//! Live Windows Graphics Capture source for monitor and window recording.

use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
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

use super::gpu::GpuConverter;
use super::mix::{self, TimedSource, SAMPLE_RATE};
use super::timeline::{frames_for_hns, recording_origin_hns, RecordingControl};
use super::video::H264Writer;
use super::voice::Sources;
use super::wasapi::{Capture, Endpoint};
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

// WGC and the recording coordinator use the multithreaded COM apartment.
// All access to the Media Foundation sink is serialized by the WGC handler
// mutex; the coordinator finalizes only after joining the capture worker.
struct SerializedWriter(H264Writer);
// SAFETY: sink writer access is serialized within the MTA. No concurrent
// WriteSample/Finalize calls are possible.
unsafe impl Send for SerializedWriter {}

#[derive(Clone, Copy)]
struct QpcClock {
    frequency: i64,
}

impl QpcClock {
    fn new() -> Result<Self, String> {
        use windows::Win32::System::Performance::QueryPerformanceFrequency;
        let mut frequency = 0i64;
        unsafe { QueryPerformanceFrequency(&mut frequency) }
            .map_err(|e| format!("Cannot read the recording clock: {e}"))?;
        if frequency <= 0 {
            return Err("Recording clock has an invalid frequency".into());
        }
        Ok(Self { frequency })
    }

    fn now_hns(self) -> Result<i64, String> {
        use windows::Win32::System::Performance::QueryPerformanceCounter;
        let mut ticks = 0i64;
        unsafe { QueryPerformanceCounter(&mut ticks) }
            .map_err(|e| format!("Cannot read the recording clock: {e}"))?;
        if ticks < 0 {
            return Err("Recording clock returned a negative time".into());
        }
        i64::try_from(i128::from(ticks) * 10_000_000 / i128::from(self.frequency))
            .map_err(|_| "Recording clock overflow".into())
    }
}

/// Pauses/resumes at a timestamp from the same clock as WGC and WASAPI.
pub fn toggle_pause(control: &RecordingControl) -> Result<bool, String> {
    let clock = QpcClock::new()?;
    control.toggle_with_clock(|| clock.now_hns())
}

/// Record the UI/worker stop instant on the capture clock, before finalization.
pub fn request_stop(control: &RecordingControl, copy: bool) {
    control.request_stop_with_clock(|| QpcClock::new()?.now_hns(), copy);
}

const SILENT: Sources = Sources {
    microphone: false,
    pc_sound: false,
};
const AUDIO_GRACE_HNS: i64 = 1_000_000; // 100 ms for late WASAPI packets
const AUDIO_CHUNK: usize = SAMPLE_RATE as usize / 10;

struct VideoAudio {
    microphone: Option<Capture>,
    pc_sound: Option<Capture>,
    mic_pending: TimedSource,
    pc_pending: TimedSource,
    written_frames: u64,
    source_frames: u64,
    pcm: Vec<i16>,
}

impl VideoAudio {
    fn open(sources: Sources) -> Result<Option<Self>, String> {
        if !sources.microphone && !sources.pc_sound {
            return Ok(None);
        }
        // Open every explicitly requested source or fail before recording.
        // Never silently capture an unrequested device or lose a source.
        let microphone = sources
            .microphone
            .then(|| Capture::open(Endpoint::Microphone))
            .transpose()?;
        let pc_sound = sources
            .pc_sound
            .then(|| Capture::open(Endpoint::PcSound))
            .transpose()?;
        Ok(Some(Self {
            microphone,
            pc_sound,
            mic_pending: TimedSource::default(),
            pc_pending: TimedSource::default(),
            written_frames: 0,
            source_frames: 0,
            pcm: Vec::with_capacity(AUDIO_CHUNK),
        }))
    }

    fn drain(&mut self) -> Result<(f32, f32), String> {
        let mic = self
            .microphone
            .as_ref()
            .map(|capture| capture.drain_timed(&mut self.mic_pending))
            .transpose()?
            .unwrap_or(0.0);
        let pc = self
            .pc_sound
            .as_ref()
            .map(|capture| capture.drain_timed(&mut self.pc_pending))
            .transpose()?
            .unwrap_or(0.0);
        Ok((mic, pc))
    }

    fn stop_sources(&mut self) {
        self.microphone = None;
        self.pc_sound = None;
    }

    fn write_until(
        &mut self,
        recording: &mut MonitorRecording,
        stop_hns: i64,
        finalizing: bool,
    ) -> Result<(), String> {
        let stop_hns = recording
            .control
            .stop_hns()
            .map_or(stop_hns, |stop| stop.min(stop_hns));
        let end_hns = recording
            .closed_hns
            .map_or(stop_hns, |closed| closed.min(stop_hns));
        let (Some(origin_hns), Some(writer)) = (recording.origin_hns, recording.writer.as_mut())
        else {
            return Ok(());
        };
        let timeline = recording.control.snapshot();
        let raw_end = if finalizing {
            end_hns
        } else {
            end_hns.saturating_sub(AUDIO_GRACE_HNS)
        };
        let raw_frames = frames_for_hns(raw_end.saturating_sub(origin_hns));
        if !finalizing {
            // WGC may have no new frames on a static desktop. Hold the last
            // frame occasionally, but never add frames during a pause.
            if let Some(timestamp) = timeline.video_timestamp(origin_hns, raw_end) {
                writer.0.repeat_static_if_needed(timestamp)?;
            }
        }
        while self.source_frames < raw_frames {
            let (paused, end) = timeline.audio_run(origin_hns, self.source_frames, raw_frames);
            let count = (end - self.source_frames).min(AUDIO_CHUNK as u64) as usize;
            if paused {
                // Advance the source clock and discard paused audio, never
                // padding the compressed output with the paused interval.
                self.mic_pending
                    .discard_before(origin_hns as u64, self.source_frames + count as u64);
                self.pc_pending
                    .discard_before(origin_hns as u64, self.source_frames + count as u64);
            } else {
                self.pcm.clear();
                mix::mix_timed_frames(
                    &mut [&mut self.mic_pending, &mut self.pc_pending],
                    origin_hns as u64,
                    self.source_frames,
                    count,
                    &mut self.pcm,
                );
                writer.0.write_audio(&self.pcm)?;
                self.written_frames += count as u64;
            }
            self.source_frames += count as u64;
        }
        if finalizing {
            let duration = writer
                .0
                .final_duration_hns(timeline.active_duration(origin_hns, end_hns));
            let frames = frames_for_hns(duration);
            // A very short final video frame may need one frame period.
            // Match its duration with silence, not audio captured after Stop.
            while self.written_frames < frames {
                let count = (frames - self.written_frames).min(AUDIO_CHUNK as u64) as usize;
                self.pcm.clear();
                self.pcm.resize(count, 0);
                writer.0.write_audio(&self.pcm)?;
                self.written_frames += count as u64;
            }
        }
        Ok(())
    }
}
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

/// Align small timing variations to the next 60 FPS presentation time.
/// Use an absolute grid so rounding never accumulates. A late frame outside
/// the jitter window keeps its actual time, including after a long stall.
fn capture_time(
    timeline: &super::timeline::PauseTimeline,
    origin: i64,
    previous: Option<(i64, i64)>,
    raw: i64,
    now: i64,
    fps: u32,
) -> Option<i64> {
    let mapped = timeline.video_timestamp(origin, raw)?;
    let Some((last_raw, last_video)) = previous else {
        return Some(mapped);
    };
    if raw <= last_raw {
        return None;
    }
    // The session validates 1..=120 FPS before starting WGC.
    let period = 10_000_000 / i64::from(fps);
    if fps != 60 {
        return Some(mapped);
    }
    let elapsed = i128::from(last_video.saturating_sub(origin));
    let rate = i128::from(fps);
    let slot = (elapsed * rate + 5_000_000) / 10_000_000 + 1;
    let next = i128::from(origin) + slot * 10_000_000 / rate;
    let next = i64::try_from(next).unwrap_or(i64::MAX);
    if raw.saturating_sub(now) <= period {
        // Allow at most a quarter frame (4.17 ms) in either direction.
        return Some(if mapped.abs_diff(next) <= (period / 4) as u64 {
            next
        } else {
            mapped
        });
    }
    // Some compositors predict more than one frame into the future. Keep
    // presentation between arrival and one period ahead. Both raw and
    // delivery must be outside pauses on the same timeline snapshot.
    let delivery = timeline.video_timestamp(origin, now)?;
    Some(mapped.min(next.clamp(delivery, delivery.saturating_add(period))))
}

#[cfg(test)]
mod capture_time_tests {
    use super::super::timeline::PauseTimeline;
    use super::capture_time;

    #[test]
    fn off_grid_and_late_timestamps_are_preserved() {
        let t = PauseTimeline::default();
        let last = Some((100, 100));
        assert_eq!(capture_time(&t, 100, last, 200, 300, 60), Some(200));
        assert_eq!(capture_time(&t, 100, last, 200, 150, 60), Some(200));
        assert_eq!(capture_time(&t, 100, last, 100, 150, 60), None);
    }

    #[test]
    fn predicted_frames_stay_within_one_period_of_delivery() {
        let t = PauseTimeline::default();
        let mut last = Some((0, 0));
        for i in 1..=600 {
            let now = i * 10_000_000 / 60 - 50_000;
            let raw = now + 310_000;
            let pts = capture_time(&t, 0, last, raw, now, 60).unwrap();
            assert_eq!(pts, i * 10_000_000 / 60);
            last = Some((raw, pts));
        }
        // No catch-up burst after an idle gap.
        let pts = capture_time(&t, 0, last, 130_310_000, 130_000_000, 60);
        assert_eq!(pts, Some(130_000_000));
    }

    #[test]
    fn steady_motion_absorbs_small_phase_errors_without_drift() {
        let t = PauseTimeline::default();
        let mut last = Some((0, 0));
        for i in 1..=600 {
            let target = i * 10_000_000 / 60;
            let raw = target + if i % 2 == 0 { 35_000 } else { -35_000 };
            let pts = capture_time(&t, 0, last, raw, raw, 60).unwrap();
            assert_eq!(pts, target);
            last = Some((raw, pts));
        }
        let late = 100_300_000;
        assert_eq!(capture_time(&t, 0, last, late, late, 60), Some(late));
        let raw = 100_320_000;
        assert_eq!(capture_time(&t, 0, last, raw, raw, 30), Some(raw));
    }

    #[test]
    fn predictions_cannot_cross_a_pause() {
        let mut t = PauseTimeline::default();
        t.toggle_at(1_000_000).unwrap();
        t.toggle_at(2_000_000).unwrap();
        let last = Some((700_000, 700_000));
        assert_eq!(capture_time(&t, 0, last, 1_200_000, 900_000, 60), None);
        assert_eq!(capture_time(&t, 0, last, 2_100_000, 1_800_000, 60), None);
        let pts = capture_time(&t, 0, last, 2_500_000, 2_200_000, 60);
        assert_eq!(pts, Some(1_200_000));
    }
}

struct MonitorRecording {
    // Raw WGC and mapped video times of the last submitted capture.
    previous: Option<(i64, i64)>,
    writer: Option<SerializedWriter>,
    gpu: Option<GpuConverter>,
    origin_hns: Option<i64>,
    closed_hns: Option<i64>,
    clock: QpcClock,
    control: Arc<RecordingControl>,
    with_audio: bool,
    path: PathBuf,
    fps: u32,
    geometry: Option<FrameGeometry>,
    capture_frames: u64,
    scratch: Vec<u8>,
}

impl MonitorRecording {
    fn finish(&mut self, stop_hns: i64) -> Result<VideoCaptureResult, String> {
        let writer = self.writer.take().ok_or("No video frames were captured")?;
        if self.origin_hns.is_none() {
            return Err("No video frames were captured".into());
        }
        let frames = writer.0.frames_written();
        let dropped = writer.0.frames_dropped();
        let stop_hns = self
            .closed_hns
            .map_or(stop_hns, |closed| closed.min(stop_hns));
        let duration = self
            .control
            .snapshot()
            .active_duration(self.origin_hns.unwrap_or(stop_hns), stop_hns);
        let duration = writer.0.final_duration_hns(duration);
        writer.0.finish_at(duration)?;
        tracing::info!(
            "Screen recording finalized: {} captured frames, {frames} submitted, {dropped} rate-limited, {duration} hns, GPU surfaces={}",
            self.capture_frames, self.gpu.is_some()
        );
        Ok(VideoCaptureResult {
            capture_frames: self.capture_frames,
            rate_limited_frames: dropped,
            active_duration_hns: duration,
            gpu_surfaces: self.gpu.is_some(),
            ..Default::default()
        })
    }
}

/// Finalize captured media even when the final audio drain fails. A failed
/// device may leave some buffered samples; preserve them and fill only the
/// missing part of the clip with silence.
fn finalize_capture(
    handler: &mut MonitorRecording,
    audio: Option<&mut VideoAudio>,
    stop_hns: i64,
    mut audio_interrupted: bool,
    drain: impl FnOnce(&mut VideoAudio) -> Result<(f32, f32), String>,
) -> Result<VideoCaptureResult, String> {
    if let Some(audio) = audio {
        if let Err(error) = drain(audio) {
            tracing::warn!("Final audio drain failed; preserving the recording: {error}");
            audio_interrupted = true;
            audio.stop_sources();
        }
        audio.write_until(handler, stop_hns, true)?;
    }
    let mut result = handler.finish(stop_hns)?;
    result.audio_interrupted = audio_interrupted;
    Ok(result)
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
    type Flags = (
        PathBuf,
        u32,
        Option<FrameGeometry>,
        QpcClock,
        Arc<RecordingControl>,
        bool,
    );
    type Error = CaptureError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (path, fps, geometry, clock, control, with_audio) = ctx.flags;
        // Window frame dimensions must come from WGC's first frame, not
        // GetWindowRect (which may include invisible resize borders).
        if let Some(g) = geometry {
            g.crop
                .even_bounds(g.width, g.height)
                .map_err(std::io::Error::other)?;
        }
        Ok(Self {
            writer: None,
            gpu: None,
            origin_hns: None,
            closed_hns: None,
            clock,
            control,
            with_audio,
            path,
            fps,
            geometry,
            previous: None,
            capture_frames: 0,
            scratch: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.control.stopped() && self.origin_hns.is_none() {
            return Ok(());
        }
        let timestamp = frame.timestamp()?.Duration;
        if timestamp < 0 {
            return Err(std::io::Error::other("Capture timestamp cannot be negative").into());
        }
        let now = self.clock.now_hns().map_err(std::io::Error::other)?;
        let Some(mapped_timestamp) = capture_time(
            &self.control.snapshot(),
            self.origin_hns.unwrap_or(timestamp),
            self.previous,
            timestamp,
            now,
            self.fps,
        ) else {
            return Ok(());
        };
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
        if self.writer.is_none() {
            if now.abs_diff(timestamp) > 50_000_000 {
                return Err(std::io::Error::other("Capture and audio clocks do not agree").into());
            }
            let bounds = geometry
                .crop
                .even_bounds(width, height)
                .map_err(std::io::Error::other)?;
            // Try the GPU texture path before submitting any CPU frames.
            // Once a stream is opened, its media type cannot change midfile.
            let gpu_result = (|| {
                let gpu = GpuConverter::from_frame(frame, bounds, self.fps)?;
                let surface = gpu.convert(frame)?;
                let mut writer = H264Writer::create_gpu(
                    &self.path,
                    geometry.crop.width & !1,
                    geometry.crop.height & !1,
                    self.fps,
                    self.with_audio,
                    gpu.device(),
                )?;
                // The opened encoder is ready now. Hold the initial image at
                // the shared start clock, rather than dating the recording
                // back to the frame that triggered lengthy encoder setup.
                let origin = recording_origin_hns(timestamp, self.clock.now_hns()?);
                if self.control.stopped() {
                    return Err("Recording stopped before encoder startup completed".into());
                }
                writer.write_surface_at(&surface, origin)?;
                Ok::<_, String>((gpu, writer, origin))
            })();
            match gpu_result {
                Ok((gpu, writer, origin)) => {
                    self.gpu = Some(gpu);
                    self.writer = Some(SerializedWriter(writer));
                    self.origin_hns = Some(origin);
                    self.previous = Some((timestamp, origin));
                    self.capture_frames += 1;
                    self.control.mark_ready();
                    return Ok(());
                }
                Err(error) => {
                    tracing::warn!("GPU recording setup unavailable, using BGRA fallback: {error}");
                    // Only the private unfinished file may have been created
                    // by the failed writer. Its COM objects have been dropped.
                    if self.path.exists() {
                        std::fs::remove_file(&self.path)?;
                    }
                }
            }
            if self.control.stopped() {
                return Ok(());
            }
            let writer = H264Writer::create_with_audio(
                &self.path,
                geometry.crop.width & !1,
                geometry.crop.height & !1,
                self.fps,
                self.with_audio,
            )
            .map_err(std::io::Error::other)?;
            // The first CPU sample establishes the same ready-time origin
            // after the initial staging readback, just like the GPU route.
            self.writer = Some(SerializedWriter(writer));
        }
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| std::io::Error::other("Recording already stopped"))?;
        // Avoid a GPU-to-CPU copy entirely for frames the timestamp limiter
        // would reject. Only accepted frames reach the staging texture.
        if !writer
            .0
            .should_read_frame(mapped_timestamp)
            .map_err(std::io::Error::other)?
        {
            return Ok(());
        }
        if let Some(gpu) = &self.gpu {
            let surface = gpu.convert(frame).map_err(std::io::Error::other)?;
            writer
                .0
                .write_surface_at(&surface, mapped_timestamp)
                .map_err(std::io::Error::other)?;
            self.previous = Some((timestamp, mapped_timestamp));
            self.capture_frames += 1;
            self.control.mark_ready();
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
        let mapped_timestamp = if self.origin_hns.is_none() {
            recording_origin_hns(
                timestamp,
                self.clock.now_hns().map_err(std::io::Error::other)?,
            )
        } else {
            mapped_timestamp
        };
        if self.origin_hns.is_none() && self.control.stopped() {
            return Ok(());
        }
        writer
            .0
            .write_bgra_at(pixels, mapped_timestamp)
            .map_err(std::io::Error::other)?;
        let _ = self.origin_hns.get_or_insert(mapped_timestamp);
        self.previous = Some((timestamp, mapped_timestamp));
        self.capture_frames += 1;
        self.control.mark_ready();
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        let closed_hns = self.clock.now_hns().map_err(std::io::Error::other)?;
        self.closed_hns = Some(closed_hns);
        // The target closing is a stop request too. Reserve the clipboard
        // generation now, not after encoding, and preserve any earlier stop.
        self.control
            .request_stop_with_clock(|| Ok(closed_hns), true);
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
    record_monitor(
        path,
        fps,
        Arc::new(RecordingControl::new(stop)),
        monitor,
        bounds,
        bounds,
        SILENT,
    )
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
    record_monitor_region_with_audio(
        path,
        fps,
        Arc::new(RecordingControl::new(stop)),
        region,
        SILENT,
    )
}

fn record_monitor_region_with_audio(
    path: PathBuf,
    fps: u32,
    control: Arc<RecordingControl>,
    region: ScreenRect,
    sources: Sources,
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
    record_monitor(path, fps, control, monitor, bounds, region, sources)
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
    control: Arc<RecordingControl>,
    target: RecordingTarget,
    sources: Sources,
) -> Result<VideoCaptureResult, String> {
    match target {
        RecordingTarget::Region(region) => {
            record_monitor_region_with_audio(path, fps, control, region, sources)
        }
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
            record_item(path, fps, control, window, None, sources)
        }
    }
}

fn record_monitor(
    path: PathBuf,
    fps: u32,
    control: Arc<RecordingControl>,
    monitor: Monitor,
    bounds: ScreenRect,
    region: ScreenRect,
    sources: Sources,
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
    record_item(path, fps, control, monitor, Some(geometry), sources)
}

fn record_item<T: TryInto<GraphicsCaptureItemType> + Send + 'static>(
    path: PathBuf,
    fps: u32,
    control: Arc<RecordingControl>,
    item: T,
    geometry: Option<FrameGeometry>,
    sources: Sources,
) -> Result<VideoCaptureResult, String> {
    let _com = ComApartment::initialize()?;
    let clock = QpcClock::new()?;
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
    let mut audio = VideoAudio::open(sources)?;
    let settings = Settings::new(
        item,
        // Keep the OS's capture indicators and default cursor behavior. Newer
        // optional properties fail outright on older Windows builds. Software
        // timestamp pacing already limits readback to the requested FPS; an
        // extra OS minimum interval can discard frames near the refresh edge.
        CursorCaptureSettings::Default,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        (
            path.clone(),
            fps,
            geometry,
            clock,
            control.clone(),
            audio.is_some(),
        ),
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
    let mut failure = None;
    let mut audio_interrupted = false;
    let started = Instant::now();
    while !control.stopped() && !capture.is_finished() {
        if !control.ready() && started.elapsed() >= Duration::from_secs(10) {
            failure =
                Some("Windows did not deliver the first recording frame within 10 seconds".into());
            request_stop(&control, true);
            break;
        }
        if let Some(audio) = &mut audio {
            match audio.drain() {
                Ok((mic, pc)) => control.observe_audio(mic, pc),
                Err(error) => {
                    tracing::warn!("Audio capture failed; finalizing the recording: {error}");
                    audio_interrupted = true;
                    audio.stop_sources();
                    request_stop(&control, true);
                    break;
                }
            }
        }
        let tick = (|| {
            let now = clock.now_hns()?;
            let mut handler = callback.lock();
            if let Some(origin) = handler.origin_hns {
                control.publish_elapsed(control.snapshot().active_duration(origin, now));
            }
            if let Some(audio) = &mut audio {
                audio.write_until(&mut handler, now, false)?;
            }
            Ok::<(), String>(())
        })();
        if let Err(error) = tick {
            failure = Some(error);
            request_stop(&control, true);
            break;
        }
        if last_disk_check.elapsed() >= Duration::from_secs(1) {
            last_disk_check = Instant::now();
            match free_space_bytes(&path) {
                Ok(available) if below_stop_reserve(available) => {
                    stopped_for_low_disk = true;
                    request_stop(&control, true);
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!("Disk-space monitoring failed during recording: {error}");
                    disk_check_failed = true;
                    request_stop(&control, true);
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(if audio.is_some() { 10 } else { 25 }));
    }

    // Capture the stop time before joining. Closing or stopping capture may
    // take a moment; do not record that extra time into the file.
    let stop_hns = control.stop_hns().map_or_else(|| clock.now_hns(), Ok);
    let stop_result = capture
        .stop()
        .map_err(|e| format!("Could not stop screen capture: {e}"));
    let finish_result = (|| {
        stop_result?;
        if let Some(error) = failure {
            return Err(error);
        }
        let stop_hns = stop_hns?;
        let mut handler = callback.lock();
        finalize_capture(
            &mut handler,
            audio.as_mut(),
            stop_hns,
            audio_interrupted,
            VideoAudio::drain,
        )
    })();
    match finish_result {
        Ok(mut result) => {
            result.stopped_for_low_disk = stopped_for_low_disk;
            result.disk_check_failed = disk_check_failed;
            Ok(result)
        }
        Err(error) => {
            // Drop the sink before unlinking the incomplete MP4.
            drop(callback.lock().writer.take());
            drop(callback);
            let _ = std::fs::remove_file(&path);
            Err(error)
        }
    }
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

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn failed_audio_drain_preserves_decodable_video() {
        let _com = ComApartment::initialize().unwrap();
        let path = std::env::temp_dir().join(format!(
            "stul-audio-recovery-{}-{}.mp4",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let result = (|| {
            let origin = 10_000_000;
            let control = Arc::new(RecordingControl::new(Arc::new(AtomicBool::new(false))));
            let mut writer = H264Writer::create_with_audio(&path, 64, 64, 60, true)?;
            let pixels = vec![128u8; 64 * 64 * 4];
            for frame in 0..6 {
                writer.write_bgra_at(&pixels, origin + frame * 166_667)?;
            }
            let mut handler = MonitorRecording {
                writer: Some(SerializedWriter(writer)),
                gpu: None,
                origin_hns: Some(origin),
                closed_hns: None,
                clock: QpcClock::new()?,
                control,
                with_audio: true,
                path: path.clone(),
                fps: 60,
                geometry: None,
                previous: None,
                capture_frames: 6,
                scratch: Vec::new(),
            };
            // No physical audio endpoint is opened by this test.
            let mut audio = VideoAudio {
                microphone: None,
                pc_sound: None,
                mic_pending: TimedSource::default(),
                pc_pending: TimedSource::default(),
                written_frames: 0,
                source_frames: 0,
                pcm: Vec::with_capacity(AUDIO_CHUNK),
            };
            audio.mic_pending.push(origin as u64, vec![0.2; 2_400]);
            let outcome = finalize_capture(
                &mut handler,
                Some(&mut audio),
                origin + 1_000_000,
                false,
                |_| Err("simulated device disconnect".into()),
            )?;
            assert!(outcome.audio_interrupted);
            assert_eq!(outcome.capture_frames, 6);
            let decoded = super::super::video::tests::read_decoded_frames(&path)?;
            assert_eq!(decoded.len(), 6);
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        result.unwrap();
    }
}
