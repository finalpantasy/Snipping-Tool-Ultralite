//! Interface translations.
//!
//! English text is its own key: `tr("Copy")` returns the active language's
//! translation of "Copy", or "Copy" itself when there is none. Each language is
//! a `locales/<code>.toml` file of `"English" = "Translation"` lines, embedded
//! in the binary and parsed only when that language is first used.
//!
//! `{name}` placeholders are filled by [`trf`]. Text kept in tables, such as
//! tab names, is marked with [`n_`] so `cargo xtask i18n` can find it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// One interface language.
pub struct Language {
    /// BCP 47 tag, also the `general.language` setting value.
    pub code: &'static str,
    /// The language's own name for itself, shown in Settings.
    pub native: &'static str,
    /// The embedded catalog; empty for English.
    source: &'static str,
}

macro_rules! language {
    ($code:literal, $native:literal) => {
        Language {
            code: $code,
            native: $native,
            source: include_str!(concat!("../locales/", $code, ".toml")),
        }
    };
}

/// English first; the rest roughly by number of speakers. Scripts that need
/// text shaping (Arabic, Devanagari, Bengali, Thai) wait for a shaping engine:
/// the glyph-by-glyph renderer would draw them wrongly.
pub static LANGUAGES: &[Language] = &[
    Language {
        code: "en",
        native: "English",
        source: "",
    },
    language!("zh-CN", "简体中文"),
    language!("es", "Español"),
    language!("fr", "Français"),
    language!("pt-BR", "Português (Brasil)"),
    language!("ru", "Русский"),
    language!("ja", "日本語"),
    language!("de", "Deutsch"),
    language!("id", "Bahasa Indonesia"),
    language!("tr", "Türkçe"),
    language!("vi", "Tiếng Việt"),
    language!("ko", "한국어"),
    language!("it", "Italiano"),
    language!("pl", "Polski"),
    language!("uk", "Українська"),
    language!("zh-TW", "繁體中文"),
];

/// The `general.language` value that follows the system language.
pub const AUTO: &str = "auto";

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static CATALOGS: OnceLock<Vec<OnceLock<HashMap<&'static str, &'static str>>>> = OnceLock::new();

fn catalog(index: usize) -> &'static HashMap<&'static str, &'static str> {
    let slots = CATALOGS.get_or_init(|| LANGUAGES.iter().map(|_| OnceLock::new()).collect());
    slots[index].get_or_init(|| parse(LANGUAGES[index].source))
}

/// Parse a catalog. A bad file falls back to English instead of failing: a
/// translation mistake must never stop the app from starting.
pub fn parse(source: &str) -> HashMap<&'static str, &'static str> {
    if source.is_empty() {
        return HashMap::new();
    }
    match source.parse::<toml::Table>() {
        Ok(table) => table
            .into_iter()
            .filter_map(|(key, value)| match value {
                toml::Value::String(text) if !text.is_empty() => Some((
                    &*Box::leak(key.into_boxed_str()),
                    &*Box::leak(text.into_boxed_str()),
                )),
                _ => None,
            })
            .collect(),
        Err(error) => {
            tracing::warn!("Translation catalog could not be read: {error}");
            HashMap::new()
        }
    }
}

/// Marks text for translation where it is stored, not shown. Look it up with
/// [`tr`] when drawing.
pub const fn n_(text: &'static str) -> &'static str {
    text
}

/// The active language's text for `english`.
pub fn tr(english: &str) -> &str {
    let index = CURRENT.load(Ordering::Relaxed);
    if index == 0 {
        return english;
    }
    catalog(index).get(english).copied().unwrap_or(english)
}

/// [`tr`], then each `{name}` replaced by its value.
pub fn trf(english: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    fill(tr(english), args)
}

/// Replace `{name}` placeholders. Unknown names are left as written.
pub fn fill(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match args.iter().find(|(key, _)| *key == name) {
                    Some((_, value)) => out.push_str(&value.to_string()),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The active language.
pub fn current() -> &'static Language {
    &LANGUAGES[CURRENT.load(Ordering::Relaxed)]
}

pub fn current_index() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

/// Apply a `general.language` setting: a language code, or "auto" (or
/// anything unknown) for the system language.
pub fn set_language(setting: &str) {
    let index = if setting.is_empty() || setting.eq_ignore_ascii_case(AUTO) {
        system_languages().iter().find_map(|tag| match_tag(tag))
    } else {
        match_tag(setting)
    }
    .unwrap_or(0);
    CURRENT.store(index, Ordering::Relaxed);
}

/// The best supported language for a BCP 47 or POSIX tag such as `de-AT`,
/// `zh-Hant-HK`, `pt_PT.UTF-8` or `sr-Latn`.
pub fn match_tag(tag: &str) -> Option<usize> {
    let tag = tag
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .replace('_', "-")
        .to_ascii_lowercase();
    if tag.is_empty() || tag == "c" || tag == "posix" {
        return None;
    }
    if let Some(i) = LANGUAGES
        .iter()
        .position(|l| l.code.eq_ignore_ascii_case(&tag))
    {
        return Some(i);
    }
    let mut parts = tag.split('-');
    let primary = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let code = match primary {
        // Traditional script, or a region that uses it.
        "zh" if rest
            .iter()
            .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo")) =>
        {
            "zh-TW"
        }
        "zh" => "zh-CN",
        "pt" => "pt-BR",
        // Older Indonesian code still sent by some systems.
        "in" => "id",
        other => other,
    };
    LANGUAGES
        .iter()
        .position(|l| l.code.eq_ignore_ascii_case(code))
}

/// The user's preferred interface languages, most preferred first.
pub fn system_languages() -> Vec<String> {
    let mut tags = Vec::new();
    // An explicit environment setting wins on every system, which also makes
    // the language easy to try: `LANG=de snipping-tool-ul`.
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            if !value.is_empty() {
                tags.push(value);
                break;
            }
        }
    }
    if let Ok(list) = std::env::var("LANGUAGE") {
        tags.extend(list.split(':').filter(|t| !t.is_empty()).map(String::from));
    }
    tags.extend(platform_languages());
    tags
}

#[cfg(target_os = "windows")]
fn platform_languages() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, PWSTR::null(), &mut len)
            .is_err()
            || len == 0
        {
            return Vec::new();
        }
        let mut buffer = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
        .is_err()
        {
            return Vec::new();
        }
        buffer
            .split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

#[cfg(target_os = "macos")]
fn platform_languages() -> Vec<String> {
    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFLocaleCopyPreferredLanguages() -> core_foundation::array::CFArrayRef;
    }
    // GUI apps started from Finder get no LANG, so ask the system.
    unsafe {
        let array = CFLocaleCopyPreferredLanguages();
        if array.is_null() {
            return Vec::new();
        }
        let array: CFArray<CFString> = CFArray::wrap_under_create_rule(array);
        array.iter().map(|s| s.to_string()).collect()
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn platform_languages() -> Vec<String> {
    Vec::new()
}

/// Is the active language written with Han characters? Used to pick the CJK
/// fallback font order so Chinese, Japanese and Korean each look right.
pub fn cjk_preference() -> Option<&'static str> {
    match current().code {
        "zh-CN" => Some("zh-CN"),
        "zh-TW" => Some("zh-TW"),
        "ja" => Some("ja"),
        "ko" => Some("ko"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_match_the_closest_language() {
        let code = |t: &str| match_tag(t).map(|i| LANGUAGES[i].code);
        assert_eq!(code("de-AT"), Some("de"));
        assert_eq!(code("zh-Hant-HK"), Some("zh-TW"));
        assert_eq!(code("zh_HK.UTF-8"), Some("zh-TW"));
        assert_eq!(code("zh-Hans-CN"), Some("zh-CN"));
        assert_eq!(code("zh-SG"), Some("zh-CN"));
        assert_eq!(code("pt_PT.UTF-8"), Some("pt-BR"));
        assert_eq!(code("en-GB"), Some("en"));
        assert_eq!(code("in-ID"), Some("id"));
        assert_eq!(code("C"), None);
        assert_eq!(code("C.UTF-8"), None);
        assert_eq!(code("xx-YY"), None);
        assert_eq!(code(""), None);
    }

    #[test]
    fn placeholders_are_filled_by_name() {
        let n = 3;
        assert_eq!(
            fill("{n} of {total}", &[("n", &n), ("total", &7)]),
            "3 of 7"
        );
        assert_eq!(
            fill("keep {unknown} and {", &[("n", &n)]),
            "keep {unknown} and {"
        );
    }

    #[test]
    fn a_broken_catalog_falls_back_to_english() {
        assert!(parse("this is = not toml \"").is_empty());
        let good = parse("\"Copy\" = \"Kopieren\"\n\"Empty\" = \"\"");
        assert_eq!(good.get("Copy"), Some(&"Kopieren"));
        assert!(!good.contains_key("Empty"));
    }
}
