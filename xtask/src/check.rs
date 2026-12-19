//! `cargo xtask check`: one fast, low-priority pass over what changed, with
//! one short line per step, made for people and agents alike.
//!
//! Steps: format, translations, lint (warnings in changed files only), tests.
//! Tests cover the library plus the integration suites that touch a changed
//! file; `--full` runs every suite. `--json` prints one JSON object at the end.
//! Full logs go to `<target>/xtask-check/`.

use crate::Res;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

pub struct Options {
    pub full: bool,
    pub json: bool,
    /// Compare with this git ref instead of the working tree's HEAD.
    pub base: Option<String>,
}

struct Step {
    name: &'static str,
    ok: bool,
    seconds: f64,
    summary: String,
    details: Vec<String>,
}

/// Finished steps; prints each one as it ends so a slow build is never silent.
struct Report {
    json: bool,
    steps: Vec<Step>,
}

impl Report {
    fn push(&mut self, s: Step) {
        if !self.json {
            println!(
                "{} {:<12} {:>6.1}s  {}",
                if s.ok { "PASS" } else { "FAIL" },
                s.name,
                s.seconds,
                s.summary
            );
            for d in &s.details {
                println!("       {d}");
            }
        }
        self.steps.push(s);
    }
}

/// Lowers this process's priority so cargo and the tests it starts (which
/// inherit it) leave the machine responsive.
fn lower_priority() {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn SetPriorityClass(process: isize, class: u32) -> i32;
        }
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        // SAFETY: the pseudo handle needs no closing; both calls are plain Win32.
        unsafe {
            SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        }
    }
}

fn target_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"))
}

fn run(root: &Path, program: &str, args: &[&str], log: &Path) -> Res<(bool, String)> {
    let out = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::write(log, &text);
    Ok((out.status.success(), text))
}

/// Changed and untracked files, relative to the root, with `/` separators.
fn changed_files(root: &Path, base: Option<&str>) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut add = |args: &[&str]| {
        if let Ok(out) = Command::new("git").args(args).current_dir(root).output() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let line = line.trim();
                if !line.is_empty() {
                    files.insert(line.replace('\\', "/"));
                }
            }
        }
    };
    add(&["diff", "--name-only", base.unwrap_or("HEAD")]);
    add(&["ls-files", "--others", "--exclude-standard"]);
    files
}

/// Line ranges each changed file gained, from `git diff -U0`; untracked
/// files count as entirely new (`None`).
fn changed_lines(
    root: &Path,
    base: Option<&str>,
    changed: &BTreeSet<String>,
) -> std::collections::BTreeMap<String, Option<Vec<(u32, u32)>>> {
    let mut map: std::collections::BTreeMap<String, Option<Vec<(u32, u32)>>> =
        changed.iter().map(|f| (f.clone(), None)).collect();
    let Ok(out) = Command::new("git")
        .args(["diff", "-U0", "--no-color", base.unwrap_or("HEAD")])
        .current_dir(root)
        .output()
    else {
        return map;
    };
    let mut file = String::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(path) = line.strip_prefix("+++ b/") {
            file = path.to_string();
            map.insert(file.clone(), Some(Vec::new()));
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            // @@ -a,b +c,d @@
            let Some(plus) = hunk.split_whitespace().find(|w| w.starts_with('+')) else {
                continue;
            };
            let mut parts = plus[1..].split(',');
            let start: u32 = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let count: u32 = parts.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            if count > 0 {
                if let Some(Some(ranges)) = map.get_mut(&file) {
                    ranges.push((start, start + count - 1));
                }
            }
        }
    }
    map
}

fn touched(
    lines: &std::collections::BTreeMap<String, Option<Vec<(u32, u32)>>>,
    file: &str,
    line: u32,
) -> bool {
    match lines.get(file) {
        None => false,
        Some(None) => true,
        Some(Some(ranges)) => ranges.iter().any(|&(a, b)| line >= a && line <= b),
    }
}

/// `src/recording/voice.rs` -> `recording`; `src/agent.rs` -> `agent`.
fn module_of(file: &str) -> Option<String> {
    let rest = file.strip_prefix("src/")?;
    let first = rest.split('/').next()?;
    let name = first.strip_suffix(".rs").unwrap_or(first);
    (name != "main" && name != "lib").then(|| name.to_string())
}

/// Integration suites to run for these changes: changed suites, suites that
/// use a changed module, and every suite when main.rs, lib.rs or a shared
/// test helper changed.
pub fn select_suites(root: &Path, changed: &BTreeSet<String>) -> Option<Vec<String>> {
    let everything = changed.iter().any(|f| {
        f == "src/main.rs"
            || f == "src/lib.rs"
            || f == "Cargo.toml"
            || f == "Cargo.lock"
            || f.starts_with("tests/support/")
            || f == "build.rs"
    });
    if everything {
        return None;
    }
    let modules: Vec<String> = changed.iter().filter_map(|f| module_of(f)).collect();
    let mut suites = Vec::new();
    let Ok(dir) = std::fs::read_dir(root.join("tests")) else {
        return Some(suites);
    };
    let mut entries: Vec<_> = dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let rel = format!("tests/{stem}.rs");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let use_lines: Vec<&str> = text
            .lines()
            .filter(|l| l.trim_start().starts_with("use snipping_tool_ul"))
            .collect();
        let uses = modules.iter().any(|m| {
            text.contains(&format!("snipping_tool_ul::{m}::"))
                || use_lines.iter().any(|l| {
                    l.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|w| w == m)
                })
        });
        if changed.contains(&rel) || uses {
            suites.push(stem);
        }
    }
    Some(suites)
}

/// Lines of a test log worth showing: failures and the first panic lines.
fn test_failures(log: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in log.lines() {
        let t = line.trim();
        if (t.starts_with("test ") && t.ends_with("FAILED"))
            || t.contains("panicked at")
            || t.starts_with("error[")
            || t.starts_with("error:")
        {
            out.push(t.chars().take(220).collect());
        }
        if out.len() >= 12 {
            out.push("...".into());
            break;
        }
    }
    out
}

fn test_counts(log: &str) -> (u64, u64, u64) {
    let (mut p, mut f, mut i) = (0, 0, 0);
    for line in log.lines() {
        if let Some(rest) = line.trim().strip_prefix("test result: ") {
            let num = |key: &str| {
                rest.split(';')
                    .find(|s| s.trim().ends_with(key))
                    .and_then(|s| s.split_whitespace().rev().nth(1))
                    .and_then(|n| n.parse::<u64>().ok())
                    .unwrap_or(0)
            };
            p += num("passed");
            f += num("failed");
            i += num("ignored");
        }
    }
    (p, f, i)
}

pub fn run_check(root: &Path, opts: &Options) -> Res<ExitCode> {
    lower_priority();
    let logs = target_dir(root).join("xtask-check");
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    let changed = changed_files(root, opts.base.as_deref());
    let lines = changed_lines(root, opts.base.as_deref(), &changed);
    if !opts.json {
        println!(
            "{} changed file(s); logs in {}",
            changed.len(),
            logs.display()
        );
    }
    let mut report = Report {
        json: opts.json,
        steps: Vec::new(),
    };

    // Format.
    let t = Instant::now();
    let (ok, log) = run(root, "cargo", &["fmt", "--check"], &logs.join("fmt.log"))?;
    let unformatted: BTreeSet<String> = log
        .lines()
        .filter_map(|l| l.strip_prefix("Diff in "))
        .map(|l| {
            let l = l.trim().trim_start_matches(r"\\?\");
            let skip = if l.as_bytes().get(1) == Some(&b':') {
                2
            } else {
                0
            };
            let end = l[skip..].find(':').map_or(l.len(), |i| i + skip);
            l[..end].to_string()
        })
        .collect();
    report.push(Step {
        name: "format",
        ok,
        seconds: t.elapsed().as_secs_f64(),
        summary: if ok {
            "formatted".into()
        } else {
            format!("{} file(s) need `cargo fmt`", unformatted.len().max(1))
        },
        details: unformatted.into_iter().take(10).collect(),
    });

    // Translations: missing or stale strings in any language.
    let t = Instant::now();
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let root_s = root.to_string_lossy();
    let (ran, log) = run(
        root,
        &me.to_string_lossy(),
        &["i18n", "--root", &root_s],
        &logs.join("i18n.log"),
    )?;
    let behind: Vec<String> = log
        .lines()
        .filter(|l| {
            l.contains(" missing") && {
                let n: Vec<u64> = l
                    .split_whitespace()
                    .filter_map(|w| w.parse().ok())
                    .collect();
                n.iter().any(|&x| x > 0)
            }
        })
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let langs = log.lines().filter(|l| l.contains(" missing")).count();
    report.push(Step {
        name: "translations",
        ok: ran && behind.is_empty(),
        seconds: t.elapsed().as_secs_f64(),
        summary: if behind.is_empty() {
            format!("{langs} languages complete")
        } else {
            format!("{} of {langs} languages behind", behind.len())
        },
        details: behind,
    });

    // Lint: errors anywhere, warnings only in changed files.
    let t = Instant::now();
    let (built, log) = run(
        root,
        "cargo",
        &[
            "clippy",
            "--release",
            "--locked",
            "--all-targets",
            "--message-format=short",
        ],
        &logs.join("clippy.log"),
    )?;
    let mut lint: Vec<String> = log
        .lines()
        .filter(|l| l.contains(": warning: ") || l.contains(": error"))
        .filter(|l| {
            let file = l.split(':').next().unwrap_or("").replace('\\', "/");
            let line: u32 = l
                .split(':')
                .nth(1)
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            l.contains(": error") || touched(&lines, &file, line)
        })
        .map(|l| l.chars().take(220).collect())
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();
    let new_warnings = lint.len();
    lint.truncate(15);
    report.push(Step {
        name: "lint",
        ok: built && new_warnings == 0,
        seconds: t.elapsed().as_secs_f64(),
        summary: if !built {
            "build failed".into()
        } else if new_warnings == 0 {
            "no warnings in changed files".into()
        } else {
            format!("{new_warnings} warning(s) in changed files")
        },
        details: lint,
    });

    // Tests.
    let t = Instant::now();
    let suites = if opts.full {
        None
    } else {
        select_suites(root, &changed)
    };
    let mut args: Vec<String> = ["test", "--release", "--locked", "--no-fail-fast"]
        .map(String::from)
        .to_vec();
    let scope = match &suites {
        None => "all suites".to_string(),
        Some(list) => {
            args.push("--lib".into());
            args.push("--bins".into());
            for s in list {
                args.push("--test".into());
                args.push(s.clone());
            }
            if list.is_empty() {
                "library only".into()
            } else {
                format!("library + {}", list.join(", "))
            }
        }
    };
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (tests_ok, log) = run(root, "cargo", &arg_refs, &logs.join("test.log"))?;
    let (p, f, i) = test_counts(&log);
    report.push(Step {
        name: "tests",
        ok: tests_ok && f == 0,
        seconds: t.elapsed().as_secs_f64(),
        summary: format!("{p} passed, {f} failed, {i} ignored ({scope})"),
        details: if tests_ok {
            Vec::new()
        } else {
            test_failures(&log)
        },
    });

    let steps = &report.steps;
    let all_ok = steps.iter().all(|s| s.ok);
    if opts.json {
        let json = serde_json::json!({
            "ok": all_ok,
            "changed_files": changed.len(),
            "logs": logs,
            "steps": steps.iter().map(|s| serde_json::json!({
                "name": s.name, "ok": s.ok, "seconds": (s.seconds * 10.0).round() / 10.0,
                "summary": s.summary, "details": s.details,
            })).collect::<Vec<_>>(),
        });
        println!("{json}");
    }
    Ok(if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_come_from_source_paths() {
        assert_eq!(module_of("src/agent.rs").as_deref(), Some("agent"));
        assert_eq!(
            module_of("src/recording/voice.rs").as_deref(),
            Some("recording")
        );
        assert_eq!(module_of("src/main.rs"), None);
        assert_eq!(module_of("tests/a.rs"), None);
    }

    #[test]
    fn counts_add_up_across_suites() {
        let log = "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured\n\
                   test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured\n";
        assert_eq!(test_counts(log), (5, 1, 1));
    }

    #[test]
    fn shared_changes_select_every_suite() {
        let changed: BTreeSet<String> = ["src/main.rs".to_string()].into();
        assert!(select_suites(Path::new("."), &changed).is_none());
    }
}
