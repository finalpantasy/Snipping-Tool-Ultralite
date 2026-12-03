//! Latency pass micro-benchmarks with generated pixels only. Memory DCs and
//! DIB sections stand in for the screen: no window, capture, clipboard, OCR
//! engine or network access.
//!
//! Run with `cargo run --release --example latency_pass_bench -- <section>`,
//! where section is `ocr`, `upload`, `pixelate`, `history`, `icons`, `capture`
//! or `all`.
//!
//! The same file also builds against the tree before the pass: copy it (and
//! `tests/support/capture_rect_before.rs`) there and build with
//! `RUSTFLAGS="--cfg ul_before"`. Routes that do not exist there print `new=NaN`.
#![allow(unexpected_cfgs)]
use snipping_tool_ul::{
    capture::CapturedScreen,
    config::Config,
    editor_ui::EditorUi,
    geometry::Point,
    overlay::selection::Selection,
    preview::EditorView,
    preview_render::PreviewRenderer,
    state::OverlayState,
    tools::{AnnotationTool, ToolKind},
    upload::{no_setup_request, UploadHost},
};
use std::{hint::black_box, time::Instant};

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}
fn time(runs: usize, mut run: impl FnMut()) -> f64 {
    run();
    median(
        (0..runs)
            .map(|_| {
                let start = Instant::now();
                run();
                start.elapsed().as_secs_f64() * 1000.
            })
            .collect(),
    )
}
/// `time` for a route added by the pass; NaN in a `ul_before` build.
macro_rules! time_new {
    ($runs:expr, $run:expr) => {{
        #[cfg(not(ul_before))]
        let t = time($runs, $run);
        #[cfg(ul_before)]
        let t = f64::NAN;
        t
    }};
}
fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut s = seed | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as u8
        })
        .collect()
}
fn screen(width: u32, height: u32) -> CapturedScreen {
    let mut pixels = vec![255; width as usize * height as usize * 4];
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        p[0] = (i % 251) as u8;
        p[1] = (i / width as usize % 233) as u8;
        p[2] = (i % 7 * 31) as u8;
    }
    CapturedScreen {
        pixels,
        width,
        height,
        x_offset: 0,
        y_offset: 0,
        scale_factor: 1.,
    }
}

// ---- OCR grayscale fill (src/ocr/native.rs) ----
#[cfg(target_os = "windows")]
fn old_luminance(p: &[u8]) -> u8 {
    let gray = (77 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32 + 128) >> 8;
    let alpha = p[3] as u32;
    ((gray * alpha + 255 * (255 - alpha) + 127) / 255) as u8
}
#[cfg(target_os = "windows")]
/// The fill loop as it was, minus the per-row cancellation check.
fn old_gray_fill(data: &mut [u8], pixels: &[u8], width: u32, height: u32, stride: usize) {
    for y in 0..height as usize {
        let offset = y * stride;
        for x in 0..width as usize {
            let p = &pixels[(y * width as usize + x) * 4..][..4];
            data[offset + x] = old_luminance(p);
        }
    }
}
/// The fill loop now in ocr/native.rs, minus the per-row cancellation check.
#[cfg(all(target_os = "windows", not(ul_before)))]
fn new_gray_fill(data: &mut [u8], pixels: &[u8], width: u32, stride: usize) {
    let row_bytes = width as usize * 4;
    for (y, src) in pixels.chunks_exact(row_bytes).enumerate() {
        let offset = y * stride;
        snipping_tool_ul::ocr::luminance_row(&mut data[offset..offset + width as usize], src);
    }
}
#[cfg(target_os = "windows")]
fn ocr() {
    for (w, h) in [(1920u32, 1080u32), (3840, 2160)] {
        let mut pixels = screen(w, h).pixels;
        let stride = w as usize + 12;
        let mut data = vec![0u8; stride * h as usize];
        let old = time(20, || {
            old_gray_fill(&mut data, &pixels, w, h, stride);
            black_box(&data);
        });
        let new = time_new!(20, || {
            new_gray_fill(&mut data, &pixels, w, stride);
            black_box(&data);
        });
        println!("ocr gray fill {w}x{h} opaque: old={old:.3}ms new={new:.3}ms");
        for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
            p[3] = (i % 3 * 127) as u8;
        }
        let old = time(20, || {
            old_gray_fill(&mut data, &pixels, w, h, stride);
            black_box(&data);
        });
        let new = time_new!(20, || {
            new_gray_fill(&mut data, &pixels, w, stride);
            black_box(&data);
        });
        println!("ocr gray fill {w}x{h} translucent: old={old:.3}ms new={new:.3}ms");
    }
}

// ---- Upload multipart boundary check (src/upload.rs) ----
fn upload() {
    for mb in [2usize, 8, 24] {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(noise(mb << 20, 7));
        let boundary = "SnippingToolUL18c2f0a9d4e3b7";
        let t = time(15, || {
            black_box(no_setup_request(&png, UploadHost::Catbox, boundary).unwrap());
        });
        println!("upload request body {mb} MB: {t:.3}ms");
    }
}

// ---- Live pixelate drag (src/preview_render.rs) ----
fn pixelate() {
    let cfg = Config::default();
    for (w, h, translucent) in [
        (1920u32, 1080u32, false),
        (3840, 2160, false),
        (1920, 1080, true),
    ] {
        let mut source = screen(w, h);
        if translucent {
            for (i, p) in source.pixels.chunks_exact_mut(4).enumerate() {
                p[3] = (i * 7) as u8;
            }
        }
        let mut state = OverlayState::new(source, &cfg);
        state.preview_mode = true;
        state.canvas_height = h;
        state.selection = Some(Selection {
            x: 0.,
            y: 0.,
            width: w as f32,
            height: h as f32,
        });
        state.active_tool = ToolKind::Pixelate;
        let mut frame = tiny_skia::Pixmap::new(1410, 918).unwrap();
        let view = EditorView::default();
        let mut renderer = PreviewRenderer::default();
        renderer.draw(&state, &mut frame, &view, 1.5);
        let t = time(5, || {
            state.pixelate_tool.on_mouse_down(Point::new(40., 30.));
            for step in 0..200 {
                let f = step as f32 / 200.;
                state.pixelate_tool.on_mouse_move(Point::new(
                    60. + f * (w as f32 - 100.),
                    50. + f * (h as f32 - 80.),
                ));
                renderer.draw(&state, &mut frame, &view, 1.5);
                black_box(frame.data());
            }
            state
                .pixelate_tool
                .on_mouse_up(Point::new(w as f32 - 40., h as f32 - 30.));
        });
        println!(
            "pixelate drag {w}x{h}{}, 200 frames: total={t:.2}ms per-frame={:.3}ms grids={}",
            if translucent { " translucent" } else { "" },
            t / 200.,
            renderer.pixelation_builds()
        );
    }
}

// ---- Editor first frame icons (src/editor_ui.rs, src/icons.rs) ----
fn icons() {
    let cfg = Config::default();
    let mut state = OverlayState::new(screen(1920, 1080), &cfg);
    state.preview_mode = true;
    state.canvas_height = 1080;
    let mut frame = tiny_skia::Pixmap::new(1410, 918).unwrap();
    let mut cold = Vec::new();
    for _ in 0..31 {
        let ui = EditorUi::new(&cfg);
        let start = Instant::now();
        ui.draw_controls(&mut frame, 1.5, &mut state, 1.);
        cold.push(start.elapsed().as_secs_f64() * 1000.);
        black_box(frame.data());
    }
    let mut warm = Vec::new();
    let mut previous = EditorUi::new(&cfg);
    previous.draw_controls(&mut frame, 1.5, &mut state, 1.);
    for _ in 0..31 {
        // As open_preview does: keep the previous editor's icon cache.
        let icons = std::mem::take(&mut previous.header.icons);
        let mut ui = EditorUi::new(&cfg);
        ui.header.icons = icons;
        let start = Instant::now();
        ui.draw_controls(&mut frame, 1.5, &mut state, 1.);
        warm.push(start.elapsed().as_secs_f64() * 1000.);
        black_box(frame.data());
        previous = ui;
    }
    println!(
        "editor draw_controls, new EditorUi per snip: cold={:.3}ms carried-icons={:.3}ms",
        median(cold),
        median(warm)
    );
}

// ---- History Copy (src/history_ui.rs -> clipboard_image::prepare) ----
/// What `clipboard_image::prepare` does, into Vecs instead of global memory:
/// with no PNG, the DIB on a second thread while the PNG encodes (4 MB or
/// more); with a ready PNG, a copy of it and then the DIB.
fn clipboard_payload(pixels: &[u8], w: u32, h: u32, png: Option<&[u8]>) -> (Vec<u8>, Vec<u8>) {
    use snipping_tool_ul::clipboard_image::{dibv5_len, encode_png, write_dibv5};
    if let Some(png) = png {
        let png = png.to_vec();
        let mut dib = vec![0; dibv5_len(w, h).unwrap()];
        write_dibv5(&mut dib, pixels, w, h);
        return (png, dib);
    }
    std::thread::scope(|scope| {
        let dib = scope.spawn(|| {
            let mut dib = vec![0; dibv5_len(w, h).unwrap()];
            write_dibv5(&mut dib, pixels, w, h);
            dib
        });
        let png = encode_png(pixels, w, h).unwrap();
        (png, dib.join().unwrap())
    })
}
fn history() {
    for (w, h) in [(1920u32, 1080u32), (3840, 2160)] {
        // Desktop-like content: flat panels with text-like ink.
        let mut pixels = vec![255u8; w as usize * h as usize * 4];
        for (i, px) in pixels.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % w as usize, i / w as usize);
            let ink = ((x * 7 + y * 13) % 29 == 0) as u8 * 180;
            px[..3].copy_from_slice(&[240 - ink, 238 - ink, (y / 90 * 20) as u8]);
        }
        let png = snipping_tool_ul::clipboard_image::encode_png(&pixels, w, h).unwrap();
        let path =
            std::env::temp_dir().join(format!("ul-latency-bench-{}-{w}.png", std::process::id()));
        std::fs::write(&path, &png).unwrap();
        let old = time(11, || {
            let rgba = snipping_tool_ul::history_copy::decode(&path).unwrap();
            black_box(clipboard_payload(rgba.as_raw(), w, h, None));
        });
        let new = time_new!(11, || {
            let (rgba, png) = snipping_tool_ul::history_copy::decode_keeping_png(&path).unwrap();
            assert!(png.is_some());
            black_box(clipboard_payload(rgba.as_raw(), w, h, png.as_deref()));
        });
        println!(
            "history copy {w}x{h} ({} KB PNG): old={old:.3}ms new={new:.3}ms",
            png.len() >> 10
        );
        let _ = std::fs::remove_file(&path);
    }
}

// ---- Repeat-region / CLI capture (src/capture/windows.rs) ----
#[cfg(target_os = "windows")]
#[path = "../tests/support/capture_rect_before.rs"]
mod before;
#[cfg(target_os = "windows")]
mod gdi {
    use super::*;
    use windows::Win32::Graphics::Gdi::*;
    pub fn info(width: u32, height: u32) -> BITMAPINFO {
        BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    /// A memory DC with a DIB section selected; stands in for the screen.
    pub struct Section {
        pub dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
    }
    impl Section {
        pub fn new(width: u32, height: u32) -> Self {
            unsafe {
                let dc = CreateCompatibleDC(None);
                let mut bits = std::ptr::null_mut();
                let bitmap =
                    CreateDIBSection(dc, &info(width, height), DIB_RGB_COLORS, &mut bits, None, 0)
                        .unwrap();
                let old = SelectObject(dc, bitmap);
                let len = width as usize * height as usize * 4;
                std::slice::from_raw_parts_mut(bits.cast::<u8>(), len)
                    .copy_from_slice(&noise(len, 3));
                Self { dc, bitmap, old }
            }
        }
    }
    impl Drop for Section {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bitmap);
                let _ = DeleteDC(self.dc);
            }
        }
    }
}
#[cfg(target_os = "windows")]
fn capture() {
    let source = gdi::Section::new(3840 + 64, 2160 + 64);
    for (w, h) in [(800u32, 600u32), (1920, 1080), (3840, 2160)] {
        let rect = snipping_tool_ul::capture::ScreenRect {
            x: 17,
            y: 9,
            width: w,
            height: h,
        };
        let old = time(15, || unsafe {
            black_box(before::capture_rect_before(source.dc, rect, 1.).unwrap());
        });
        let new = time_new!(15, || unsafe {
            black_box(snipping_tool_ul::capture::capture_dc_region(source.dc, rect, 1.).unwrap());
        });
        println!("region capture {w}x{h}: old={old:.3}ms new={new:.3}ms");
    }
}

fn main() {
    let section = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let all = section == "all";
    #[cfg(target_os = "windows")]
    if all || section == "ocr" {
        ocr();
    }
    if all || section == "upload" {
        upload();
    }
    if all || section == "pixelate" {
        pixelate();
    }
    if all || section == "history" {
        history();
    }
    if all || section == "icons" {
        icons();
    }
    #[cfg(target_os = "windows")]
    if all || section == "capture" {
        capture();
    }
}
