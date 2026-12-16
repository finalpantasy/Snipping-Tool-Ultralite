#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "windows")]
pub use windows::{
    capture_dc_region, capture_frozen_desktop, capture_region, initialize_dpi, monitor_rects,
    virtual_bounds, BgraSnapshot,
};

/// Physical virtual-desktop coordinates, including negative monitor origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    pub fn between(a: (i32, i32), b: (i32, i32)) -> Self {
        Self {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            width: a.0.abs_diff(b.0),
            height: a.1.abs_diff(b.1),
        }
    }

    pub fn intersect(self, bounds: Self) -> Option<Self> {
        let x = i64::from(self.x).max(i64::from(bounds.x));
        let y = i64::from(self.y).max(i64::from(bounds.y));
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(bounds.x) + i64::from(bounds.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(bounds.y) + i64::from(bounds.height));
        (right > x && bottom > y).then_some(Self {
            x: x as i32,
            y: y as i32,
            width: (right - x) as u32,
            height: (bottom - y) as u32,
        })
    }

    /// True when every pixel lies on one of the (non-overlapping) monitors.
    /// The virtual-desktop box alone also contains gaps between monitors of
    /// different sizes, which capture as black.
    pub fn covered_by(self, monitors: &[ScreenRect]) -> bool {
        let area = u64::from(self.width) * u64::from(self.height);
        let covered: u64 = monitors
            .iter()
            .filter_map(|m| self.intersect(*m))
            .map(|r| u64::from(r.width) * u64::from(r.height))
            .sum();
        area > 0 && covered == area
    }
}

impl std::str::FromStr for ScreenRect {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parts: Vec<_> = value.split(',').map(str::trim).collect();
        if parts.len() != 4 {
            return Err("Use physical x,y,width,height".into());
        }
        let rect = Self {
            x: parts[0].parse().map_err(|_| "Invalid x")?,
            y: parts[1].parse().map_err(|_| "Invalid y")?,
            width: parts[2].parse().map_err(|_| "Invalid width")?,
            height: parts[3].parse().map_err(|_| "Invalid height")?,
        };
        if rect.width == 0 || rect.height == 0 {
            return Err("Region dimensions must be positive".into());
        }
        Ok(rect)
    }
}

#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
mod wayland;

/// A captured screen's pixel data and metadata.
#[derive(Debug, Clone)]
pub struct CapturedScreen {
    /// RGBA8 pixels, row-major order.
    pub pixels: Vec<u8>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// X offset of this screen in virtual-desktop coordinates.
    pub x_offset: i32,
    /// Y offset of this screen in virtual-desktop coordinates.
    pub y_offset: i32,
    /// Display scale factor (e.g. 1.0, 1.25, 1.5, 2.0).
    pub scale_factor: f64,
}

impl CapturedScreen {
    pub fn bounds(&self) -> ScreenRect {
        ScreenRect {
            x: self.x_offset,
            y: self.y_offset,
            width: self.width,
            height: self.height,
        }
    }

    /// Consume a frozen desktop, retaining only the selected physical pixels.
    /// No new desktop read occurs here. A full-screen selection reuses its buffer.
    pub fn into_region(self, region: ScreenRect) -> Result<Self, CaptureError> {
        let invalid = || CaptureError::PlatformError("Invalid snapshot pixels".into());
        let stride = (self.width as usize).checked_mul(4).ok_or_else(invalid)?;
        let expected = stride
            .checked_mul(self.height as usize)
            .ok_or_else(invalid)?;
        if self.width == 0 || self.height == 0 || expected != self.pixels.len() {
            return Err(invalid());
        }
        let bounds = self.bounds();
        let region = region.intersect(bounds).ok_or(CaptureError::NoDisplay)?;
        if region == bounds {
            return Ok(self);
        }
        let row_bytes = (region.width as usize).checked_mul(4).ok_or_else(invalid)?;
        let len = row_bytes
            .checked_mul(region.height as usize)
            .ok_or_else(invalid)?;
        let x = (i64::from(region.x) - i64::from(bounds.x)) as usize;
        let y = (i64::from(region.y) - i64::from(bounds.y)) as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).map_err(|_| {
            CaptureError::PlatformError("Not enough memory for selected image".into())
        })?;
        for row in y..y + region.height as usize {
            let offset = row * stride + x * 4;
            pixels.extend_from_slice(&self.pixels[offset..offset + row_bytes]);
        }
        Ok(Self {
            pixels,
            width: region.width,
            height: region.height,
            x_offset: region.x,
            y_offset: region.y,
            scale_factor: self.scale_factor,
        })
    }
}

/// Errors that can occur during screen capture.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("Permission denied")]
    PermissionDenied,
    #[error("No display available")]
    NoDisplay,
    #[error("Platform error: {0}")]
    PlatformError(String),
}

/// Trait for platform-specific screen capture implementations.
pub trait ScreenCapture {
    /// Capture all connected screens and return their pixel data.
    fn capture_all_screens(&self) -> Result<Vec<CapturedScreen>, CaptureError>;
}

/// Create a platform-appropriate screen capturer.
pub fn create_capturer() -> Result<Box<dyn ScreenCapture>, CaptureError> {
    #[cfg(target_os = "windows")]
    {
        Ok(Box::new(windows::WindowsCapturer::new()))
    }

    #[cfg(target_os = "linux")]
    {
        // X11 only. Under Wayland, XWayland returns a black or partial
        // image, so say so instead of showing a wrong snip. Portal capture
        // is not implemented yet (capture/wayland.rs).
        if wayland_session() && std::env::var_os("SNIPPING_TOOL_UL_FORCE_X11").is_none() {
            return Err(CaptureError::PlatformError(
                "Wayland sessions are not supported yet. Log out and choose an X11 (Xorg) \
                 session, then try again."
                    .to_string(),
            ));
        }
        Ok(Box::new(x11::X11Capturer::new()?))
    }

    #[cfg(target_os = "macos")]
    {
        Ok(Box::new(macos::MacCapturer::new()?))
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Err(CaptureError::PlatformError(
            "Unsupported platform".to_string(),
        ))
    }
}

/// Convert 32-bit little-endian rows with the alpha byte skipped (B, G, R, X
/// in memory, as macOS display images use) to opaque RGBA. Rows may be
/// padded beyond `w * 4`.
pub fn bgrx_rows_to_rgba(
    data: &[u8],
    w: usize,
    h: usize,
    stride: usize,
) -> Result<Vec<u8>, CaptureError> {
    if w == 0 || h == 0 {
        return Err(CaptureError::NoDisplay);
    }
    if stride < w * 4 || data.len() < stride * (h - 1) + w * 4 {
        return Err(CaptureError::PlatformError(
            "Display image buffer is smaller than its size".to_string(),
        ));
    }
    let mut pixels = vec![0u8; w * h * 4];
    for (y, dst_row) in pixels.chunks_exact_mut(w * 4).enumerate() {
        let src_row = &data[y * stride..y * stride + w * 4];
        for (d, s) in dst_row.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
    }
    Ok(pixels)
}

#[cfg(test)]
mod bgrx_tests {
    use super::bgrx_rows_to_rgba;

    #[test]
    fn padded_bgrx_rows_become_opaque_rgba() {
        // 2x2 image, stride 12 (4 bytes of row padding), X bytes set to 0.
        let data = [
            1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 9, 9, //
            7, 8, 9, 0, 10, 11, 12, 0,
        ];
        let rgba = bgrx_rows_to_rgba(&data, 2, 2, 12).unwrap();
        assert_eq!(
            rgba,
            [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]
        );
    }

    #[test]
    fn short_or_empty_buffers_are_errors_not_panics() {
        assert!(bgrx_rows_to_rgba(&[0; 15], 2, 2, 8).is_err());
        assert!(bgrx_rows_to_rgba(&[0; 8], 2, 1, 4).is_err());
        assert!(bgrx_rows_to_rgba(&[], 0, 0, 0).is_err());
    }
}

/// The desktop session is Wayland (with or without XWayland).
#[cfg(target_os = "linux")]
pub fn wayland_session() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"))
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}
