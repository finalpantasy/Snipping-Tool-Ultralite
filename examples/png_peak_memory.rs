//! Peak heap allocated while encoding a screenshot-like frame as PNG: the
//! serial encoder (what 0.3.30 used) against the parallel strip encoder.
//! Pure in-memory work; never opens the clipboard or a window.
//!
//! Run with `cargo run --release --example png_peak_memory`.
#[path = "support/leak_counters.rs"]
mod counters;

use snipping_tool_ul::png_encode::{encode_rgba_fast, encode_rgba_serial};

/// Flat panels, text-like ink and a gradient band, like a desktop snip.
fn frame(width: u32, height: u32) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let ink = ((x * 7 + y * 13) % 29 == 0) as u8 * 180;
            let band = if y % 240 < 40 { (x % 256) as u8 } else { 238 };
            [240 - ink, band - ink.min(band), (y / 9 % 256) as u8, 255]
        })
        .collect()
}

fn peak_of(f: impl FnOnce() -> Vec<u8>) -> (usize, usize) {
    counters::reset_peak();
    let start = counters::peak();
    let png = f();
    let peak = counters::peak() - start;
    (peak, png.len())
}

fn main() {
    let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
    for (w, h) in [(1920, 1080), (3840, 2160), (7680, 4320)] {
        let px = frame(w, h);
        let (serial, s_len) = peak_of(|| encode_rgba_serial(&px, w, h).unwrap());
        let (fast, f_len) = peak_of(|| encode_rgba_fast(&px, w, h).unwrap());
        assert_eq!(s_len, f_len);
        println!(
            "{w}x{h}: input {:.1} MB, PNG {:.2} MB, peak extra serial {:.2} MB, parallel {:.2} MB",
            mb(px.len()),
            mb(s_len),
            mb(serial),
            mb(fast)
        );
    }
}
