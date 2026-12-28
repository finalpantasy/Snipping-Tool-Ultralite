//! Shared pause timeline: all media use one monotonic 100 ns clock.

use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Arc, Mutex,
};

use super::mix::SAMPLE_RATE;

#[derive(Debug, Clone, Copy)]
struct PauseSpan {
    start: i64,
    end: Option<i64>,
    /// Total time in all earlier, completed pauses.
    prior_hns: i64,
}

#[derive(Debug, Clone, Default)]
pub struct PauseTimeline {
    // The capture and audio workers take snapshots far more often than
    // the UI edits the timeline. Share storage until a pause state changes.
    spans: Arc<Vec<PauseSpan>>,
    stop_hns: Option<i64>,
    clipboard_ticket: Option<u64>,
}

/// Convert a nonnegative duration to mono PCM frames on the recording clock.
pub fn frames_for_hns(duration: i64) -> u64 {
    (u128::from(duration.max(0) as u64) * u128::from(SAMPLE_RATE) / 10_000_000) as u64
}

/// Start at the ready clock, not the older frame that triggered encoder setup.
/// The initial image is retained; queued pre-start frames and audio are trimmed.
pub fn recording_origin_hns(first_capture_hns: i64, ready_hns: i64) -> i64 {
    first_capture_hns.max(ready_hns)
}

impl PauseTimeline {
    pub fn paused(&self) -> bool {
        self.spans.last().is_some_and(|span| span.end.is_none())
    }

    /// Pause spans are half-open [start, end); the resumed frame at end is active.
    pub fn toggle_at(&mut self, now: i64) -> Result<bool, String> {
        if now < 0
            || self
                .spans
                .last()
                .is_some_and(|span| now < span.end.unwrap_or(span.start))
        {
            return Err("Recording pause clock moved backwards".into());
        }
        let spans = Arc::make_mut(&mut self.spans);
        if let Some(span) = spans.last_mut().filter(|span| span.end.is_none()) {
            span.end = Some(now);
            Ok(false)
        } else {
            let prior_hns = spans.last().map_or(0, |span| {
                span.prior_hns + (span.end.unwrap_or(now) - span.start)
            });
            spans.push(PauseSpan {
                start: now,
                end: None,
                prior_hns,
            });
            Ok(true)
        }
    }

    /// Return cumulative paused time and whether this instant is paused.
    /// Live frames normally use the newest span. A delayed packet or an
    /// origin inside the history can locate its span by binary search.
    fn pause_at(&self, time: i64) -> (i64, bool) {
        let Some(last) = self.spans.last() else {
            return (0, false);
        };
        if time < self.spans[0].start {
            return (0, false);
        }
        let span = if time >= last.start {
            last
        } else {
            let n = self.spans.partition_point(|span| span.start <= time);
            &self.spans[n - 1]
        };
        let end = span.end.unwrap_or(time).min(time);
        let paused = span.end.is_none_or(|resume| time < resume);
        (span.prior_hns + (end - span.start), paused)
    }

    pub fn active_duration(&self, origin: i64, end: i64) -> i64 {
        let end = self.stop_hns.map_or(end, |stop| end.min(stop));
        if end <= origin {
            return 0;
        }
        let paused = self.pause_at(end).0 - self.pause_at(origin).0;
        end.saturating_sub(origin).saturating_sub(paused).max(0)
    }

    /// Map a raw capture timestamp onto the compressed video timeline.
    /// A frame inside a paused interval must not reach the encoder.
    pub fn video_timestamp(&self, origin: i64, raw: i64) -> Option<i64> {
        if raw < origin || self.stop_hns.is_some_and(|stop| raw >= stop) {
            return None;
        }
        let (elapsed, paused) = self.pause_at(raw);
        if paused {
            return None;
        }
        Some(raw.saturating_sub(elapsed - self.pause_at(origin).0))
    }

    /// Next nonempty run of raw 48 kHz samples with the same pause state.
    /// Boundaries use the same source clock as the PCM mixer.
    pub fn audio_run(&self, origin: i64, frame: u64, limit: u64) -> (bool, u64) {
        let index = self.spans.partition_point(|span| {
            span.end
                .is_some_and(|end| frames_for_hns(end.saturating_sub(origin)) <= frame)
        });
        if let Some(span) = self.spans.get(index) {
            let start = frames_for_hns(span.start.saturating_sub(origin));
            let end = span
                .end
                .map_or(u64::MAX, |end| frames_for_hns(end.saturating_sub(origin)));
            if frame < start {
                return (false, start.min(limit));
            }
            if frame < end {
                return (true, end.min(limit));
            }
        }
        (false, limit)
    }
}

/// Small synchronized control shared by the recording worker and native UI.
/// The pause clock is explicit so it can be exercised without GUI or devices.
pub struct RecordingControl {
    stop: Arc<AtomicBool>,
    ready: AtomicBool,
    // UI status reads must never wait for a worker's timeline snapshot.
    paused: AtomicBool,
    elapsed_hns: AtomicU64,
    mic_peak: AtomicU32,
    pc_peak: AtomicU32,
    timeline: Mutex<PauseTimeline>,
}

impl RecordingControl {
    pub fn new(stop: Arc<AtomicBool>) -> Self {
        Self {
            stop,
            ready: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            elapsed_hns: AtomicU64::new(0),
            mic_peak: AtomicU32::new(0),
            pc_peak: AtomicU32::new(0),
            timeline: Mutex::new(PauseTimeline::default()),
        }
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Timestamp a stop and reserve a clipboard ticket before waking the worker.
    /// The same mutex serializes pause and stop boundaries with media snapshots.
    pub fn request_stop_with_clock(&self, clock: impl FnOnce() -> Result<i64, String>, copy: bool) {
        self.request_stop_with_ticket(clock, || copy.then(crate::clipboard_queue::reserve));
    }

    fn request_stop_with_ticket(
        &self,
        clock: impl FnOnce() -> Result<i64, String>,
        reserve_ticket: impl FnOnce() -> Option<u64>,
    ) {
        let mut timeline = self.timeline.lock().unwrap_or_else(|p| p.into_inner());
        if self.stopped() {
            return;
        }
        timeline.stop_hns = clock().ok();
        timeline.clipboard_ticket = reserve_ticket();
        self.stop.store(true, Ordering::Release);
    }

    pub fn stop_hns(&self) -> Option<i64> {
        self.snapshot().stop_hns
    }

    pub fn clipboard_ticket(&self) -> Option<u64> {
        self.snapshot().clipboard_ticket
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn mark_ready(&self) {
        self.ready.store(true, Ordering::Release);
    }

    pub fn toggle_at(&self, now: i64) -> Result<bool, String> {
        self.toggle_with_clock(|| Ok(now))
    }

    /// Read the pause timestamp while holding the timeline mutex, so a
    /// subsequent capture snapshot cannot observe a stale pause boundary.
    pub fn toggle_with_clock(
        &self,
        now: impl FnOnce() -> Result<i64, String>,
    ) -> Result<bool, String> {
        if !self.ready() || self.stopped() {
            return Err("Recording is not ready to pause".into());
        }
        let mut timeline = self.timeline.lock().unwrap_or_else(|p| p.into_inner());
        if self.stopped() {
            return Err("Recording is not ready to pause".into());
        }
        let paused = timeline.toggle_at(now()?)?;
        self.paused.store(paused, Ordering::Release);
        Ok(paused)
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> PauseTimeline {
        self.timeline
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn publish_elapsed(&self, duration: i64) {
        self.elapsed_hns
            .store(duration.max(0) as u64, Ordering::Relaxed);
    }

    pub fn elapsed_seconds(&self) -> u64 {
        self.elapsed_hns.load(Ordering::Relaxed) / 10_000_000
    }

    // Positive finite f32 bit patterns retain numeric ordering. Accumulate
    // peaks across capture polls until the bar takes the next 250 ms snapshot.
    pub fn observe_audio(&self, microphone: f32, pc_sound: f32) {
        if !self.paused() {
            self.mic_peak
                .fetch_max(microphone.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
            self.pc_peak
                .fetch_max(pc_sound.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn take_audio_peaks(&self) -> (f32, f32) {
        let mic = f32::from_bits(self.mic_peak.swap(0, Ordering::Relaxed));
        let pc = f32::from_bits(self.pc_peak.swap(0, Ordering::Relaxed));
        if self.paused() {
            (0.0, 0.0)
        } else {
            (mic, pc)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_share_history_and_preserve_previous_pause_state() {
        let control = RecordingControl::new(Arc::new(AtomicBool::new(false)));
        control.mark_ready();
        control.toggle_at(10).unwrap();
        let snapshot = control.snapshot();
        assert!(Arc::ptr_eq(&snapshot.spans, &control.snapshot().spans));
        control.toggle_at(20).unwrap();
        assert!(snapshot.paused());
        assert!(!control.paused());
        assert_eq!(snapshot.video_timestamp(0, 30), None);
        assert_eq!(control.snapshot().video_timestamp(0, 30), Some(20));
    }

    #[test]
    fn long_history_matches_linear_reference_at_pause_boundaries() {
        let mut timeline = PauseTimeline::default();
        for i in 0..512 {
            let start = i * 10_000;
            timeline.toggle_at(start).unwrap();
            timeline.toggle_at(start + (i % 5) * 1_000).unwrap();
        }
        timeline.toggle_at(5_120_000).unwrap();
        for origin in [0, 10_500, 2_100_000, 5_115_000] {
            for raw in (origin..5_130_000).step_by(1_000) {
                let mut expected = raw - origin;
                let mut paused = false;
                for span in timeline.spans.iter() {
                    let end = span.end.unwrap_or(i64::MAX);
                    expected -= (end.min(raw) - span.start.max(origin)).max(0);
                    paused |= (span.start..end).contains(&raw);
                }
                assert_eq!(timeline.active_duration(origin, raw), expected);
                assert_eq!(
                    timeline.video_timestamp(origin, raw),
                    (!paused).then_some(origin + expected)
                );
            }
        }
    }

    #[test]
    fn audio_skips_finished_pauses_and_subsample_spans() {
        let mut timeline = PauseTimeline::default();
        for time in [0, 10, 1_000, 2_000, 2_000, 2_001, 3_000] {
            timeline.toggle_at(time).unwrap();
        }
        assert_eq!(timeline.audio_run(0, 0, 20), (false, 4));
        assert_eq!(timeline.audio_run(0, 4, 20), (true, 9));
        assert_eq!(timeline.audio_run(0, 9, 20), (false, 14));
        assert_eq!(timeline.audio_run(0, 14, 20), (true, 20));
    }

    #[test]
    fn maps_video_across_multiple_pauses_without_recording_the_gaps() {
        let mut timeline = PauseTimeline::default();
        let origin = 100_000_000;
        assert_eq!(timeline.toggle_at(origin + 10_000_000), Ok(true));
        assert_eq!(timeline.video_timestamp(origin, origin + 12_000_000), None);
        assert_eq!(timeline.toggle_at(origin + 30_000_000), Ok(false));
        assert_eq!(
            timeline.video_timestamp(origin, origin + 30_000_000),
            Some(origin + 10_000_000)
        );
        timeline.toggle_at(origin + 40_000_000).unwrap();
        timeline.toggle_at(origin + 60_000_000).unwrap();
        assert_eq!(
            timeline.active_duration(origin, origin + 70_000_000),
            30_000_000
        );
        assert_eq!(
            timeline.video_timestamp(origin, origin + 70_000_000),
            Some(origin + 30_000_000)
        );
    }

    #[test]
    fn encoder_startup_is_not_recorded_and_prestart_audio_is_trimmed() {
        use super::super::mix::{mix_timed_frames, TimedSource};
        let first = 10_000_000;
        let ready = first + 3_000_000; // 300 ms encoder initialization
        let origin = recording_origin_hns(first, ready);
        assert_eq!(origin, ready);
        assert_eq!(recording_origin_hns(ready, first), ready);
        let timeline = PauseTimeline::default();
        assert_eq!(timeline.video_timestamp(origin, first), None);
        assert_eq!(timeline.video_timestamp(origin, ready), Some(ready));
        assert_eq!(
            timeline.active_duration(origin, ready + 100_000_000),
            100_000_000
        );
        let mut source = TimedSource::default();
        let mut samples = vec![0.9; 14_400]; // audio before Ready must be trimmed
        samples.extend([0.2; 48]);
        source.push(first as u64, samples);
        let mut pcm = Vec::new();
        mix_timed_frames(&mut [&mut source], origin as u64, 0, 48, &mut pcm);
        assert_eq!(pcm, vec![(0.2f32 * i16::MAX as f32).round() as i16; 48]);
    }

    #[test]
    fn splits_audio_at_exact_pause_boundaries() {
        let origin = 10_000_000;
        let mut timeline = PauseTimeline::default();
        timeline.toggle_at(origin + 10_000_000).unwrap();
        timeline.toggle_at(origin + 20_000_000).unwrap();
        let limit = 144_000;
        assert_eq!(timeline.audio_run(origin, 0, limit), (false, 48_000));
        assert_eq!(timeline.audio_run(origin, 48_000, limit), (true, 96_000));
        assert_eq!(timeline.audio_run(origin, 96_000, limit), (false, limit));
        timeline.toggle_at(origin + 25_000_000).unwrap();
        assert_eq!(timeline.audio_run(origin, 120_000, limit), (true, limit));
        assert_eq!(
            frames_for_hns(timeline.active_duration(origin, origin + 30_000_000)),
            72_000
        );
    }

    #[test]
    fn stop_while_paused_does_not_extend_the_recorded_duration() {
        let origin = 50_000_000;
        let mut timeline = PauseTimeline::default();
        timeline.toggle_at(origin + 10_000_000).unwrap();
        assert_eq!(
            timeline.active_duration(origin, origin + 100_000_000),
            10_000_000
        );
        assert_eq!(timeline.audio_run(origin, 48_000, 480_000), (true, 480_000));
        assert!(timeline.toggle_at(origin).is_err());
    }

    #[test]
    fn pause_removes_audio_samples_instead_of_writing_a_silent_gap() {
        use super::super::mix::{mix_timed_frames, TimedSource};
        let origin = 1_000_000;
        let mut timeline = PauseTimeline::default();
        timeline.toggle_at(origin + 10_000).unwrap();
        timeline.toggle_at(origin + 20_000).unwrap();
        let mut source = TimedSource::default();
        let mut samples = vec![0.1; 48];
        samples.extend([0.9; 48]); // must never be written
        samples.extend([0.2; 48]);
        source.push(origin as u64, samples);
        let mut pcm = Vec::new();
        let mut frame = 0;
        while frame < 144 {
            let (paused, end) = timeline.audio_run(origin, frame, 144);
            if paused {
                source.discard_before(origin as u64, end);
            } else {
                mix_timed_frames(
                    &mut [&mut source],
                    origin as u64,
                    frame,
                    (end - frame) as usize,
                    &mut pcm,
                );
            }
            frame = end;
        }
        assert_eq!(pcm.len(), 96);
        assert_eq!(&pcm[..48], &[(0.1f32 * i16::MAX as f32).round() as i16; 48]);
        assert_eq!(&pcm[48..], &[(0.2f32 * i16::MAX as f32).round() as i16; 48]);
    }

    #[test]
    fn timestamped_stop_rejects_later_frames_and_is_not_extended_by_repeated_stop() {
        let control = RecordingControl::new(Arc::new(AtomicBool::new(false)));
        control.mark_ready();
        control.request_stop_with_clock(|| Ok(130), false);
        control.request_stop_with_clock(|| Ok(200), false);
        let timeline = control.snapshot();
        assert_eq!(control.stop_hns(), Some(130));
        assert_eq!(timeline.video_timestamp(100, 129), Some(129));
        assert_eq!(timeline.video_timestamp(100, 130), None);
        assert_eq!(timeline.video_timestamp(100, 200), None);
        assert_eq!(timeline.active_duration(100, 200), 30);
    }

    #[test]
    fn first_stop_reserves_copy_before_worker_wakes_and_never_replaces_it() {
        let control = RecordingControl::new(Arc::new(AtomicBool::new(false)));
        control.mark_ready();
        control.request_stop_with_ticket(
            || Ok(130),
            || {
                assert!(!control.stopped());
                Some(17)
            },
        );
        assert!(control.stopped());
        assert_eq!(control.clipboard_ticket(), Some(17));
        // A later UI Stop or capture-close notification must not invalidate
        // clipboard requests made after the original stop.
        control.request_stop_with_ticket(|| Ok(200), || panic!("Stop reserved twice"));
        assert_eq!(control.clipboard_ticket(), Some(17));
        assert_eq!(control.stop_hns(), Some(130));
    }

    #[test]
    fn control_refuses_pause_before_first_frame_or_after_stop() {
        let stop = Arc::new(AtomicBool::new(false));
        let control = RecordingControl::new(stop.clone());
        assert!(control.toggle_at(10).is_err());
        control.mark_ready();
        assert_eq!(control.toggle_at(20), Ok(true));
        assert!(control.paused());
        control.request_stop();
        assert!(stop.load(Ordering::Acquire));
        assert!(control.toggle_at(30).is_err());
    }
}
