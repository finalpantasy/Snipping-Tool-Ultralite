//! Repository tooling. Run from the repository root with `cargo xtask <command>`.
//!
//! Commands:
//!   png-size <file> [--expect WxH]   check a PNG signature and print its size
//!   package-windows [--out DIR]      build the Windows zip, SHA256.json and SHA256SUMS
//!   notices                          write docs/DEPENDENCY_NOTICES.md
//!   chart                            write docs/media/comparison-{light,dark}.svg
//!   concepts                         write design/frosted/{capture,editor}-frosted.svg
//!   i18n                             regenerate locales/_template.toml, report gaps
//!   check [--full] [--json] [--base REF]  format, translations, lint and tests for what changed
//!
//! Every command takes `--root DIR` (default: current directory).

mod chart;
mod check;
mod concepts;
mod i18n;
mod notices;
mod package;
mod png;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub type Res<T> = Result<T, String>;

/// Generated text files are written with CRLF line ends, matching the files
/// already committed to the repository (they were produced on Windows).
pub fn write_crlf(path: &Path, text: &str) -> Res<()> {
    let text = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n");
    std::fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: cargo xtask <png-size <file> [--expect WxH] | package-windows [--out DIR] | notices | chart | concepts | i18n | check [--full] [--json] [--base REF]> [--root DIR]"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return usage();
    }
    let cmd = args.remove(0);
    let mut root = PathBuf::from(".");
    let mut out: Option<PathBuf> = None;
    let mut expect: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let take = |i: &mut usize| -> Option<String> {
            *i += 1;
            args.get(*i).cloned()
        };
        match args[i].as_str() {
            "--root" => match take(&mut i) {
                Some(v) => root = PathBuf::from(v),
                None => return usage(),
            },
            "--out" => match take(&mut i) {
                Some(v) => out = Some(PathBuf::from(v)),
                None => return usage(),
            },
            "--expect" => match take(&mut i) {
                Some(v) => expect = Some(v),
                None => return usage(),
            },
            _ => positional.push(args[i].clone()),
        }
        i += 1;
    }
    let result = match cmd.as_str() {
        "png-size" => match positional.first() {
            Some(f) => png::run(Path::new(f), expect.as_deref()),
            None => return usage(),
        },
        "package-windows" => package::run(&root, out.as_deref().unwrap_or(Path::new("out"))),
        "notices" => notices::run(&root),
        "chart" => chart::run(&root),
        "concepts" => concepts::run(&root),
        "i18n" => i18n::run(&root),
        "check" => {
            let base = positional
                .iter()
                .position(|a| a == "--base")
                .and_then(|i| positional.get(i + 1).cloned());
            check::run_check(
                &root,
                &check::Options {
                    full: positional.iter().any(|a| a == "--full"),
                    json: positional.iter().any(|a| a == "--json"),
                    base,
                },
            )
        }
        _ => return usage(),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
