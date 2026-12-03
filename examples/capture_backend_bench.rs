//! GDI against DXGI Desktop Duplication, timed the way a user meets them:
//! the first capture in a fresh process (cold) and the following ones
//! (second snip), for the frozen full desktop and for an 800x600 region.
//! Each backend runs in its own child process so neither warms the other.
//!
//! This reads the real screen, so it refuses to run outside CI (`CI=true`,
//! which GitHub Actions sets). Run there with
//! `cargo run --release --example capture_backend_bench`.
#[cfg(windows)]
fn main() {
    use std::time::Instant;
    if std::env::var("CI").ok().as_deref() != Some("true") {
        eprintln!("capture_backend_bench reads the screen; it only runs in CI (CI=true).");
        std::process::exit(2);
    }
    snipping_tool_ul::capture::initialize_dpi();
    let backend = std::env::var("SNIPPING_TOOL_UL_CAPTURE_BACKEND").ok();
    let Some(backend) = backend else {
        let me = std::env::current_exe().unwrap();
        for backend in ["gdi", "dxgi-strict"] {
            let status = std::process::Command::new(&me)
                .env("SNIPPING_TOOL_UL_CAPTURE_BACKEND", backend)
                .status()
                .unwrap();
            if !status.success() {
                println!("{backend}: child exited with {status} (DXGI unavailable here?)");
            }
        }
        return;
    };
    let bounds = snipping_tool_ul::capture::virtual_bounds();
    let region = snipping_tool_ul::capture::ScreenRect {
        x: bounds.x + 100,
        y: bounds.y + 100,
        width: 800.min(bounds.width.saturating_sub(100)),
        height: 600.min(bounds.height.saturating_sub(100)),
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let mut desktop = Vec::new();
    for _ in 0..6 {
        let t = Instant::now();
        let snapshot = match snipping_tool_ul::capture::capture_frozen_desktop() {
            Ok(s) => s,
            Err(e) => {
                println!("{backend}: capture failed: {e}");
                std::process::exit(1);
            }
        };
        desktop.push(ms(t));
        drop(snapshot);
    }
    let mut regions = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let shot = snipping_tool_ul::capture::capture_region(region).unwrap();
        regions.push(ms(t));
        drop(shot);
    }
    let cold = desktop.remove(0);
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    println!(
        "{backend:>11}: desktop {}x{} cold {cold:.1} ms, second+ median {:.1} ms; region {}x{} median {:.1} ms",
        bounds.width,
        bounds.height,
        median(&mut desktop),
        region.width,
        region.height,
        median(&mut regions)
    );
}

#[cfg(not(windows))]
fn main() {
    println!("Windows only");
}
