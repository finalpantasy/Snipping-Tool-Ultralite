//! Memory costs targeted by the 2026-12-03 memory pass. Synthetic pixels and
//! installed Windows fonts only: no window, capture, clipboard or user data.
//! Each section runs in its own process so process-wide state (loaded fonts,
//! heap caches) starts clean:
//!
//! `cargo run --release --example memory_pass_bench -- <frame|trim|font|flatten|present>`
#[allow(dead_code)]
#[path = "support/leak_counters.rs"]
mod counters;

use snipping_tool_ul::{
    capture::CapturedScreen, config::Config, editor_ui::EditorUi, geometry,
    overlay::selection::Selection, preview::EditorView, preview_render::PreviewRenderer,
    state::OverlayState, tools::Annotation,
};
use std::{hint::black_box, sync::atomic::Ordering, time::Instant};
use tiny_skia::Pixmap;

fn live() -> usize {
    counters::LIVE.load(Ordering::SeqCst)
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / 1_000_000.
}

fn median(mut run: impl FnMut() -> f64) -> f64 {
    black_box(run());
    let mut samples: Vec<f64> = (0..9).map(|_| run()).collect();
    samples.sort_by(f64::total_cmp);
    samples[4]
}

fn timed(f: impl FnOnce()) -> f64 {
    let start = Instant::now();
    f();
    start.elapsed().as_secs_f64() * 1000.
}

/// Flat panels, text-like strokes and a gradient strip, all opaque.
fn ui_frame(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % width as usize) as u32, (i / width as usize) as u32);
        let panel = if (x / 240 + y / 160) % 3 == 0 {
            245
        } else {
            32
        };
        let text = (y % 18 < 11) && ((x * 7 + y * 3) % 13 < 4) && (x / 240) % 2 == 0;
        let v = if text { 255 - panel } else { panel };
        let g = if y > height * 3 / 4 {
            (x * 255 / width) as u8
        } else {
            v
        };
        p.copy_from_slice(&[v, g, v.wrapping_add(8), 255]);
    }
    pixels
}

fn marks(width: u32, height: u32, count: usize) -> Vec<Annotation> {
    let (cw, ch) = (width as f32 / 4., height as f32 / 3.);
    (0..count)
        .map(|i| {
            let p = geometry::Point::new((i % 4) as f32 * cw + 20., (i / 4) as f32 * ch + 20.);
            if i % 3 == 2 {
                Annotation::Pixelate {
                    top_left: p,
                    size: geometry::Size::new(cw * 0.6, ch * 0.5),
                    block_size: 8,
                }
            } else {
                Annotation::Arrow {
                    start: p,
                    end: geometry::Point::new(p.x + cw * 0.6, p.y + ch * 0.5),
                    color: geometry::Color::red(),
                    thickness: 5.,
                }
            }
        })
        .collect()
}

fn editor(width: u32, height: u32) -> OverlayState {
    let mut state = OverlayState::new(
        CapturedScreen {
            pixels: ui_frame(width, height),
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
    state.annotations = marks(width, height, 12);
    state
}

/// The same calls as `App::render_preview`, without the window.
fn render_preview(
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

/// memory-3: what the hidden editor keeps while the picker is up.
fn frame_section() {
    println!("[hidden editor while picking: window, image, live bytes]");
    for &(ww, wh, iw, ih) in &[
        (1410u32, 918u32, 1920u32, 1080u32),
        (3840, 2100, 3840, 2160),
    ] {
        let dpi = 1.5;
        let mut state = editor(iw, ih);
        let mut ui = EditorUi::new(&Config::default());
        let view = EditorView::default();
        let start = live();
        let mut frame = Pixmap::new(ww, wh);
        let mut renderer = PreviewRenderer::default();
        render_preview(
            &ui,
            &mut renderer,
            frame.as_mut().unwrap(),
            &mut state,
            &view,
            dpi,
        );
        let open = live() - start;
        // Picker branch before the fix: only the chrome cache is released.
        ui.release_frame_cache();
        let kept_before = live().saturating_sub(start);
        // Picker branch after the fix: the derived render caches go too.
        let renderer_bytes = renderer.retained_bytes();
        frame = None;
        renderer = PreviewRenderer::default();
        let kept_after = live().saturating_sub(start);
        black_box((&frame, &renderer));
        // Cancelled picker: the first frame back rebuilds from nothing.
        let mut warm_frame = Pixmap::new(ww, wh).unwrap();
        let mut warm = PreviewRenderer::default();
        render_preview(&ui, &mut warm, &mut warm_frame, &mut state, &view, dpi);
        let warm_ms = median(|| {
            timed(|| render_preview(&ui, &mut warm, &mut warm_frame, &mut state, &view, dpi))
        });
        let cold_ms = median(|| {
            timed(|| {
                let mut frame = Pixmap::new(ww, wh).unwrap();
                let mut renderer = PreviewRenderer::default();
                render_preview(&ui, &mut renderer, &mut frame, &mut state, &view, dpi);
                black_box(frame.data());
            })
        });
        println!(
            "{ww}x{wh} image {iw}x{ih}: open {:.2} MB, kept while picking before {:.2} MB \
             (renderer {:.2} MB), after {:.2} MB; redraw warm {warm_ms:.2} ms, \
             first frame back {cold_ms:.2} ms",
            mb(open),
            mb(kept_before),
            mb(renderer_bytes),
            mb(kept_after),
        );
    }
}

/// memory-1: private bytes left behind by a headless snip session, before and
/// after the idle trim the tray runs once all windows close.
fn trim_section() {
    {
        let mut kept = Vec::new();
        for &(w, h) in &[(1920u32, 1080u32), (2560, 1440), (1280, 720)] {
            let state = editor(w, h);
            let (flat, fw, fh) = state.flattened_selection().unwrap();
            let png = snipping_tool_ul::clipboard_image::encode_png(&flat, fw, fh).unwrap();
            let mut frame = Pixmap::new(1410, 918).unwrap();
            let mut renderer = PreviewRenderer::default();
            let mut state = state;
            render_preview(
                &EditorUi::new(&Config::default()),
                &mut renderer,
                &mut frame,
                &mut state,
                &EditorView::default(),
                1.5,
            );
            kept.push(black_box(png).len());
            black_box(snipping_tool_ul::tools::measure_text_width(
                "Quarterly numbers, see row 42",
                24.,
            ));
        }
        // Mid-size buffers like thumbnails, PNG chunks and icon caches.
        let buffers: Vec<Vec<u8>> = (0..20)
            .map(|i| vec![i as u8; 64 * 1024 + i * 17 * 1024])
            .collect();
        black_box(&buffers);
        black_box(kept);
    }
    let before: serde_json::Value = counters::metrics();
    let took = timed(snipping_tool_ul::background::trim_idle_memory);
    let after = counters::metrics();
    let get = |v: &serde_json::Value, k: &str| v[k].as_u64().unwrap_or(0) as usize;
    println!(
        "idle trim: private {:.2} -> {:.2} MB (freed {:.2} MB), working set {:.2} -> {:.2} MB, \
         heap committed {:.2} -> {:.2} MB, {took:.2} ms",
        mb(get(&before, "private_bytes")),
        mb(get(&after, "private_bytes")),
        mb(get(&before, "private_bytes").saturating_sub(get(&after, "private_bytes"))),
        mb(get(&before, "working_set_bytes")),
        mb(get(&after, "working_set_bytes")),
        mb(get(&before, "heap_committed_bytes")),
        mb(get(&after, "heap_committed_bytes")),
    );
}

/// memory-2: bytes kept after IME text needs a system fallback font.
fn font_section() {
    let latin = "Quarterly numbers, see row 42";
    snipping_tool_ul::tools::measure_text_width(latin, 24.);
    let get = |v: &serde_json::Value, k: &str| v[k].as_u64().unwrap_or(0) as i64;
    let m0 = counters::metrics();
    let t = timed(|| {
        snipping_tool_ul::tools::measure_text_width("\u{65e5}", 24.);
    });
    let m1 = counters::metrics();
    let e = timed(|| {
        snipping_tool_ul::tools::measure_text_width("\u{1f600}", 24.);
    });
    let m2 = counters::metrics();
    let mut worst: f64 = 0.;
    let mut total = 0.;
    let mut text = String::new();
    for i in 0..40 {
        text.push(char::from_u32(0x4E00 + i * 0x200).unwrap());
        let took = timed(|| {
            snipping_tool_ul::tools::measure_text_width(&text, 24.);
        });
        worst = worst.max(took);
        total += took;
    }
    let m3 = counters::metrics();
    let d = |a: &serde_json::Value, b: &serde_json::Value, k: &str| {
        (get(b, k) - get(a, k)) as f64 / 1_000_000.
    };
    println!(
        "first CJK char: +{:.2} MB rust live, +{:.2} MB private, {t:.1} ms",
        d(&m0, &m1, "rust_live_bytes"),
        d(&m0, &m1, "private_bytes"),
    );
    println!(
        "then emoji (no fallback has it): +{:.2} MB rust live, +{:.2} MB private, {e:.1} ms",
        d(&m1, &m2, "rust_live_bytes"),
        d(&m1, &m2, "private_bytes"),
    );
    println!(
        "40 new CJK blocks: mean {:.2} ms, worst {worst:.2} ms; total kept since Latin \
         +{:.2} MB rust live, +{:.2} MB private",
        total / 40.,
        d(&m0, &m3, "rust_live_bytes"),
        d(&m0, &m3, "private_bytes"),
    );
}

/// memory-4: Copy and Save worker shape. Bytes above the worker's input
/// while the flattened image is encoded.
fn flatten_section() {
    for &(w, h) in &[(1920u32, 1080u32), (3840, 2160)] {
        let annotations = marks(w, h, 3);
        let n = w as usize * h as usize * 4;
        for variant in ["current", "fixed"] {
            let pixels = ui_frame(w, h);
            let start = live() - n;
            counters::reset_peak();
            let (held, flatten_peak, encode_peak) = if variant == "current" {
                worker_current(pixels, w, h, &annotations, start)
            } else {
                worker_fixed(pixels, w, h, &annotations, start)
            };
            println!(
                "{w}x{h} {variant:7}: held during encode {:.2} MB, peak in flatten {:.2} MB, \
                 peak in encode {:.2} MB (N = {:.2} MB)",
                mb(held),
                mb(flatten_peak),
                mb(encode_peak),
                mb(n),
            );
        }
    }
}

/// The closure body in `App::copy` and `App::save_chosen_path` before the fix.
fn worker_current(
    pixels: Vec<u8>,
    w: u32,
    h: u32,
    to_flatten: &[Annotation],
    start: usize,
) -> (usize, usize, usize) {
    let pixels = if to_flatten.is_empty() {
        pixels
    } else {
        snipping_tool_ul::export::flatten_annotations(&pixels, w, h, to_flatten)
    };
    let flatten_peak = counters::peak() - start;
    let held = live() - start;
    counters::reset_peak();
    let png = snipping_tool_ul::clipboard_image::encode_png(&pixels, w, h).unwrap();
    black_box(&png);
    (held, flatten_peak, counters::peak() - start)
}

/// The same body after the fix.
fn worker_fixed(
    pixels: Vec<u8>,
    w: u32,
    h: u32,
    to_flatten: &[Annotation],
    start: usize,
) -> (usize, usize, usize) {
    let pixels = snipping_tool_ul::export::flatten_annotations_owned(pixels, w, h, to_flatten);
    let flatten_peak = counters::peak() - start;
    let held = live() - start;
    counters::reset_peak();
    let png = snipping_tool_ul::clipboard_image::encode_png(&pixels, w, h).unwrap();
    black_box(&png);
    (held, flatten_peak, counters::peak() - start)
}

/// history-and-ui-1: bytes Home, Settings and About keep between frames.
/// The swizzle buffer mirrors `Glass::present` (kept) and
/// `Glass::present_in_place` (none); no window or Direct2D is created.
fn present_section() {
    use snipping_tool_ul::{about, launcher, settings_ui};
    for scale in [1.0f32, 1.5, 2.0] {
        let size = |w: u32, h: u32| ((w as f32 * scale) as u32, (h as f32 * scale) as u32);
        let windows: [(&str, (u32, u32)); 3] = [
            (
                "Home",
                size(
                    launcher::WIDTH,
                    launcher::Model::new(Default::default(), String::new()).height(),
                ),
            ),
            ("Settings", size(settings_ui::WIN_W, settings_ui::WIN_H)),
            ("About", size(about::WIDTH, about::HEIGHT)),
        ];
        for (name, (w, h)) in windows {
            let mut frame = Pixmap::new(w, h).unwrap();
            let mut settings = settings_ui::SettingsUi::new(Config::default());
            let home = launcher::Model::new(Default::default(), "Ctrl+Shift+S".into());
            let mut draw = |frame: &mut Pixmap| match name {
                "Home" => home.render(frame),
                "Settings" => settings.draw(frame),
                _ => about::draw(frame, false, false),
            };
            draw(&mut frame);
            let start = live();
            let mut bgra: Vec<u8> = vec![0; frame.data().len()];
            for (dst, src) in bgra.chunks_exact_mut(4).zip(frame.data().chunks_exact(4)) {
                dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
            }
            black_box(&bgra);
            let kept_copy = live() - start;
            drop(bgra);
            let start = live();
            for px in frame.data_mut().chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            black_box(frame.data());
            let kept_in_place = live() - start;
            draw(&mut frame);
            println!(
                "{name:8} {w}x{h} @{scale}: kept between frames {:.2} MB with present, \
                 {:.2} MB with present_consumed",
                mb(kept_copy),
                mb(kept_in_place),
            );
        }
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("frame") => frame_section(),
        Some("trim") => trim_section(),
        Some("font") => font_section(),
        Some("flatten") => flatten_section(),
        Some("present") => present_section(),
        _ => eprintln!("usage: memory_pass_bench <frame|trim|font|flatten|present>"),
    }
}
