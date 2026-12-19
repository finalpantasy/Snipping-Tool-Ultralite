//! Voice notes: the microphone, PC sound or both, mixed to mono AAC.
use super::mix::{self, Source, SAMPLE_RATE};
use super::wasapi::{Capture, Endpoint};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(10);
/// How far a source may run ahead of the wall clock before its oldest
/// samples are dropped (100 ms).
const MAX_AHEAD: usize = SAMPLE_RATE as usize / 10;
/// Shortest note worth keeping; a double press of the hotkey makes nothing.
pub const MIN_SECONDS: f64 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sources {
    pub microphone: bool,
    pub pc_sound: bool,
}

/// Live numbers for the recording bar.
#[derive(Default)]
pub struct Meters {
    microphone: AtomicU32,
    pc_sound: AtomicU32,
    frames: AtomicU64,
    paused: AtomicBool,
}

impl Meters {
    pub fn microphone(&self) -> f32 {
        f32::from_bits(self.microphone.load(Ordering::Relaxed))
    }
    pub fn pc_sound(&self) -> f32 {
        f32::from_bits(self.pc_sound.load(Ordering::Relaxed))
    }
    pub fn seconds(&self) -> f64 {
        self.frames.load(Ordering::Relaxed) as f64 / SAMPLE_RATE as f64
    }
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

/// A finished voice note.
#[derive(Clone, Debug)]
pub struct Note {
    pub path: PathBuf,
    pub seconds: f64,
    pub bytes: u64,
    /// A requested source that could not be opened, such as a missing
    /// microphone while PC sound still recorded.
    pub warning: Option<String>,
}

pub struct VoiceRecorder {
    stop: Arc<AtomicBool>,
    meters: Arc<Meters>,
    thread: Option<std::thread::JoinHandle<Result<Note, String>>>,
}

impl VoiceRecorder {
    /// Starts recording into `path` and returns once the devices are open,
    /// so an error (no microphone) is reported before anything is shown.
    pub fn start(sources: Sources, path: PathBuf) -> Result<Self, String> {
        if !sources.microphone && !sources.pc_sound {
            return Err(crate::i18n::tr(
                "Turn on the microphone or PC sound to record a voice note",
            )
            .into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let meters = Arc::new(Meters::default());
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let thread = {
            let stop = stop.clone();
            let meters = meters.clone();
            std::thread::Builder::new()
                .name("voice-note".into())
                .spawn(move || record(sources, &path, &stop, &meters, ready_tx))
                .map_err(|e| format!("Cannot start recording: {e}"))?
        };
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                meters,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("The audio device did not respond".into())
            }
        }
    }

    pub fn meters(&self) -> Arc<Meters> {
        self.meters.clone()
    }

    pub fn set_paused(&self, paused: bool) {
        self.meters.paused.store(paused, Ordering::Relaxed);
    }

    /// Stops, finishes the file and returns it. A note shorter than
    /// `MIN_SECONDS` is deleted and reported as an error.
    pub fn stop(mut self) -> Result<Note, String> {
        self.stop.store(true, Ordering::Relaxed);
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(result)) => result,
            _ => Err("Recording stopped unexpectedly".into()),
        }
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct ComThread;
impl ComThread {
    fn init() -> Result<Self, String> {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| format!("Audio is not available: {e}"))?;
        Ok(Self)
    }
}
impl Drop for ComThread {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

fn record(
    sources: Sources,
    path: &Path,
    stop: &AtomicBool,
    meters: &Meters,
    ready: std::sync::mpsc::SyncSender<Result<(), String>>,
) -> Result<Note, String> {
    let setup = (|| {
        let com = ComThread::init()?;
        let mut warning = None;
        let mut open = |wanted: bool, endpoint| -> Option<Capture> {
            if !wanted {
                return None;
            }
            Capture::open(endpoint).map_err(|e| warning = Some(e)).ok()
        };
        let mic = open(sources.microphone, Endpoint::Microphone);
        let pc = open(sources.pc_sound, Endpoint::PcSound);
        if mic.is_none() && pc.is_none() {
            return Err(warning.unwrap_or_else(|| "No audio source".into()));
        }
        let writer = super::m4a::AacWriter::create(path, SAMPLE_RATE, 1)?;
        Ok((com, mic, pc, writer, warning))
    })();
    let (_com, mic, pc, mut writer, warning) = match setup {
        Ok(parts) => {
            let _ = ready.send(Ok(()));
            parts
        }
        Err(e) => {
            let _ = std::fs::remove_file(path);
            let _ = ready.send(Err(e.clone()));
            return Err(e);
        }
    };

    let mut mic_source = Source::default();
    let mut pc_source = Source::default();
    let mut pcm = Vec::with_capacity(SAMPLE_RATE as usize / 10);
    let mut clock = Instant::now();
    let mut clock_frames = 0u64;
    let mut failure = None;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(POLL);
        let mut drain = |capture: &Option<Capture>, source: &mut Source, meter: &AtomicU32| {
            if let Some(capture) = capture {
                match capture.drain(&mut source.pending) {
                    Ok(peak) => meter.store(peak.to_bits(), Ordering::Relaxed),
                    Err(e) => failure = Some(e),
                }
            }
        };
        drain(&mic, &mut mic_source, &meters.microphone);
        drain(&pc, &mut pc_source, &meters.pc_sound);
        if failure.is_some() {
            break;
        }
        if meters.paused() {
            // Paused time is not recorded: drop what arrived and restart the clock.
            mic_source.pending.clear();
            pc_source.pending.clear();
            clock = Instant::now();
            clock_frames = 0;
            continue;
        }
        let due = (clock.elapsed().as_secs_f64() * SAMPLE_RATE as f64) as u64;
        let frames = due.saturating_sub(clock_frames) as usize;
        if frames == 0 {
            continue;
        }
        clock_frames += frames as u64;
        mic_source.bound(frames, MAX_AHEAD);
        pc_source.bound(frames, MAX_AHEAD);
        pcm.clear();
        mix::mix_frames(&mut [&mut mic_source, &mut pc_source], frames, &mut pcm);
        if let Err(e) = writer.write(&pcm) {
            failure = Some(e);
            break;
        }
        meters.frames.fetch_add(frames as u64, Ordering::Relaxed);
    }
    drop(mic);
    drop(pc);
    let seconds = writer.seconds_written();
    let finished = writer.finish();
    if let Some(e) = failure.or(finished.err()) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    if seconds < MIN_SECONDS {
        let _ = std::fs::remove_file(path);
        return Err(crate::i18n::tr("Voice note too short").into());
    }
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    Ok(Note {
        path: path.to_path_buf(),
        seconds,
        bytes,
        warning,
    })
}
