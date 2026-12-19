use snipping_tool_ul::config::Config;

#[test]
fn one_wrong_value_keeps_every_other_setting() {
    let text = r#"
[general]
default_thickness = "thick"
theme = "light"
history_enabled = true
editor_on_top = true
language = "de"

[workflow]
auto_save = true
open_preview = 7
"#;
    assert!(toml::from_str::<Config>(text).is_err());
    let (cfg, dropped) = Config::parse_lenient(text).expect("valid TOML");
    assert_eq!(cfg.general.theme, "light");
    assert!(cfg.general.history_enabled);
    assert!(cfg.general.editor_on_top);
    assert_eq!(cfg.general.language, "de");
    assert!(cfg.workflow.auto_save);
    assert!(
        cfg.workflow.open_preview,
        "bad value falls back to its default"
    );
    assert_eq!(
        cfg.general.default_thickness,
        Config::default().general.default_thickness
    );
    assert_eq!(
        dropped,
        ["workflow.open_preview", "general.default_thickness"]
    );
}

#[test]
fn every_section_accepts_any_single_valid_key() {
    // Lenient parsing tests keys one at a time, so no section may require
    // a field: serialize the defaults and parse each key alone.
    let text = toml::to_string(&Config::default()).unwrap();
    let (_, dropped) = Config::parse_lenient(&text).unwrap();
    assert!(dropped.is_empty(), "keys wrongly dropped: {dropped:?}");
}

#[test]
fn broken_toml_is_not_lenient() {
    assert!(Config::parse_lenient("[general\ntheme = ").is_none());
}

#[test]
fn voice_note_settings_round_trip_and_default_sensibly() {
    let defaults = Config::default().recording;
    assert!(
        defaults.microphone,
        "a voice note records the microphone by default"
    );
    assert!(!defaults.pc_sound, "PC sound is opt-in");
    assert_eq!(defaults.voice_hotkey, "Ctrl+Shift+Alt+V");

    let mut cfg = Config::default();
    cfg.recording.microphone = false;
    cfg.recording.pc_sound = true;
    cfg.recording.voice_hotkey = String::new();
    let text = toml::to_string(&cfg).unwrap();
    let back: Config = toml::from_str(&text).unwrap();
    assert!(!back.recording.microphone);
    assert!(back.recording.pc_sound);
    assert_eq!(
        back.recording.voice_hotkey, "",
        "an empty shortcut stays off"
    );

    let (lenient, dropped) =
        Config::parse_lenient("[recording]\nmicrophone = \"yes\"\npc_sound = true\n").unwrap();
    assert!(
        lenient.recording.microphone,
        "bad value falls back to its default"
    );
    assert!(lenient.recording.pc_sound);
    assert_eq!(dropped, ["recording.microphone"]);
}
