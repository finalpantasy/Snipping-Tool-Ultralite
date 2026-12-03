//! Lucide Icons (ISC, with Feather-derived MIT icons), stroked with tiny-skia.
//!
//! The SVG sources live in `icons/svg.rs`; `examples/bake_icons.rs` turns them
//! into the path data in `icons/paths.rs`, so no SVG is parsed at run time.
//! Icons are rendered to a `tiny_skia::Pixmap` on first use and cached.

use std::collections::HashMap;

mod paths;
#[cfg(test)]
mod svg;

/// Stroke the baked icon `index` at `size` pixels in an opaque color. This is
/// the draw resvg made for each SVG element: 2 px wide in the 24 px box, round
/// caps and joins, the SVG default miter limit, anti-aliased source-over.
fn render_icon(index: usize, size: u32, (r, g, b): (u8, u8, u8)) -> Option<tiny_skia::Pixmap> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    let stroke = tiny_skia::Stroke {
        width: 2.,
        miter_limit: 4.,
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        dash: None,
    };
    let scale = size as f32 / 24.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    for part in paths::ICONS[index] {
        let mut builder =
            tiny_skia::PathBuilder::with_capacity(part.verbs.len(), part.points.len() / 2);
        let mut p = part.points.chunks_exact(2).map(|p| (p[0], p[1]));
        let mut next = || p.next().expect("baked icon points");
        for verb in part.verbs {
            match verb {
                0 => {
                    let (x, y) = next();
                    builder.move_to(x, y);
                }
                1 => {
                    let (x, y) = next();
                    builder.line_to(x, y);
                }
                2 => {
                    let ((x1, y1), (x, y)) = (next(), next());
                    builder.quad_to(x1, y1, x, y);
                }
                3 => {
                    let ((x1, y1), (x2, y2), (x, y)) = (next(), next(), next());
                    builder.cubic_to(x1, y1, x2, y2, x, y);
                }
                _ => builder.close(),
            }
        }
        if let Some(path) = builder.finish() {
            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
        }
    }
    Some(pixmap)
}

/// `#rrggbb`, the only form callers pass.
fn parse_color(color: &str) -> Option<(u8, u8, u8)> {
    let hex = color.strip_prefix('#').filter(|h| h.len() == 6)?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Icon index, pixel size and color.
type Key = (u8, u32, (u8, u8, u8));

/// Cache for rendered icon pixmaps, keyed by icon, size and color.
#[derive(Default)]
pub struct IconCache {
    icons: HashMap<Key, tiny_skia::Pixmap>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Get a cached icon or render it on first access. `color` is `#rrggbb`.
    pub fn get_or_render(
        &mut self,
        name: &str,
        size: u32,
        color: &str,
    ) -> Option<&tiny_skia::Pixmap> {
        use std::collections::hash_map::Entry;
        let index = paths::NAMES.iter().position(|&n| n == name)?;
        let rgb = parse_color(color)?;
        match self.icons.entry((index as u8, size, rgb)) {
            Entry::Occupied(e) => Some(e.into_mut()),
            Entry::Vacant(e) => Some(e.insert(render_icon(index, size, rgb)?)),
        }
    }
}

/// Alpha-blend `src` pixmap onto `dst` pixmap at the given offset.
pub fn blend_pixmap(
    dst: &mut tiny_skia::Pixmap,
    src: &tiny_skia::Pixmap,
    offset_x: i32,
    offset_y: i32,
) {
    let dst_w = dst.width() as i32;
    let dst_h = dst.height() as i32;
    let src_w = src.width() as i32;
    let src_h = src.height() as i32;

    let dst_data = dst.data_mut();
    let src_data = src.data();

    for sy in 0..src_h {
        let dy = offset_y + sy;
        if dy < 0 || dy >= dst_h {
            continue;
        }
        for sx in 0..src_w {
            let dx = offset_x + sx;
            if dx < 0 || dx >= dst_w {
                continue;
            }

            let si = ((sy * src_w + sx) * 4) as usize;
            let di = ((dy * dst_w + dx) * 4) as usize;

            let sa = src_data[si + 3] as u32;
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                dst_data[di..di + 4].copy_from_slice(&src_data[si..si + 4]);
                continue;
            }

            // Standard alpha compositing (src is premultiplied by tiny-skia).
            // +127 rounds to nearest instead of truncating toward darker.
            let inv_sa = 255 - sa;
            for c in 0..3 {
                let s = src_data[si + c] as u32;
                let d = dst_data[di + c] as u32;
                dst_data[di + c] = (s + (d * inv_sa + 127) / 255).min(255) as u8;
            }
            let da = dst_data[di + 3] as u32;
            dst_data[di + 3] = (sa + (da * inv_sa + 127) / 255).min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The renderer before icons were baked: the SVG through usvg and resvg.
    fn resvg_icon(name: &str, size: u32, color: &str) -> Option<tiny_skia::Pixmap> {
        let svg = svg::get_svg(name)?.replace("currentColor", color);
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
        let scale = size as f32 / 24.0;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        Some(pixmap)
    }

    /// Every icon, at every pixel size from 1 to 96 (all UI sizes at every
    /// scale up to 4x) and in every theme color icons are drawn in, plus
    /// black, white and a saturated red, is byte-identical to resvg.
    #[test]
    fn baked_icons_match_resvg_at_every_size_and_color() {
        let colors = [
            "#f2f5fa", "#d9e1ee", "#f9fbf8", "#007c91", "#53c8d6", "#f0c674", "#ff6e7a", "#1c2535",
            "#445165", "#006a7c", "#a46600", "#c8324c", "#000000", "#ffffff",
        ];
        assert_eq!(paths::NAMES, svg::NAMES);
        let (mut max_diff, mut differing, mut total) = (0u8, 0u64, 0u64);
        for (index, name) in svg::NAMES.iter().enumerate() {
            for size in 1..=96 {
                for color in colors {
                    let old = resvg_icon(name, size, color).unwrap();
                    let new = render_icon(index, size, parse_color(color).unwrap()).unwrap();
                    for (a, b) in old.data().chunks_exact(4).zip(new.data().chunks_exact(4)) {
                        let d = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                        max_diff = max_diff.max(d);
                        differing += (d > 0) as u64;
                        total += 1;
                    }
                }
            }
        }
        println!("icon parity: {total} pixels, {differing} differ, max channel diff {max_diff}");
        assert_eq!((differing, max_diff), (0, 0));
    }

    #[test]
    fn lookups_parse_only_six_digit_hex_and_known_names() {
        assert_eq!(parse_color("#007c91"), Some((0, 124, 145)));
        assert_eq!(parse_color("007c91"), None);
        assert_eq!(parse_color("#07c"), None);
        let mut cache = IconCache::new();
        assert!(cache.get_or_render("ul-logo", 24, "#000000").is_none());
        assert!(cache.get_or_render("gear", 0, "#000000").is_none());
        assert_eq!(
            cache.get_or_render("gear", 24, "#000000").unwrap().width(),
            24
        );
    }
}
