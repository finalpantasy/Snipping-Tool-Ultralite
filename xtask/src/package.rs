use crate::Res;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime};

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// First `version = "..."` line of Cargo.toml (greedy to the last quote, like the old regex).
fn read_version(root: &Path) -> Res<String> {
    let text =
        std::fs::read_to_string(root.join("Cargo.toml")).map_err(|e| format!("Cargo.toml: {e}"))?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("version = \"") {
            if let Some(end) = rest.rfind('"') {
                if end > 0 {
                    return Ok(rest[..end].to_string());
                }
            }
        }
    }
    Err("no version line in Cargo.toml".into())
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Res<()> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel_name = format!("{rel}/{name}");
        let path = entry.path();
        if path.is_dir() {
            walk(&path, &rel_name, out)?;
        } else if path.is_file() {
            out.push((rel_name, path));
        }
    }
    Ok(())
}

/// Python json.dumps(obj, indent=1) for a flat string->string map (ensure_ascii on).
fn json_dumps(map: &BTreeMap<String, String>) -> String {
    fn esc(s: &str) -> String {
        let mut o = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                '\t' => o.push_str("\\t"),
                '\u{8}' => o.push_str("\\b"),
                '\u{c}' => o.push_str("\\f"),
                c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                    let mut b = [0u16; 2];
                    for u in c.encode_utf16(&mut b) {
                        o.push_str(&format!("\\u{:04x}", u));
                    }
                }
                c => o.push(c),
            }
        }
        o.push('"');
        o
    }
    if map.is_empty() {
        return "{}".into();
    }
    let items: Vec<String> = map
        .iter()
        .map(|(k, v)| format!(" {}: {}", esc(k), esc(v)))
        .collect();
    format!("{{\n{}\n}}", items.join(",\n"))
}

pub fn run(root: &Path, out_dir: &Path) -> Res<ExitCode> {
    let version = read_version(root)?;
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    files.insert(
        "snipping-tool-ul.exe".into(),
        root.join("target/release/snipping-tool-ul.exe"),
    );
    for name in [
        "CHANGELOG.md",
        "LICENSE",
        "README.md",
        "THIRD_PARTY_NOTICES.md",
    ] {
        files.insert(name.into(), root.join(name));
    }
    for folder in ["assets", "docs", "scripts"] {
        let mut found = Vec::new();
        walk(&root.join(folder), folder, &mut found)?;
        files.extend(found);
    }

    let mut sums: BTreeMap<String, String> = BTreeMap::new();
    let mut data: Vec<(&String, Vec<u8>)> = Vec::new();
    for (k, p) in &files {
        let bytes = std::fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))?;
        sums.insert(k.clone(), hex_upper(&Sha256::digest(&bytes)));
        data.push((k, bytes));
    }

    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let name = format!("Snipping-Tool-UL-{version}-Windows-x64.zip");
    let zip_path = out_dir.join(&name);
    let file = std::fs::File::create(&zip_path)
        .map_err(|e| format!("create {}: {e}", zip_path.display()))?;
    let mut z = zip::ZipWriter::new(file);
    // Fixed timestamp (1980-01-01) so the same inputs always give the same archive.
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9))
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    for (k, bytes) in &data {
        z.start_file(k.as_str(), opts).map_err(|e| e.to_string())?;
        z.write_all(bytes).map_err(|e| e.to_string())?;
    }
    z.start_file("SHA256.json", opts)
        .map_err(|e| e.to_string())?;
    z.write_all((json_dumps(&sums) + "\n").as_bytes())
        .map_err(|e| e.to_string())?;
    z.finish().map_err(|e| e.to_string())?;

    let digest = hex_upper(&Sha256::digest(
        std::fs::read(&zip_path).map_err(|e| e.to_string())?,
    ));
    let sums_name = format!("SHA256SUMS-{version}.txt");
    let sums_path = out_dir.join(&sums_name);
    std::fs::write(&sums_path, format!("{digest}  {name}\n")).map_err(|e| e.to_string())?;

    let dir = out_dir.to_string_lossy().replace('\\', "/");
    let lines = format!("zip={dir}/{name}\nsums={dir}/{sums_name}\n");
    print!("{lines}");
    if let Ok(gh) = std::env::var("GITHUB_OUTPUT") {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&gh)
            .map_err(|e| format!("{gh}: {e}"))?;
        f.write_all(lines.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(ExitCode::SUCCESS)
}
