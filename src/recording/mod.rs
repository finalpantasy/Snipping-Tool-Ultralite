//! Voice notes and experimental Windows screen recording (docs/RECORDING-PLAN.md).
pub mod mix;
pub mod timeline;

#[cfg(windows)]
pub mod bar;

#[cfg(windows)]
pub mod m4a;
#[cfg(windows)]
pub mod voice;
#[cfg(windows)]
pub mod wasapi;

use std::path::PathBuf;

/// Recordings stay in Videos so a pasted file keeps working after the
/// clipboard moves on.
pub fn recordings_dir() -> Result<PathBuf, String> {
    dirs::video_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Videos")))
        .map(|videos| videos.join("Snipping Tool UL"))
        .ok_or_else(|| crate::i18n::tr("Videos folder unavailable").to_string())
}

/// A new, not yet existing path for a voice note in `dir`.
pub fn new_voice_note_path(dir: &std::path::Path) -> PathBuf {
    let base = mix::file_name(
        crate::i18n::tr("Voice note"),
        "m4a",
        chrono::Local::now().naive_local(),
    );
    let mut path = dir.join(&base);
    let stem = base.trim_end_matches(".m4a").to_string();
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).m4a"));
        n += 1;
    }
    path
}

#[cfg(windows)]
mod gpu;
#[cfg(all(windows, test))]
mod live_ci;
#[cfg(windows)]
pub mod video;
/// Outcome metadata for a finalized video capture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VideoCaptureResult {
    /// Recording stopped automatically to preserve the configured free-space reserve.
    pub stopped_for_low_disk: bool,
    /// Disk-space monitoring failed during capture; recording was stopped safely.
    pub disk_check_failed: bool,
    /// Unique capture frames submitted, excluding static repeats.
    pub capture_frames: u64,
    /// Source frames intentionally rejected by the target-cadence limiter.
    pub rate_limited_frames: u64,
    /// Final active video presentation duration (100-nanosecond units).
    pub active_duration_hns: i64,
    /// Whether GPU NV12 surfaces were submitted instead of BGRA readback.
    pub gpu_surfaces: bool,
}

#[cfg(windows)]
pub mod windows_capture;
/// A new, not-yet-existing path for a screen recording in dir.
pub fn new_video_path(dir: &std::path::Path) -> PathBuf {
    let base = mix::file_name(
        crate::i18n::tr("Screen recording"),
        "mp4",
        chrono::Local::now().naive_local(),
    );
    let mut path = dir.join(&base);
    let stem = base.trim_end_matches(".mp4").to_string();
    let mut n = 2;
    while path.exists() || path.with_extension("partial.mp4").exists() {
        path = dir.join(format!("{stem} ({n}).mp4"));
        n += 1;
    }
    path
}
