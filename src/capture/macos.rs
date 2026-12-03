// macOS screen capture (experimental).
//
// Captures each active display with CGDisplayCreateImage. macOS 10.15 and
// later require Screen Recording permission; without it the system returns
// only the wallpaper, so permission is checked first and a clear error is
// returned instead of a misleading image.

use super::{bgrx_rows_to_rgba, CaptureError, CapturedScreen, ScreenCapture};

use core_graphics::display::CGDisplay;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

pub struct MacCapturer;

impl MacCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        Ok(Self)
    }
}

impl ScreenCapture for MacCapturer {
    fn capture_all_screens(&self) -> Result<Vec<CapturedScreen>, CaptureError> {
        // SAFETY: both functions take no arguments and only read or prompt
        // for the calling process's TCC state.
        let allowed = unsafe { CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() };
        if !allowed {
            return Err(CaptureError::PlatformError(
                "Screen Recording permission is off. Allow Snipping Tool UL in System Settings > \
                 Privacy & Security > Screen Recording, then reopen it."
                    .to_string(),
            ));
        }
        let main = CGDisplay::main().id;
        let mut ids = CGDisplay::active_displays().map_err(|e| {
            CaptureError::PlatformError(format!("Could not list displays (CGError {e})"))
        })?;
        // The main display first, like the primary screen on Windows.
        ids.sort_by_key(|&id| id != main);
        let mut screens = Vec::with_capacity(ids.len());
        for id in ids {
            screens.push(capture_display(CGDisplay::new(id))?);
        }
        if screens.is_empty() {
            return Err(CaptureError::NoDisplay);
        }
        Ok(screens)
    }
}

fn capture_display(display: CGDisplay) -> Result<CapturedScreen, CaptureError> {
    let image = display.image().ok_or_else(|| {
        CaptureError::PlatformError(format!("Display {} returned no image", display.id))
    })?;
    if image.bits_per_pixel() != 32 {
        return Err(CaptureError::PlatformError(format!(
            "Unsupported display pixel format: {} bits per pixel",
            image.bits_per_pixel()
        )));
    }
    let (w, h, stride) = (image.width(), image.height(), image.bytes_per_row());
    let data = image.data();
    let pixels = bgrx_rows_to_rgba(data.bytes(), w, h, stride)?;
    // Bounds are in points; the image is in pixels (2x on Retina).
    let bounds = display.bounds();
    let scale = if bounds.size.width > 0.0 {
        w as f64 / bounds.size.width
    } else {
        1.0
    };
    Ok(CapturedScreen {
        pixels,
        width: w as u32,
        height: h as u32,
        x_offset: (bounds.origin.x * scale).round() as i32,
        y_offset: (bounds.origin.y * scale).round() as i32,
        scale_factor: scale,
    })
}
