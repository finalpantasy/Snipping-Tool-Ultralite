//! Renders Settings, Home, the editor frame and empty History in several
//! languages to check that translated text fits. No window, no capture.
use snipping_tool_ul::{
    config::Config,
    i18n,
    launcher::{Model, HEIGHT, WIDTH},
    settings_ui::{SettingsUi, WIN_H, WIN_W},
};
use tiny_skia::Pixmap;

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "target/language-preview".into());
    std::fs::create_dir_all(&out).unwrap();
    let langs: Vec<String> = std::env::args().skip(2).collect();
    let langs = if langs.is_empty() {
        ["en", "de", "ru", "ja", "zh-CN", "vi", "es", "fr"]
            .map(String::from)
            .to_vec()
    } else {
        langs
    };
    for lang in &langs {
        i18n::set_language(lang);
        let config = Config::default();
        let mut ui = SettingsUi::new(Config::default());
        for tab in 0..4 {
            ui.active_tab = tab;
            let mut frame = Pixmap::new(WIN_W, WIN_H).unwrap();
            ui.draw(&mut frame);
            frame
                .save_png(out.join(format!("{lang}-settings-{tab}.png")))
                .unwrap();
        }
        let model = Model::new(config.workflow.clone(), config.hotkey.capture.clone());
        let mut home = Pixmap::new(WIDTH, HEIGHT).unwrap();
        model.render(&mut home);
        home.save_png(out.join(format!("{lang}-home.png"))).unwrap();
        let editor = snipping_tool_ul::editor_ui::EditorUi::new(&config);
        let screen = snipping_tool_ul::capture::CapturedScreen {
            pixels: vec![200; 800 * 450 * 4],
            width: 800,
            height: 450,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        };
        let mut state = snipping_tool_ul::state::OverlayState::new(screen, &config);
        state.preview_mode = true;
        let mut frame = Pixmap::new(1200, 760).unwrap();
        editor.draw_base(&mut frame, 1.);
        editor.draw_controls(&mut frame, 1., &mut state, 1.);
        frame
            .save_png(out.join(format!("{lang}-editor.png")))
            .unwrap();
        let mut history = Pixmap::new(
            snipping_tool_ul::history_ui::WIN_W,
            snipping_tool_ul::history_ui::WIN_H,
        )
        .unwrap();
        snipping_tool_ul::history_ui::draw_empty_history(&mut history, false);
        history
            .save_png(out.join(format!("{lang}-history.png")))
            .unwrap();
    }
    println!("Rendered {} languages to {}", langs.len(), out.display());
}
