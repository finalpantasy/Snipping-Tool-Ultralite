use crate::args::Region;
use ul_record::{Rect, TILE};
#[cfg(target_os = "linux")]
#[path = "x11.rs"]
mod platform;
#[cfg(windows)]
#[path = "win.rs"]
mod platform;
pub use platform::{Device, Surface};

/// Commit a packed dirty patch after all its motion vectors have been read.
pub fn patch(previous: &mut Surface, current: &Surface, r: Rect, w: usize) {
    if r.w > 0 && r.h > 0 {
        let pitch = w * 4;
        let src = current.bytes();
        let dst = previous.bytes_mut();
        for row in 0..r.h {
            let p = (r.y + row) * pitch + r.x * 4;
            let q = row * r.w * 4;
            dst[p..p + r.w * 4].copy_from_slice(&src[q..q + r.w * 4]);
        }
    }
}

/// Intersect in physical coordinates first. Expand to encoder blocks only
/// inside the crop, including when an output starts at a negative coordinate.
fn damage_rect(r: Region, left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    let local =
        |v: i32, origin: i32, max: usize| (v as i64 - origin as i64).clamp(0, max as i64) as usize;
    let x = local(left, r.x, r.w);
    let y = local(top, r.y, r.h);
    let right = local(right, r.x, r.w);
    let bottom = local(bottom, r.y, r.h);
    if x >= right || y >= bottom {
        return Rect::screen(0, 0);
    }
    let x = x / TILE * TILE;
    let y = y / TILE * TILE;
    Rect {
        x,
        y,
        w: right.next_multiple_of(TILE).min(r.w) - x,
        h: bottom.next_multiple_of(TILE).min(r.h) - y,
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    if a.w == 0 {
        return b;
    }
    if b.w == 0 {
        return a;
    }
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// # Safety
/// The mapped source must be live, contain at least area.y + area.h rows
/// and share no storage with dest. Pitch can include uninitialized padding.
#[cfg(any(windows, test))]
unsafe fn pack_mapped(
    source: *const u8,
    pitch: usize,
    area: Rect,
    dest: &mut [u8],
) -> std::io::Result<()> {
    let bytes = area.w * 4;
    if source.is_null()
        || pitch < (area.x + area.w) * 4
        || dest.len() < area.h * bytes
        || bytes == 0
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid staging texture stride",
        ));
    }
    let rows = &mut dest[..area.h * bytes];
    for (y, row) in rows.chunks_exact_mut(bytes).enumerate() {
        let offset = (area.y + y) * pitch + area.x * 4;
        // SAFETY: the surface contract covers the rows and the stride
        // check covers all active pixels. No padding is read.
        unsafe {
            std::ptr::copy_nonoverlapping(source.add(offset), row.as_mut_ptr(), bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Region;

    #[test]
    fn clip_dirty_rectangles_to_tile_grid_on_a_negative_monitor() {
        let r = Region {
            x: -1024,
            y: -8,
            w: 145,
            h: 99,
        };
        assert_eq!(
            damage_rect(r, -2000, -12, -1023, -7),
            Rect::screen(TILE, TILE)
        );
        assert_eq!(
            damage_rect(r, -880, 90, 500, 500),
            Rect {
                x: 144,
                y: 96,
                w: 1,
                h: 3
            }
        );
        assert_eq!(damage_rect(r, -879, 5, 0, 200), Rect::screen(0, 0));
        assert_eq!(
            damage_rect(r, i32::MIN, i32::MIN, i32::MAX, i32::MAX),
            Rect::screen(145, 99)
        );
        assert_eq!(damage_rect(r, -900, 12, -900, 40), Rect::screen(0, 0));
    }

    #[test]
    fn union_includes_the_vacated_and_new_rectangles() {
        let a = Rect {
            x: 32,
            y: 0,
            w: 32,
            h: 32,
        };
        let b = Rect {
            x: 96,
            y: 64,
            w: 4,
            h: 12,
        };
        assert_eq!(
            union(a, b),
            Rect {
                x: 32,
                y: 0,
                w: 68,
                h: 76
            }
        );
        assert_eq!(union(Rect::screen(0, 0), a), a);
        assert_eq!(union(b, Rect::screen(0, 0)), b);
    }

    #[test]
    fn mapped_stride_padding_never_enters_the_encoded_patch() {
        let source = (0..96).collect::<Vec<u8>>();
        let mut result = [255; 24];
        let area = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        // SAFETY: source has three complete rows of 32 bytes each.
        unsafe {
            pack_mapped(source.as_ptr(), 32, area, &mut result).unwrap();
        }
        assert_eq!(result[..8], source[36..44]);
        assert_eq!(result[8..16], source[68..76]);
        assert_eq!(result[16..], [255; 8]);
        // SAFETY: both layouts must be rejected before reading.
        unsafe {
            assert!(pack_mapped(source.as_ptr(), 8, area, &mut result).is_err());
            assert!(pack_mapped(source.as_ptr(), 32, area, &mut result[..8]).is_err());
        }
    }
}
