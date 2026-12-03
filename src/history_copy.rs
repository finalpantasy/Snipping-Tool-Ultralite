//! Bounded original-resolution History decoding. Clipboard publication is separate.
use image::ImageDecoder;
use std::path::Path;
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENCODED_BYTES: u64 = 256 * 1024 * 1024;

pub fn decode(path: &Path) -> Result<image::RgbaImage, String> {
    check_size(path)?;
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    decode_reader(reader).map(consume)
}

/// `decode`, reading the file once and also returning its bytes when they
/// are a PNG holding exactly the decoded RGBA8 pixels and nothing that
/// changes how they display (History's own files). The clipboard can then
/// publish those bytes instead of encoding the same pixels again.
pub fn decode_keeping_png(path: &Path) -> Result<(image::RgbaImage, Option<Vec<u8>>), String> {
    check_size(path)?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes[..]))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let image = decode_reader(reader)?;
    let rgba8 = matches!(image, image::DynamicImage::ImageRgba8(_));
    let png = (rgba8 && plain_png(&bytes)).then_some(bytes);
    Ok((consume(image), png))
}

/// A PNG made of only IHDR, IDAT and IEND chunks, nothing after IEND.
/// Color-space, gamma, palette and transparency chunks rule the file out.
fn plain_png(bytes: &[u8]) -> bool {
    let Some(mut rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    while rest.len() >= 12 {
        let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let kind = &rest[4..8];
        if !matches!(kind, b"IHDR" | b"IDAT" | b"IEND") {
            return false;
        }
        let Some(next) = len.checked_add(12).and_then(|end| rest.get(end..)) else {
            return false;
        };
        if kind == b"IEND" {
            return next.is_empty();
        }
        rest = next;
    }
    false
}

fn check_size(path: &Path) -> Result<(), String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_ENCODED_BYTES {
        return Err("History image file is too large to copy safely".into());
    }
    Ok(())
}

fn decode_reader<R: std::io::BufRead + std::io::Seek>(
    mut reader: image::ImageReader<R>,
) -> Result<image::DynamicImage, String> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(65_536);
    limits.max_image_height = Some(65_536);
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    let rgba_bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|n| n.checked_mul(4));
    if width == 0
        || height == 0
        || rgba_bytes.is_none_or(|n| n > MAX_BYTES)
        || decoder.total_bytes() > MAX_BYTES
    {
        return Err("History image exceeds the 128 MiB decoded-image limit".into());
    }
    image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())
}

fn consume(image: image::DynamicImage) -> image::RgbaImage {
    // The usual capture PNG is already RGBA8; keep its allocation, never clone it.
    image.into_rgba8()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            Self(std::env::temp_dir().join(format!(
                "ul-history-copy-{}-{}.png",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    #[test]
    fn file_decode_keeps_capture_pixels_and_rejects_corruption() {
        let file = Fixture::new();
        let pixels = image::RgbaImage::from_fn(31, 19, |x, y| {
            image::Rgba([x as u8, y as u8, 90, (x + y) as u8])
        });
        pixels.save(&file.0).unwrap();
        assert_eq!(decode(&file.0).unwrap(), pixels);
        std::fs::write(&file.0, b"broken PNG").unwrap();
        assert!(decode(&file.0).is_err());
    }
    #[test]
    fn huge_png_header_is_rejected_before_a_full_image_is_allocated() {
        let file = Fixture::new();
        // Only an authored PNG header, no enormous pixel allocation or file.
        let mut encoder =
            png::Encoder::new(std::fs::File::create(&file.0).unwrap(), 65_536, 65_536);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_chunk(png::chunk::IDAT, &[]).unwrap();
        drop(writer);
        assert!(decode(&file.0).is_err());
    }
    #[test]
    fn rgba_storage_is_transferred_without_another_full_image_allocation() {
        let pixels = image::RgbaImage::from_pixel(64, 32, image::Rgba([17, 29, 255, 128]));
        let address = pixels.as_raw().as_ptr();
        let output = consume(image::DynamicImage::ImageRgba8(pixels));
        assert_eq!(output.as_raw().as_ptr(), address);
        assert_eq!(output.get_pixel(20, 10).0, [17, 29, 255, 128]);
    }
    /// Pixels always match `decode`. Bytes come back only for a plain RGBA8
    /// PNG; anything the clipboard would display differently is re-encoded.
    #[test]
    fn png_bytes_are_kept_only_for_plain_rgba8_files() {
        let pixels = image::RgbaImage::from_fn(37, 23, |x, y| {
            image::Rgba([
                (x * 7) as u8,
                (y * 11) as u8,
                90,
                [255, 0, 128][(x % 3) as usize],
            ])
        });
        let png_with = |color: png::ColorType,
                        depth: png::BitDepth,
                        extra: &[(png::chunk::ChunkType, &[u8])],
                        data: &[u8]| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, 37, 23);
            encoder.set_color(color);
            encoder.set_depth(depth);
            let mut writer = encoder.write_header().unwrap();
            for (kind, chunk) in extra {
                writer.write_chunk(*kind, chunk).unwrap();
            }
            writer.write_image_data(data).unwrap();
            drop(writer);
            out
        };
        let rgba = pixels.as_raw().as_slice();
        let rgb: Vec<u8> = rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let wide: Vec<u8> = rgba.iter().flat_map(|&v| [v, v]).collect();
        let history = crate::clipboard_image::encode_png(rgba, 37, 23).unwrap();
        let gamma = png_with(
            png::ColorType::Rgba,
            png::BitDepth::Eight,
            &[(png::chunk::gAMA, &45_455u32.to_be_bytes())],
            rgba,
        );
        let mut trailing = history.clone();
        trailing.extend_from_slice(b"junk");
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgba8(pixels.clone())
            .into_rgb8()
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        for (name, bytes, kept) in [
            ("History encoder", history.clone(), true),
            (
                "png crate RGBA8",
                png_with(png::ColorType::Rgba, png::BitDepth::Eight, &[], rgba),
                true,
            ),
            (
                "RGB8",
                png_with(png::ColorType::Rgb, png::BitDepth::Eight, &[], &rgb),
                false,
            ),
            (
                "RGBA16",
                png_with(png::ColorType::Rgba, png::BitDepth::Sixteen, &[], &wide),
                false,
            ),
            ("gamma chunk", gamma, false),
            ("data after IEND", trailing, false),
            ("JPEG", jpeg, false),
        ] {
            let file = Fixture::new();
            std::fs::write(&file.0, &bytes).unwrap();
            let (decoded, png) = decode_keeping_png(&file.0).unwrap();
            assert_eq!(decoded, decode(&file.0).unwrap(), "{name}");
            assert_eq!(png.is_some(), kept, "{name}");
            if let Some(png) = png {
                assert_eq!(png, bytes, "{name}");
                assert_eq!(decoded, pixels, "{name}");
            }
        }
        let file = Fixture::new();
        std::fs::write(&file.0, b"broken PNG").unwrap();
        assert!(decode_keeping_png(&file.0).is_err());
        assert!(!plain_png(&history[..history.len() - 1]));
        assert!(!plain_png(b""));
    }
    /// A file written the way `history::save_pixels_locked` writes it hands
    /// the clipboard exactly the bytes the old route encoded from the decoded
    /// pixels, so History Copy publishes the same PNG as before.
    #[test]
    fn history_file_bytes_equal_the_previous_clipboard_encode() {
        use image::ImageEncoder;
        use std::io::Write;
        let (w, h) = (613, 347);
        let pixels: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let ink = ((x * 7 + y * 13) % 29 == 0) as u8 * 180;
                [240 - ink, 238 - ink, (y / 9 * 20) as u8, 255]
            })
            .collect();
        let file = Fixture::new();
        let mut out = std::io::BufWriter::new(std::fs::File::create(&file.0).unwrap());
        image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(&pixels, w, h, image::ExtendedColorType::Rgba8)
        .unwrap();
        out.flush().unwrap();
        drop(out);
        let (decoded, png) = decode_keeping_png(&file.0).unwrap();
        assert_eq!(decoded.as_raw(), &pixels);
        let previous = crate::clipboard_image::encode_png(decoded.as_raw(), w, h).unwrap();
        assert!(png.unwrap() == previous);
    }
    #[test]
    fn grayscale_conversion_preserves_original_resolution_and_alpha() {
        let image = image::GrayAlphaImage::from_pixel(31, 19, image::LumaA([80, 127]));
        let result = consume(image::DynamicImage::ImageLumaA8(image));
        assert_eq!(result.dimensions(), (31, 19));
        assert_eq!(result.get_pixel(5, 6).0, [80, 80, 80, 127]);
    }
}
