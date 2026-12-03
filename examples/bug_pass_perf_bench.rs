//! UI-thread and snip-path costs targeted by the 2026-12-03 performance pass.
//! Synthetic pixels only: no window, capture, clipboard or user data. The
//! clipboard section builds the same global-memory payloads as
//! `clipboard_image::prepare` without opening the clipboard.
//!
//! Run with `cargo run --release --example bug_pass_perf_bench`.
#[cfg(target_os = "windows")]
fn main() {
    use snipping_tool_ul::clipboard_image::{dibv5_len, encode_png, write_dibv5};
    use snipping_tool_ul::{
        capture::CapturedScreen, config::Config, geometry, overlay::selection::Selection,
        preview::EditorView, preview_render::PreviewRenderer, state::OverlayState, tools,
    };
    use std::{hint::black_box, time::Instant};
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    struct Global(HGLOBAL);
    // SAFETY: a moveable global handle is process-wide and only used by one thread at a time.
    unsafe impl Send for Global {}
    impl Drop for Global {
        fn drop(&mut self) {
            let _ = unsafe { GlobalFree(self.0) };
        }
    }
    fn global(len: usize, fill: impl FnOnce(&mut [u8])) -> Global {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, len) }.unwrap();
        let ptr = unsafe { GlobalLock(handle) }.cast::<u8>();
        fill(unsafe { std::slice::from_raw_parts_mut(ptr, len) });
        let _ = unsafe { GlobalUnlock(handle) };
        Global(handle)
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

    fn serial(pixels: &[u8], w: u32, h: u32) -> (Global, Global) {
        let encoded = encode_png(pixels, w, h).unwrap();
        let png = global(encoded.len(), |d| d.copy_from_slice(&encoded));
        drop(encoded);
        let dib = global(dibv5_len(w, h).unwrap(), |d| write_dibv5(d, pixels, w, h));
        (png, dib)
    }

    fn parallel(pixels: &[u8], w: u32, h: u32) -> (Global, Global) {
        std::thread::scope(|scope| {
            let dib =
                scope.spawn(|| global(dibv5_len(w, h).unwrap(), |d| write_dibv5(d, pixels, w, h)));
            let encoded = encode_png(pixels, w, h).unwrap();
            let png = global(encoded.len(), |d| d.copy_from_slice(&encoded));
            (png, dib.join().unwrap())
        })
    }

    fn median(mut run: impl FnMut() -> f64) -> f64 {
        for _ in 0..2 {
            black_box(run());
        }
        let mut samples: Vec<f64> = (0..9).map(|_| run()).collect();
        samples.sort_by(f64::total_cmp);
        samples[4]
    }
    fn timed(f: impl FnOnce()) -> f64 {
        let start = Instant::now();
        f();
        start.elapsed().as_secs_f64() * 1000.
    }

    fn editor(width: u32, height: u32, annotated: bool) -> OverlayState {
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
        if annotated {
            let (cw, ch) = (width as f32 / 4., height as f32 / 3.);
            for i in 0..12 {
                let p = geometry::Point::new((i % 4) as f32 * cw + 20., (i / 4) as f32 * ch + 20.);
                state.annotations.push(if i % 6 == 5 {
                    tools::Annotation::Pixelate {
                        top_left: p,
                        size: geometry::Size::new(cw * 0.6, ch * 0.5),
                        block_size: 8,
                    }
                } else {
                    tools::Annotation::Arrow {
                        start: p,
                        end: geometry::Point::new(p.x + cw * 0.6, p.y + ch * 0.5),
                        color: geometry::Color::red(),
                        thickness: 5.,
                    }
                });
            }
        }
        state
    }

    let sizes = [(1920u32, 1080u32), (3840, 2160)];

    println!("[clipboard prepare: png + dibv5 global payloads]");
    for &(w, h) in &sizes {
        let pixels = ui_frame(w, h);
        let s = median(|| timed(|| drop(black_box(serial(&pixels, w, h)))));
        let p = median(|| timed(|| drop(black_box(parallel(&pixels, w, h)))));
        println!("{w}x{h} serial {s:.1} ms  parallel {p:.1} ms");
    }

    println!("[history clone of a fresh snip buffer]");
    for &(w, h) in &sizes {
        let pixels = ui_frame(w, h);
        let c = median(|| timed(|| drop(black_box(pixels.clone()))));
        println!("{w}x{h} clone {c:.1} ms");
    }

    println!("[first editor frame for a new screenshot]");
    for &(w, h) in &sizes {
        let state = editor(w, h, false);
        let mut frame = tiny_skia::Pixmap::new(1920, 1080).unwrap();
        let view = EditorView::default();
        let first = median(|| {
            let mut renderer = PreviewRenderer::default();
            timed(|| renderer.draw(&state, &mut frame, &view, 1.))
        });
        let all = median(|| {
            timed(|| {
                black_box(state.screenshot.pixels.chunks_exact(4).all(|p| p[3] == 255));
            })
        });
        let fold = median(|| {
            timed(|| {
                black_box(
                    state
                        .screenshot
                        .pixels
                        .chunks_exact(4)
                        .fold(255u8, |a, p| a & p[3])
                        == 255,
                );
            })
        });
        println!(
            "{w}x{h} first draw {first:.2} ms  scan all() {all:.2} ms  scan fold {fold:.2} ms"
        );
    }

    println!("[Copy: UI-thread selection work with 12 annotations]");
    for &(w, h) in &sizes {
        let state = editor(w, h, true);
        let flat = median(|| timed(|| drop(black_box(state.flattened_selection()))));
        let raw = median(|| timed(|| drop(black_box(state.export_selection()))));
        println!("{w}x{h} flattened_selection {flat:.1} ms  export_selection {raw:.1} ms");
    }
}

#[cfg(not(target_os = "windows"))]
fn main() {}
