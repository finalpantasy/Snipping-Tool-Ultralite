//! X11 MIT-SHM 1.2 capture. The server and this process share three anonymous
//! mappings. No process-global SysV segments survive a crash.
use super::union;
use crate::{args::Region, Result};
use std::{fs::File, io, os::fd::AsRawFd, ptr, slice};
use ul_record::Rect;
use x11rb::{
    connection::Connection,
    cookie::Cookie,
    protocol::{
        damage::{ConnectionExt as _, ReportLevel},
        shm::{ConnectionExt as _, GetImageReply},
        xfixes::{ConnectionExt as _, GetCursorImageReply},
        xproto::{ImageFormat, ImageOrder, VisualClass},
    },
    rust_connection::RustConnection,
};

pub struct Surface {
    id: u32,
    ptr: *mut u8,
    len: usize,
}

// SAFETY: No reference outlives the synchronous MIT-SHM reply. Only the
// reader owns the X11 connection. Each mapping has one owner at a time.
unsafe impl Send for Surface {}

impl Surface {
    /// An X server faulting in thousands of fresh 4K pages during GetImage
    /// can block all desktop updates. Populate them before the recording clock.
    pub fn warm(&mut self) {
        // SAFETY: advice covers the live shared mapping. Unsupported kernels
        // fall back to ordinary demand paging, without affecting correctness.
        unsafe {
            libc::madvise(self.ptr.cast(), self.len, libc::MADV_POPULATE_WRITE);
        }
    }
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is live and initialized. The server writes only
        // in Device::read with exclusive access, before its synchronous reply.
        unsafe { slice::from_raw_parts(self.ptr, self.len) }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and this surface is exclusively borrowed.
        unsafe { slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: this surface owns the entire mmap until this point.
        unsafe {
            libc::munmap(self.ptr.cast(), self.len);
        }
    }
}

pub struct Device {
    c: RustConnection,
    root: u32,
    region: Region,
    damage: Option<(u32, u32)>,
    cursor: bool,
    last_dirty: Rect,
    stable: bool,
    pointer: Option<(i16, i16, u32, Rect)>,
}

impl Device {
    pub fn open(request: Option<Region>, cursor: bool) -> Result<(Self, Region)> {
        let (c, s) = x11rb::connect(None)?;
        let setup = c.setup();
        let screen = &setup.roots[s];
        let root = screen.root;
        let bounds = Region {
            x: 0,
            y: 0,
            w: screen.width_in_pixels as usize,
            h: screen.height_in_pixels as usize,
        };
        let region = request.unwrap_or(bounds);
        if !bounds.contains(region)
            || !ul_record::valid_dimensions(region.w, region.h)
            || region.x as usize + region.w > 32768
            || region.y as usize + region.h > 32768
        {
            return Err("Region outside the X11 screen or unsupported dimensions".into());
        }
        let rgb = screen
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .any(|v| {
                v.visual_id == screen.root_visual
                    && v.class == VisualClass::TRUE_COLOR
                    && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)
            });
        if screen.root_depth != 24
            || !rgb
            || setup.image_byte_order != ImageOrder::LSB_FIRST
            || !setup
                .pixmap_formats
                .iter()
                .any(|f| f.depth == 24 && f.bits_per_pixel == 32)
        {
            return Err("This build requires a 24-bit TrueColor BGRX X11 display".into());
        }
        let version = c.shm_query_version()?.reply()?;
        if (version.major_version, version.minor_version) < (1, 2) {
            return Err("Local MIT-SHM 1.2 is required".into());
        }
        let fixes = c
            .xfixes_query_version(5, 0)
            .map(|v| v.reply().ok())
            .ok()
            .flatten();
        if cursor && fixes.is_none() {
            return Err("Pointer capture needs XFixes".into());
        }
        let damage = if fixes.is_some_and(|v| v.major_version >= 2) {
            Self::track_damage(&c, root).ok()
        } else {
            None
        };
        Ok((
            Self {
                c,
                root,
                region,
                damage,
                cursor,
                last_dirty: Rect::screen(0, 0),
                stable: false,
                pointer: None,
            },
            region,
        ))
    }

    fn track_damage(c: &RustConnection, root: u32) -> Result<(u32, u32)> {
        c.damage_query_version(1, 1)?.reply()?;
        let damage = c.generate_id()?;
        let parts = c.generate_id()?;
        c.xfixes_create_region(parts, &[])?.check()?;
        c.damage_create(damage, root, ReportLevel::NON_EMPTY)?
            .check()?;
        Ok((damage, parts))
    }

    pub fn surface(&self) -> Result<Surface> {
        let id = self.c.generate_id()?;
        let len = self.region.w * self.region.h * 4;
        let reply = self.c.shm_create_segment(id, len as u32, false)?.reply()?;
        let file = File::from(reply.shm_fd);
        if file.metadata()?.len() < len as u64 {
            return Err("Short MIT-SHM segment".into());
        }
        // SAFETY: verified file length, writable shared mapping, no fixed address.
        let base = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if base == libc::MAP_FAILED {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Surface {
            id,
            ptr: base.cast(),
            len,
        })
    }

    fn get(&self, id: u32, area: Rect) -> Result<Cookie<'_, RustConnection, GetImageReply>> {
        Ok(self.c.shm_get_image(
            self.root,
            (self.region.x + area.x as i32) as i16,
            (self.region.y + area.y as i32) as i16,
            area.w as u16,
            area.h as u16,
            u32::MAX,
            ImageFormat::Z_PIXMAP.into(),
            id,
            0,
        )?)
    }

    pub fn read(&mut self, surface: &mut Surface, force: bool) -> Result<Rect> {
        let r = self.region;
        let full = Rect::screen(r.w, r.h);
        // Subtract first. Changes during and after the read are also tracked
        // on the next tick. Batch the requests on a single X11 round trip.
        let region = if let Some((id, parts)) = self.damage {
            self.c.damage_subtract(id, x11rb::NONE, parts)?;
            Some(self.c.xfixes_fetch_region(parts)?)
        } else {
            None
        };
        let pointer = if self.cursor {
            Some(self.c.xfixes_get_cursor_image()?)
        } else {
            None
        };
        let predicted = if force || region.is_none() {
            full
        } else if self.stable {
            self.last_dirty
        } else {
            Rect::screen(0, 0)
        };
        let early = if predicted.w > 0 {
            Some(self.get(surface.id, predicted)?)
        } else {
            None
        };
        let mut dirty = if let Some(reply) = region {
            let rect = reply.reply()?.extents;
            clip(r, rect.x as i32, rect.y as i32, rect.width, rect.height)
        } else {
            full
        };
        let cursor = pointer.map(|p| p.reply()).transpose()?;
        let mut state = None;
        if let Some(ref c) = cursor {
            let bounds = clip(
                r,
                c.x as i32 - c.xhot as i32,
                c.y as i32 - c.yhot as i32,
                c.width,
                c.height,
            );
            state = Some((c.x, c.y, c.cursor_serial, bounds));
            if state != self.pointer {
                if let Some((_, _, _, old)) = self.pointer {
                    dirty = union(dirty, old);
                }
                dirty = union(dirty, bounds);
            }
        }
        if let Some(reply) = early.map(|c| c.reply()).transpose()? {
            validate(reply, predicted)?;
        }
        while let Some(event) = self.c.poll_for_event()? {
            if let x11rb::protocol::Event::Error(err) = event {
                return Err(format!("X11 error: {err:?}").into());
            }
        }
        // A wrong prediction never excludes pixels. Request the complete
        // actual damage if the first read missed even a single tile.
        let area = if force || (predicted.w > 0 && union(predicted, dirty) == predicted) {
            predicted
        } else {
            if dirty.w > 0 {
                validate(self.get(surface.id, dirty)?.reply()?, dirty)?;
            }
            dirty
        };
        self.pointer = state;
        self.stable = dirty == self.last_dirty;
        self.last_dirty = dirty;
        if let Some(c) = cursor {
            let patch = Region {
                x: r.x + area.x as i32,
                y: r.y + area.y as i32,
                w: area.w,
                h: area.h,
            };
            draw_cursor(surface.bytes_mut(), patch, c);
        }
        Ok(area)
    }
}

fn validate(reply: GetImageReply, r: Rect) -> Result<()> {
    if reply.size as usize != r.w * r.h * 4 || reply.depth != 24 {
        return Err("X11 display format changed".into());
    }
    Ok(())
}

fn clip(r: Region, x: i32, y: i32, w: u16, h: u16) -> Rect {
    super::damage_rect(r, x, y, x + w as i32, y + h as i32)
}

fn draw_cursor(frame: &mut [u8], r: Region, c: GetCursorImageReply) {
    let left = c.x as i32 - c.xhot as i32 - r.x;
    let top = c.y as i32 - c.yhot as i32 - r.y;
    for dy in 0..c.height as i32 {
        let y = top + dy;
        if y < 0 || y >= r.h as i32 {
            continue;
        }
        for dx in 0..c.width as i32 {
            let x = left + dx;
            if x < 0 || x >= r.w as i32 {
                continue;
            }
            let src = c.cursor_image[dy as usize * c.width as usize + dx as usize].to_le_bytes();
            let at = (y as usize * r.w + x as usize) * 4;
            // XFixes supplies premultiplied ARGB.
            for i in 0..3 {
                frame[at + i] = src[i].saturating_add(
                    ((frame[at + i] as u16 * (255 - src[3] as u16) + 127) / 255) as u8,
                );
            }
        }
    }
}
