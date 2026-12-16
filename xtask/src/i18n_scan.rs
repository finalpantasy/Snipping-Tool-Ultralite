//! Finds translatable strings in Rust source. Shared by `cargo xtask i18n`
//! and the app's tests/i18n_tests.rs (included there with #[path]).

/// `(line, text)` for each `tr("…")`, `trf("…"` and `n_("…")` in Rust source.
/// The literal may start on the next line, as rustfmt writes long calls.
pub fn scan(source: &str) -> Vec<(usize, String)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    for marker in ["tr(", "trf(", "n_("] {
        let mut from = 0;
        while let Some(pos) = source[from..].find(marker) {
            let start = from + pos;
            from = start + marker.len();
            // `str("` or `attr("` are not the marker.
            if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
                continue;
            }
            let rest = source[from..].trim_start();
            let Some(body) = rest.strip_prefix('"') else {
                continue;
            };
            if let Some(text) = literal(body) {
                let line = source[..start].matches('\n').count() + 1;
                found.push((line, text));
            }
        }
    }
    found
}

/// Decode a Rust string literal body up to its closing quote.
pub fn literal(rest: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '0' => out.push('\0'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                '\\' => out.push('\\'),
                'u' => {
                    let hex: String = chars
                        .by_ref()
                        .skip_while(|c| *c == '{')
                        .take_while(|c| *c != '}')
                        .collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                // A line continuation skips the newline and leading spaces.
                '\n' | '\r' => {
                    let rest: String = chars.collect();
                    return literal(rest.trim_start()).map(|tail| out + &tail);
                }
                _ => return None,
            },
            _ => out.push(c),
        }
    }
    None
}
