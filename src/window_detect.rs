//! Window detection for "Capture Window" mode.
//!
//! Enumerates all visible, non-minimised windows and returns their screen-space
//! rectangles in front-to-back Z-order. Snipping Tool UL's own windows are excluded by
//! comparing the owning process id against ours.

/// A screen-space rectangle: (x, y, width, height).
pub type WinRect = (i32, i32, i32, i32);

/// A selectable top-level window, preserving its identity for live capture.
#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
pub struct WindowCandidate {
    pub rect: WinRect,
    pub hwnd: usize,
    pub process_id: u32,
}

/// Return visible windows in Z-order (front-to-back).
#[cfg(target_os = "windows")]
pub fn enumerate_window_candidates() -> Vec<WindowCandidate> {
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn enum_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: EnumWindows invokes this callback synchronously on the calling
        // thread, so the mutable reference is unique for the duration of the call.
        // The pointer originates from a live &mut Vec<WindowCandidate>.
        let rects = &mut *(lparam.0 as *mut Vec<WindowCandidate>);

        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }

            // Skip our own windows (overlay, pins, settings, history) by PID.
            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == std::process::id() {
                return BOOL(1);
            }

            // Skip cloaked windows: UWP apps keep invisible "visible" windows
            // around that would otherwise be selectable but show nothing.
            let mut cloaked: u32 = 0;
            let cloak_ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut _,
                std::mem::size_of::<u32>() as u32,
            );
            if cloak_ok.is_ok() && cloaked != 0 {
                return BOOL(1);
            }

            // Prefer the DWM extended frame bounds: GetWindowRect includes the
            // invisible resize border / drop shadow (~7px per side on Win10+).
            let mut rect = RECT::default();
            let dwm_ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut rect as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            );
            if dwm_ok.is_err() && GetWindowRect(hwnd, &mut rect).is_err() {
                return BOOL(1);
            }

            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            // Skip tiny/invisible windows
            if w > 1 && h > 1 {
                rects.push(WindowCandidate {
                    rect: (rect.left, rect.top, w, h),
                    hwnd: hwnd.0 as usize,
                    process_id: pid,
                });
            }
        }

        BOOL(1) // continue enumeration
    }

    let mut rects: Vec<WindowCandidate> = Vec::new();

    unsafe {
        let _ = EnumWindows(
            Some(enum_callback),
            LPARAM(&mut rects as *mut Vec<WindowCandidate> as isize),
        );
    }

    rects
}

/// Return visible window rectangles for the still-snip picker.
#[cfg(windows)]
pub fn enumerate_window_rects() -> Vec<WinRect> {
    enumerate_window_candidates()
        .into_iter()
        .map(|candidate| candidate.rect)
        .collect()
}

/// Match the clipped selection to its front-most original window identity.
/// The picker and this lookup use the same front-to-back candidate order.
#[cfg(windows)]
pub fn candidate_for_selection(
    candidates: &[WindowCandidate],
    selected: crate::capture::ScreenRect,
    bounds: crate::capture::ScreenRect,
) -> Option<WindowCandidate> {
    candidates.iter().copied().find(|candidate| {
        let (x, y, w, h) = candidate.rect;
        if w <= 0 || h <= 0 {
            return false;
        }
        let rect = crate::capture::ScreenRect {
            x,
            y,
            width: w as u32,
            height: h as u32,
        };
        rect.intersect(bounds) == Some(selected)
    })
}

/// Find the front-most window rect that contains the given screen-space point.
pub fn window_at_point(rects: &[WinRect], screen_x: i32, screen_y: i32) -> Option<WinRect> {
    rects.iter().copied().find(|&(wx, wy, ww, wh)| {
        ww > 0
            && wh > 0
            && screen_x >= wx
            && (screen_x as i64) < wx as i64 + ww as i64
            && screen_y >= wy
            && (screen_y as i64) < wy as i64 + wh as i64
    })
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_window_rects() -> Vec<WinRect> {
    Vec::new()
}

#[cfg(all(test, windows))]
mod recording_target_tests {
    use super::{candidate_for_selection, WindowCandidate};
    use crate::capture::ScreenRect;

    #[test]
    fn resolves_clipped_selection_to_frontmost_window_identity() {
        let bounds = ScreenRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let selected = ScreenRect {
            x: 0,
            y: 5,
            width: 40,
            height: 50,
        };
        let candidates = [
            WindowCandidate {
                rect: (-10, 5, 50, 50),
                hwnd: 1,
                process_id: 8,
            },
            WindowCandidate {
                rect: (-20, 5, 60, 50),
                hwnd: 2,
                process_id: 9,
            },
        ];
        let chosen = candidate_for_selection(&candidates, selected, bounds).unwrap();
        assert_eq!((chosen.hwnd, chosen.process_id), (1, 8));
        assert!(candidate_for_selection(&[], selected, bounds).is_none());
    }
}
