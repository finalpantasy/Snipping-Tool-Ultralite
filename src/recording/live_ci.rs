//! Live WGC acceptance on a disposable GitHub-hosted Windows runner only.
//! This fixture must never be run on the user's working desktop.
use super::timeline::RecordingControl;
use super::video::{inspect_mp4, tests::read_decoded_frames};
use super::voice::Sources;
use super::windows_capture::{record_target, toggle_pause, RecordingTarget};
use crate::window_detect::WindowCandidate;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::*;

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
                WS_POPUP | WS_VISIBLE,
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
        let dark = unsafe { CreateSolidBrush(COLORREF(0x00202020)) };
        let light = unsafe { CreateSolidBrush(COLORREF(0x00E0E0E0)) };
        let result = Self { hwnd, dark, light };
        if dark.is_invalid() || light.is_invalid() {
            return Err("Cannot create synthetic window brushes".into());
        }
        Ok(result)
    }

    fn paint(&self, light: bool) -> Result<(), String> {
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
            let result = FillRect(dc, &rect, if light { self.light } else { self.dark });
            ReleaseDC(self.hwnd, dc);
            if result == 0 {
                return Err("Cannot fill synthetic window".into());
            }
            let _ = GdiFlush();
            DwmFlush().map_err(|e| e.to_string())?;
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

#[test]
#[ignore = "only on disposable GitHub-hosted Windows runners"]
fn synthetic_window_live_60fps() {
    // Deliberately check before touching any GUI API. The only intended
    // invocation is the explicitly isolated hosted CI workflow step.
    assert!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
            && std::env::var("STUL_CI_WINDOW_PROBE").as_deref() == Ok("1"),
        "Live window probe refused: not a disposable hosted Windows runner"
    );
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
    let path = std::env::temp_dir().join(format!("stul-live-ci-{}.mp4", std::process::id()));
    let result = (|| {
        let window = SyntheticWindow::new()?;
        window.paint(false)?;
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
            let mut light = false;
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
                    }
                }
                if now >= next {
                    light = !light;
                    window.paint(light)?;
                    // Anchor to wall clock; never create a burst of overdue paints.
                    next = now + Duration::from_micros(15_000);
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            Ok::<_, String>((paused, resumed))
        })();
        control.request_stop();
        let capture = worker.join().map_err(|_| "WGC capture worker panicked")??;
        let (paused, resumed) = animation?;
        assert!(paused && resumed, "Pause/Resume was not exercised");
        let metadata = inspect_mp4(&path)?;
        let decoded = read_decoded_frames(&path)?;
        assert_eq!((metadata.fps_numerator, metadata.fps_denominator), (60, 1));
        assert!(metadata.width >= 320 && metadata.height >= 180);
        assert!(decoded.iter().any(|(_, _, luma)| *luma < 80));
        assert!(decoded.iter().any(|(_, _, luma)| *luma > 180));
        let (last, duration, _) = *decoded.last().ok_or("Live MP4 has no decoded frames")?;
        assert!((last + duration - capture.active_duration_hns).abs() < 2_000_000);
        let seconds = capture.active_duration_hns as f64 / 10_000_000.0;
        let delivered = capture.capture_frames as f64 / seconds;
        eprintln!(
            "WGC: {} unique submitted frames, {:.2}s active, {:.2} FPS, {} rate-limited, GPU surfaces={}",
            capture.capture_frames, seconds, delivered, capture.rate_limited_frames, capture.gpu_surfaces
        );
        // This is a real compositor test, not an assertion about MP4 metadata.
        // The release target is <1% missed frames at nominal 60 Hz.
        assert!(
            (9.5..=10.5).contains(&seconds),
            "Active duration: {seconds}s"
        );
        assert!(
            delivered >= 59.4,
            "Real 60 FPS WGC target missed: {delivered:.2} FPS"
        );
        Ok::<(), String>(())
    })();
    let _ = std::fs::remove_file(&path);
    unsafe { CoUninitialize() };
    result.unwrap();
}
