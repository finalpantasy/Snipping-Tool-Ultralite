//! Shared-mode WASAPI capture of the default microphone or, in loopback, of
//! what the PC is playing. Windows converts either to 48 kHz float stereo.
use super::mix::SAMPLE_RATE;
use std::collections::VecDeque;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const CHANNELS: u16 = 2;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// Buffer Windows keeps for us between polls.
const BUFFER_HNS: i64 = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Microphone,
    PcSound,
}

pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

impl Capture {
    /// Opens and starts the default device. COM must be initialized on the
    /// calling thread, which must also be the one that drains it.
    pub fn open(endpoint: Endpoint) -> Result<Self, String> {
        let missing = || match endpoint {
            Endpoint::Microphone => crate::i18n::tr("No microphone found").to_string(),
            Endpoint::PcSound => {
                crate::i18n::tr("No speakers or headphones found for PC sound").to_string()
            }
        };
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| format!("Audio is not available: {e}"))?;
        let flow = match endpoint {
            Endpoint::Microphone => eCapture,
            Endpoint::PcSound => eRender,
        };
        let device =
            unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(|_| missing())?;
        let client: IAudioClient =
            unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|_| missing())?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * 4 * CHANNELS as u32,
            nBlockAlign: 4 * CHANNELS,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if endpoint == Endpoint::PcSound {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                BUFFER_HNS,
                0,
                &format,
                None,
            )
        }
        .map_err(|e| format!("{}: {e}", missing()))?;
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(|e| format!("Audio capture failed: {e}"))?;
        unsafe { client.Start() }.map_err(|e| format!("Audio capture failed: {e}"))?;
        Ok(Self { client, capture })
    }

    /// Move every waiting packet into `out` as mono. Returns the peak level
    /// of what arrived.
    pub fn drain(&self, out: &mut VecDeque<f32>) -> Result<f32, String> {
        let mut peak = 0.0f32;
        let fail = |e: windows::core::Error| format!("Audio capture stopped: {e}");
        loop {
            let waiting = unsafe { self.capture.GetNextPacketSize() }.map_err(fail)?;
            if waiting == 0 {
                return Ok(peak);
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
            }
            .map_err(fail)?;
            let start = out.len();
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                out.extend(std::iter::repeat_n(0.0, frames as usize));
            } else {
                // SAFETY: GetBuffer returned `frames` frames of the float
                // stereo format negotiated in `open`.
                let samples = unsafe {
                    std::slice::from_raw_parts(
                        data.cast::<f32>(),
                        frames as usize * CHANNELS as usize,
                    )
                };
                super::mix::downmix_into(samples, CHANNELS as usize, out);
            }
            unsafe { self.capture.ReleaseBuffer(frames) }.map_err(fail)?;
            let (a, b) = out.as_slices();
            let arrived = if start < a.len() {
                super::mix::peak(&a[start..]).max(super::mix::peak(b))
            } else {
                super::mix::peak(&b[start - a.len()..])
            };
            peak = peak.max(arrived);
        }
    }
    /// Drain packets with their source QPC position (already in 100-ns units).
    /// Never invent a timestamp when a driver explicitly marks it invalid.
    pub fn drain_timed(&self, out: &mut super::mix::TimedSource) -> Result<f32, String> {
        let mut peak = 0.0f32;
        let fail = |e: windows::core::Error| format!("Audio capture stopped: {e}");
        loop {
            let waiting = unsafe { self.capture.GetNextPacketSize() }.map_err(fail)?;
            if waiting == 0 {
                return Ok(peak);
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            let mut qpc_hns = 0u64;
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc_hns))
            }
            .map_err(fail)?;
            let invalid_time = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
            let samples = if invalid_time {
                Vec::new()
            } else if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                vec![0.0; frames as usize]
            } else {
                // SAFETY: GetBuffer returned the negotiated interleaved float format.
                let samples = unsafe {
                    std::slice::from_raw_parts(
                        data.cast::<f32>(),
                        frames as usize * CHANNELS as usize,
                    )
                };
                samples
                    .chunks_exact(CHANNELS as usize)
                    .map(|frame| frame.iter().sum::<f32>() / f32::from(CHANNELS))
                    .collect()
            };
            unsafe { self.capture.ReleaseBuffer(frames) }.map_err(fail)?;
            if invalid_time {
                return Err("Audio device returned an invalid capture timestamp".into());
            }
            peak = peak.max(super::mix::peak(&samples));
            out.push(qpc_hns, samples);
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}
