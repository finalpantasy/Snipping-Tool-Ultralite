//! Serial against parallel PNG encoding (`png_encode`), median of 5 runs.
//! Pure in-memory work; never opens the clipboard or a window.
//!
//! Run with `cargo run --release --example png_parallel_bench [strips]`.
use snipping_tool_ul::png_encode::{encode_rgba_fast, encode_rgba_serial, encode_rgba_strips};
use std::{hint::black_box, time::Instant};

/// Staggered tiles of the committed app screenshots (real UI text, icons,
/// flat panels and gradients), the same frame `clipboard_encode_bench` uses.
fn screenshot_frame(width: u32, height: u32) -> Vec<u8> {
    let root = env!("CARGO_MANIFEST_DIR");
    let tiles: Vec<_> = [
        "docs/images/editor-light.png",
        "docs/images/editor-dark.png",
        "docs/media/upload-light.png",
    ]
    .iter()
    .map(|path| image::open(format!("{root}/{path}")).unwrap().into_rgba8())
    .collect();
    let mut frame = image::RgbaImage::new(width, height);
    let (tw, th) = tiles[0].dimensions();
    for (row, y) in (0..height).step_by(th as usize).enumerate() {
        let shift = (row as u32 * tw / 3) % tw;
        for (col, x) in (0..width + tw).step_by(tw as usize).enumerate() {
            let tile = &tiles[(row + col) % tiles.len()];
            image::imageops::overlay(&mut frame, tile, i64::from(x) - i64::from(shift), y.into());
        }
    }
    frame.into_raw()
}

fn median_ms(mut f: impl FnMut() -> usize) -> (f64, usize) {
    let mut size = 0;
    let mut times: Vec<f64> = (0..5)
        .map(|_| {
            let t = Instant::now();
            size = black_box(f());
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times[2], size)
}

fn main() {
    let forced: Option<usize> = std::env::args().nth(1).and_then(|s| s.parse().ok());
    println!(
        "cores {}",
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    for (name, w, h) in [
        ("256x256", 256, 256),
        ("512x512", 512, 512),
        ("800x600", 800, 600),
        ("1280x720", 1280, 720),
        ("1080p", 1920, 1080),
        ("1440p", 2560, 1440),
        ("4K", 3840, 2160),
        ("8K", 7680, 4320),
    ] {
        let px = screenshot_frame(w, h);
        // Warm caches and the allocator once.
        black_box(encode_rgba_serial(&px, w, h).unwrap());
        let (old, old_size) = median_ms(|| encode_rgba_serial(&px, w, h).unwrap().len());
        let (new, new_size) = match forced {
            Some(n) => median_ms(|| encode_rgba_strips(&px, w, h, n).len()),
            None => median_ms(|| encode_rgba_fast(&px, w, h).unwrap().len()),
        };
        assert_eq!(
            encode_rgba_fast(&px, w, h).unwrap(),
            encode_rgba_serial(&px, w, h).unwrap()
        );
        println!(
            "{name:>9}: serial {old:7.2} ms  parallel {new:7.2} ms  x{:.2}  bytes {old_size} vs {new_size}",
            old / new
        );
    }
}
