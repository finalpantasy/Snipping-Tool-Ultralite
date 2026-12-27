//! Live Windows Graphics Capture source for monitor and window recording.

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
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

use super::video::H264Writer;
use super::VideoCaptureResult;
use crate::capture::ScreenRect;
use crate::i18n::trf;
use crate::window_detect::WindowCandidate;

/// The selection preserves a window identity rather than cropping its
/// screen coordinates when the user chooses Window mode.
#[derive(Debug, Clone, Copy)]
pub enum RecordingTarget {
    Region(ScreenRect),
    Window(WindowCandidate),
}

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
// SAFETY: the writer is accessed under the handler mutex and finalized on
// the capture worker on close, or on the coordinator after the worker joins.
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
    path: PathBuf,
    fps: u32,
    geometry: Option<FrameGeometry>,
    finalized: bool,
    scratch: Vec<u8>,
}

impl MonitorRecording {
    fn finish(&mut self) -> Result<(), String> {
        if self.finalized {
            return Ok(());
        }
        let writer = self.writer.take().ok_or("No video frames were captured")?;
        let frames = writer.0.frames_written();
        let dropped = writer.0.frames_dropped();
        let duration = self
            .first_frame_at
            .map(|start| (start.elapsed().as_nanos() / 100) as i64)
            .unwrap_or(0);
        writer.0.finish_at(duration)?;
        self.finalized = true;
        tracing::info!("Screen recording finalized: {frames} frames, {dropped} rate-limited");
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct FrameGeometry {
    width: u32,
    height: u32,
    crop: CropRegion,
}

#[derive(Clone, Copy)]
struct CropRegion {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl CropRegion {
    /// Validated D3D11 crop box, with the far edge aligned for H.264. The
    /// capture crate copies this area on the GPU before mapping it, avoiding
    /// a full-monitor readback for small regions.
    fn even_bounds(
        self,
        source_width: u32,
        source_height: u32,
    ) -> Result<(u32, u32, u32, u32), String> {
        let right = self
            .x
            .checked_add(self.width)
            .ok_or("Invalid crop bounds")?;
        let bottom = self
            .y
            .checked_add(self.height)
            .ok_or("Invalid crop bounds")?;
        if self.width < 2 || self.height < 2 || right > source_width || bottom > source_height {
            return Err("Selected area is outside the captured monitor".into());
        }
        Ok((
            self.x,
            self.y,
            self.x + (self.width & !1),
            self.y + (self.height & !1),
        ))
    }
}

impl GraphicsCaptureApiHandler for MonitorRecording {
    type Flags = (PathBuf, u32, Option<FrameGeometry>);
    type Error = CaptureError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (path, fps, geometry) = ctx.flags;
        // Window frame dimensions must come from WGC's first frame, not
        // GetWindowRect (which may include invisible resize borders).
        if let Some(g) = geometry {
            g.crop
                .even_bounds(g.width, g.height)
                .map_err(std::io::Error::other)?;
        }
        Ok(Self {
            writer: None,
            first_frame_at: None,
            path,
            fps,
            geometry,
            finalized: false,
            scratch: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let (width, height) = (frame.width(), frame.height());
        let geometry = *self.geometry.get_or_insert_with(|| FrameGeometry {
            width,
            height,
            crop: CropRegion {
                x: 0,
                y: 0,
                width,
                height,
            },
        });
        if width != geometry.width || height != geometry.height {
            return Err(std::io::Error::other(format!(
                "Capture size changed during recording ({}x{} to {}x{})",
                geometry.width, geometry.height, width, height
            ))
            .into());
        }
        let timestamp = frame.timestamp()?.Duration;
        self.first_frame_at.get_or_insert_with(Instant::now);
        if self.writer.is_none() {
            geometry
                .crop
                .even_bounds(width, height)
                .map_err(std::io::Error::other)?;
            let writer = H264Writer::create(
                &self.path,
                geometry.crop.width & !1,
                geometry.crop.height & !1,
                self.fps,
            )
            .map_err(std::io::Error::other)?;
            self.writer = Some(ThreadAffineWriter(writer));
        }
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| std::io::Error::other("Recording already stopped"))?;
        // Avoid a GPU-to-CPU copy entirely for frames the timestamp limiter
        // would reject. Only accepted frames reach the staging texture.
        if !writer
            .0
            .should_read_frame(timestamp)
            .map_err(std::io::Error::other)?
        {
            return Ok(());
        }
        let (left, top, right, bottom) = geometry
            .crop
            .even_bounds(width, height)
            .map_err(std::io::Error::other)?;
        let buffer = if left == 0 && top == 0 && right == width && bottom == height {
            frame.buffer()?
        } else {
            // windows-capture 2.0.1 uses D3D11 CopySubresourceRegion into
            // a crop-sized staging texture, then maps only that rectangle.
            frame.buffer_crop(left, top, right, bottom)?
        };
        let pixels = buffer.as_nopadding_buffer(&mut self.scratch);
        writer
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

/// Start a recording for the selected monitor region or exact window.
pub fn record_target(
    path: PathBuf,
    fps: u32,
    stop: Arc<AtomicBool>,
    target: RecordingTarget,
) -> Result<VideoCaptureResult, String> {
    match target {
        RecordingTarget::Region(region) => record_monitor_region(path, fps, stop, region),
        RecordingTarget::Window(candidate) => {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};
            let hwnd = HWND(candidate.hwnd as *mut std::ffi::c_void);
            if !unsafe { IsWindow(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
                return Err("The selected window is no longer available".into());
            }
            let window = Window::from_raw_hwnd(hwnd.0);
            let process_id = window
                .process_id()
                .map_err(|e| format!("Selected window no longer exists: {e}"))?;
            if process_id != candidate.process_id || !window.is_valid() {
                return Err("The selected window is no longer available".into());
            }
            record_item(path, fps, stop, window, None)
        }
    }
}

fn record_monitor(
    path: PathBuf,
    fps: u32,
    stop: Arc<AtomicBool>,
    monitor: Monitor,
    bounds: ScreenRect,
    region: ScreenRect,
) -> Result<VideoCaptureResult, String> {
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
    let geometry = FrameGeometry {
        width,
        height,
        crop,
    };
    record_item(path, fps, stop, monitor, Some(geometry))
}

fn record_item<T: TryInto<GraphicsCaptureItemType> + Send + 'static>(
    path: PathBuf,
    fps: u32,
    stop: Arc<AtomicBool>,
    item: T,
    geometry: Option<FrameGeometry>,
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
    let settings = Settings::new(
        item,
        CursorCaptureSettings::WithCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Custom(Duration::from_secs_f64(1.0 / f64::from(fps))),
        DirtyRegionSettings::ReportAndRender,
        ColorFormat::Bgra8,
        (path.clone(), fps, geometry),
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
    use super::{crop_for_region, CropRegion, ScreenRect};

    #[test]
    fn gpu_crop_box_uses_selected_offset_and_even_edges() {
        let crop = CropRegion {
            x: 1,
            y: 1,
            width: 3,
            height: 2,
        };
        assert_eq!(crop.even_bounds(4, 3).unwrap(), (1, 1, 3, 3));
    }

    #[test]
    fn odd_monitor_dimensions_crop_only_the_far_edges() {
        let crop = CropRegion {
            x: 0,
            y: 0,
            width: 3,
            height: 3,
        };
        assert_eq!(crop.even_bounds(3, 3).unwrap(), (0, 0, 2, 2));
    }

    #[test]
    fn rejects_small_out_of_bounds_and_overflowing_gpu_boxes() {
        let crop = CropRegion {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        assert!(crop.even_bounds(1, 1).is_err());
        assert!(CropRegion { x: 3, ..crop }.even_bounds(4, 3).is_err());
        let overflow = CropRegion {
            x: u32::MAX,
            ..crop
        };
        assert!(overflow.even_bounds(4, 3).is_err());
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
