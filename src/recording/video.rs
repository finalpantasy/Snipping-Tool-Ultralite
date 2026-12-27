//! Timestamped H.264 MP4 writer for Windows Media Foundation.
//!
//! Frames are tightly packed BGRA/RGB32. Source capture timestamps are preserved.
//! Variable frame durations keep desktop-idle gaps from speeding up playback.
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

const HNS_PER_SECOND: i64 = 10_000_000;
fn target_bitrate_bps(width: u32, height: u32, fps: u32) -> u32 {
    ((u64::from(width) * u64::from(height) * u64::from(fps) * 7) / 100).clamp(4_000_000, 60_000_000)
        as u32
}

struct Platform;
impl Platform {
    fn start() -> Result<Self, String> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }
            .map_err(|e| format!("Media Foundation is not available: {e}"))?;
        Ok(Self)
    }
}
impl Drop for Platform {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

fn packed_pair(a: u32, b: u32) -> u64 {
    (u64::from(a) << 32) | u64::from(b)
}

fn frame_period_hns(fps: u32) -> i64 {
    HNS_PER_SECOND / i64::from(fps)
}

/// Assign a frame to a slot on the original capture timeline. A small early
/// tolerance allows normal capture jitter (and integer timestamp rounding)
/// without accepting two frames in a slot or resetting the cadence after a
/// slightly early frame.
fn frame_slot(timestamp: i64, fps: u32) -> u128 {
    let tolerance = (frame_period_hns(fps) / 8).min(20_000);
    (timestamp.max(0) as u128 + tolerance as u128) * u128::from(fps) / HNS_PER_SECOND as u128
}

/// Writes a timestamped H.264 MP4. The last sample is held until the next
/// timestamp so its duration, including the final quiet interval, is correct.
pub struct H264Writer {
    writer: IMFSinkWriter,
    stream: u32,
    width: u32,
    height: u32,
    fps: u32,
    frames: u64,
    dropped_frames: u64,
    first_timestamp: Option<i64>,
    last_timestamp: Option<i64>,
    pending: Option<IMFSample>,
    _platform: Platform,
}

impl H264Writer {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err("Video dimensions must be positive even numbers".into());
        }
        if !(1..=120).contains(&fps) {
            return Err("Frame rate must be between 1 and 120 FPS".into());
        }
        let frame_bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Video frame is too large")?;
        if frame_bytes > i32::MAX as u32 {
            return Err("Video frame is too large".into());
        }

        let platform = Platform::start()?;
        let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
        let mut attributes = None;
        unsafe { MFCreateAttributes(&mut attributes, 2) }
            .map_err(|e| fail("Recording setup failed", e))?;
        let attributes = attributes.ok_or("Recording setup failed")?;
        unsafe {
            attributes
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(|e| fail("MP4 setup failed", e))?;
            attributes
                .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
                .map_err(|e| fail("Encoder setup failed", e))?;
            attributes
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(|e| fail("Hardware encoder setup failed", e))?;
        }
        let writer = unsafe {
            MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)
        }
        .map_err(|e| fail("Cannot create MP4 file", e))?;

        let output = unsafe { MFCreateMediaType() }.map_err(|e| fail("H.264 setup failed", e))?;
        unsafe {
            output
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| fail("H.264 setup failed", e))?;
            output
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| fail("H.264 setup failed", e))?;
            output
                .SetUINT32(&MF_MT_AVG_BITRATE, target_bitrate_bps(width, height, fps))
                .map_err(|e| fail("H.264 setup failed", e))?;
            output
                .SetUINT64(&MF_MT_FRAME_SIZE, packed_pair(width, height))
                .map_err(|e| fail("H.264 setup failed", e))?;
            output
                .SetUINT64(&MF_MT_FRAME_RATE, packed_pair(fps, 1))
                .map_err(|e| fail("H.264 setup failed", e))?;
            output
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed_pair(1, 1))
                .map_err(|e| fail("H.264 setup failed", e))?;
            output
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| fail("H.264 setup failed", e))?;
        }
        let stream = unsafe { writer.AddStream(&output) }
            .map_err(|e| fail("H.264 stream setup failed", e))?;

        let input =
            unsafe { MFCreateMediaType() }.map_err(|e| fail("Frame input setup failed", e))?;
        unsafe {
            input
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| fail("Frame input setup failed", e))?;
            input
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| fail("Frame input setup failed", e))?;
            input
                .SetUINT64(&MF_MT_FRAME_SIZE, packed_pair(width, height))
                .map_err(|e| fail("Frame input setup failed", e))?;
            input
                .SetUINT64(&MF_MT_FRAME_RATE, packed_pair(fps, 1))
                .map_err(|e| fail("Frame input setup failed", e))?;
            input
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed_pair(1, 1))
                .map_err(|e| fail("Frame input setup failed", e))?;
            input
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| fail("Frame input setup failed", e))?;
            input
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)
                .map_err(|e| fail("Frame input setup failed", e))?;
        }
        unsafe { writer.SetInputMediaType(stream, &input, None) }
            .map_err(|e| fail("No compatible H.264 encoder is available", e))?;
        unsafe { writer.BeginWriting() }.map_err(|e| fail("Cannot start MP4 recording", e))?;
        Ok(Self {
            writer,
            stream,
            width,
            height,
            fps,
            frames: 0,
            dropped_frames: 0,
            first_timestamp: None,
            last_timestamp: None,
            pending: None,
            _platform: platform,
        })
    }

    /// Submit one BGRA frame at its Windows Graphics Capture timestamp.
    pub fn write_bgra_at(&mut self, pixels: &[u8], capture_time_hns: i64) -> Result<(), String> {
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Invalid frame dimensions")?;
        if pixels.len() != expected {
            return Err(format!(
                "Expected {expected} frame bytes, got {}",
                pixels.len()
            ));
        }
        if capture_time_hns < 0 {
            return Err("Capture timestamp cannot be negative".into());
        }
        let origin = *self.first_timestamp.get_or_insert(capture_time_hns);
        let timestamp = capture_time_hns.saturating_sub(origin);
        if let Some(last) = self.last_timestamp {
            if timestamp <= last || frame_slot(timestamp, self.fps) <= frame_slot(last, self.fps) {
                self.dropped_frames += 1;
                return Ok(());
            }
            self.flush_pending(timestamp - last)?;
        }
        let buffer = unsafe { MFCreateMemoryBuffer(pixels.len() as u32) }
            .map_err(|e| format!("Cannot allocate video frame: {e}"))?;
        let mut ptr = std::ptr::null_mut();
        unsafe { buffer.Lock(&mut ptr, None, None) }
            .map_err(|e| format!("Cannot lock video frame: {e}"))?;
        // SAFETY: MF allocated a buffer at least pixels.len() bytes long.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), ptr, pixels.len()) };
        unsafe { buffer.Unlock() }.map_err(|e| format!("Cannot unlock video frame: {e}"))?;
        unsafe { buffer.SetCurrentLength(pixels.len() as u32) }
            .map_err(|e| format!("Cannot submit video frame: {e}"))?;
        let sample =
            unsafe { MFCreateSample() }.map_err(|e| format!("Cannot create video sample: {e}"))?;
        unsafe {
            sample
                .AddBuffer(&buffer)
                .map_err(|e| format!("Cannot attach video frame: {e}"))?;
            sample
                .SetSampleTime(timestamp)
                .map_err(|e| format!("Cannot timestamp video frame: {e}"))?;
        }
        self.pending = Some(sample);
        self.last_timestamp = Some(timestamp);
        self.frames += 1;
        Ok(())
    }

    /// Constant-cadence helper for deterministic synthetic writer tests.
    pub fn write_bgra(&mut self, pixels: &[u8]) -> Result<(), String> {
        self.write_bgra_at(pixels, self.time_of(self.frames))
    }

    fn flush_pending(&mut self, duration: i64) -> Result<(), String> {
        let Some(sample) = self.pending.take() else {
            return Ok(());
        };
        unsafe {
            sample
                .SetSampleDuration(duration.max(1))
                .map_err(|e| format!("Cannot set video frame duration: {e}"))?;
            self.writer
                .WriteSample(self.stream, &sample)
                .map_err(|e| format!("Video encode failed: {e}"))?;
        }
        Ok(())
    }

    fn time_of(&self, frame: u64) -> i64 {
        (u128::from(frame) * HNS_PER_SECOND as u128 / u128::from(self.fps)) as i64
    }
    pub fn frames_written(&self) -> u64 {
        self.frames
    }
    pub fn frames_dropped(&self) -> u64 {
        self.dropped_frames
    }
    pub fn duration_seconds(&self) -> f64 {
        self.last_timestamp
            .map(|last| (last + frame_period_hns(self.fps)) as f64 / HNS_PER_SECOND as f64)
            .unwrap_or(0.0)
    }
    pub fn finish_at(mut self, total_duration_hns: i64) -> Result<(), String> {
        let had_frames = self.frames > 0;
        if let Some(last) = self.last_timestamp {
            let duration = total_duration_hns
                .saturating_sub(last)
                .max(frame_period_hns(self.fps));
            self.flush_pending(duration)?;
        }
        unsafe { self.writer.Finalize() }.map_err(|e| format!("Failed to finalize MP4: {e}"))?;
        if !had_frames {
            return Err("No video frames were captured".into());
        }
        Ok(())
    }
    pub fn finish(self) -> Result<(), String> {
        let duration = self.time_of(self.frames);
        self.finish_at(duration)
    }
}

/// Read back a finalized MP4 through Media Foundation's source reader. This
/// verifies that the container opens, exposes an H.264 video stream and yields
/// the expected dimensions, nominal frame rate and encoded sample count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoMetadata {
    pub width: u32,
    pub height: u32,
    pub fps_numerator: u32,
    pub fps_denominator: u32,
    pub frames: u64,
}

pub fn inspect_mp4(path: &Path) -> Result<VideoMetadata, String> {
    let _platform = Platform::start()?;
    let fail = |error: windows::core::Error| format!("Cannot read MP4: {error}");
    let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None) }
        .map_err(fail)?;
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let current = unsafe { reader.GetCurrentMediaType(stream) }.map_err(fail)?;
    let subtype = unsafe { current.GetGUID(&MF_MT_SUBTYPE) }.map_err(fail)?;
    if subtype != MFVideoFormat_H264 {
        return Err("MP4 video stream is not H.264".into());
    }
    let size = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE) }.map_err(fail)?;
    let rate = unsafe { current.GetUINT64(&MF_MT_FRAME_RATE) }.map_err(fail)?;
    let mut metadata = VideoMetadata {
        width: (size >> 32) as u32,
        height: size as u32,
        fps_numerator: (rate >> 32) as u32,
        fps_denominator: rate as u32,
        frames: 0,
    };
    loop {
        let mut flags = 0u32;
        let mut sample = None;
        unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample)) }
            .map_err(fail)?;
        if sample.is_some() {
            metadata.frames += 1;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    if metadata.frames == 0 || metadata.width == 0 || metadata.height == 0 {
        return Err("MP4 contains no video samples".into());
    }
    Ok(metadata)
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    #[test]
    fn bitrate_is_bounded_and_scales_with_resolution_and_fps() {
        assert_eq!(target_bitrate_bps(640, 480, 30), 4_000_000);
        assert_eq!(target_bitrate_bps(1920, 1080, 60), 8_709_120);
        assert_eq!(target_bitrate_bps(7680, 4320, 120), 60_000_000);
    }

    #[test]
    fn cadence_uses_the_original_clock_instead_of_accumulating_jitter() {
        // 60 Hz capture timestamps may arrive a fraction of a millisecond
        // early. A last-frame delta limiter would reject these frames.
        let timestamps = [0, 165_000, 332_000, 499_000, 666_000, 832_000];
        let slots = timestamps.map(|time| frame_slot(time, 60));
        assert_eq!(slots, [0, 1, 2, 3, 4, 5]);
        assert_eq!(frame_slot(100_000, 60), 0);
        assert_eq!(frame_slot(200_000, 60), 1);
        assert_eq!(frame_slot(10_000_000, 60), 60);
        assert_eq!(frame_slot(10_000_000, 30), 30);
    }

    #[test]
    fn writer_drops_early_frames_and_keeps_capture_gaps() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path = std::env::temp_dir().join(format!("stul-video-vfr-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let result = (|| {
            let mut writer = H264Writer::create(&path, 64, 64, 60)?;
            let frame = vec![128u8; 64 * 64 * 4];
            writer.write_bgra_at(&frame, 1_000_000)?;
            writer.write_bgra_at(&frame, 1_100_000)?;
            writer.write_bgra_at(&frame, 1_166_666)?;
            writer.write_bgra_at(&frame, 1_666_666)?;
            assert_eq!(writer.frames_written(), 3);
            assert_eq!(writer.frames_dropped(), 1);
            writer.finish_at(2_000_000)?;
            let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            assert!(metadata.len() > 0);
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        unsafe { CoUninitialize() };
        result.unwrap();
    }
    #[test]
    fn accepts_jittered_60fps_frames_without_changing_their_timestamps() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path =
            std::env::temp_dir().join(format!("stul-video-jitter-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let result = (|| {
            let mut writer = H264Writer::create(&path, 64, 64, 60)?;
            let frame = vec![128u8; 64 * 64 * 4];
            for timestamp in [0, 165_000, 332_000, 499_000, 666_000, 832_000] {
                writer.write_bgra_at(&frame, 1_000_000 + timestamp)?;
            }
            // Repeated and out-of-order timestamps must never reach the encoder.
            writer.write_bgra_at(&frame, 1_832_000)?;
            writer.write_bgra_at(&frame, 1_666_000)?;
            assert_eq!(writer.frames_written(), 6);
            assert_eq!(writer.frames_dropped(), 2);
            writer.finish_at(1_000_000)?;
            let metadata = inspect_mp4(&path)?;
            assert_eq!(metadata.frames, 6);
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        unsafe { CoUninitialize() };
        result.unwrap();
    }

    #[test]
    fn writes_a_finalized_60fps_mp4() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path =
            std::env::temp_dir().join(format!("stul-video-writer-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let result = (|| {
            let mut writer = H264Writer::create(&path, 64, 64, 60)?;
            let mut frame = vec![0u8; 64 * 64 * 4];
            for n in 0..60u8 {
                for px in frame.as_chunks_mut::<4>().0 {
                    px.copy_from_slice(&[n, 80, 160, 255]);
                }
                writer.write_bgra(&frame)?;
            }
            assert_eq!(writer.frames_written(), 60);
            assert!((writer.duration_seconds() - 1.0).abs() < 0.0001);
            writer.finish()?;
            let metadata = inspect_mp4(&path)?;
            assert_eq!((metadata.width, metadata.height), (64, 64));
            assert_eq!((metadata.fps_numerator, metadata.fps_denominator), (60, 1));
            assert_eq!(metadata.frames, 60);

            let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            assert!(metadata.len() > 0);
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        unsafe { CoUninitialize() };
        result.unwrap();
    }
}
