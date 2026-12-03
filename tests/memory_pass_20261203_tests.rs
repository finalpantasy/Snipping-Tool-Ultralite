//! Memory pass 2026-12-03: freeing caches and buffers must not change what is
//! drawn, copied or saved. Synthetic pixels and font files only: no window,
//! capture or clipboard.
use snipping_tool_ul::{
    about,
    capture::CapturedScreen,
    config::Config,
    editor_ui::EditorUi,
    export,
    font::LazyFont,
    geometry::{Color, Point, Size},
    launcher,
    overlay::selection::Selection,
    preview::EditorView,
    preview_render::PreviewRenderer,
    settings_ui,
    state::OverlayState,
    tools::Annotation,
};
use tiny_skia::Pixmap;

fn pixels(width: u32, height: u32) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            [(x * 7) as u8, (y * 5) as u8, ((x ^ y) * 3) as u8, 255]
        })
        .collect()
}

fn marks(width: u32, height: u32) -> Vec<Annotation> {
    let (w, h) = (width as f32, height as f32);
    vec![
        Annotation::Arrow {
            start: Point::new(w * 0.1, h * 0.1),
            end: Point::new(w * 0.6, h * 0.5),
            color: Color::red(),
            thickness: 5.,
        },
        Annotation::Pixelate {
            top_left: Point::new(w * 0.3, h * 0.2),
            size: Size::new(w * 0.4, h * 0.4),
            block_size: 8,
        },
        Annotation::Rectangle {
            top_left: Point::new(w * 0.5, h * 0.6),
            size: Size::new(w * 0.3, h * 0.2),
            color: Color::red(),
            thickness: 3.,
        },
    ]
}

fn editor(width: u32, height: u32) -> OverlayState {
    let mut state = OverlayState::new(
        CapturedScreen {
            pixels: pixels(width, height),
            width,
            height,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        },
        &Config::default(),
    );
    state.preview_mode = true;
    state.canvas_height = height;
    state.selection = Some(Selection {
        x: 0.,
        y: 0.,
        width: width as f32,
        height: height as f32,
    });
    state.annotations = marks(width, height);
    state
}

/// The calls `App::render_preview` makes, without the window.
fn render(
    ui: &EditorUi,
    renderer: &mut PreviewRenderer,
    frame: &mut Pixmap,
    state: &mut OverlayState,
    view: &EditorView,
    dpi: f64,
) {
    ui.draw_base(frame, dpi as f32);
    renderer.draw(state, frame, view, dpi);
    let layout = view.framed_layout(
        state.screenshot.width,
        state.screenshot.height,
        frame.width(),
        frame.height(),
        dpi,
    );
    ui.draw_controls(frame, dpi as f32, state, layout.scale);
}

#[test]
fn an_editor_restored_after_a_cancelled_picker_redraws_the_same_frame() {
    let mut state = editor(960, 600);
    let mut ui = EditorUi::new(&Config::default());
    let mut view = EditorView::default();
    view.zoom = 1.3;
    let (w, h, dpi) = (1410, 918, 1.5);
    let mut frame = Pixmap::new(w, h).unwrap();
    let mut renderer = PreviewRenderer::default();
    render(&ui, &mut renderer, &mut frame, &mut state, &view, dpi);
    render(&ui, &mut renderer, &mut frame, &mut state, &view, dpi);
    let shown = frame.data().to_vec();
    assert!(renderer.retained_bytes() > 0);

    // The picker opens: every derived cache goes, the image and marks stay.
    ui.release_frame_cache();
    drop(frame);
    renderer = PreviewRenderer::default();
    assert_eq!(renderer.retained_bytes(), 0);

    // Cancel: the first frame back is rebuilt from nothing.
    let mut frame = Pixmap::new(w, h).unwrap();
    render(&ui, &mut renderer, &mut frame, &mut state, &view, dpi);
    assert!(frame.data() == shown.as_slice(), "restored frame differs");
    assert!(renderer.retained_bytes() > 0);
}

#[test]
fn the_owned_flatten_matches_the_borrowed_one_and_frees_its_source() {
    let (w, h) = (320, 200);
    let source = pixels(w, h);
    let annotations = marks(w, h);
    let expected = export::flatten_annotations(&source, w, h, &annotations);
    assert_ne!(expected, source, "the marks must change the image");
    assert_eq!(
        export::flatten_annotations_owned(source.clone(), w, h, &annotations),
        expected
    );
    // Without marks the worker keeps the buffer it was given, uncopied.
    let at = source.as_ptr();
    let same = export::flatten_annotations_owned(source, w, h, &[]);
    assert_eq!(same.as_ptr(), at);
    assert_eq!(same, pixels(w, h));
}

/// `present_consumed` leaves the frame swizzled to BGRA. Home, Settings and
/// About must draw every pixel again, so that residue can never show.
#[test]
fn home_settings_and_about_redraw_every_pixel_over_a_swizzled_frame() {
    for scale in [1.0f32, 1.5, 2.0] {
        let size = |w: u32, h: u32| ((w as f32 * scale) as u32, (h as f32 * scale) as u32);
        let mut settings = settings_ui::SettingsUi::new(Config::default());
        let home = launcher::Model::new(Default::default(), "Ctrl+Shift+S".into());
        let cases: [(&str, (u32, u32)); 3] = [
            ("Home", size(launcher::WIDTH, home.height())),
            ("Settings", size(settings_ui::WIN_W, settings_ui::WIN_H)),
            ("About", size(about::WIDTH, about::HEIGHT)),
        ];
        for (name, (w, h)) in cases {
            let mut draw = |frame: &mut Pixmap| match name {
                "Home" => home.render(frame),
                "Settings" => settings.draw(frame),
                _ => about::draw(frame, false, false),
            };
            let mut fresh = Pixmap::new(w, h).unwrap();
            draw(&mut fresh);
            let mut reused = Pixmap::new(w, h).unwrap();
            draw(&mut reused);
            for px in reused.data_mut().chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            draw(&mut reused);
            assert!(
                reused.data() == fresh.data(),
                "{name} at {scale}x shows the previous BGRA frame"
            );
        }
    }
}

fn open_sans_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/font.ttf")
}

/// Characters from many blocks, loaded in a mixed order.
fn sample() -> Vec<char> {
    (0x20u32..0x600)
        .chain(0x2000..0x2200)
        .chain([0xFFFD, 0x1F600, 0xE000])
        .filter_map(char::from_u32)
        .collect()
}

#[test]
fn a_file_font_keeps_no_bytes_and_draws_like_a_full_parse() {
    let path = open_sans_path();
    let bytes = std::fs::read(&path).unwrap();
    let full = fontdue::Font::from_bytes(
        bytes.as_slice(),
        fontdue::FontSettings {
            collection_index: 0,
            scale: 40.0,
            load_substitutions: false,
        },
    )
    .unwrap();
    let from_file = LazyFont::from_file(&path, "").unwrap();
    assert_eq!(from_file.retained_source_bytes(), 0);
    assert_eq!(
        LazyFont::new(bytes.clone())
            .unwrap()
            .retained_source_bytes(),
        bytes.len()
    );
    for &ch in &sample() {
        for px in [13.0f32, 24.0] {
            assert_eq!(full.metrics(ch, px), from_file.metrics(ch, px), "{ch:?}");
            assert_eq!(
                full.rasterize(ch, px),
                from_file.rasterize(ch, px),
                "{ch:?}"
            );
        }
    }
    // Blocks requested at load time give the same glyphs as later loads.
    let text = "\u{0416}\u{03a9}\u{2026}";
    let preloaded = LazyFont::from_file(&path, text).unwrap();
    for ch in text.chars() {
        assert_eq!(full.rasterize(ch, 24.), preloaded.rasterize(ch, 24.));
    }
}

#[test]
fn a_system_fallback_from_file_matches_the_in_memory_font() {
    let Some(path) = ["YuGothM.ttc", "msyh.ttc", "malgun.ttf"]
        .iter()
        .filter_map(|name| {
            let path = std::path::PathBuf::from(std::env::var_os("WINDIR")?)
                .join("Fonts")
                .join(name);
            path.exists().then_some(path)
        })
        .next()
    else {
        eprintln!("skipped: no CJK system font");
        return;
    };
    let in_memory = LazyFont::new(std::fs::read(&path).unwrap()).unwrap();
    let from_file = LazyFont::from_file(&path, "\u{65e5}").unwrap();
    assert_eq!(from_file.retained_source_bytes(), 0);
    // Han, kana, Hangul and full-width forms: each needs a new block.
    let text = "\u{65e5}\u{672c}\u{8a9e}\u{3042}\u{30a2}\u{3000}\u{d55c}\u{ff21}\u{4e00}\u{9fa0}";
    for ch in text.chars() {
        assert_eq!(
            in_memory.rasterize(ch, 24.),
            from_file.rasterize(ch, 24.),
            "{ch:?}"
        );
    }
}

#[test]
fn a_font_file_that_changes_draws_missing_glyphs_instead_of_rereading() {
    let path = std::env::temp_dir().join(format!(
        "memory-pass-font-{}-{:?}.ttf",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::copy(open_sans_path(), &path).unwrap();
    let font = LazyFont::from_file(&path, "").unwrap();
    let latin = font.metrics('A', 24.);
    // The file is replaced by a different font after the first load.
    std::fs::write(&path, b"not a font").unwrap();
    let cyrillic = font.metrics('\u{0416}', 24.);
    let missing = font.metrics('\u{E000}', 24.);
    assert_eq!(cyrillic, missing);
    assert_eq!(font.metrics('A', 24.), latin, "loaded blocks stay usable");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_idle_trim_leaves_the_heap_usable() {
    let blocks: Vec<Vec<u8>> = (0..64).map(|i| vec![i as u8; 4096 + i * 997]).collect();
    drop(blocks);
    snipping_tool_ul::background::trim_idle_memory();
    snipping_tool_ul::background::trim_idle_memory();
    let again: Vec<Vec<u8>> = (0..64).map(|i| vec![i as u8; 4096 + i * 997]).collect();
    assert!(again
        .iter()
        .enumerate()
        .all(|(i, b)| b.iter().all(|&v| v == i as u8)));
}
