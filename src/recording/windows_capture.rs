//! Live Windows Graphics Capture source for video recording.

use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use super::video::H264Writer;
use super::VideoCaptureResult;
use crate::capture::ScreenRect;
use crate::i18n::trf;

type CaptureError = Box<dyn std::error::Error + Send + Sync>;

struct ComApartment;
impl ComApartment {
    fn initialize() -> Result<Self, String> {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|error| format!("Could not initialize the recording MTA: {error}"))?;
        Ok(Self)
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        use windows::Win32::System::Com::CoUninitialize;
        unsafe { CoUninitialize() };
    }
}

// The handler is created and called on the capture worker. CaptureControl joins
// that worker before the coordinator finalizes the writer through its callback.
struct ThreadAffineWriter(H264Writer);
// SAFETY: the writer is only accessed under the handler mutex; finalization is
// performed after CaptureControl::stop has joined the callback thread.
unsafe impl Send for ThreadAffineWriter {}
const START_MIN_FREE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const STOP_FREE_BYTES: u64 = 1024 * 1024 * 1024;

fn has_start_space(available: u64) -> bool {
    available >= START_MIN_FREE_BYTES
}

fn below_stop_reserve(available: u64) -> bool {
    available < STOP_FREE_BYTES
}

fn free_space_bytes(path: &Path) -> Result<u64, String> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let directory = path
        .parent()
        .ok_or("Recording path has no parent directory")?;
    let directory = windows::core::HSTRING::from(directory.as_os_str());
    let mut available = 0u64;
    unsafe { GetDiskFreeSpaceExW(&directory, Some(&mut available), None, None) }
        .map_err(|error| format!("Cannot check free disk space: {error}"))?;
    Ok(available)
}

struct MonitorRecording {
    writer: Option<ThreadAffineWriter>,
    first_frame_at: Option<Instant>,
    width: u32,
    height: u32,
    crop: CropRegion,
    encoded: Vec<u8>,
    scratch: Vec<u8>,
}

impl MonitorRecording {
    fn finish(&mut self) -> Result<(), String> {
        let Some(writer) = self.writer.take() else {
            return Ok(());
        };
        let frames = writer.0.frames_written();
        let dropped = writer.0.frames_dropped();
        let duration = self
            .first_frame_at
            .map(|start| (start.elapsed().as_nanos() / 100) as i64)
            .unwrap_or(0);
        writer.0.finish_at(duration)?;
        tracing::info!("Screen recording finalized: {frames} frames, {dropped} dropped");
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct CropRegion {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

// Crop a physical screen rectangle from a tightly packed BGRA monitor frame.
// Drop the final row/column only when needed for H.264 4:2:0 alignment.
fn crop_region_even(
    pixels: &[u8],
    source_width: u32,
    source_height: u32,
    region: CropRegion,
    output: &mut Vec<u8>,
) -> Result<(), String> {
    let expected = (source_width as usize)
        .checked_mul(source_height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Invalid capture dimensions")?;
    let right = region
        .x
        .checked_add(region.width)
        .ok_or("Invalid crop bounds")?;
    let bottom = region
        .y
        .checked_add(region.height)
        .ok_or("Invalid crop bounds")?;
    if pixels.len() != expected
        || region.width < 2
        || region.height < 2
        || right > source_width
        || bottom > source_height
    {
        return Err("Selected area is outside the captured monitor".into());
    }
    let output_width = (region.width & !1) as usize;
    let output_height = (region.height & !1) as usize;
    let source_stride = source_width as usize * 4;
    let output_stride = output_width * 4;
    let x_bytes = region.x as usize * 4;
    output.clear();
    output
        .try_reserve(output_stride * output_height)
        .map_err(|_| "Not enough memory for recording crop")?;
    for row in 0..output_height {
        let start = (region.y as usize + row) * source_stride + x_bytes;
        output.extend_from_slice(&pixels[start..start + output_stride]);
    }
    Ok(())
}
impl GraphicsCaptureApiHandler for MonitorRecording {
    type Flags = (PathBuf, u32, u32, u32, CropRegion);
    type Error = CaptureError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (path, fps, width, height, crop) = ctx.flags;
        // H.264 4:2:0 encoders require even dimensions. Crop only the far
        // right column / bottom row when a display reports an odd mode.
        let encoded_width = crop.width & !1;
        let encoded_height = crop.height & !1;
        if encoded_width == 0 || encoded_height == 0 {
            return Err(
                std::io::Error::other("Primary monitor is too small for H.264 recording").into(),
            );
        }
        let writer = H264Writer::create(&path, encoded_width, encoded_height, fps)
            .map(ThreadAffineWriter)
            .map_err(std::io::Error::other)?;
        Ok(Self {
            writer: Some(writer),
            first_frame_at: None,
            width,
            height,
            crop,
            encoded: Vec::new(),
            scratch: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if frame.width() != self.width || frame.height() != self.height {
            return Err(std::io::Error::other(format!(
                "Display size changed during recording ({}x{} to {}x{})",
                self.width,
                self.height,
                frame.width(),
                frame.height()
            ))
            .into());
        }
        let timestamp = frame.timestamp()?.Duration;
        self.first_frame_at.get_or_insert_with(Instant::now);
        let buffer = frame.buffer()?;
        let pixels = buffer.as_nopadding_buffer(&mut self.scratch);
        let pixels = if self.crop.x == 0
            && self.crop.y == 0
            && self.crop.width == self.width
            && self.crop.height == self.height
            && self.width % 2 == 0
            && self.height % 2 == 0
        {
            pixels
        } else {
            crop_region_even(
                pixels,
                self.width,
                self.height,
                self.crop,
                &mut self.encoded,
            )
            .map_err(std::io::Error::other)?;
            self.encoded.as_slice()
        };
        self.writer
            .as_mut()
            .ok_or_else(|| std::io::Error::other("Recording already stopped"))?
            .0
            .write_bgra_at(pixels, timestamp)
            .map_err(std::io::Error::other)?;
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.finish().map_err(std::io::Error::other)?;
        Ok(())
    }
}

/// Capture the primary monitor until the stop flag becomes true.
pub fn record_primary_monitor(
    path: PathBuf,
    fps: u32,
    stop: Arc<AtomicBool>,
) -> Result<VideoCaptureResult, String> {
    let monitor = Monitor::primary().map_err(|e| format!("Cannot find primary monitor: {e}"))?;
    let bounds = monitor_bounds(&monitor)?;
    record_monitor(path, fps, stop, monitor, bounds, bounds)
}

/// Full-screen recording selects the physical display under the pointer.
pub fn full_screen_region() -> Result<ScreenRect, String> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut point = POINT::default();
    let monitor = if unsafe { GetCursorPos(&mut point) }.is_ok() {
        let handle = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY) };
        if handle.0.is_null() {
            return Err("Cannot find recording monitor".into());
        }
        Monitor::from_raw_hmonitor(handle.0)
    } else {
        Monitor::primary().map_err(|e| format!("Cannot find primary monitor: {e}"))?
    };
    monitor_bounds(&monitor)
}

/// Capture a selected physical rectangle entirely on one monitor.
pub fn record_monitor_region(
    path: PathBuf,
    fps: u32,
    stop: Arc<AtomicBool>,
    region: ScreenRect,
) -> Result<VideoCaptureResult, String> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    let center_x = i64::from(region.x) + i64::from(region.width) / 2;
    let center_y = i64::from(region.y) + i64::from(region.height) / 2;
    let point = POINT {
        x: i32::try_from(center_x).map_err(|_| "Selected area has invalid coordinates")?,
        y: i32::try_from(center_y).map_err(|_| "Selected area has invalid coordinates")?,
    };
    let handle = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) };
    if handle.0.is_null() {
        return Err("The selected area is not on a monitor".into());
    }
    let monitor = Monitor::from_raw_hmonitor(handle.0);
    let bounds = monitor_bounds(&monitor)?;
    record_monitor(path, fps, stop, monitor, bounds, region)
}

fn monitor_bounds(monitor: &Monitor) -> Result<ScreenRect, String> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    let handle = HMONITOR(monitor.as_raw_hmonitor());
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
        return Err("Cannot read monitor bounds".into());
    }
    let rect = info.rcMonitor;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return Err("Monitor has invalid bounds".into());
    }
    Ok(ScreenRect {
        x: rect.left,
        y: rect.top,
        width: width as u32,
        height: height as u32,
    })
}

fn crop_for_region(bounds: ScreenRect, region: ScreenRect) -> Result<CropRegion, String> {
    if region.width < 2 || region.height < 2 || region.intersect(bounds) != Some(region) {
        return Err("Choose a valid recording area fully inside one monitor".into());
    }
    Ok(CropRegion {
        x: (i64::from(region.x) - i64::from(bounds.x)) as u32,
        y: (i64::from(region.y) - i64::from(bounds.y)) as u32,
        width: region.width,
        height: region.height,
    })
}

fn record_monitor(
    path: PathBuf,
    fps: u32,
    stop: Arc<AtomicBool>,
    monitor: Monitor,
    bounds: ScreenRect,
    region: ScreenRect,
) -> Result<VideoCaptureResult, String> {
    let _com = ComApartment::initialize()?;
    let initial_free = free_space_bytes(&path)?;
    if !has_start_space(initial_free) {
        let available_mib = initial_free / (1024 * 1024);
        return Err(trf(
            "At least 2 GiB of free disk space is required to start recording ({available} MiB available).",
            &[("available", &available_mib)],
        ));
    }
    if !(1..=120).contains(&fps) {
        return Err("Frame rate must be between 1 and 120 FPS".into());
    }
    let width = monitor
        .width()
        .map_err(|e| format!("Cannot read monitor width: {e}"))?;
    let height = monitor
        .height()
        .map_err(|e| format!("Cannot read monitor height: {e}"))?;
    if width == 0 || height == 0 || width != bounds.width || height != bounds.height {
        return Err("Monitor dimensions changed or could not be read".into());
    }
    let crop = crop_for_region(bounds, region)?;
    let settings = Settings::new(
        monitor,
        CursorCaptureSettings::WithCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Custom(Duration::from_secs_f64(1.0 / f64::from(fps))),
        DirtyRegionSettings::ReportAndRender,
        ColorFormat::Bgra8,
        (path.clone(), fps, width, height, crop),
    );
    let capture = match MonitorRecording::start_free_threaded(settings) {
        Ok(capture) => capture,
        Err(error) => {
            let _ = std::fs::remove_file(&path);
            return Err(format!("Windows screen capture failed to start: {error}"));
        }
    };
    let callback = capture.callback();

    let mut stopped_for_low_disk = false;
    let mut disk_check_failed = false;
    let mut last_disk_check = Instant::now();
    while !stop.load(Ordering::Acquire) && !capture.is_finished() {
        if last_disk_check.elapsed() >= Duration::from_secs(1) {
            last_disk_check = Instant::now();
            match free_space_bytes(&path) {
                Ok(available) if below_stop_reserve(available) => {
                    stopped_for_low_disk = true;
                    stop.store(true, Ordering::Release);
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!("Disk-space monitoring failed during recording: {error}");
                    disk_check_failed = true;
                    stop.store(true, Ordering::Release);
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    // stop() posts WM_QUIT and joins the capture worker. Only then is the
    // callback idle and safe to finalize; this also handles a static desktop.
    let stop_result = capture
        .stop()
        .map_err(|e| format!("Could not stop screen capture: {e}"));
    let finish_result = callback.lock().finish();
    if let Err(error) = stop_result {
        let _ = finish_result;
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    if let Err(error) = finish_result {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    Ok(VideoCaptureResult {
        stopped_for_low_disk,
        disk_check_failed,
    })
}

#[cfg(test)]
mod dimension_tests {
    use super::{crop_for_region, crop_region_even, CropRegion, ScreenRect};

    #[test]
    fn crops_a_selected_offset_region_and_even_aligns_its_edges() {
        let source: Vec<u8> = (0..48).collect(); // 4x3 BGRA pixels
        let mut output = Vec::new();
        crop_region_even(
            &source,
            4,
            3,
            CropRegion {
                x: 1,
                y: 1,
                width: 3,
                height: 2,
            },
            &mut output,
        )
        .unwrap();
        assert_eq!(output.len(), 2 * 2 * 4);
        assert_eq!(&output[..8], &source[20..28]);
        assert_eq!(&output[8..], &source[36..44]);
    }

    #[test]
    fn crops_odd_full_monitor_dimensions_at_the_far_edges() {
        let source: Vec<u8> = (0..36).collect(); // 3x3 BGRA pixels
        let mut output = Vec::new();
        crop_region_even(
            &source,
            3,
            3,
            CropRegion {
                x: 0,
                y: 0,
                width: 3,
                height: 3,
            },
            &mut output,
        )
        .unwrap();
        assert_eq!(output.len(), 2 * 2 * 4);
        assert_eq!(&output[..8], &source[..8]);
        assert_eq!(&output[8..], &source[12..20]);
    }

    #[test]
    fn rejects_malformed_or_out_of_bounds_regions() {
        let mut output = Vec::new();
        let crop = CropRegion {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        assert!(crop_region_even(&[0; 8], 3, 3, crop, &mut output).is_err());
        assert!(
            crop_region_even(&[0; 48], 4, 3, CropRegion { x: 3, ..crop }, &mut output,).is_err()
        );
        assert!(crop_region_even(&[0; 4], 1, 1, crop, &mut output).is_err());
    }

    #[test]
    fn coordinates_are_relative_to_the_selected_monitor_not_the_primary() {
        let monitor = ScreenRect {
            x: -1920,
            y: -200,
            width: 1920,
            height: 1080,
        };
        let region = ScreenRect {
            x: -1820,
            y: 0,
            width: 400,
            height: 200,
        };
        let crop = crop_for_region(monitor, region).unwrap();
        assert_eq!(
            (crop.x, crop.y, crop.width, crop.height),
            (100, 200, 400, 200)
        );
        assert!(crop_for_region(monitor, ScreenRect { x: -100, ..region }).is_err());
    }
}

#[cfg(test)]
mod disk_guard_tests {
    use super::{below_stop_reserve, has_start_space, START_MIN_FREE_BYTES, STOP_FREE_BYTES};

    #[test]
    fn recording_start_requires_at_least_two_gib_free() {
        assert!(!has_start_space(START_MIN_FREE_BYTES - 1));
        assert!(has_start_space(START_MIN_FREE_BYTES));
        assert!(has_start_space(START_MIN_FREE_BYTES + 1));
    }

    #[test]
    fn recording_stops_only_below_the_one_gib_reserve() {
        assert!(below_stop_reserve(STOP_FREE_BYTES - 1));
        assert!(!below_stop_reserve(STOP_FREE_BYTES));
        assert!(!below_stop_reserve(STOP_FREE_BYTES + 1));
    }
}
