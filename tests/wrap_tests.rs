use snipping_tool_ul::ui::{measure, wrap};

#[test]
fn english_wraps_at_spaces_within_the_width() {
    let text = "Win+Shift+S is not remapped. Capture hotkey is configured in General. Startup stays optional.";
    let lines = wrap(text, 11., 200.);
    assert!(lines.len() >= 2, "{lines:?}");
    for line in &lines {
        assert!(measure(line, 11.) <= 200., "{line}");
        assert!(!line.starts_with(' ') && !line.ends_with(' '));
    }
    assert_eq!(lines.join(" "), text);
}

#[test]
fn text_without_spaces_breaks_inside_words() {
    let text = "UL をこのアカウントにインストールしてから、このアカウントの Microsoft Snipping Tool を削除します。";
    let lines = wrap(text, 12., 120.);
    assert!(lines.len() >= 2, "{lines:?}");
    for line in &lines {
        assert!(measure(line, 12.) <= 120., "{line}");
    }
    assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
}

#[test]
fn short_and_empty_text() {
    assert_eq!(wrap("Copied", 12., 300.), vec!["Copied".to_string()]);
    assert!(wrap("", 12., 300.).is_empty());
}
