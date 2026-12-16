//! A mark being drawn repaints only the area it covers. Every partial frame
//! must equal a full render byte for byte, and the editor controls must leave
//! the canvas alone whenever partial frames are allowed.
use snipping_tool_ul::{
    capture::CapturedScreen,
    config::Config,
    editor_ui::EditorUi,
    geometry::{Color, Point, Size},
    launcher::{Action, Menu},
    preview::EditorView,
    preview_render::PreviewRenderer,
    state::OverlayState,
    tools::{Annotation, AnnotationTool, ToolKind},
};

const STROKE_TOOLS: [ToolKind; 9] = [
    ToolKind::Arrow,
    ToolKind::Rectangle,
    ToolKind::RoundedRect,
    ToolKind::Circle,
    ToolKind::Line,
    ToolKind::Measurement,
    ToolKind::Pencil,
    ToolKind::Highlight,
    ToolKind::Pixelate,
];

fn state(w: u32, h: u32) -> OverlayState {
    let mut pixels = vec![255; (w * h * 4) as usize];
    for (i, px) in pixels.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        px[0] = (x * 5 + y * 3) as u8;
        px[1] = (y * 7) as u8;
        px[2] = (x ^ y) as u8;
    }
    let mut s = OverlayState::new(
        CapturedScreen {
            pixels,
            width: w,
            height: h,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        },
        &Config::default(),
    );
    s.preview_mode = true;
    s.annotations.push(Annotation::Arrow {
        start: Point::new(20., 20.),
        end: Point::new(w as f32 * 0.7, h as f32 * 0.8),
        color: Color::red(),
        thickness: 6.,
    });
    s.annotations.push(Annotation::Pixelate {
        top_left: Point::new(w as f32 * 0.5, 10.),
        size: Size::new(60., 40.),
        block_size: 8,
    });
    s
}

fn tool(s: &mut OverlayState) -> &mut dyn AnnotationTool {
    match s.active_tool {
        ToolKind::Arrow => &mut s.arrow_tool,
        ToolKind::Rectangle => &mut s.rectangle_tool,
        ToolKind::RoundedRect => &mut s.rounded_rect_tool,
        ToolKind::Circle => &mut s.circle_tool,
        ToolKind::Line => &mut s.line_tool,
        ToolKind::Measurement => &mut s.measurement_tool,
        ToolKind::Pencil => &mut s.pencil_tool,
        ToolKind::Highlight => &mut s.highlight_tool,
        ToolKind::Pixelate => &mut s.pixelate_tool,
        ToolKind::Spotlight => &mut s.spotlight_tool,
        other => panic!("no drag tool for {other:?}"),
    }
}

/// The frame a full render produces, on the same backdrop.
fn full(s: &OverlayState, size: (u32, u32), view: &EditorView, dpi: f64) -> tiny_skia::Pixmap {
    let mut p = tiny_skia::Pixmap::new(size.0, size.1).unwrap();
    p.fill(tiny_skia::Color::from_rgba8(40, 44, 52, 255));
    PreviewRenderer::default().draw(s, &mut p, view, dpi);
    p
}

/// A path that grows, doubles back and zigzags, so marks both grow and
/// shrink and pencil joins form sharp miters.
fn path(step: u32, w: f32, h: f32) -> Point {
    let t = step as f32;
    let zig = if step.is_multiple_of(2) { 1. } else { -1. };
    let x = w * 0.2 + (t * 9.) % (w * 0.7);
    let y = h * 0.5 + zig * (8. + t % 5. * 6.) - if step > 20 { (t - 20.) * 4. } else { 0. };
    Point::new(x, y.clamp(2., h - 2.))
}

#[test]
fn stroke_frames_match_full_renders() {
    let cases = [
        ((900u32, 640u32), 1.0f64, 1.0f64, 6.0f32),
        ((1350, 960), 1.5, 1.0, 14.0),
        ((1800, 1280), 2.0, 2.5, 30.0),
    ];
    for &(size, dpi, zoom, thickness) in &cases {
        let mut view = EditorView::default();
        view.zoom = zoom;
        for kind in STROKE_TOOLS {
            let mut s = state(420, 300);
            s.active_tool = kind;
            s.set_thickness_all(thickness);
            let mut renderer = PreviewRenderer::default();
            let mut frame = tiny_skia::Pixmap::new(size.0, size.1).unwrap();
            frame.fill(tiny_skia::Color::from_rgba8(40, 44, 52, 255));
            renderer.draw(&s, &mut frame, &view, dpi);
            tool(&mut s).on_mouse_down(Point::new(150., 150.));
            // The first live frame is full; every later one may be partial.
            tool(&mut s).on_mouse_move(path(0, 420., 300.));
            frame.fill(tiny_skia::Color::from_rgba8(40, 44, 52, 255));
            renderer.draw(&s, &mut frame, &view, dpi);
            assert!(
                frame.data() == full(&s, size, &view, dpi).data(),
                "{kind:?} at dpi {dpi}: the full frame before any partial one differs"
            );
            let mut largest = 0u64;
            for step in 1..40 {
                tool(&mut s).on_mouse_move(path(step, 420., 300.));
                let area = renderer
                    .draw_stroke(&s, &mut frame, &view, dpi)
                    .unwrap_or_else(|| panic!("{kind:?} step {step}: no partial frame"));
                largest = largest.max((area[2] - area[0]) as u64 * (area[3] - area[1]) as u64);
                let expected = full(&s, size, &view, dpi);
                if frame.data() != expected.data() {
                    let (mut lo, mut hi, mut n) = ((u32::MAX, u32::MAX), (0, 0), 0);
                    for (i, (a, b)) in frame
                        .data()
                        .chunks_exact(4)
                        .zip(expected.data().chunks_exact(4))
                        .enumerate()
                    {
                        if a != b {
                            let (x, y) = (i as u32 % size.0, i as u32 / size.0);
                            lo = (lo.0.min(x), lo.1.min(y));
                            hi = (hi.0.max(x), hi.1.max(y));
                            n += 1;
                        }
                    }
                    panic!(
                        "{kind:?} at dpi {dpi} zoom {zoom}, step {step}: {n} pixels differ \
                         in {lo:?}..={hi:?}; repainted area {area:?}"
                    );
                }
            }
            assert_eq!(renderer.partial_frames, 39, "{kind:?}");
            assert!(
                largest < size.0 as u64 * size.1 as u64 / 2,
                "{kind:?}: partial area {largest} is not smaller than the frame"
            );
            // Finishing the mark is a normal full frame again.
            let done = tool(&mut s).on_mouse_up(path(40, 420., 300.));
            s.annotations.extend(done);
            frame.fill(tiny_skia::Color::from_rgba8(40, 44, 52, 255));
            renderer.draw(&s, &mut frame, &view, dpi);
            assert!(
                frame.data() == full(&s, size, &view, dpi).data(),
                "{kind:?} commit"
            );
            assert!(renderer.draw_stroke(&s, &mut frame, &view, dpi).is_none());
        }
    }
}

#[test]
fn partial_frames_are_refused_when_more_than_the_mark_changed() {
    let view = EditorView::default();
    let size = (900, 640);
    let fresh = |s: &OverlayState| {
        let mut r = PreviewRenderer::default();
        let mut f = tiny_skia::Pixmap::new(size.0, size.1).unwrap();
        r.draw(s, &mut f, &view, 1.);
        (r, f)
    };
    let mut s = state(420, 300);
    s.active_tool = ToolKind::Pencil;
    s.pencil_tool.on_mouse_down(Point::new(40., 40.));
    s.pencil_tool.on_mouse_move(Point::new(60., 70.));

    // No earlier frame of this size.
    let (mut r, _) = fresh(&s);
    let mut other = tiny_skia::Pixmap::new(800, 640).unwrap();
    assert!(r.draw_stroke(&s, &mut other, &view, 1.).is_none());

    // A committed mark changed.
    let (mut r, mut f) = fresh(&s);
    s.annotations.pop();
    let before = f.clone();
    assert!(r.draw_stroke(&s, &mut f, &view, 1.).is_none());
    assert!(
        f.data() == before.data(),
        "a refused stroke frame must not touch the frame"
    );

    // Zoom or pan changed.
    let (mut r, mut f) = fresh(&s);
    let mut zoomed = EditorView::default();
    zoomed.zoom = 1.7;
    assert!(r.draw_stroke(&s, &mut f, &zoomed, 1.).is_none());

    // Text being typed and the eyedropper swatch are not tracked.
    let (mut r, mut f) = fresh(&s);
    s.text_input_active = true;
    s.text_input_buffer = "hi".into();
    assert!(r.draw_stroke(&s, &mut f, &view, 1.).is_none());
    s.text_input_active = false;
    s.text_input_buffer.clear();

    // A live Spotlight dims the whole image.
    let mut s = state(420, 300);
    s.active_tool = ToolKind::Spotlight;
    s.spotlight_tool.on_mouse_down(Point::new(40., 40.));
    s.spotlight_tool.on_mouse_move(Point::new(90., 90.));
    let (mut r, mut f) = fresh(&s);
    s.spotlight_tool.on_mouse_move(Point::new(120., 100.));
    assert!(r.draw_stroke(&s, &mut f, &view, 1.).is_none());
}

/// Device pixels the canvas copy can write, as in the renderer.
fn well(w: u32, h: u32, dpi: f32) -> [u32; 4] {
    let r = EditorUi::canvas_rect(w as f32 / dpi, h as f32 / dpi);
    let edge = |v: f32| ((v * dpi) as f64 - 0.5).ceil().max(0.) as u32;
    [
        edge(r.x),
        edge(r.y),
        edge(r.x + r.w).min(w),
        edge(r.y + r.h).min(h),
    ]
}

fn painted_inside(p: &tiny_skia::Pixmap, r: [u32; 4]) -> Option<(u32, u32)> {
    let w = p.width();
    (r[1]..r[3])
        .flat_map(|y| (r[0]..r[2]).map(move |x| (x, y)))
        .find(|&(x, y)| p.data()[((y * w + x) * 4 + 3) as usize] != 0)
}

#[test]
fn controls_leave_the_canvas_clear_when_partial_frames_are_allowed() {
    let mut ui = EditorUi::new(&Config::default());
    let sizes = [
        (800u32, 600u32, 1.0f32),
        (1920, 1080, 1.0),
        (1680, 1050, 1.25),
        (2400, 1350, 1.5),
        (3840, 2160, 2.0),
    ];
    for &(w, h, dpi) in &sizes {
        for kind in STROKE_TOOLS
            .into_iter()
            .chain([ToolKind::Select, ToolKind::Text])
        {
            for variant in 0..4 {
                let mut s = state(420, 300);
                s.active_tool = kind;
                ui.header.keyboard_focus = variant == 1;
                ui.header.copied = variant != 2;
                ui.header.status = match variant {
                    2 => "Copied".into(),
                    3 => "A long status line that runs well across the bottom of the window".into(),
                    _ => String::new(),
                };
                if variant == 3 {
                    s.toast_message = Some("Saved".into());
                    s.toast_until =
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
                    s.undo_stack
                        .push(snipping_tool_ul::tools::UndoAction::Add(0));
                }
                assert!(ui.leaves_canvas_clear());
                let mut p = tiny_skia::Pixmap::new(w, h).unwrap();
                ui.draw_controls(&mut p, dpi, &mut s, 1.);
                if let Some(at) = painted_inside(&p, well(w, h, dpi)) {
                    panic!("{kind:?} variant {variant} at {w}x{h} @ {dpi}: controls paint {at:?} over the canvas");
                }
            }
        }
    }
    // The guard is what keeps menus and tooltips out of partial frames.
    let mut s = state(420, 300);
    ui.header.menu = Menu::Tools;
    assert!(!ui.leaves_canvas_clear());
    let mut p = tiny_skia::Pixmap::new(1920, 1080).unwrap();
    ui.draw_controls(&mut p, 1., &mut s, 1.);
    assert!(
        painted_inside(&p, well(1920, 1080, 1.)).is_some(),
        "the menu check found nothing"
    );
    ui.header.menu = Menu::None;
    ui.header.hovered = Some(Action::New);
    assert!(!ui.leaves_canvas_clear());
}
