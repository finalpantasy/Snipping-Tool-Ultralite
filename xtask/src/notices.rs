use crate::{write_crlf, Res};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Python str.rstrip() whitespace set.
fn py_ws(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// Collects registry license notices for the locked Windows dependency graph.
/// Input: target/dependency-metadata.json, from
/// `cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc`.
pub fn run(root: &Path) -> Res<ExitCode> {
    let raw = std::fs::read_to_string(root.join("target/dependency-metadata.json"))
        .map_err(|e| format!("target/dependency-metadata.json: {e}"))?;
    let data: Value =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let ids: std::collections::HashSet<&str> = data["resolve"]["nodes"]
        .as_array()
        .ok_or("no resolve.nodes")?
        .iter()
        .filter_map(|n| n["id"].as_str())
        .collect();
    let mut pkgs: Vec<&Value> = data["packages"]
        .as_array()
        .ok_or("no packages")?
        .iter()
        .collect();
    pkgs.sort_by(|a, b| {
        (
            a["name"].as_str().unwrap_or(""),
            a["version"].as_str().unwrap_or(""),
        )
            .cmp(&(
                b["name"].as_str().unwrap_or(""),
                b["version"].as_str().unwrap_or(""),
            ))
    });
    let mut out = String::from(
        "# Dependency notices\n\nGenerated from Cargo.lock and locally installed crate license files for the Windows build. Build and optional graph entries can appear here as well.\n",
    );
    let mut count = 0;
    for p in pkgs {
        if !ids.contains(p["id"].as_str().unwrap_or("")) || p["source"].is_null() {
            continue;
        }
        let name = p["name"].as_str().unwrap_or("");
        let version = p["version"].as_str().unwrap_or("");
        let manifest = PathBuf::from(p["manifest_path"].as_str().ok_or("manifest_path")?);
        let folder = manifest.parent().ok_or("manifest parent")?.to_path_buf();
        let mut files: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&folder) {
            for e in rd.flatten() {
                let f = e.path();
                let upper = e.file_name().to_string_lossy().to_uppercase();
                if f.is_file()
                    && ["LICENSE", "COPYING", "NOTICE", "COPYRIGHT"]
                        .iter()
                        .any(|s| upper.starts_with(s))
                {
                    files.push(f);
                }
            }
        }
        // Case-insensitive name order (what the Windows run of the old script produced).
        files.sort_by(|a, b| (norm(a), a).cmp(&(norm(b), b)));
        let license = p["license"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("See crate license files");
        out.push_str(&format!(
            "\n## {name} {version}\n\nDeclared license: {license}.\n"
        ));
        if let Some(repo) = p["repository"].as_str().filter(|s| !s.is_empty()) {
            out.push_str(&format!("\nSource: {repo}\n"));
        }
        if let Some(lf) = p["license_file"].as_str().filter(|s| !s.is_empty()) {
            let extra = folder.join(lf);
            if extra.is_file() && !files.iter().any(|f| norm(f) == norm(&extra)) {
                files.push(extra);
            }
        }
        for f in &files {
            let Ok(bytes) = std::fs::read(f) else {
                continue;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            let fname = f
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push_str(&format!(
                "\n### {fname}\n\n```text\n{}\n```\n",
                text.trim_end_matches(py_ws)
            ));
        }
        count += 1;
    }
    write_crlf(&root.join("docs/DEPENDENCY_NOTICES.md"), &out)?;
    println!("Collected license metadata and available notices for {count} packages.");
    Ok(ExitCode::SUCCESS)
}
