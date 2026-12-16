use crate::geometry::{Point, Size};
use crate::i18n::{tr, trf};
use crate::tools::{render_annotation, Annotation};
use tiny_skia::{Pixmap, PremultipliedColorU8};

/// Flatten annotations onto a pixel buffer.
///
/// Input and output are straight (non-premultiplied) RGBA8 pixels.
/// Internally converts to premultiplied alpha for tiny-skia rendering,
/// then converts back to straight alpha for the output.
/// `flatten_annotations` for a worker that owns the source: the source is
/// freed as soon as the flattened copy exists, so the encode that follows
/// never holds both full-size images. Without annotations the source is
/// returned as is.
pub fn flatten_annotations_owned(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    annotations: &[Annotation],
) -> Vec<u8> {
    if annotations.is_empty() {
        return pixels;
    }
    flatten_annotations(&pixels, width, height, annotations)
}

pub fn flatten_annotations(
    pixels: &[u8],
    width: u32,
    height: u32,
    annotations: &[Annotation],
) -> Vec<u8> {
    if width == 0 || height == 0 {
        return pixels.to_vec();
    }
    let Some(expected_len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return pixels.to_vec();
    };
    if expected_len != pixels.len() {
        return pixels.to_vec();
    }
    if annotations.is_empty() {
        return pixels.to_vec();
    }
    let mut pixmap = match Pixmap::new(width, height) {
        Some(p) => p,
        None => return pixels.to_vec(),
    };

    // Exact validation above keeps every source pixel aligned with the pixmap.
    // Fast path: screenshots are fully opaque (a=255), so premultiplication is a
    // no-op — we can copy components directly instead of multiplying per pixel.
    let all_opaque = pixels.chunks_exact(4).all(|px| px[3] == 255);
    if all_opaque {
        // Opaque straight RGBA is already valid premultiplied data: one memcpy
        // instead of a per-pixel constructor (3.4 ms -> 0.4 ms at 1080p).
        pixmap.data_mut().copy_from_slice(&pixels[..expected_len]);
    } else {
        let pm_pixels = pixmap.pixels_mut();
        // Straight RGBA in — premultiply each component. The multiply guarantees
        // component <= alpha, so from_rgba cannot fail here.
        for (i, chunk) in pixels.chunks_exact(4).enumerate() {
            let a = chunk[3] as u16;
            let pm = |c: u8| ((c as u16 * a + 127) / 255) as u8;
            pm_pixels[i] =
                PremultipliedColorU8::from_rgba(pm(chunk[0]), pm(chunk[1]), pm(chunk[2]), chunk[3])
                    .unwrap_or(PremultipliedColorU8::TRANSPARENT);
        }
    }

    // Spotlight: dim everything, then restore the spotlit rectangles from the
    // source. The editor does this in renderer.rs; exports used to skip it, so
    // Copy/Save/Upload/Pin produced an image with no dimming at all.
    let spotlights: Vec<(Point, Size)> = annotations
        .iter()
        .filter_map(|a| match a {
            Annotation::Spotlight { top_left, size } => Some((*top_left, *size)),
            _ => None,
        })
        .collect();
    if !spotlights.is_empty() {
        apply_spotlights(&mut pixmap, pixels, width, &spotlights);
    }

    // Render each annotation exactly once, over the dimmed base
    for annotation in annotations {
        render_annotation(annotation, &mut pixmap, Some(pixels), Some(width));
    }

    // Demultiply back to straight alpha in place; opaque pixels are already
    // straight, so screenshots skip the division and a second full buffer.
    let mut output = pixmap.take();
    for px in output.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a == 0 {
            px[..3].fill(0);
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = (*c as u16 * 255 / a) as u8;
            }
        }
    }

    output
}

/// Dim `pixmap` by 50% black and copy each spotlight rectangle back from the
/// straight-alpha `source` (same dimensions as the pixmap). Shared by the
/// editor renderer and the export path so both produce the same pixels.
pub fn apply_spotlights(
    pixmap: &mut Pixmap,
    source: &[u8],
    source_width: u32,
    spotlights: &[(Point, Size)],
) {
    let (pw, ph) = (pixmap.width(), pixmap.height());
    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, pw as f32, ph as f32) {
        let mut dim = tiny_skia::Paint::default();
        dim.set_color(tiny_skia::Color::from_rgba(0.0, 0.0, 0.0, 0.5).unwrap());
        dim.anti_alias = false;
        pixmap.fill_rect(r, &dim, tiny_skia::Transform::identity(), None);
    }
    let data = pixmap.data_mut();
    for (tl, sz) in spotlights {
        // Same whole-pixel span as the pixelate and canvas clipping paths.
        let (sx, sw) = crate::geometry::outward_span(tl.x, sz.width);
        let (sy, sh) = crate::geometry::outward_span(tl.y, sz.height);
        let copy_w = sw
            .min(source_width.saturating_sub(sx))
            .min(pw.saturating_sub(sx));
        if copy_w == 0 {
            continue;
        }
        // Float-to-u32 casts saturate at u32::MAX, so clamp the exclusive end
        // with saturating addition before iterating very large spotlights.
        let end_y = sy.saturating_add(sh).min(ph);
        let Some(copy_bytes) = (copy_w as usize).checked_mul(4) else {
            continue;
        };
        for y in sy..end_y {
            let src_start = (y as usize)
                .checked_mul(source_width as usize)
                .and_then(|offset| offset.checked_add(sx as usize))
                .and_then(|offset| offset.checked_mul(4));
            let dst_start = (y as usize)
                .checked_mul(pw as usize)
                .and_then(|offset| offset.checked_add(sx as usize))
                .and_then(|offset| offset.checked_mul(4));
            let Some((src_start, dst_start)) = src_start.zip(dst_start) else {
                continue;
            };
            let Some(src_end) = src_start.checked_add(copy_bytes) else {
                continue;
            };
            let Some(dst_end) = dst_start.checked_add(copy_bytes) else {
                continue;
            };
            if src_end <= source.len() && dst_end <= data.len() {
                // Opaque source pixels are identical in straight and
                // premultiplied form; translucent ones are premultiplied here.
                for (dst, src) in data[dst_start..dst_end]
                    .chunks_exact_mut(4)
                    .zip(source[src_start..src_end].chunks_exact(4))
                {
                    let a = src[3] as u16;
                    if a == 255 {
                        dst.copy_from_slice(src);
                    } else {
                        for c in 0..3 {
                            dst[c] = ((src[c] as u16 * a + 127) / 255) as u8;
                        }
                        dst[3] = src[3];
                    }
                }
            }
        }
    }
}

/// Crop a screenshot to a selection region, offset annotations, and flatten.
///
/// `screenshot_pixels` is straight RGBA8 for the full screenshot.
/// Annotations are in screenshot-absolute coordinates and will be offset
/// by (-sel_x, -sel_y) to become selection-relative.
pub fn crop_and_flatten(
    screenshot_pixels: &[u8],
    screenshot_width: u32,
    sel_x: u32,
    sel_y: u32,
    sel_w: u32,
    sel_h: u32,
    annotations: &[Annotation],
) -> Vec<u8> {
    // Validate row geometry before deriving the height. All indexing below is
    // in usize so u32 row-byte and pixel-offset multiplication cannot wrap.
    let Some(row_bytes) = (screenshot_width as usize).checked_mul(4) else {
        return Vec::new();
    };
    if row_bytes == 0 || screenshot_pixels.len() % row_bytes != 0 {
        return Vec::new();
    }
    let screenshot_height = screenshot_pixels.len() / row_bytes;

    // Clamp selection to the validated screenshot bounds.
    let clamped_w = sel_w.min(screenshot_width.saturating_sub(sel_x));
    let start_y = sel_y as usize;
    let clamped_h = (sel_h as usize).min(screenshot_height.saturating_sub(start_y));
    let Some(start_x_bytes) = (sel_x as usize).checked_mul(4) else {
        return Vec::new();
    };
    let Some(crop_row_bytes) = (clamped_w as usize).checked_mul(4) else {
        return Vec::new();
    };
    let Some(cropped_len) = crop_row_bytes.checked_mul(clamped_h) else {
        return Vec::new();
    };
    let Some(end_y) = start_y.checked_add(clamped_h) else {
        return Vec::new();
    };

    // Crop the pixel buffer, returning an empty result if allocation or any
    // source offset is not representable.
    let mut cropped = Vec::new();
    if cropped.try_reserve_exact(cropped_len).is_err() {
        return Vec::new();
    }
    for row in start_y..end_y {
        let Some(start) = row
            .checked_mul(row_bytes)
            .and_then(|offset| offset.checked_add(start_x_bytes))
        else {
            return Vec::new();
        };
        let Some(end) = start.checked_add(crop_row_bytes) else {
            return Vec::new();
        };
        if end > screenshot_pixels.len() {
            return Vec::new();
        }
        cropped.extend_from_slice(&screenshot_pixels[start..end]);
    }

    // Nothing to draw: the crop is already the output, no second copy.
    if annotations.is_empty() {
        return cropped;
    }

    // Offset annotations to selection-relative coordinates
    let offset_annotations: Vec<Annotation> = annotations
        .iter()
        .map(|a| offset_annotation(a, sel_x as f32, sel_y as f32))
        .collect();

    flatten_annotations(&cropped, clamped_w, clamped_h as u32, &offset_annotations)
}

/// Offset an annotation's coordinates by (-dx, -dy).
pub fn offset_annotation(annotation: &Annotation, dx: f32, dy: f32) -> Annotation {
    match annotation {
        Annotation::Arrow {
            start,
            end,
            color,
            thickness,
        } => Annotation::Arrow {
            start: Point::new(start.x - dx, start.y - dy),
            end: Point::new(end.x - dx, end.y - dy),
            color: *color,
            thickness: *thickness,
        },
        Annotation::Rectangle {
            top_left,
            size,
            color,
            thickness,
        } => Annotation::Rectangle {
            top_left: Point::new(top_left.x - dx, top_left.y - dy),
            size: Size::new(size.width, size.height),
            color: *color,
            thickness: *thickness,
        },
        Annotation::Pencil {
            points,
            color,
            thickness,
        } => Annotation::Pencil {
            points: points
                .iter()
                .map(|p| Point::new(p.x - dx, p.y - dy))
                .collect(),
            color: *color,
            thickness: *thickness,
        },
        Annotation::Text {
            position,
            text,
            color,
            font_size,
        } => Annotation::Text {
            position: Point::new(position.x - dx, position.y - dy),
            text: text.clone(),
            color: *color,
            font_size: *font_size,
        },
        Annotation::Pixelate {
            top_left,
            size,
            block_size,
        } => Annotation::Pixelate {
            top_left: Point::new(top_left.x - dx, top_left.y - dy),
            size: Size::new(size.width, size.height),
            block_size: *block_size,
        },
        Annotation::Ellipse {
            center,
            radius_x,
            radius_y,
            color,
            thickness,
        } => Annotation::Ellipse {
            center: Point::new(center.x - dx, center.y - dy),
            radius_x: *radius_x,
            radius_y: *radius_y,
            color: *color,
            thickness: *thickness,
        },
        Annotation::Line {
            start,
            end,
            color,
            thickness,
        } => Annotation::Line {
            start: Point::new(start.x - dx, start.y - dy),
            end: Point::new(end.x - dx, end.y - dy),
            color: *color,
            thickness: *thickness,
        },
        Annotation::Highlight {
            top_left,
            size,
            color,
        } => Annotation::Highlight {
            top_left: Point::new(top_left.x - dx, top_left.y - dy),
            size: Size::new(size.width, size.height),
            color: *color,
        },
        Annotation::StepMarker {
            position,
            number,
            color,
            size,
        } => Annotation::StepMarker {
            position: Point::new(position.x - dx, position.y - dy),
            number: *number,
            color: *color,
            size: *size,
        },
        Annotation::RoundedRect {
            top_left,
            size,
            color,
            thickness,
            radius,
        } => Annotation::RoundedRect {
            top_left: Point::new(top_left.x - dx, top_left.y - dy),
            size: Size::new(size.width, size.height),
            color: *color,
            thickness: *thickness,
            radius: *radius,
        },
        Annotation::Spotlight { top_left, size } => Annotation::Spotlight {
            top_left: Point::new(top_left.x - dx, top_left.y - dy),
            size: Size::new(size.width, size.height),
        },
        Annotation::Measurement { start, end, color } => Annotation::Measurement {
            start: Point::new(start.x - dx, start.y - dy),
            end: Point::new(end.x - dx, end.y - dy),
            color: *color,
        },
    }
}

/// Copy pixel data to the system clipboard.
///
/// `pixels` is straight RGBA8 data.
pub fn copy_to_clipboard(pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
    copy_with_ticket(crate::clipboard_queue::reserve(), pixels, width, height).map(|_| ())
}

pub fn validate_image(pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || len != Some(pixels.len()) {
        return Err(tr("Invalid image dimensions or RGBA buffer length").into());
    }
    Ok(())
}

pub fn copy_with_ticket(
    ticket: u64,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> Result<bool, String> {
    copy_with_ticket_sequence(ticket, pixels, width, height).map(|s| s.is_some())
}

/// `copy_with_ticket` for pixels that already have a PNG encoding (a History
/// file): Windows publishes those bytes instead of encoding the pixels again.
/// `png` must decode to exactly `pixels`.
pub fn copy_png_with_ticket(
    ticket: u64,
    pixels: &[u8],
    width: u32,
    height: u32,
    png: Option<&[u8]>,
) -> Result<bool, String> {
    copy_inner(ticket, pixels, width, height, png).map(|s| s.is_some())
}

/// Like `copy_with_ticket`, but also returns the clipboard sequence number
/// the copy produced, read while the clipboard writer is still held.
/// `Ok(None)` means a newer request was kept.
pub fn copy_with_ticket_sequence(
    ticket: u64,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> Result<Option<u32>, String> {
    copy_inner(ticket, pixels, width, height, None)
}

fn copy_inner(
    ticket: u64,
    pixels: &[u8],
    width: u32,
    height: u32,
    png: Option<&[u8]>,
) -> Result<Option<u32>, String> {
    validate_image(pixels, width, height)?;
    let mut sequence = 0;
    // Windows: PNG and DIBV5 are built before the clipboard opens, then
    // published with bounded busy retries.
    // Encode before taking the clipboard writer: an older copy that was mid
    // encode used to hold it and delay a new snip's copy and its editor.
    #[cfg(windows)]
    if !crate::clipboard_queue::is_current(ticket) {
        return Ok(None);
    }
    #[cfg(windows)]
    let payload = crate::clipboard_image::prepare(pixels, width, height, png)?;
    #[cfg(windows)]
    let copied = crate::clipboard_queue::run(ticket, || {
        let inside = crate::clipboard_image::publish(payload)?;
        // Windows may count the change when the clipboard closes. One step
        // past the value read inside is still UL's copy; more means another
        // app wrote in between, so the copy is not claimed (Copy stays shown).
        let after = clipboard_sequence();
        sequence = if after.wrapping_sub(inside) <= 1 {
            after
        } else {
            0
        };
        Ok(())
    })?;
    #[cfg(not(windows))]
    let _ = png;
    #[cfg(not(windows))]
    let copied = crate::clipboard_queue::run(ticket, || {
        crate::clipboard_text::set_image(pixels, width, height)
    })?;
    // Sequence 0 marks an unconfirmed copy: it still succeeded.
    Ok(copied.then_some(sequence))
}

/// The clipboard's change counter. It moves whenever any app copies.
pub fn clipboard_sequence() -> u32 {
    #[cfg(windows)]
    return unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    #[cfg(not(windows))]
    0
}

/// Save pixel data to an image file (accepts owned Vec to avoid redundant copy).
///
/// When `default_dir` is `Some`, auto-saves to that directory with a
/// timestamped PNG filename (no dialog). When `None`, opens a native save
/// dialog offering PNG, JPEG, and WebP formats.
///
/// Returns `Ok(Some(path))` on success, `Ok(None)` if the user cancelled,
/// or `Err` on failure.
pub fn save_to_file(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    default_dir: Option<&std::path::Path>,
) -> Result<Option<String>, String> {
    if let Some(dir) = default_dir {
        let stem = chrono::Local::now()
            .format("snipping_tool_ul_%Y-%m-%d_%H%M%S_%3f")
            .to_string();
        return save_auto_png(&pixels, width, height, dir, &stem)
            .map(|p| Some(p.to_string_lossy().into_owned()));
    }
    if let Some(path) = choose_save_path(None) {
        save_image_to_path(pixels, width, height, &path)?;
        Ok(Some(path.to_string_lossy().into_owned()))
    } else {
        Ok(None)
    }
}

/// Chooser only: no pixel copying, annotation rendering or image encoding.
pub fn choose_save_path(initial_dir: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let name = chrono::Local::now()
        .format("snipping_tool_ul_%Y-%m-%d_%H%M%S.png")
        .to_string();
    let mut dialog = rfd::FileDialog::new()
        .set_file_name(&name)
        .add_filter(tr("PNG Image"), &["png"])
        .add_filter(tr("JPEG Image"), &["jpg", "jpeg"])
        .add_filter(tr("WebP Image"), &["webp"]);
    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    let chosen = dialog.save_file()?;
    let saved = with_image_extension(chosen.clone());
    // The dialog asked about overwriting the typed name only. When ".png"
    // was added, never replace a different existing file without asking.
    if saved != chosen && saved.exists() {
        return Some(free_name(&saved));
    }
    Some(saved)
}

/// `name (2).png`, `name (3).png`... the first that does not exist yet.
pub fn free_name(path: &std::path::Path) -> std::path::PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..10_000)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// A typed name such as `shot.bmp` or `notes.final` would otherwise get PNG
/// bytes under a name that says something else; keep it and add `.png`.
pub fn with_image_extension(path: std::path::PathBuf) -> std::path::PathBuf {
    let known = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "webp"].contains(&e.to_lowercase().as_str()));
    if known {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".png");
    name.into()
}

/// JPEG has no alpha. Dropping it shows whatever color a transparent pixel
/// stores, usually black, so composite over white the way Paint does.
pub fn rgb_on_white(img: &image::RgbaImage) -> image::RgbImage {
    let (w, h) = img.dimensions();
    let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
    for p in img.as_raw().chunks_exact(4) {
        let a = u32::from(p[3]);
        if a == 255 {
            rgb.extend_from_slice(&p[..3]);
        } else {
            let white = 255 * (255 - a);
            for &c in &p[..3] {
                rgb.push(((u32::from(c) * a + white + 127) / 255) as u8);
            }
        }
    }
    image::RgbImage::from_raw(w, h, rgb).expect("three bytes per pixel")
}

/// Encode an explicit, already chosen path. No dialog is opened here.
pub fn save_image_to_path(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    path: &std::path::Path,
) -> Result<(), String> {
    validate_image(&pixels, width, height)?;
    let img = image::RgbaImage::from_raw(width, height, pixels).ok_or(tr("Invalid image"))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("png")
        .to_lowercase();
    // Encode beside the destination and rename on success, so a failed or
    // interrupted encode never truncates a file the user chose to overwrite.
    let (part, file) = reserve_save_file(path)?;
    let encoded = (|| -> Result<(), String> {
        let mut writer = std::io::BufWriter::new(file);
        if ext == "jpg" || ext == "jpeg" {
            // The crate default (75, subsampled) smears text edges in screenshots.
            let rgb = rgb_on_white(&img);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 92)
                .encode_image(&rgb)
                .map_err(|e| e.to_string())?;
        } else if ext == "webp" {
            img.write_with_encoder(image::codecs::webp::WebPEncoder::new_lossless(&mut writer))
                .map_err(|e| e.to_string())?;
        } else {
            let (w, h) = img.dimensions();
            crate::png_encode::write_rgba_fast(&mut writer, img.as_raw(), w, h)?;
        }
        use std::io::Write;
        writer.flush().map_err(|e| e.to_string())
    })();
    if let Err(e) = encoded {
        let _ = std::fs::remove_file(&part);
        return Err(trf("Failed to save image: {e}", &[("e", &e)]));
    }
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        trf("Failed to save image: {e}", &[("e", &e)])
    })
}

/// Each writer owns its staging file. Neither a pre-existing sibling nor a
/// concurrent save may be truncated or removed by this save's cleanup.
fn reserve_save_file(
    path: &std::path::Path,
) -> Result<(std::path::PathBuf, std::fs::File), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .ok_or(tr("Save destination must name a file"))?;
    for _ in 0..128 {
        let mut part_name = name.to_owned();
        part_name.push(format!(
            ".ul-{}-{}.part",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let part = path.with_file_name(part_name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
        {
            Ok(file) => return Ok((part, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(trf("Failed to create save file: {e}", &[("e", &e)])),
        }
    }
    Err(tr("Unable to reserve a temporary save file; existing files were preserved").into())
}

fn save_auto_png(
    pixels: &[u8],
    width: u32,
    height: u32,
    dir: &std::path::Path,
    stem: &str,
) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    validate_image(pixels, width, height)?;
    std::fs::create_dir_all(dir)
        .map_err(|e| trf("Failed to create auto-save folder: {e}", &[("e", &e)]))?;
    // Encode into a staging file, then claim the final name without replacing
    // anything. A crash or power loss mid-encode leaves only a .part file, never
    // a truncated PNG that sync clients upload or Explorer lists as a capture.
    let (part, file) = reserve_save_file(&dir.join(format!("{stem}.png")))?;
    let mut writer = std::io::BufWriter::new(file);
    let written = crate::png_encode::encode_rgba_fast(pixels, width, height)
        .map_err(|e| trf("Failed to encode auto-save: {e}", &[("e", &e)]))
        .and_then(|png| {
            writer
                .write_all(&png)
                .and_then(|()| writer.flush())
                .map_err(|e| trf("Failed to write auto-save: {e}", &[("e", &e)]))
        });
    drop(writer);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    for suffix in 0..128 {
        let name = if suffix == 0 {
            format!("{stem}.png")
        } else {
            format!("{stem}_{suffix}.png")
        };
        let path = dir.join(name);
        match std::fs::hard_link(&part, &path) {
            Ok(()) => {
                let _ = std::fs::remove_file(&part);
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // No hard links here (FAT, some network shares): reserve the
                // name with an empty file, then move the finished PNG over it.
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => {
                        let _ = std::fs::remove_file(&part);
                        return Err(trf("Failed to create auto-save file: {e}", &[("e", &e)]));
                    }
                }
                return match std::fs::rename(&part, &path) {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_file(&part);
                        let _ = std::fs::remove_file(&path);
                        Err(trf("Failed to save auto-save: {e}", &[("e", &e)]))
                    }
                };
            }
        }
    }
    let _ = std::fs::remove_file(&part);
    Err(tr("Auto-save filename collision limit reached; existing captures were preserved.").into())
}

#[cfg(test)]
mod save_tests {
    use super::*;
    struct TempFolder(std::path::PathBuf);
    impl TempFolder {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "ul-save-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            Self(path)
        }
    }
    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn auto_save_creates_destination_and_preserves_same_timestamp_captures() {
        let temp = TempFolder::new();
        let dir = temp.0.join("chosen/subfolder");
        let a = save_auto_png(&[1, 2, 3, 255], 1, 1, &dir, "same-time").unwrap();
        let before = std::fs::read(&a).unwrap();
        let b = save_auto_png(&[4, 5, 6, 255], 1, 1, &dir, "same-time").unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), before);
        assert_eq!(
            image::open(&a).unwrap().to_rgba8().as_raw(),
            &[1, 2, 3, 255]
        );
        assert_eq!(
            image::open(&b).unwrap().to_rgba8().as_raw(),
            &[4, 5, 6, 255]
        );
    }
    #[test]
    fn auto_save_leaves_only_finished_pngs_in_the_folder() {
        let temp = TempFolder::new();
        let a = save_auto_png(&[1, 2, 3, 255], 1, 1, &temp.0, "shot").unwrap();
        let b = save_auto_png(&[4, 5, 6, 255], 1, 1, &temp.0, "shot").unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&temp.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["shot.png", "shot_1.png"]);
        assert_eq!(a.file_name().unwrap(), "shot.png");
        assert_eq!(b.file_name().unwrap(), "shot_1.png");
    }
    #[test]
    fn invalid_auto_save_does_not_create_folders_or_files() {
        let temp = TempFolder::new();
        assert!(save_auto_png(&[], 1, 1, &temp.0, "bad").is_err());
        assert!(!temp.0.exists());
        assert!(save_image_to_path(vec![], 1, 1, &temp.0.join("bad.png")).is_err());
        assert!(!temp.0.exists());
    }
    #[test]
    fn chosen_paths_save_png_jpeg_and_webp_without_opening_dialogs() {
        let temp = TempFolder::new();
        std::fs::create_dir_all(&temp.0).unwrap();
        for ext in ["png", "jpg", "webp"] {
            let path = temp.0.join(format!("capture.{ext}"));
            save_image_to_path([40, 80, 120, 255].repeat(4), 2, 2, &path).unwrap();
            let decoded = image::open(path).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), (2, 2));
            if ext != "jpg" {
                assert_eq!(decoded.as_raw(), &[40, 80, 120, 255].repeat(4));
            }
        }
    }
}
