//! Live WGC acceptance capturing only a generated window owned by this process.
//! Default: disposable GitHub-hosted runner. A local run requires an explicit
//! user-approved exception; normal tests must never open the working desktop.
use super::timeline::RecordingControl;
use super::video::{inspect_mp4, tests::read_decoded_frames};
use super::voice::Sources;
use super::windows_capture::{record_target, toggle_pause, RecordingTarget};
use crate::window_detect::WindowCandidate;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Measure timing gaps, not just the average rate. Reset the previous paint
/// on pause so an intentional pause never appears to be a producer stall.
#[derive(Default)]
struct GapStats {
    last: Option<i64>,
    over_20ms: u64,
    over_33ms: u64,
    max_hns: i64,
}

impl GapStats {
    fn observe(&mut self, timestamp: i64) {
        if let Some(previous) = self.last.replace(timestamp) {
            let gap = timestamp.saturating_sub(previous);
            if gap > 200_000 {
                self.over_20ms += 1;
            }
            if gap > 333_333 {
                self.over_33ms += 1;
            }
            self.max_hns = self.max_hns.max(gap);
        }
    }

    fn reset(&mut self) {
        self.last = None;
    }

    fn report(&self, label: &str) {
        eprintln!(
            "{label}: {} gaps >20 ms, {} gaps >33.33 ms, max {:.2} ms",
            self.over_20ms,
            self.over_33ms,
            self.max_hns as f64 / 10_000.0
        );
    }
}

#[test]
fn timing_gaps_exclude_paused_intervals() {
    let mut stats = GapStats::default();
    for timestamp in [0, 100_000, 350_000, 800_000] {
        stats.observe(timestamp);
    }
    stats.reset();
    stats.observe(10_000_000);
    stats.observe(10_050_000);

    assert_eq!(stats.over_20ms, 2);
    assert_eq!(stats.over_33ms, 1);
    assert_eq!(stats.max_hns, 450_000);
}

struct SyntheticWindow {
    hwnd: HWND,
    dark: HBRUSH,
    light: HBRUSH,
}

impl SyntheticWindow {
    fn new() -> Result<Self, String> {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Snipping Tool synthetic recording fixture"),
                WS_POPUP,
                30,
                30,
                640,
                360,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|e| e.to_string())?;
        // Windows 11 22621 rejects WGC CreateForWindow on the special
        // no-activate/topmost styles. Show a normal window without activating it.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        let dark = unsafe { CreateSolidBrush(COLORREF(0x00202020)) };
        let light = unsafe { CreateSolidBrush(COLORREF(0x00E0E0E0)) };
        let result = Self { hwnd, dark, light };
        if dark.is_invalid() || light.is_invalid() {
            return Err("Cannot create synthetic window brushes".into());
        }
        Ok(result)
    }

    fn paint(&self, frame: u64) -> Result<(), String> {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let mut rect = RECT::default();
            GetClientRect(self.hwnd, &mut rect).map_err(|e| e.to_string())?;
            let dc = GetDC(self.hwnd);
            if dc.is_invalid() {
                return Err("Cannot paint synthetic window".into());
            }
            // Small slowly changing marker for decoded luma and a moving bar
            // for every paint. Avoid flashing the entire window at 60 Hz.
            let marker = RECT {
                left: 0,
                top: 0,
                right: 32,
                bottom: 32,
            };
            let x = (frame % 576) as i32;
            let bar = RECT {
                left: x,
                top: 100,
                right: x + 64,
                bottom: 260,
            };
            let background = FillRect(dc, &rect, self.dark);
            let marker_fill = FillRect(
                dc,
                &marker,
                if (frame / 60).is_multiple_of(2) {
                    self.dark
                } else {
                    self.light
                },
            );
            let bar_fill = FillRect(dc, &bar, self.light);
            ReleaseDC(self.hwnd, dc);
            if background == 0 || marker_fill == 0 || bar_fill == 0 {
                return Err("Cannot fill synthetic window".into());
            }
            if !GdiFlush().as_bool() {
                return Err("Cannot flush synthetic window drawing".into());
            }
        }
        Ok(())
    }

    fn candidate(&self) -> WindowCandidate {
        WindowCandidate {
            rect: (30, 30, 640, 360),
            hwnd: self.hwnd.0 as usize,
            process_id: std::process::id(),
        }
    }
}

impl Drop for SyntheticWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.dark);
            let _ = DeleteObject(self.light);
        }
    }
}

// The source must keep animating independently of the recorder. Waiting for
// DwmFlush after every GDI paint can halve its rate during window capture.
// Feed two updates per target period and let WGC timestamp actual deliveries.
const PAINT_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 120);

fn next_paint(previous: Instant, now: Instant) -> Instant {
    let next = previous + PAINT_PERIOD;
    if next <= now {
        // Skip missed deadlines instead of bursting to catch up.
        now + PAINT_PERIOD
    } else {
        next
    }
}

#[test]
fn paint_deadlines_absorb_jitter_and_skip_stalls() {
    let start = Instant::now();
    let late = start + Duration::from_millis(1);
    assert_eq!(next_paint(start, late), start + PAINT_PERIOD);
    let stalled = start + PAINT_PERIOD * 4;
    assert_eq!(next_paint(start, stalled), stalled + PAINT_PERIOD);
}

#[test]
#[ignore = "requires isolated hosted runner or explicit local-window approval"]
fn synthetic_window_live_60fps() {
    // Refuse before any GUI API. The local token is process-scoped and must
    // only be supplied after the user explicitly authorizes this visible test.
    // Never impersonate CI by setting the GitHub environment flags locally.
    let hosted = std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
        && std::env::var("STUL_CI_WINDOW_PROBE").as_deref() == Ok("1");
    let local = std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        && std::env::var("STUL_LOCAL_WINDOW_PROBE").as_deref() == Ok("I_APPROVE_SYNTHETIC_WINDOW");
    assert!(
        hosted || local,
        "Live window probe refused: no explicit approval"
    );
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
    let path = std::env::temp_dir().join(format!("stul-live-ci-{}.mp4", std::process::id()));
    // Final assertions can panic. Preserve their failure, but always clean up
    // the generated MP4 and COM apartment before propagating it.
    let result = std::panic::catch_unwind(|| {
        let window = SyntheticWindow::new()?;
        window.paint(0)?;
        let control = Arc::new(RecordingControl::new(Arc::new(AtomicBool::new(false))));
        let worker_control = control.clone();
        let target = RecordingTarget::Window(window.candidate());
        let worker_path = path.clone();
        let worker = std::thread::spawn(move || {
            record_target(
                worker_path,
                60,
                worker_control,
                target,
                Sources {
                    microphone: false,
                    pc_sound: false,
                },
            )
        });
        let began = Instant::now();
        let animation = (|| {
            let mut ready_at = None;
            let mut paused = false;
            let mut resumed = false;
            let mut frame = 0u64;
            let mut active_paints = 0u64;
            let mut paint_gaps = GapStats::default();
            let mut next = Instant::now();
            while !worker.is_finished() && began.elapsed() < Duration::from_secs(25) {
                let now = Instant::now();
                if control.ready() {
                    let ready = *ready_at.get_or_insert(now);
                    let duration = now.saturating_duration_since(ready);
                    if duration >= Duration::from_secs(12) {
                        break;
                    }
                    if duration >= Duration::from_secs(6) && !resumed {
                        if !paused || toggle_pause(&control)? {
                            return Err("Synthetic pause did not resume".into());
                        }
                        resumed = true;
                    } else if duration >= Duration::from_secs(4) && !paused {
                        if !toggle_pause(&control)? {
                            return Err("Synthetic pause did not start".into());
                        }
                        paused = true;
                        paint_gaps.reset();
                    }
                }
                if now >= next {
                    frame += 1;
                    window.paint(frame)?;
                    if ready_at.is_some() && (!paused || resumed) {
                        active_paints += 1;
                        paint_gaps.observe((began.elapsed().as_nanos() / 100) as i64);
                    }
                    next = next_paint(next, now);
                } else {
                    std::thread::sleep(next - now);
                }
            }
            Ok::<_, String>((paused, resumed, active_paints, paint_gaps))
        })();
        control.request_stop();
        let capture = worker.join().map_err(|_| "WGC capture worker panicked")??;
        let (paused, resumed, active_paints, paint_gaps) = animation?;
        assert!(paused && resumed, "Pause/Resume was not exercised");
        let seconds = capture.active_duration_hns as f64 / 10_000_000.0;
        let delivered = capture.capture_frames as f64 / seconds;
        let paint_rate = active_paints as f64 / seconds;
        eprintln!(
            "Synthetic window: {active_paints} GDI-flushed active paints, {paint_rate:.2} paints/s"
        );
        eprintln!(
            "WGC: {} unique submitted frames, {:.2}s active, {:.2} FPS, {} rate-limited, GPU surfaces={}",
            capture.capture_frames, seconds, delivered, capture.rate_limited_frames, capture.gpu_surfaces
        );
        paint_gaps.report("Synthetic paint spacing");
        let metadata = inspect_mp4(&path)?;
        let decoded = read_decoded_frames(&path)?;
        let reported = f64::from(metadata.fps_numerator) / f64::from(metadata.fps_denominator);
        let decoded_rate = decoded.len() as f64 / seconds;
        eprintln!(
            "MP4: {} decoded frames, {decoded_rate:.2} FPS, media type rate {}/{} = {reported:.2} FPS",
            decoded.len(), metadata.fps_numerator, metadata.fps_denominator
        );
        let mut decoded_gaps = GapStats::default();
        for &(timestamp, _, _) in &decoded {
            decoded_gaps.observe(timestamp);
        }
        decoded_gaps.report("Decoded sample spacing");
        // A source reader may report the actual mean rate for a VFR stream,
        // not the requested 60/1. Verify both real cadence and decode rate.
        assert!(metadata.width >= 320 && metadata.height >= 180);
        assert!(decoded.iter().any(|(_, _, luma)| *luma < 80));
        assert!(decoded.iter().any(|(_, _, luma)| *luma > 180));
        assert!(decoded.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let (last, duration, _) = *decoded.last().ok_or("Live MP4 has no decoded frames")?;
        assert!((last + duration - capture.active_duration_hns).abs() < 2_000_000);
        // This is a real compositor test, not an assertion about MP4 metadata.
        // The release target is <1% missed frames at nominal 60 Hz.
        assert!(
            (9.5..=10.5).contains(&seconds),
            "Active duration: {seconds}s"
        );
        if local {
            assert!(
                capture.gpu_surfaces,
                "Local GPU capture path was not selected"
            );
        }
        assert!(
            delivered >= 59.4,
            "Real 60 FPS WGC target missed: {delivered:.2} FPS"
        );
        assert!(
            (59.4..=60.6).contains(&decoded_rate),
            "Decoded cadence outside 60 FPS tolerance: {decoded_rate:.2}"
        );
        assert!(
            (59.4..=60.6).contains(&reported),
            "Media type mean rate outside 60 FPS tolerance: {reported:.2}"
        );
        Ok::<(), String>(())
    });
    let _ = std::fs::remove_file(&path);
    unsafe { CoUninitialize() };
    match result {
        Ok(result) => result.unwrap(),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}
