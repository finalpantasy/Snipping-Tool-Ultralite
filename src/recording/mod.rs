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
    /// Audio capture failed after the recording began; usable media was saved.
    pub audio_interrupted: bool,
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
/// An exclusive reservation shared by all cooperating recorder processes.
pub struct VideoPathReservation {
    path: PathBuf,
    lock: PathBuf,
}

impl VideoPathReservation {
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn partial_path(&self) -> PathBuf {
        self.path.with_extension("partial.mp4")
    }

    /// Move the completed MP4 without replacing any existing destination.
    #[cfg(windows)]
    pub fn publish(&self) -> Result<(), String> {
        use windows::Win32::Storage::FileSystem::MoveFileW;
        let partial = self.partial_path();
        let from = windows::core::HSTRING::from(partial.as_os_str());
        let to = windows::core::HSTRING::from(self.path.as_os_str());
        unsafe { MoveFileW(&from, &to) }.map_err(|error| {
            format!(
                "Recording saved at {} but could not be renamed to {}: {error}",
                partial.display(),
                self.path.display()
            )
        })
    }
}

impl Drop for VideoPathReservation {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock);
    }
}

/// Reserve a unique final and partial recording name before starting the worker.
pub fn reserve_video_path(dir: &std::path::Path) -> Result<VideoPathReservation, String> {
    let base = mix::file_name(
        crate::i18n::tr("Screen recording"),
        "mp4",
        chrono::Local::now().naive_local(),
    );
    reserve_video_name(dir, &base)
}

fn reserve_video_name(dir: &std::path::Path, base: &str) -> Result<VideoPathReservation, String> {
    let stem = base.trim_end_matches(".mp4");
    for n in 1..=10_000 {
        let path = if n == 1 {
            dir.join(base)
        } else {
            dir.join(format!("{stem} ({n}).mp4"))
        };
        let lock = path.with_extension("recording-lock");
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(file) => drop(file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("Cannot reserve recording path: {error}")),
        }
        let reservation = VideoPathReservation { path, lock };
        if !reservation.path.exists() && !reservation.partial_path().exists() {
            return Ok(reservation);
        }
    }
    Err("Could not reserve a unique recording path".into())
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn simultaneous_reservations_do_not_share_names() {
        let dir = std::env::temp_dir().join(format!(
            "ul-recording-reservation-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        let a = reserve_video_name(&dir, "test.mp4").unwrap();
        let other_dir = dir.clone();
        let b = std::thread::spawn(move || reserve_video_name(&other_dir, "test.mp4").unwrap())
            .join()
            .unwrap();
        assert_ne!(a.path(), b.path());
        std::fs::write(a.partial_path(), b"recoverable").unwrap();
        let partial = a.partial_path();
        drop(a);
        let c = reserve_video_name(&dir, "test.mp4").unwrap();
        assert_ne!(c.partial_path(), partial);
        assert_eq!(std::fs::read(partial).unwrap(), b"recoverable");
        drop(b);
        drop(c);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn publish_does_not_overwrite_or_remove_recoverable_clip() {
        let dir = std::env::temp_dir().join(format!(
            "ul-recording-publish-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        let reservation = reserve_video_name(&dir, "test.mp4").unwrap();
        std::fs::write(reservation.partial_path(), b"recording").unwrap();
        std::fs::write(reservation.path(), b"existing").unwrap();
        assert!(reservation.publish().is_err());
        assert_eq!(std::fs::read(reservation.path()).unwrap(), b"existing");
        assert_eq!(
            std::fs::read(reservation.partial_path()).unwrap(),
            b"recording"
        );
        drop(reservation);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
