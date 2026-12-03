use snipping_tool_ul::{
    config::Config,
    settings_ui::{Action, SettingsUi, WIN_H, WIN_W},
    ui::editor_window_level,
};
use winit::window::WindowLevel;

#[test]
fn editor_stays_on_top_only_when_chosen_and_nothing_else_is_open() {
    assert_eq!(editor_window_level(true, false), WindowLevel::AlwaysOnTop);
    // Settings, History, About or the Save As dialog must never be covered.
    assert_eq!(editor_window_level(true, true), WindowLevel::Normal);
    assert_eq!(editor_window_level(false, false), WindowLevel::Normal);
    assert_eq!(editor_window_level(false, true), WindowLevel::Normal);
}

#[test]
fn keep_on_top_defaults_off_and_old_configs_load_without_it() {
    assert!(!Config::default().general.editor_on_top);
    let old: Config = toml::from_str("[general]\ntheme = \"light\"\n").unwrap();
    assert!(!old.general.editor_on_top);
    let mut on = Config::default();
    on.general.editor_on_top = true;
    let back: Config = toml::from_str(&toml::to_string(&on).unwrap()).unwrap();
    assert!(back.general.editor_on_top);
}

#[test]
fn keep_on_top_switch_is_visible_above_the_footer_and_toggles() {
    let mut ui = SettingsUi::new(Config::default());
    let mut p = tiny_skia::Pixmap::new(WIN_W, WIN_H).unwrap();
    ui.draw(&mut p);
    // The row must sit above the footer divider (WIN_H - 72) and the save
    // error banner (WIN_H - 96), so it is never hidden or overlapped.
    let row_y = (105..WIN_H - 96)
        .find(|&y| matches!(ui.on_click(330., y as f32), Some(Action::ToggleEditorOnTop)))
        .expect("Keep editor on top must be clickable above the footer");
    let last_row = (105..WIN_H)
        .filter(|&y| matches!(ui.on_click(330., y as f32), Some(Action::ToggleEditorOnTop)))
        .max()
        .unwrap();
    assert!(last_row < WIN_H - 96, "row ends at {last_row}");
    assert!(row_y > 105);
    assert!(!ui.handle_action(Action::ToggleEditorOnTop));
    assert!(ui.config.general.editor_on_top);
    ui.handle_action(Action::ToggleEditorOnTop);
    assert!(!ui.config.general.editor_on_top);
}
