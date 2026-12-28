//! Timestamped H.264 MP4 writer for Windows Media Foundation.
//!
//! Frames are tightly packed BGRA/RGB32. Source capture timestamps are preserved.
//! Variable frame durations keep desktop-idle gaps from speeding up playback.
use super::m4a::AudioStream;
use super::mix::SAMPLE_RATE;
use std::path::Path;
use windows::core::{Interface, HSTRING};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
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
/// without shifting the schedule after a slightly early frame.
fn frame_slot(timestamp: i64, fps: u32) -> u128 {
    let tolerance = (frame_period_hns(fps) / 8).min(20_000);
    (timestamp.max(0) as u128 + tolerance as u128) * u128::from(fps) / HNS_PER_SECOND as u128
}

/// Keep the frame budget on the capture clock. A short stall can leave one
/// unused slot for a fresh frame. Never retime a sample or bank idle time.
#[derive(Default)]
struct FramePacer {
    last_timestamp: Option<i64>,
    used_slot: u128,
}

impl FramePacer {
    /// Preflight is read-only: both the capture callback and writer check it.
    fn accepts(&self, timestamp: i64, fps: u32) -> bool {
        let Some(last) = self.last_timestamp else {
            return true;
        };
        // A late frame just before a boundary must not cause a tiny sample.
        timestamp.saturating_sub(last) >= frame_period_hns(fps) / 2
            && frame_slot(timestamp, fps) > self.used_slot
    }

    fn commit(&mut self, timestamp: i64, fps: u32) {
        let slot = frame_slot(timestamp, fps);
        // After four periods of silence, discard any unused budget. During
        // motion, spend at most one missed slot, always on new input.
        self.used_slot = match self.last_timestamp {
            Some(last) if timestamp.saturating_sub(last) < 4 * frame_period_hns(fps) => {
                (self.used_slot + 1).max(slot.saturating_sub(1))
            }
            _ => slot,
        };
        self.last_timestamp = Some(timestamp);
    }
}

fn set_nv12_color(ty: &IMFMediaType) -> Result<(), String> {
    let fail = |e: windows::core::Error| format!("NV12 color metadata setup failed: {e}");
    unsafe {
        ty.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
            .map_err(fail)?;
        ty.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            .map_err(fail)?;
        ty.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)
            .map_err(fail)?;
        ty.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
            .map_err(fail)?;
    }
    Ok(())
}

/// Check the actual sink-writer transform, not merely the requested encoder
/// preference. Some vendors omit this attribute, so absence means unknown.
fn hardware_encoder_reported(writer: &IMFSinkWriter, stream: u32) -> bool {
    let Ok(extended) = writer.cast::<IMFSinkWriterEx>() else {
        return false;
    };
    for index in 0..16 {
        let mut category = windows::core::GUID::zeroed();
        let mut transform = None;
        if unsafe {
            extended.GetTransformForStream(stream, index, Some(&mut category), &mut transform)
        }
        .is_err()
        {
            break;
        }
        if category != MFT_CATEGORY_VIDEO_ENCODER {
            continue;
        }
        if let Some(transform) = transform {
            if let Ok(attributes) = unsafe { transform.GetAttributes() } {
                if unsafe { attributes.GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute) }
                    .is_ok_and(|length| length > 0)
                {
                    return true;
                }
            }
        }
    }
    false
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
    pacer: FramePacer,
    pending: Option<IMFSample>,
    audio: Option<AudioStream>,
    device_manager: Option<IMFDXGIDeviceManager>,
    _platform: Platform,
}

impl H264Writer {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        Self::create_with_audio(path, width, height, fps, false)
    }

    /// Create an H.264 MP4, optionally with a mono 48 kHz AAC audio track.
    /// Video and PCM timestamps start at zero on the same sink writer.
    pub fn create_with_audio(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        with_audio: bool,
    ) -> Result<Self, String> {
        Self::create_inner(path, width, height, fps, with_audio, None)
    }

    pub(crate) fn create_gpu(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        with_audio: bool,
        device: &ID3D11Device,
    ) -> Result<Self, String> {
        Self::create_inner(path, width, height, fps, with_audio, Some(device))
    }

    fn create_inner(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        with_audio: bool,
        device: Option<&ID3D11Device>,
    ) -> Result<Self, String> {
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
        unsafe { MFCreateAttributes(&mut attributes, 3) }
            .map_err(|e| fail("Recording setup failed", e))?;
        let attributes = attributes.ok_or("Recording setup failed")?;
        unsafe {
            attributes
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(|e| fail("MP4 setup failed", e))?;
            // Leave sink-writer backpressure enabled so slow encoders cannot
            // accumulate an unlimited queue of full-size video surfaces.
            attributes
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(|e| fail("Hardware encoder setup failed", e))?;
        }
        let device_manager = if let Some(device) = device {
            let mut token = 0;
            let mut manager = None;
            unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager) }
                .map_err(|e| fail("DXGI manager setup failed", e))?;
            let manager = manager.ok_or("DXGI device manager is missing")?;
            unsafe {
                manager
                    .ResetDevice(device, token)
                    .map_err(|e| fail("DXGI device setup failed", e))?;
                attributes
                    .SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)
                    .map_err(|e| fail("DXGI sink setup failed", e))?;
            }
            Some(manager)
        } else {
            None
        };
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
        if device_manager.is_some() {
            set_nv12_color(&output)?;
        }
        let stream = unsafe { writer.AddStream(&output) }
            .map_err(|e| fail("H.264 stream setup failed", e))?;

        let input =
            unsafe { MFCreateMediaType() }.map_err(|e| fail("Frame input setup failed", e))?;
        unsafe {
            input
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| fail("Frame input setup failed", e))?;
            let subtype = if device_manager.is_some() {
                &MFVideoFormat_NV12
            } else {
                &MFVideoFormat_RGB32
            };
            input
                .SetGUID(&MF_MT_SUBTYPE, subtype)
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
            let stride = if device_manager.is_some() {
                width
            } else {
                width * 4
            };
            input
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, stride)
                .map_err(|e| fail("Frame input setup failed", e))?;
            if device_manager.is_some() {
                // Match the D3D11 video processor's BT.709 studio-range NV12.
                set_nv12_color(&input)?;
            }
        }
        unsafe { writer.SetInputMediaType(stream, &input, None) }
            .map_err(|e| fail("No compatible H.264 encoder is available", e))?;
        let audio = if with_audio {
            Some(AudioStream::add(&writer, SAMPLE_RATE, 1)?)
        } else {
            None
        };
        unsafe { writer.BeginWriting() }.map_err(|e| fail("Cannot start MP4 recording", e))?;
        tracing::info!(
            "Recording input: {}; hardware encoder reported: {}",
            if device_manager.is_some() {
                "D3D11 NV12 surface"
            } else {
                "CPU RGB32 buffer"
            },
            hardware_encoder_reported(&writer, stream)
        );
        Ok(Self {
            writer,
            stream,
            width,
            height,
            fps,
            frames: 0,
            dropped_frames: 0,
            first_timestamp: None,
            pacer: FramePacer::default(),
            pending: None,
            audio,
            device_manager,
            _platform: platform,
        })
    }

    /// Check cadence before mapping a capture texture. Skipped frames are
    /// counted here; the accepted frame is still committed by write_bgra_at.
    pub fn should_read_frame(&mut self, capture_time_hns: i64) -> Result<bool, String> {
        if capture_time_hns < 0 {
            return Err("Capture timestamp cannot be negative".into());
        }
        if let Some(origin) = self.first_timestamp {
            let timestamp = capture_time_hns.saturating_sub(origin);
            if !self.pacer.accepts(timestamp, self.fps) {
                self.dropped_frames += 1;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Submit one BGRA frame at its Windows Graphics Capture timestamp.
    pub fn write_bgra_at(&mut self, pixels: &[u8], capture_time_hns: i64) -> Result<(), String> {
        if self.device_manager.is_some() {
            return Err("This MP4 writer requires a D3D11 NV12 surface".into());
        }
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
        if !self.should_read_frame(capture_time_hns)? {
            return Ok(());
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
        self.write_buffer_at(&buffer, capture_time_hns)
    }

    pub(crate) fn write_surface_at(
        &mut self,
        surface: &ID3D11Texture2D,
        capture_time_hns: i64,
    ) -> Result<(), String> {
        if self.device_manager.is_none() {
            return Err("This MP4 writer requires a BGRA buffer".into());
        }
        if !self.should_read_frame(capture_time_hns)? {
            return Ok(());
        }
        let buffer = unsafe { MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, surface, 0, false) }
            .map_err(|e| format!("Cannot attach NV12 texture: {e}"))?;
        let length = unsafe { buffer.GetMaxLength() }
            .map_err(|e| format!("Cannot get NV12 texture size: {e}"))?;
        unsafe { buffer.SetCurrentLength(length) }
            .map_err(|e| format!("Cannot set NV12 sample size: {e}"))?;
        self.write_buffer_at(&buffer, capture_time_hns)
    }

    fn write_buffer_at(
        &mut self,
        buffer: &IMFMediaBuffer,
        capture_time_hns: i64,
    ) -> Result<(), String> {
        let origin = *self.first_timestamp.get_or_insert(capture_time_hns);
        let timestamp = capture_time_hns.saturating_sub(origin);
        if let Some(last) = self.pacer.last_timestamp {
            self.flush_pending(timestamp - last)?;
        }
        let sample =
            unsafe { MFCreateSample() }.map_err(|e| format!("Cannot create video sample: {e}"))?;
        unsafe {
            sample
                .AddBuffer(buffer)
                .map_err(|e| format!("Cannot attach video frame: {e}"))?;
            sample
                .SetSampleTime(timestamp)
                .map_err(|e| format!("Cannot timestamp video frame: {e}"))?;
        }
        self.pending = Some(sample);
        self.pacer.commit(timestamp, self.fps);
        self.frames += 1;
        Ok(())
    }

    /// Submit one held frame if capture has been static for at least one
    /// second. Keep audio interleaving bounded without polling the GPU or
    /// storing a second full-size frame throughout normal moving capture.
    pub fn repeat_static_if_needed(&mut self, capture_time_hns: i64) -> Result<(), String> {
        let (Some(origin), Some(last), Some(pending)) = (
            self.first_timestamp,
            self.pacer.last_timestamp,
            self.pending.as_ref(),
        ) else {
            return Ok(());
        };
        if capture_time_hns.saturating_sub(origin).saturating_sub(last) < HNS_PER_SECOND {
            return Ok(());
        }
        if self.device_manager.is_some() {
            // The surface is immutable and stays alive through both sample
            // references. No GPU readback just to repeat a held frame.
            let buffer = unsafe { pending.GetBufferByIndex(0) }
                .map_err(|e| format!("Cannot retain held NV12 surface: {e}"))?;
            return self.write_buffer_at(&buffer, capture_time_hns);
        }
        let buffer = unsafe { pending.ConvertToContiguousBuffer() }
            .map_err(|e| format!("Cannot read held video frame: {e}"))?;
        let expected = (self.width as usize) * (self.height as usize) * 4;
        let length = unsafe { buffer.GetCurrentLength() }
            .map_err(|e| format!("Cannot read held video frame length: {e}"))?
            as usize;
        if length != expected {
            return Err("Held video frame has an invalid size".into());
        }
        let mut ptr = std::ptr::null_mut();
        unsafe { buffer.Lock(&mut ptr, None, None) }
            .map_err(|e| format!("Cannot lock held video frame: {e}"))?;
        // SAFETY: length was verified against the original full frame size.
        let pixels = unsafe { std::slice::from_raw_parts(ptr, length) }.to_vec();
        unsafe { buffer.Unlock() }.map_err(|e| format!("Cannot unlock held video frame: {e}"))?;
        // The old sample is no longer locked when the writer flushes it.
        self.write_bgra_at(&pixels, capture_time_hns)
    }

    /// Append mono 48 kHz PCM to the MP4's audio track. The sample count
    /// determines the audio timestamps; the caller supplies silence for gaps.
    pub fn write_audio(&mut self, pcm: &[i16]) -> Result<(), String> {
        let audio = self.audio.as_mut().ok_or("This MP4 has no audio track")?;
        audio.write(&self.writer, pcm)
    }

    pub fn audio_seconds_written(&self) -> Option<f64> {
        self.audio.as_ref().map(AudioStream::seconds_written)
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
        self.pacer
            .last_timestamp
            .map(|last| (last + frame_period_hns(self.fps)) as f64 / HNS_PER_SECOND as f64)
            .unwrap_or(0.0)
    }
    pub fn final_duration_hns(&self, requested_hns: i64) -> i64 {
        self.pacer.last_timestamp.map_or(0, |last| {
            requested_hns.max(last.saturating_add(frame_period_hns(self.fps)))
        })
    }

    pub fn finish_at(mut self, total_duration_hns: i64) -> Result<(), String> {
        let had_frames = self.frames > 0;
        if let Some(last) = self.pacer.last_timestamp {
            let duration = self
                .final_duration_hns(total_duration_hns)
                .saturating_sub(last);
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
pub(crate) mod tests {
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
    fn short_stalls_recover_on_real_frames_at_high_refresh_rates() {
        for hz in [120, 144, 165, 240] {
            let mut pacer = FramePacer::default();
            let mut count = 0;
            let mut old_count = 0;
            let mut old_slot = None;
            for index in 0..10 * hz {
                // A brief compositor gap every half second, then fresh frames.
                let phase = index % (hz / 2);
                if (3..3 + (hz + 54) / 55).contains(&phase) {
                    continue;
                }
                let time = index * HNS_PER_SECOND / hz;
                let slot = frame_slot(time, 60);
                if old_slot != Some(slot) {
                    old_slot = Some(slot);
                    old_count += 1;
                }
                if pacer.accepts(time, 60) {
                    assert!(pacer.accepts(time, 60));
                    if let Some(last) = pacer.last_timestamp {
                        assert!(time - last >= frame_period_hns(60) / 2);
                    }
                    pacer.commit(time, 60);
                    count += 1;
                    assert!(count <= slot + 1);
                    assert!(!pacer.accepts(time, 60));
                    assert!(!pacer.accepts(time - 1, 60));
                }
            }
            assert!(count > old_count, "{hz} Hz: {count} vs {old_count}");
            assert_eq!(count, 600, "{hz} Hz");
        }
    }

    #[test]
    fn idle_gaps_expire_credit_and_regular_input_stays_capped() {
        for fps in [30, 60] {
            let mut pacer = FramePacer::default();
            let period = frame_period_hns(fps);
            pacer.commit(0, fps);
            pacer.commit(10 * HNS_PER_SECOND, fps);
            assert!(!pacer.accepts(10 * HNS_PER_SECOND + period / 2, fps));
            assert!(pacer.accepts(10 * HNS_PER_SECOND + period, fps));

            for hz in [30, 60, 75, 120, 144, 165, 240] {
                let mut pacer = FramePacer::default();
                let mut count = 0;
                for index in 0..10 * hz {
                    let time = index * HNS_PER_SECOND / hz;
                    if pacer.accepts(time, fps) {
                        pacer.commit(time, fps);
                        count += 1;
                    }
                }
                assert_eq!(count, 10 * hz.min(i64::from(fps)));
            }
        }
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
            // Rejected capture frames can skip pixel readback altogether.
            assert!(!writer.should_read_frame(1_100_000)?);
            assert!(writer.should_read_frame(1_166_666)?);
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

    /// Decode NV12 frames and return presentation timestamps, sample
    /// durations, and luma. The fixtures are flat, so one pixel is sufficient.
    pub(crate) fn read_decoded_frames(path: &Path) -> Result<Vec<(i64, i64, u8)>, String> {
        let _platform = Platform::start()?;
        let fail = |e: windows::core::Error| format!("Cannot decode MP4: {e}");
        let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None) }
            .map_err(fail)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let ty = unsafe { MFCreateMediaType() }.map_err(fail)?;
        unsafe {
            ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(fail)?;
            ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .map_err(fail)?;
            reader
                .SetCurrentMediaType(stream, None, &ty)
                .map_err(fail)?;
        }
        let mut frames = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            unsafe {
                reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
            }
            .map_err(fail)?;
            if let Some(sample) = sample {
                let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(fail)?;
                let mut ptr = std::ptr::null_mut();
                let mut length = 0u32;
                unsafe { buffer.Lock(&mut ptr, None, Some(&mut length)) }.map_err(fail)?;
                let luma = if length > 0 && !ptr.is_null() {
                    // SAFETY: the locked NV12 buffer contains at least one byte.
                    Some(unsafe { *ptr })
                } else {
                    None
                };
                unsafe { buffer.Unlock() }.map_err(fail)?;
                let duration = unsafe { sample.GetSampleDuration() }.map_err(fail)?;
                frames.push((
                    timestamp,
                    duration,
                    luma.ok_or("Decoded video frame is empty")?,
                ));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        Ok(frames)
    }

    #[test]
    fn muxed_mp4_decodes_video_and_aac_with_aligned_synthetic_signal() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path =
            std::env::temp_dir().join(format!("stul-video-audio-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let result = (|| {
            let mut writer = H264Writer::create_with_audio(&path, 64, 64, 60, true)?;
            let mut frame = vec![0u8; 64 * 64 * 4];
            let mut pcm = [0i16; 800]; // 48 kHz / 60 FPS
            for n in 0..60 {
                // Start a 100 ms visual flash and test tone together at 0.5 s.
                let signal = (30..36).contains(&n);
                let shade = if signal { 255 } else { 0 };
                for px in frame.as_chunks_mut::<4>().0 {
                    px.copy_from_slice(&[shade, shade, shade, 255]);
                }
                for (i, sample) in pcm.iter_mut().enumerate() {
                    *sample = if signal {
                        if i % 48 < 24 {
                            12_000
                        } else {
                            -12_000
                        }
                    } else {
                        0
                    };
                }
                writer.write_bgra(&frame)?;
                writer.write_audio(&pcm)?;
            }
            assert_eq!(writer.audio_seconds_written(), Some(1.0));
            writer.finish()?;

            let video = read_decoded_frames(&path)?;
            assert_eq!(video.len(), 60);
            let flash_time = video
                .iter()
                .find(|(_, _, luma)| *luma > 180)
                .ok_or("Decoded flash is missing")?
                .0 as f64
                / HNS_PER_SECOND as f64;
            assert!((flash_time - 0.5).abs() < 0.05);
            let (rate, channels, samples) = super::super::m4a::decode_pcm(&path)?;
            assert_eq!((rate, channels), (SAMPLE_RATE, 1));
            let seconds = samples.len() as f64 / f64::from(rate);
            assert!((seconds - 1.0).abs() < 0.1, "decoded audio: {seconds}s");
            let pulse = samples
                .iter()
                .position(|sample| sample.unsigned_abs() > 3000)
                .ok_or("Decoded audio pulse is missing")?;
            let pulse_time = pulse as f64 / f64::from(rate);
            assert!(
                (pulse_time - flash_time).abs() < 0.05,
                "synthetic A/V offset: {} ms",
                (pulse_time - flash_time) * 1000.0
            );
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        unsafe { CoUninitialize() };
        result.unwrap();
    }

    #[test]
    fn held_static_frame_keeps_audio_interleaved_without_new_capture() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path =
            std::env::temp_dir().join(format!("stul-video-static-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let result = (|| {
            let mut writer = H264Writer::create_with_audio(&path, 64, 64, 60, true)?;
            let frame = vec![128u8; 64 * 64 * 4];
            let origin = 50_000_000;
            writer.write_bgra_at(&frame, origin)?;
            writer.repeat_static_if_needed(origin + 5_000_000)?;
            assert_eq!(writer.frames_written(), 1);
            writer.write_audio(&vec![0i16; 24_000])?;
            writer.repeat_static_if_needed(origin + 10_000_000)?;
            assert_eq!(writer.frames_written(), 2);
            writer.write_audio(&vec![0i16; 48_000])?;
            assert_eq!(writer.final_duration_hns(15_000_000), 15_000_000);
            writer.finish_at(15_000_000)?;
            let video = read_decoded_frames(&path)?;
            // The writer submitted two frames. Some Media Foundation encoders
            // expand long-duration inputs to nominal 60 fps (90 decoded
            // frames here); others preserve variable-duration samples.
            // Verify the displayed content and absolute presentation duration
            // instead of requiring a particular encoder's expansion policy.
            assert!((2..=91).contains(&video.len()));
            assert!(video.windows(2).all(|pair| pair[0].0 < pair[1].0));
            assert!(video
                .iter()
                .all(|(_, duration, luma)| *duration > 0 && *luma > 50 && *luma < 200));
            let (last_time, last_duration, _) = *video.last().ok_or("Decoded video is empty")?;
            let end = last_time.saturating_add(last_duration);
            assert!(
                (end - 15_000_000).abs() <= frame_period_hns(60) * 2,
                "static video presentation duration: {end} hns"
            );
            let (rate, channels, audio) = super::super::m4a::decode_pcm(&path)?;
            assert_eq!((rate, channels), (SAMPLE_RATE, 1));
            assert!((audio.len() as f64 / f64::from(rate) - 1.5).abs() < 0.1);
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_file(&path);
        unsafe { CoUninitialize() };
        result.unwrap();
    }

    /// Full-HD synthetic playback test: never reads a desktop, camera or
    /// microphone. Timing is reported, not asserted on shared CI hardware.
    #[test]
    fn decodes_two_seconds_of_1080p60_motion() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
        let path =
            std::env::temp_dir().join(format!("stul-video-1080p60-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let result = (|| {
            let started = std::time::Instant::now();
            let mut writer = H264Writer::create(&path, 1920, 1080, 60)?;
            let mut frame = vec![0u8; 1920 * 1080 * 4];
            for n in 0..120 {
                let level = if n % 30 < 15 { 32 } else { 224 };
                frame.fill(level);
                writer.write_bgra(&frame)?;
            }
            assert_eq!(writer.frames_written(), 120);
            assert_eq!(writer.frames_dropped(), 0);
            writer.finish()?;
            let elapsed = started.elapsed().as_secs_f64();
            eprintln!("Synthetic 1080p60 encode: 120 frames in {elapsed:.2}s");
            let metadata = inspect_mp4(&path)?;
            assert_eq!((metadata.width, metadata.height), (1920, 1080));
            assert_eq!((metadata.fps_numerator, metadata.fps_denominator), (60, 1));
            assert_eq!(metadata.frames, 120);
            let decoded = read_decoded_frames(&path)?;
            assert_eq!(decoded.len(), 120);
            assert!(decoded.windows(2).all(|pair| pair[0].0 < pair[1].0));
            assert!(decoded[0].2 < 80);
            assert!(decoded[20].2 > 180);
            let (last, duration, _) = decoded[119];
            assert!((last + duration - 2 * HNS_PER_SECOND).abs() <= frame_period_hns(60));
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
            assert_eq!(writer.audio_seconds_written(), None);
            assert!(writer.write_audio(&[0]).is_err());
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
