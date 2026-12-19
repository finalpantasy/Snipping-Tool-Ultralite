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
