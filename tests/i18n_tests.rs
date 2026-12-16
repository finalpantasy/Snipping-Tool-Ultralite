//! Every interface string has a translation in every language, with the same
//! placeholders, and every catalog parses.

#[path = "../xtask/src/i18n_scan.rs"]
#[allow(dead_code)]
mod scan;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use snipping_tool_ul::i18n::{self, LANGUAGES};

fn source_keys() -> BTreeMap<String, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = BTreeMap::new();
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for (line, key) in scan::scan(&text) {
                    out.entry(key)
                        .or_insert_with(|| format!("{}:{line}", path.display()));
                }
            }
        }
    }
    out
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        out.insert(&after[..close]);
        rest = &after[close + 1..];
    }
    out
}

fn catalog(code: &str) -> BTreeMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("locales")
        .join(format!("{code}.toml"));
    let text = std::fs::read_to_string(&path).unwrap();
    let table: toml::Table = text
        .parse()
        .unwrap_or_else(|e| panic!("{code}.toml does not parse: {e}"));
    table
        .into_iter()
        .map(|(k, v)| (k, v.as_str().unwrap_or_default().to_string()))
        .collect()
}

#[test]
fn source_strings_are_found() {
    let keys = source_keys();
    assert!(keys.len() > 100, "only {} strings found", keys.len());
    assert!(keys.contains_key("Copied to clipboard"));
}

#[test]
fn every_language_translates_every_string_with_the_same_placeholders() {
    let keys = source_keys();
    let mut problems = Vec::new();
    for language in &LANGUAGES[1..] {
        let catalog = catalog(language.code);
        for (key, place) in &keys {
            match catalog.get(key) {
                None => problems.push(format!("{}: missing {key:?} ({place})", language.code)),
                Some(t) if t.trim().is_empty() => {
                    problems.push(format!("{}: empty {key:?}", language.code))
                }
                Some(t) if placeholders(t) != placeholders(key) => problems.push(format!(
                    "{}: placeholders differ in {key:?} -> {t:?}",
                    language.code
                )),
                _ => {}
            }
        }
        for key in catalog.keys() {
            if !keys.contains_key(key) {
                problems.push(format!("{}: stale {key:?}", language.code));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} translation problems:\n{}",
        problems.len(),
        problems
            .iter()
            .take(60)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn switching_language_changes_text_and_english_is_the_default() {
    assert_eq!(i18n::tr("Copied to clipboard"), "Copied to clipboard");
    i18n::set_language("de");
    let german = i18n::tr("Copied to clipboard");
    i18n::set_language("en");
    assert_ne!(german, "Copied to clipboard");
    assert_eq!(i18n::tr("Copied to clipboard"), "Copied to clipboard");
}

#[test]
fn scanner_finds_literals_that_rustfmt_moved_to_the_next_line() {
    let source = "let a = tr(\n        \"Wrapped key\",\n    );\nlet b = attr(\"not a key\");\nlet c = trf(  \"Spaced {x}\", &[]);";
    let found: Vec<String> = scan::scan(source).into_iter().map(|(_, t)| t).collect();
    assert!(found.contains(&"Wrapped key".to_string()), "{found:?}");
    assert!(found.contains(&"Spaced {x}".to_string()), "{found:?}");
    assert!(!found.iter().any(|t| t == "not a key"), "{found:?}");
}
