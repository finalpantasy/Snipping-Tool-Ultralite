//! Private X11 load generator and independent byte-level video oracle.
//! The workload never reads the recorder's clock, buffers or outputs.
#![cfg_attr(target_os = "linux", allow(clippy::too_many_arguments))]

#[cfg(target_os = "linux")]
mod art;
#[cfg(target_os = "linux")]
mod fixture;
#[cfg(target_os = "linux")]
mod live;

#[cfg(target_os = "linux")]
use fixture::{EH, EW, H, W, X, Y};
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use fixture::{Mode, Scene};
    let args = std::env::args().collect::<Vec<_>>();
    let usage = "desktop live|verify|verify-bgrx|verify-hd|raw MIXED_MODE HZ [frames]";
    let mode = Mode::parse(args.get(2).ok_or(usage)?);
    let hz = args.get(3).ok_or(usage)?.parse::<usize>()?;
    assert!((1..=240).contains(&hz));
    let scene = Scene::new(mode, hz);
    match args[1].as_str() {
        "live" => live::run(&scene),
        "verify" => scene.verify(false, false),
        "verify-bgrx" => scene.verify(true, false),
        "verify-hd" => scene.verify(true, true),
        "raw" => scene.raw(args.get(4).ok_or(usage)?.parse()?),
        _ => Err(usage.into()),
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This headless test fixture requires Linux.");
}
