//! Latency pass, 3 December 2026: each faster route must produce the same
//! pixels as the route it replaced. Generated pixels and memory DCs only: no
//! window, desktop capture or clipboard access.
use snipping_tool_ul::{
    capture::CapturedScreen, config::Config, editor_ui::EditorUi, state::OverlayState,
};

fn state() -> OverlayState {
    let (w, h) = (640u32, 360u32);
    let mut o = OverlayState::new(
        CapturedScreen {
            pixels: vec![200; (w * h * 4) as usize],
            width: w,
            height: h,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        },
        &Config::default(),
    );
    o.preview_mode = true;
    o.canvas_height = h;
    o
}

fn controls(ui: &EditorUi, dpi: f32) -> Vec<u8> {
    let mut frame = tiny_skia::Pixmap::new((940. * dpi) as u32, (612. * dpi) as u32).unwrap();
    frame.fill(tiny_skia::Color::from_rgba8(30, 60, 90, 255));
    ui.draw_controls(&mut frame, dpi, &mut state(), 1.);
    frame.data().to_vec()
}

/// A new snip's editor keeps the previous editor's icon cache (main.rs
/// open_preview). Cached icons must draw exactly what fresh ones draw, at the
/// same DPI and after a DPI change.
#[test]
fn editor_controls_with_carried_icon_cache_match_a_fresh_editor() {
    let config = Config::default();
    for (first_dpi, next_dpi) in [(1., 1.), (1.5, 1.), (1., 1.25), (2., 2.)] {
        let mut previous = EditorUi::new(&config);
        controls(&previous, first_dpi);
        let icons = std::mem::take(&mut previous.header.icons);
        let mut carried = EditorUi::new(&config);
        carried.header.icons = icons;
        let fresh = EditorUi::new(&config);
        assert_eq!(
            controls(&carried, next_dpi),
            controls(&fresh, next_dpi),
            "first {first_dpi}x, then {next_dpi}x"
        );
    }
}

#[cfg(target_os = "windows")]
#[path = "support/capture_rect_before.rs"]
mod before;

#[cfg(target_os = "windows")]
mod capture {
    use super::before;
    use snipping_tool_ul::capture::{capture_dc_region, ScreenRect};
    use windows::Win32::Graphics::Gdi::*;

    /// A memory DC holding a DIB section of noise, the fourth byte included:
    /// GDI leaves it undefined, so both routes must force alpha to 255.
    struct Source {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
    }
    impl Source {
        fn new(width: u32, height: u32, bits_per_pixel: u16) -> Self {
            unsafe {
                let dc = CreateCompatibleDC(None);
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width as i32,
                        biHeight: -(height as i32),
                        biPlanes: 1,
                        biBitCount: bits_per_pixel,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bitmap =
                    CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                let old = SelectObject(dc, bitmap);
                let stride = (width as usize * bits_per_pixel as usize).div_ceil(32) * 4;
                let mut s = 0x2545_F491u32;
                for b in std::slice::from_raw_parts_mut(bits.cast::<u8>(), stride * height as usize)
                {
                    s ^= s << 13;
                    s ^= s >> 17;
                    s ^= s << 5;
                    *b = s as u8;
                }
                Self { dc, bitmap, old }
            }
        }
    }
    impl Drop for Source {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bitmap);
                let _ = DeleteDC(self.dc);
            }
        }
    }

    #[test]
    fn region_capture_matches_the_previous_ddb_route() {
        // 32 bpp like every DWM desktop, plus 24 bpp so a format conversion
        // inside GDI is covered too.
        for bits in [32, 24] {
            let source = Source::new(301, 203, bits);
            for rect in [
                ScreenRect {
                    x: 0,
                    y: 0,
                    width: 301,
                    height: 203,
                },
                ScreenRect {
                    x: 17,
                    y: 9,
                    width: 1,
                    height: 1,
                },
                ScreenRect {
                    x: 3,
                    y: 150,
                    width: 297,
                    height: 53,
                },
                ScreenRect {
                    x: 250,
                    y: 1,
                    width: 51,
                    height: 199,
                },
            ] {
                let (old, new) = unsafe {
                    (
                        before::capture_rect_before(source.dc, rect, 1.25).unwrap(),
                        capture_dc_region(source.dc, rect, 1.25).unwrap(),
                    )
                };
                assert_eq!(
                    (new.width, new.height, new.x_offset, new.y_offset),
                    (old.width, old.height, old.x_offset, old.y_offset),
                    "{bits} bpp {rect:?}"
                );
                assert_eq!(new.scale_factor, old.scale_factor);
                assert!(new.pixels.chunks_exact(4).all(|p| p[3] == 255));
                assert!(new.pixels == old.pixels, "{bits} bpp {rect:?}");
            }
        }
    }

    #[test]
    fn empty_region_is_rejected_like_before() {
        let source = Source::new(8, 8, 32);
        let rect = ScreenRect {
            x: 0,
            y: 0,
            width: 0,
            height: 4,
        };
        unsafe {
            assert!(before::capture_rect_before(source.dc, rect, 1.).is_err());
            assert!(capture_dc_region(source.dc, rect, 1.).is_err());
        }
    }
}
