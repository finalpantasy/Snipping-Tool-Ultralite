//! Platform-free audio helpers for voice notes: downmixing, mixing two
//! sources on one clock, level meters and file names.
use std::collections::VecDeque;

/// Voice notes are mono 48 kHz, the rate Windows' AAC encoder and most chat
/// apps expect.
pub const SAMPLE_RATE: u32 = 48_000;

/// Average of the channels of interleaved float frames, appended to `out`.
pub fn downmix_into(interleaved: &[f32], channels: usize, out: &mut VecDeque<f32>) {
    let channels = channels.max(1);
    let scale = 1.0 / channels as f32;
    for frame in interleaved.chunks_exact(channels) {
        out.push_back(frame.iter().sum::<f32>() * scale);
    }
}

/// Largest absolute sample, clamped to 0..=1, for a level meter.
pub fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0f32, |peak, s| peak.max(s.abs()))
        .min(1.0)
}

/// One source's samples, waiting to be mixed.
#[derive(Default)]
pub struct Source {
    pub pending: VecDeque<f32>,
}

impl Source {
    /// Keep at most `max` samples beyond what the next mix needs. A source
    /// whose clock runs slightly fast (a microphone against the wall clock)
    /// would otherwise build up delay; the oldest samples go first.
    pub fn bound(&mut self, needed: usize, max: usize) {
        let limit = needed + max;
        if self.pending.len() > limit {
            let extra = self.pending.len() - limit;
            self.pending.drain(..extra);
        }
    }
}

/// Mix `frames` samples from each source into 16-bit PCM. A source that has
/// fewer samples ready is padded with silence: Windows sends no PC-sound
/// packets while nothing plays, and the recording must keep time anyway.
pub fn mix_frames(sources: &mut [&mut Source], frames: usize, out: &mut Vec<i16>) {
    let start = out.len();
    out.resize(start + frames, 0);
    let mut acc = vec![0.0f32; frames];
    for source in sources.iter_mut() {
        let take = frames.min(source.pending.len());
        for (slot, sample) in acc.iter_mut().zip(source.pending.drain(..take)) {
            *slot += sample;
        }
    }
    for (dst, sample) in out[start..].iter_mut().zip(acc) {
        *dst = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
    }
}

/// A WASAPI packet whose timestamp is already expressed in 100 ns QPC
/// units, matching Windows Graphics Capture's system-relative timestamp.
struct TimedPacket {
    start_hns: u64,
    samples: Vec<f32>,
}

/// Bounded packet queue for one recording source. Unlike the voice-note
/// FIFO, this preserves the actual QPC positions so silence, device gaps,
/// and packets captured before the first video frame stay aligned.
#[derive(Default)]
pub struct TimedSource {
    packets: VecDeque<TimedPacket>,
    queued_frames: usize,
}

const MAX_QUEUED_FRAMES: usize = SAMPLE_RATE as usize * 2;

fn relative_frame(timestamp: u64, origin: u64) -> i128 {
    ((i128::from(timestamp) - i128::from(origin)) * i128::from(SAMPLE_RATE)).div_euclid(10_000_000)
}

impl TimedSource {
    pub fn push(&mut self, start_hns: u64, samples: Vec<f32>) {
        if samples.is_empty() {
            return;
        }
        self.queued_frames += samples.len();
        self.packets.push_back(TimedPacket { start_hns, samples });
        // Bound memory even if the first frame or encoder is delayed.
        while self.queued_frames > MAX_QUEUED_FRAMES {
            if let Some(packet) = self.packets.pop_front() {
                self.queued_frames -= packet.samples.len();
            }
        }
    }

    fn add_to(&mut self, origin_hns: u64, start_frame: u64, acc: &mut [f32]) {
        let start = i128::from(start_frame);
        let end = start + acc.len() as i128;
        let mut source = vec![0.0f32; acc.len()];
        for packet in &self.packets {
            let packet_start = relative_frame(packet.start_hns, origin_hns);
            let packet_end = packet_start + packet.samples.len() as i128;
            let overlap_start = start.max(packet_start);
            let overlap_end = end.min(packet_end);
            if overlap_start < overlap_end {
                let dst = (overlap_start - start) as usize;
                let src = (overlap_start - packet_start) as usize;
                let len = (overlap_end - overlap_start) as usize;
                // If endpoint timestamps overlap, the later packet replaces
                // the overlap instead of adding the same source twice.
                source[dst..dst + len].copy_from_slice(&packet.samples[src..src + len]);
            }
        }
        for (slot, value) in acc.iter_mut().zip(source) {
            *slot += value;
        }
        self.discard_before(origin_hns, start_frame.saturating_add(acc.len() as u64));
    }

    /// Drop source packets already consumed or covered by a paused interval.
    /// Keep any packet tail that crosses back into active recording.
    pub fn discard_before(&mut self, origin_hns: u64, end_frame: u64) {
        self.packets.retain(|packet| {
            relative_frame(packet.start_hns, origin_hns) + packet.samples.len() as i128
                > i128::from(end_frame)
        });
        self.queued_frames = self.packets.iter().map(|packet| packet.samples.len()).sum();
    }
}

/// Mix a fixed range on the video sample clock. Empty or missing portions
/// of either source remain silence; the result is exactly `frames` long.
pub fn mix_timed_frames(
    sources: &mut [&mut TimedSource],
    origin_hns: u64,
    start_frame: u64,
    frames: usize,
    out: &mut Vec<i16>,
) {
    let mut acc = vec![0.0f32; frames];
    for source in sources {
        source.add_to(origin_hns, start_frame, &mut acc);
    }
    out.extend(
        acc.into_iter()
            .map(|value| (value.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16),
    );
}

/// `Voice note 2026-12-16 at 14.05.33.m4a`, safe on every file system.
pub fn file_name(prefix: &str, extension: &str, now: chrono::NaiveDateTime) -> String {
    format!(
        "{prefix} {}.{extension}",
        now.format("%Y-%m-%d at %H.%M.%S")
    )
}

/// "0:42", "12:05", "1:02:09".
pub fn format_duration(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "340 KB", "1.4 MB".
pub fn format_size(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1000).max(1))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_averages_channels() {
        let mut out = VecDeque::new();
        downmix_into(&[0.5, -0.5, 1.0, 0.0, 0.25, 0.25], 2, &mut out);
        assert_eq!(out, [0.0, 0.5, 0.25]);
    }

    #[test]
    fn missing_samples_become_silence() {
        let mut mic = Source::default();
        mic.pending.extend([0.5f32; 3]);
        let mut pc = Source::default();
        let mut out = Vec::new();
        mix_frames(&mut [&mut mic, &mut pc], 5, &mut out);
        let half = (0.5 * i16::MAX as f32).round() as i16;
        assert_eq!(out, [half, half, half, 0, 0]);
        assert!(mic.pending.is_empty());
    }

    #[test]
    fn mixing_adds_and_clips() {
        let mut a = Source::default();
        a.pending.extend([0.75f32, -0.75]);
        let mut b = Source::default();
        b.pending.extend([0.75f32, -0.75]);
        let mut out = Vec::new();
        mix_frames(&mut [&mut a, &mut b], 2, &mut out);
        assert_eq!(out, [i16::MAX, -i16::MAX]);
    }

    #[test]
    fn a_fast_source_drops_its_oldest_samples() {
        let mut mic = Source::default();
        mic.pending.extend((0..10).map(|n| n as f32));
        mic.bound(4, 2);
        assert_eq!(mic.pending, [4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    }

    #[test]
    fn timed_packets_preserve_silence_and_clip_pre_video_samples() {
        let origin = 1_000_000;
        let mut mic = TimedSource::default();
        let mut pc = TimedSource::default();
        mic.push(origin - 10_000, vec![0.5; 96]); // starts 1 ms before video
        pc.push(origin + 20_000, vec![0.25; 48]); // starts 2 ms after video
        let mut pcm = Vec::new();
        mix_timed_frames(&mut [&mut mic, &mut pc], origin, 0, 144, &mut pcm);
        let half = (0.5 * i16::MAX as f32).round() as i16;
        let quarter = (0.25 * i16::MAX as f32).round() as i16;
        assert_eq!(&pcm[..48], &[half; 48]);
        assert_eq!(&pcm[48..96], &[0; 48]);
        assert_eq!(&pcm[96..], &[quarter; 48]);
        assert_eq!((mic.queued_frames, pc.queued_frames), (0, 0));
    }

    #[test]
    fn timed_packets_mix_clipped_sources_and_keep_unconsumed_tail() {
        let origin = 1_000_000;
        let mut a = TimedSource::default();
        let mut b = TimedSource::default();
        a.push(origin, vec![0.75; 96]);
        b.push(origin, vec![0.75; 48]);
        let mut pcm = Vec::new();
        mix_timed_frames(&mut [&mut a, &mut b], origin, 0, 48, &mut pcm);
        assert_eq!(pcm, [i16::MAX; 48]);
        pcm.clear();
        mix_timed_frames(&mut [&mut a, &mut b], origin, 48, 48, &mut pcm);
        assert_eq!(pcm, [(0.75 * i16::MAX as f32).round() as i16; 48]);
    }

    #[test]
    fn discard_paused_audio_keeps_only_the_resumed_packet_tail() {
        let origin = 1_000_000;
        let mut source = TimedSource::default();
        source.push(origin, vec![0.5; 96]);
        source.discard_before(origin, 48);
        let mut pcm = Vec::new();
        mix_timed_frames(&mut [&mut source], origin, 48, 48, &mut pcm);
        assert_eq!(pcm, [(0.5 * i16::MAX as f32).round() as i16; 48]);
        assert!(source.packets.is_empty());
    }

    #[test]
    fn timed_queue_cannot_grow_without_video_frames() {
        let mut source = TimedSource::default();
        for n in 0..4 {
            source.push(n * 10_000_000, vec![0.1; SAMPLE_RATE as usize]);
        }
        assert_eq!(source.queued_frames, MAX_QUEUED_FRAMES);
        assert_eq!(source.packets.len(), 2);
    }

    #[test]
    fn durations_and_sizes_read_naturally() {
        assert_eq!(format_duration(42), "0:42");
        assert_eq!(format_duration(725), "12:05");
        assert_eq!(format_duration(3729), "1:02:09");
        assert_eq!(format_size(340_000), "340 KB");
        assert_eq!(format_size(1), "1 KB");
        assert_eq!(format_size(1_400_000), "1.4 MB");
    }

    #[test]
    fn file_names_have_no_reserved_characters() {
        let when = chrono::NaiveDate::from_ymd_opt(2026, 12, 6)
            .unwrap()
            .and_hms_opt(9, 5, 3)
            .unwrap();
        let name = file_name("Voice note", "m4a", when);
        assert_eq!(name, "Voice note 2026-12-06 at 09.05.03.m4a");
        assert!(!name.contains([':', '/', '\\', '*', '?', '"', '<', '>', '|']));
    }
}
