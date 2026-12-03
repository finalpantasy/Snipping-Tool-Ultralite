//! The region capture route before the latency pass (3 December 2026): a
//! zero-filled Vec, BitBlt into a device-compatible bitmap, GetDIBits into the
//! Vec, then a separate BGRA to RGBA pass. The screen DC is a parameter, so
//! tests and benchmarks drive it with a synthetic memory DC.
use snipping_tool_ul::capture::{CaptureError, CapturedScreen, ScreenRect};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, SRCCOPY,
};

/// # Safety
/// `hdc_screen` must be a valid device context.
pub unsafe fn capture_rect_before(
    hdc_screen: HDC,
    rect: ScreenRect,
    scale_factor: f64,
) -> Result<CapturedScreen, CaptureError> {
    let x = rect.x;
    let y = rect.y;
    let width = i32::try_from(rect.width).map_err(|_| CaptureError::NoDisplay)?;
    let height = i32::try_from(rect.height).map_err(|_| CaptureError::NoDisplay)?;
    if width <= 0 || height <= 0 {
        return Err(CaptureError::NoDisplay);
    }
    let buf_size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| CaptureError::PlatformError("Screen image is too large".into()))?;
    let mut bgra_pixels = Vec::new();
    bgra_pixels
        .try_reserve_exact(buf_size)
        .map_err(|_| CaptureError::PlatformError("Not enough memory for screen snapshot".into()))?;
    bgra_pixels.resize(buf_size, 0u8);

    let hdc_mem = CreateCompatibleDC(hdc_screen);
    if hdc_mem.is_invalid() {
        return Err(CaptureError::PlatformError(
            "Failed to create compatible DC".to_string(),
        ));
    }
    let hbm = CreateCompatibleBitmap(hdc_screen, width, height);
    if hbm.is_invalid() {
        let _ = DeleteDC(hdc_mem);
        return Err(CaptureError::PlatformError(
            "Failed to create bitmap".to_string(),
        ));
    }
    let old_bm = SelectObject(hdc_mem, hbm);
    let blt_result = BitBlt(
        hdc_mem,
        0,
        0,
        width,
        height,
        hdc_screen,
        x,
        y,
        SRCCOPY | CAPTUREBLT,
    );
    if blt_result.is_err() {
        SelectObject(hdc_mem, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        return Err(CaptureError::PlatformError("BitBlt failed".to_string()));
    }
    SelectObject(hdc_mem, old_bm);
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let lines = GetDIBits(
        hdc_mem,
        hbm,
        0,
        height as u32,
        Some(bgra_pixels.as_mut_ptr() as *mut _),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    SelectObject(hdc_mem, old_bm);
    let _ = DeleteObject(hbm);
    let _ = DeleteDC(hdc_mem);
    if lines != height {
        return Err(CaptureError::PlatformError(
            "GetDIBits returned an incomplete image".to_string(),
        ));
    }
    for chunk in bgra_pixels.chunks_exact_mut(4) {
        chunk.swap(0, 2);
        chunk[3] = 255;
    }
    Ok(CapturedScreen {
        pixels: bgra_pixels,
        width: width as u32,
        height: height as u32,
        x_offset: x,
        y_offset: y,
        scale_factor,
    })
}
