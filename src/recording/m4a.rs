//! AAC in an MPEG-4 file through Media Foundation's sink writer. Windows
//! ships the encoder, so voice notes add no codec to the executable.
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

/// Windows' AAC encoder accepts 96, 128, 160 or 192 kbit/s. 96 is plenty for
/// speech: about 0.72 MB a minute.
const AAC_BYTES_PER_SECOND: u32 = 12_000;
const HNS_PER_SECOND: i64 = 10_000_000;

/// Media Foundation started for this thread's lifetime of a writer.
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

/// Writes 16-bit PCM as AAC to an .m4a file. COM must be initialized on the
/// calling thread.
pub struct AacWriter {
    writer: IMFSinkWriter,
    audio: AudioStream,
    // Declared last: shut Media Foundation down after the writer is released.
    _platform: Platform,
}

fn audio_type(
    subtype: &windows::core::GUID,
    rate: u32,
    channels: u32,
) -> windows::core::Result<IMFMediaType> {
    let media = unsafe { MFCreateMediaType() }?;
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
    }
    Ok(media)
}

impl AacWriter {
    pub fn create(path: &std::path::Path, sample_rate: u32, channels: u32) -> Result<Self, String> {
        let platform = Platform::start()?;
        let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
        let mut attributes = None;
        unsafe { MFCreateAttributes(&mut attributes, 2) }
            .map_err(|e| fail("Recording setup failed", e))?;
        let attributes = attributes.ok_or("Recording setup failed")?;
        unsafe {
            attributes
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(|e| fail("Recording setup failed", e))?;
            // Encoding is cheap; do not let the writer drop audio to keep up.
            attributes
                .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
                .map_err(|e| fail("Recording setup failed", e))?;
        }
        let writer = unsafe {
            MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)
        }
        .map_err(|e| fail("Cannot create the recording file", e))?;
        let audio = AudioStream::add(&writer, sample_rate, channels)?;
        unsafe { writer.BeginWriting() }.map_err(|e| fail("Cannot start recording", e))?;
        Ok(Self {
            writer,
            audio,
            _platform: platform,
        })
    }

    /// Interleaved 16-bit samples; any whole number of frames.
    pub fn write(&mut self, samples: &[i16]) -> Result<(), String> {
        self.audio.write(&self.writer, samples)
    }

    pub fn seconds_written(&self) -> f64 {
        self.audio.seconds_written()
    }

    /// Flush the encoder and write the file's index. Without this the file
    /// does not play.
    pub fn finish(self) -> Result<(), String> {
        unsafe { self.writer.Finalize() }
            .map_err(|e| format!("Failed to finish the recording: {e}"))
    }
}

/// An AAC stream attached to an existing Media Foundation sink writer.
/// Both audio-only notes and H.264 + AAC MP4s use this same PCM clock and
/// encoder setup. Add the stream before BeginWriting, then write PCM on the
/// same initialized COM apartment as the owning sink writer.
pub(super) struct AudioStream {
    stream: u32,
    sample_rate: u32,
    channels: u32,
    written_frames: u64,
}

impl AudioStream {
    pub(super) fn add(
        writer: &IMFSinkWriter,
        sample_rate: u32,
        channels: u32,
    ) -> Result<Self, String> {
        if sample_rate == 0 || !(1..=2).contains(&channels) {
            return Err("Invalid recording audio format".into());
        }
        let pcm_bytes_per_second = sample_rate
            .checked_mul(2 * channels)
            .ok_or("Invalid recording audio sample rate")?;
        let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
        let output = audio_type(&MFAudioFormat_AAC, sample_rate, channels)
            .and_then(|t| unsafe {
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_BYTES_PER_SECOND)?;
                Ok(t)
            })
            .map_err(|e| fail("AAC setup failed", e))?;
        let stream =
            unsafe { writer.AddStream(&output) }.map_err(|e| fail("AAC setup failed", e))?;
        let input = audio_type(&MFAudioFormat_PCM, sample_rate, channels)
            .and_then(|t| unsafe {
                t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2 * channels)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, pcm_bytes_per_second)?;
                Ok(t)
            })
            .map_err(|e| fail("PCM setup failed", e))?;
        unsafe { writer.SetInputMediaType(stream, &input, None) }
            .map_err(|e| fail("This PC has no AAC encoder", e))?;
        Ok(Self {
            stream,
            sample_rate,
            channels,
            written_frames: 0,
        })
    }

    pub(super) fn write(&mut self, writer: &IMFSinkWriter, samples: &[i16]) -> Result<(), String> {
        if samples.is_empty() {
            return Ok(());
        }
        if samples.len() % self.channels as usize != 0 {
            return Err("PCM buffer contains an incomplete audio frame".into());
        }
        let frames = (samples.len() / self.channels as usize) as u64;
        let bytes = u32::try_from(std::mem::size_of_val(samples))
            .map_err(|_| "PCM buffer is too large")?;
        let next_frames = self
            .written_frames
            .checked_add(frames)
            .ok_or("Audio sample clock overflow")?;
        let result = (|| -> windows::core::Result<()> {
            let buffer = unsafe { MFCreateMemoryBuffer(bytes) }?;
            let mut ptr = std::ptr::null_mut();
            unsafe { buffer.Lock(&mut ptr, None, None) }?;
            // SAFETY: the buffer holds at least bytes readable/writable bytes while locked.
            unsafe {
                std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), ptr, bytes as usize)
            };
            unsafe { buffer.Unlock() }?;
            unsafe { buffer.SetCurrentLength(bytes) }?;
            let sample = unsafe { MFCreateSample() }?;
            unsafe {
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(self.time_of(self.written_frames))?;
                sample.SetSampleDuration(
                    self.time_of(next_frames) - self.time_of(self.written_frames),
                )?;
                writer.WriteSample(self.stream, &sample)
            }
        })();
        result.map_err(|e| format!("Failed to write audio: {e}"))?;
        self.written_frames = next_frames;
        Ok(())
    }

    fn time_of(&self, frames: u64) -> i64 {
        (frames as i128 * HNS_PER_SECOND as i128 / self.sample_rate as i128) as i64
    }

    pub(super) fn seconds_written(&self) -> f64 {
        self.written_frames as f64 / self.sample_rate as f64
    }
}

/// Decode a file to mono or stereo 16-bit PCM at its own rate. Used by tests
/// and by trimming; returns (sample rate, channels, samples).
pub fn decode_pcm(path: &std::path::Path) -> Result<(u32, u32, Vec<i16>), String> {
    let _platform = Platform::start()?;
    let fail = |e: windows::core::Error| format!("Cannot read the recording: {e}");
    let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None) }
        .map_err(fail)?;
    const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let pcm = unsafe { MFCreateMediaType() }.map_err(fail)?;
    unsafe {
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(fail)?;
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
            .map_err(fail)?;
        pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(fail)?;
        reader
            .SetCurrentMediaType(FIRST_AUDIO, None, &pcm)
            .map_err(fail)?;
    }
    let current = unsafe { reader.GetCurrentMediaType(FIRST_AUDIO) }.map_err(fail)?;
    let rate = unsafe { current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) }.map_err(fail)?;
    let channels = unsafe { current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) }.map_err(fail)?;
    let mut samples = Vec::new();
    loop {
        let mut flags = 0u32;
        let mut sample = None;
        unsafe {
            reader.ReadSample(
                FIRST_AUDIO,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
        }
        .map_err(fail)?;
        if let Some(sample) = sample {
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(fail)?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            unsafe { buffer.Lock(&mut ptr, None, Some(&mut len)) }.map_err(fail)?;
            // SAFETY: Lock returned `len` readable bytes of 16-bit PCM.
            let data = unsafe { std::slice::from_raw_parts(ptr.cast::<i16>(), len as usize / 2) };
            samples.extend_from_slice(data);
            unsafe { buffer.Unlock() }.map_err(fail)?;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    Ok((rate, channels, samples))
}
