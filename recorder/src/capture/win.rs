//! Windows CPU capture. Top-down 32-bit DIBs stay selected in their own DCs
//! for the entire session, so a frame requires one BitBlt and no GetDIBits.
use crate::{args::Region, Result};
use std::{
    io,
    mem::{size_of, zeroed},
    ptr::null_mut,
    slice,
};
use ul_record::Rect;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{
        HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        WindowsAndMessaging::*,
    },
};

#[path = "dxgi.rs"]
mod dxgi;

pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    ptr: *mut u8,
    len: usize,
}

// SAFETY: GdiFlush completes before transfer. The compatible DC uses a
// non-null source and is never accessed concurrently. The thread that owns
// the screen DC outlives both workers and releases the screen DC itself.
unsafe impl Send for Surface {}

impl Surface {
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: bitmap storage is stable until Drop, initialized at creation
        // and synchronized with GdiFlush after every write.
        unsafe { slice::from_raw_parts(self.ptr, self.len) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, with exclusive access to this surface.
        unsafe { slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: restore the original selection before freeing the two owned objects.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub struct Device {
    screen: HDC,
    region: Region,
    cursor: bool,
    duplication: Option<dxgi::Duplication>,
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: this thread owns the matching GetDC(NULL) reference.
        unsafe {
            ReleaseDC(null_mut(), self.screen);
        }
    }
}

impl Device {
    pub fn open(request: Option<Region>, cursor: bool) -> Result<(Self, Region)> {
        // SAFETY: DPI awareness must precede requesting screen coordinates.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let bounds = Region {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                w: GetSystemMetrics(SM_CXVIRTUALSCREEN) as usize,
                h: GetSystemMetrics(SM_CYVIRTUALSCREEN) as usize,
            };
            let region = request.unwrap_or_else(|| Region {
                x: 0,
                y: 0,
                w: GetSystemMetrics(SM_CXSCREEN) as usize,
                h: GetSystemMetrics(SM_CYSCREEN) as usize,
            });
            if !ul_record::valid_dimensions(region.w, region.h) || !bounds.contains(region) {
                return Err("Region outside the virtual desktop or unsupported dimensions".into());
            }
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            Ok((
                Self {
                    screen,
                    region,
                    cursor,
                    duplication: None,
                },
                region,
            ))
        }
    }

    pub fn with_duplication(mut self) -> Result<Self> {
        self.duplication = Some(dxgi::Duplication::open(self.region).map_err(|e| {
            format!("Desktop Duplication unavailable ({e}). Retry without --dxgi.")
        })?);
        Ok(self)
    }

    pub fn surface(&self) -> Result<Surface> {
        let r = self.region;
        let len = r.w * r.h * 4;
        // SAFETY: sizes are checked above. BI_RGB 32-bit scanlines are already
        // DWORD aligned. A negative height places the first row at the top.
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = r.w as i32;
            info.bmiHeader.biHeight = -(r.h as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let dc = CreateCompatibleDC(self.screen);
            if dc.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(self.screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                let error = io::Error::last_os_error();
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return Err(error.into());
            }
            let old = SelectObject(dc, bitmap);
            if old.is_null() || old as isize == -1 {
                let error = io::Error::last_os_error();
                DeleteObject(bitmap);
                DeleteDC(dc);
                return Err(error.into());
            }
            bits.cast::<u8>().write_bytes(0, len);
            Ok(Surface {
                dc,
                bitmap,
                old,
                ptr: bits.cast(),
                len,
            })
        }
    }

    pub fn read(&mut self, surface: &mut Surface, first: bool) -> Result<Rect> {
        if let Some(ref mut d) = self.duplication {
            return d.read(surface.bytes_mut(), first);
        }
        let r = self.region;
        // SAFETY: the destination DIB covers exactly the requested area.
        unsafe {
            if BitBlt(
                surface.dc,
                0,
                0,
                r.w as i32,
                r.h as i32,
                self.screen,
                r.x,
                r.y,
                SRCCOPY | CAPTUREBLT,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            if self.cursor {
                draw_cursor(surface.dc, r);
            }
            if GdiFlush() == 0 {
                return Err("Windows failed to finish copying the screen".into());
            }
        }
        Ok(Rect::screen(r.w, r.h))
    }
}

fn draw_cursor(dc: HDC, r: Region) {
    // SAFETY: the system owns hCursor. GetIconInfo gives us copies of the
    // masks even for a shared cursor. Dispose of both on every success path.
    unsafe {
        let mut c: CURSORINFO = zeroed();
        c.cbSize = size_of::<CURSORINFO>() as u32;
        if GetCursorInfo(&mut c) == 0 || c.flags & CURSOR_SHOWING == 0 {
            return;
        }
        let mut icon: ICONINFO = zeroed();
        if GetIconInfo(c.hCursor, &mut icon) == 0 {
            return;
        }
        DrawIconEx(
            dc,
            c.ptScreenPos.x - r.x - icon.xHotspot as i32,
            c.ptScreenPos.y - r.y - icon.yHotspot as i32,
            c.hCursor,
            0,
            0,
            0,
            null_mut(),
            DI_NORMAL,
        );
        if !icon.hbmMask.is_null() {
            DeleteObject(icon.hbmMask);
        }
        if !icon.hbmColor.is_null() {
            DeleteObject(icon.hbmColor);
        }
    }
}
