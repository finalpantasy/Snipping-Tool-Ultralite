//! Independent decoder tests. Run with `cargo test -- --include-ignored` and FFmpeg on PATH.
use std::{fs, io::Cursor, process::Command, time::Duration};
use ul_record::{Encoder, Frame, Matroska, Rect};

fn texture(w: usize, h: usize) -> Vec<u8> {
    let mut x = 1_u32;
    (0..w * h)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x & 0xff_ffff).to_le_bytes()
        })
        .collect()
}

fn decode(mkv: &[u8], expected: &[u8], label: &str) {
    let file =
        std::env::temp_dir().join(format!("ul-roundtrip-{}-{label}.mkv", std::process::id()));
    fs::write(&file, mkv).unwrap();
    let decoded = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(&file)
        .args([
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "bgr24",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .unwrap();
    fs::remove_file(file).unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    assert!(
        decoded.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    assert_eq!(decoded.stdout.len(), expected.len());
    if let Some(i) = decoded
        .stdout
        .iter()
        .zip(expected)
        .position(|(a, b)| a != b)
    {
        panic!(
            "byte {i} expected {} got {}",
            expected[i], decoded.stdout[i]
        );
    }
}

#[test]
#[ignore = "requires ffmpeg"]
fn exact_colors_odd_edges_repeats_and_key_reset() {
    let (w, h) = (191, 109);
    let full = Rect::screen(w, h);
    let mut enc = Encoder::new(w, h);
    let mut mux = Matroska::new(Cursor::new(Vec::new()), w, h, 60).unwrap();
    let mut previous = vec![0; w * h * 4];
    let mut expected = Vec::new();
    let mut pixels = texture(w, h);
    for i in 0..12 {
        if i % 3 != 1 {
            pixels.rotate_left(4 * w * (i + 1));
            pixels[w * h * 4 - 3] ^= i as u8;
            pixels[0] ^= 1;
        }
        let frame = if i % 6 == 0 {
            Frame::Key(&pixels)
        } else {
            Frame::Delta {
                previous: &previous,
                area: full,
                pixels: &pixels,
            }
        };
        mux.write(
            Duration::from_millis(i as u64 * 17),
            enc.encode(frame).unwrap(),
        )
        .unwrap();
        expected.extend(pixels.as_chunks::<4>().0.iter().flat_map(|p| &p[..3]));
        previous.copy_from_slice(&pixels);
    }
    let mkv = mux.finish(Duration::from_millis(204)).unwrap().into_inner();
    decode(&mkv, &expected, "odd");
}

fn shift(previous: &[u8], w: usize, h: usize, dx: isize, dy: isize) -> Vec<u8> {
    let mut pixels = vec![0; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let src_x = (x as isize + dx).rem_euclid(w as isize) as usize;
            let src_y = (y as isize + dy).rem_euclid(h as isize) as usize;
            let src = (src_y * w + src_x) * 4;
            let dst = (y * w + x) * 4;
            pixels[dst..dst + 4].copy_from_slice(&previous[src..src + 4]);
        }
    }
    pixels
}

#[test]
fn scrolling_and_diagonal_drag_reuse_pixels() {
    let (w, h) = (384, 256);
    let mut enc = Encoder::new(w, h);
    let mut previous = texture(w, h);
    enc.encode(Frame::Key(&previous)).unwrap();
    for (dx, dy) in [(0, 9), (0, -11), (-13, 0), (15, 0), (7, 9), (-12, -6)] {
        let pixels = shift(&previous, w, h, dx, dy);
        let packet = enc
            .encode(Frame::Delta {
                previous: &previous,
                area: Rect::screen(w, h),
                pixels: &pixels,
            })
            .unwrap();
        assert!(
            packet.len() < previous.len() / 4,
            "shift {dx},{dy} used {} bytes",
            packet.len()
        );
        previous = pixels;
    }
}

#[test]
#[ignore = "requires ffmpeg"]
fn signed_vectors_and_almost_matches_decode_exactly() {
    let (w, h) = (225, 193);
    let mut enc = Encoder::new(w, h);
    let mut mux = Matroska::new(Cursor::new(Vec::new()), w, h, 60).unwrap();
    let mut previous = texture(w, h);
    mux.write(Duration::ZERO, enc.encode(Frame::Key(&previous)).unwrap())
        .unwrap();
    let mut expected: Vec<u8> = previous
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p[..3].iter().copied())
        .collect();
    for (i, (dx, dy)) in [(0, -64), (63, 0), (-9, 7), (14, -11), (1, 0), (0, 0)]
        .into_iter()
        .enumerate()
    {
        let mut pixels = shift(&previous, w, h, dx, dy);
        // A promising hash or sample match must never discard a pixel.
        pixels[(w * 95 + 95) * 4 + 2] ^= 1;
        let packet = enc
            .encode(Frame::Delta {
                previous: &previous,
                area: Rect::screen(w, h),
                pixels: &pixels,
            })
            .unwrap();
        mux.write(Duration::from_millis(17 * (i + 1) as u64), packet)
            .unwrap();
        expected.extend(pixels.as_chunks::<4>().0.iter().flat_map(|p| &p[..3]));
        previous = pixels;
    }
    decode(
        &mux.finish(Duration::from_millis(119)).unwrap().into_inner(),
        &expected,
        "shift",
    );
}

#[test]
fn tiny_change_and_idle_frame_remain_compact() {
    let (w, h) = (3840, 2160);
    let mut enc = Encoder::new(w, h);
    let previous = vec![0; w * h * 4];
    enc.encode(Frame::Key(&previous)).unwrap();
    let mut pixels = vec![0; 32 * 16 * 4];
    pixels[32 * 16 * 4 - 3] = 1;
    let packet = enc
        .encode(Frame::Delta {
            previous: &previous,
            area: Rect {
                x: w - 32,
                y: h - 16,
                w: 32,
                h: 16,
            },
            pixels: &pixels,
        })
        .unwrap();
    assert!(packet.len() < 200);
    let idle = enc
        .encode(Frame::Delta {
            previous: &previous,
            area: Rect::screen(0, 0),
            pixels: &[],
        })
        .unwrap();
    assert!(idle.len() < 128, "{} bytes", idle.len());
}

#[test]
#[ignore = "requires ffprobe and ffmpeg"]
fn gaps_duration_and_exact_seek_after_second_key() {
    let mut enc = Encoder::new(65, 49);
    let mut mux = Matroska::new(Cursor::new(Vec::new()), 65, 49, 60).unwrap();
    let mut first = texture(65, 49);
    let mut last = first.clone();
    last[0] = 99;
    mux.write(Duration::ZERO, enc.encode(Frame::Key(&first)).unwrap())
        .unwrap();
    mux.write(
        Duration::from_millis(3400),
        enc.encode(Frame::Delta {
            previous: &first,
            area: Rect::screen(0, 0),
            pixels: &[],
        })
        .unwrap(),
    )
    .unwrap();
    mux.write(
        Duration::from_millis(6900),
        enc.encode(Frame::Key(&last)).unwrap(),
    )
    .unwrap();
    first[0] = 104;
    mux.write(
        Duration::from_millis(6950),
        enc.encode(Frame::Delta {
            previous: &last,
            area: Rect::screen(65, 49),
            pixels: &first,
        })
        .unwrap(),
    )
    .unwrap();
    let file = std::env::temp_dir().join(format!("ul-seek-{}.mkv", std::process::id()));
    fs::write(
        &file,
        mux.finish(Duration::from_secs(7)).unwrap().into_inner(),
    )
    .unwrap();
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "packet=pts_time:format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&file)
        .output()
        .unwrap();
    let seek = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-ss", "6.95", "-i"])
        .arg(&file)
        .args([
            "-frames:v",
            "1",
            "-pix_fmt",
            "bgr24",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .unwrap();
    fs::remove_file(file).unwrap();
    assert_eq!(
        String::from_utf8(probe.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["0.000000", "3.400000", "6.900000", "6.950000", "7.000000"]
    );
    assert_eq!(seek.stdout.len(), 65 * 49 * 3);
    assert_eq!(seek.stdout[0], 104);
}

#[test]
fn reject_invalid_packets_and_non_monotonic_times() {
    let mut mux = Matroska::new(Cursor::new(Vec::new()), 2, 2, 60).unwrap();
    assert!(mux.write(Duration::ZERO, &[0]).is_err());
    assert!(mux.write(Duration::ZERO, &[]).is_err());
    mux.write(Duration::ZERO, &[1]).unwrap();
    mux.write(Duration::from_millis(10), &[0]).unwrap();
    assert!(mux.write(Duration::from_millis(9), &[0]).is_err());
}

#[test]
fn reject_truncated_or_misaligned_patches() {
    let mut enc = Encoder::new(65, 67);
    let raw = vec![0; 65 * 67 * 4];
    assert!(enc.encode(Frame::Key(&raw[..8])).is_err());
    enc.encode(Frame::Key(&raw)).unwrap();
    for area in [
        Rect {
            x: 1,
            y: 0,
            w: 32,
            h: 32,
        },
        Rect::screen(32, 31),
        Rect {
            x: 64,
            y: 0,
            w: 2,
            h: 32,
        },
        Rect {
            x: usize::MAX,
            y: 0,
            w: 1,
            h: 32,
        },
    ] {
        assert!(enc
            .encode(Frame::Delta {
                previous: &raw,
                area,
                pixels: &raw[..area.w * area.h * 4]
            })
            .is_err());
    }
    assert!(enc
        .encode(Frame::Delta {
            previous: &raw,
            area: Rect::screen(32, 32),
            pixels: &raw[..4]
        })
        .is_err());
}

#[test]
#[ignore = "requires ffmpeg"]
fn scroll_across_bands_and_then_patch_at_last_column() {
    let (w, h) = (515, 315);
    let mut enc = Encoder::new(w, h);
    let mut mux = Matroska::new(Cursor::new(Vec::new()), w, h, 60).unwrap();
    let mut prev = texture(w, h);
    mux.write(Duration::ZERO, enc.encode(Frame::Key(&prev)).unwrap())
        .unwrap();
    let mut expected: Vec<u8> = prev
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p[..3].iter().copied())
        .collect();
    for (i, dy) in [6, 6, 6, -6, -6, 0, 0, -8].into_iter().enumerate() {
        let mut next = shift(&prev, w, h, 0, dy);
        next[(w * 167 + 514) * 4 + 1] ^= 1;
        let area = if dy == 0 {
            Rect {
                x: 512,
                y: 160,
                w: 3,
                h: 32,
            }
        } else {
            Rect::screen(w, h)
        };
        let patch: Vec<u8> = (area.y..area.y + area.h)
            .flat_map(|y| &next[(y * w + area.x) * 4..(y * w + area.x + area.w) * 4])
            .copied()
            .collect();
        let packet = enc
            .encode(Frame::Delta {
                previous: &prev,
                area,
                pixels: &patch,
            })
            .unwrap();
        mux.write(Duration::from_millis(17 * (i + 1) as u64), packet)
            .unwrap();
        expected.extend(next.as_chunks::<4>().0.iter().flat_map(|p| &p[..3]));
        prev = next;
    }
    decode(
        &mux.finish(Duration::from_millis(153)).unwrap().into_inner(),
        &expected,
        "bands",
    );
}

#[test]
fn delta_without_a_reference_is_never_serialized() {
    let raw = vec![0; 128 * 128 * 4];
    let mut enc = Encoder::new(128, 128);
    assert!(enc
        .encode(Frame::Delta {
            previous: &raw,
            area: Rect::screen(128, 128),
            pixels: &raw
        })
        .is_err());
}

fn move_with_edits(raw: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut pixels = shift(raw, w, h, -7, 5);
    // A changing overlay intersects every tile, including interior tiles.
    for y in (9..h).step_by(32) {
        for x in (10..w).step_by(32) {
            pixels[(y * w + x) * 4 + 1] ^= 0x7f;
        }
    }
    pixels
}

#[test]
fn moving_with_edits_reuses_the_matching_part() {
    let (w, h) = (512, 384);
    let mut enc = Encoder::new(w, h);
    let prev = texture(w, h);
    enc.encode(Frame::Key(&prev)).unwrap();
    let next = move_with_edits(&prev, w, h);
    let packet = enc
        .encode(Frame::Delta {
            previous: &prev,
            area: Rect::screen(w, h),
            pixels: &next,
        })
        .unwrap();
    assert!(
        packet.len() < prev.len() / 4,
        "motion plus changes took {} bytes",
        packet.len()
    );
}

#[test]
#[ignore = "requires ffmpeg"]
fn moving_with_edits_decodes_every_residual() {
    let (w, h) = (321, 237);
    let mut enc = Encoder::new(w, h);
    let mut movie = Matroska::new(Cursor::new(Vec::new()), w, h, 60).unwrap();
    let prev = texture(w, h);
    movie
        .write(Duration::ZERO, enc.encode(Frame::Key(&prev)).unwrap())
        .unwrap();
    let next = move_with_edits(&prev, w, h);
    let packet = enc
        .encode(Frame::Delta {
            previous: &prev,
            area: Rect::screen(w, h),
            pixels: &next,
        })
        .unwrap();
    movie.write(Duration::from_millis(17), packet).unwrap();
    let expected = prev
        .as_chunks::<4>()
        .0
        .iter()
        .chain(next.as_chunks::<4>().0)
        .flat_map(|p| p[..3].iter().copied())
        .collect::<Vec<_>>();
    decode(
        &movie
            .finish(Duration::from_millis(34))
            .unwrap()
            .into_inner(),
        &expected,
        "residuals",
    );
}

// Guard the transitions between a tiny vector table, a large unrelated
// picture, and sparse changes. Includes the smallest and clipped edge blocks.
#[test]
#[ignore = "requires ffmpeg"]
fn variable_entropy_and_block_edges_remain_exact() {
    for (w, h) in [
        (1, 1),
        (2, 17),
        (31, 33),
        (32, 32),
        (33, 31),
        (129, 111),
        (489, 307),
    ] {
        let mut encoder = Encoder::new(w, h);
        let mut mux = Matroska::new(Cursor::new(Vec::new()), w, h, 60).unwrap();
        let mut reference = vec![0; w * h * 4];
        let mut expected = Vec::new();
        let mut seed = 0x1828_457fu32;
        for id in 0..13 {
            let mut current = reference.clone();
            match id % 5 {
                1 => {
                    for byte in &mut current {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        *byte = seed as u8;
                    }
                }
                2 => current[(w * h - 1) * 4 + 2] ^= 1,
                3 => current = shift(&reference, w, h, -1, 1),
                4 => current.fill(0),
                _ => {}
            }
            let packet = encoder
                .encode(if id % 6 == 0 {
                    Frame::Key(&current)
                } else {
                    Frame::Delta {
                        previous: &reference,
                        area: Rect::screen(w, h),
                        pixels: &current,
                    }
                })
                .unwrap();
            mux.write(Duration::from_millis(id * 17), packet).unwrap();
            for pixel in current.as_chunks::<4>().0 {
                expected.extend_from_slice(&pixel[..3]);
            }
            reference = current;
        }
        decode(
            &mux.finish(Duration::from_millis(13 * 17))
                .unwrap()
                .into_inner(),
            &expected,
            &format!("resize-{w}x{h}"),
        );
    }
}

#[test]
fn invalid_dimensions_and_rates_fail_before_writing() {
    for (w, h, rate) in [
        (0, 1, 60),
        (1, 0, 60),
        (3840, 2160, 0),
        (3840, 2160, 241),
        (usize::MAX, usize::MAX, 1),
        (16384, 16384, 60),
    ] {
        let mut sink = Cursor::new(Vec::new());
        assert!(Matroska::new(&mut sink, w, h, rate).is_err());
        assert!(sink.get_ref().is_empty());
    }
}

#[test]
fn independently_scrolling_views_keep_a_small_residual() {
    // Four textured views moving at different rates. Only their newly
    // exposed top/bottom edges should need a substantial amount of data.
    let (w, h) = (512, 256);
    let mut enc = Encoder::new(w, h);
    let mut previous = texture(w, h);
    enc.encode(Frame::Key(&previous)).unwrap();
    for tick in 0..4 {
        let mut pixels = vec![0; previous.len()];
        for y in 0..h {
            for (col, dy) in [-3isize, 5, -7, 9].into_iter().enumerate() {
                let sy = (y as isize + dy).rem_euclid(h as isize) as usize;
                let start = (y * 4 + col) * w;
                let src = (sy * 4 + col) * w;
                pixels[start..start + w].copy_from_slice(&previous[src..src + w]);
            }
        }
        let size = enc
            .encode(Frame::Delta {
                previous: &previous,
                area: Rect::screen(w, h),
                pixels: &pixels,
            })
            .unwrap()
            .len();
        assert!(
            size < previous.len() / 9,
            "independent motion frame {tick} used {size} bytes"
        );
        previous = pixels;
    }
}

#[test]
fn cap_accounts_for_cluster_seek_index_and_trailer() {
    let mut out = Matroska::new(Cursor::new(Vec::new()), 160, 90, 60).unwrap();
    let mut last = 0;
    for n in 0..128 {
        let pts = Duration::from_secs(n * 5);
        let packet = vec![1; 2048];
        let limit = out.bound_after(packet.len());
        assert!(limit > last + 2048);
        out.write(pts, &packet).unwrap();
        last = limit;
    }
    let actual = out
        .finish(Duration::from_secs(640))
        .unwrap()
        .into_inner()
        .len() as u64;
    assert!(actual <= last && last - actual < 128);
}

#[test]
fn a_stopped_scroll_is_idle_even_when_the_background_matches_a_motion_vector() {
    use ul_record::{Differ, Job};

    let (w, h) = (256, 224);
    let full = Rect::screen(w, h);
    let mut before = texture(w, 64);
    before.resize(w * h * 4, 0);
    let after = shift(&before, w, h, 0, 5);
    let mut d = Differ::new(w, h);
    let mut job = Job::default();
    d.key(&before).unwrap();
    d.delta(&before, full, &after, &mut job).unwrap();
    assert!(!job.is_repeat());

    // A full read on GDI and an invalidated but unchanged X11 patch
    // should both leave the current picture on screen without a packet.
    d.delta(&after, full, &after, &mut job).unwrap();
    assert!(job.is_repeat(), "the full screen stopped moving");
    let area = Rect {
        x: 64,
        y: 96,
        w: 160,
        h: 64,
    };
    let mut patch = vec![0; area.w * area.h * 4];
    d.delta(&after, area, &patch, &mut job).unwrap();
    assert!(job.is_repeat(), "unmodified region after a scroll");
    patch[12] = 1;
    d.delta(&after, area, &patch, &mut job).unwrap();
    assert!(!job.is_repeat());
}

#[test]
fn delta_budget_can_recover_with_a_complete_key() {
    use ul_record::{Differ, Job};
    let (w, h) = (768, 512);
    let image = texture(w, h);
    let prev = vec![0; image.len()];
    let mut d = Differ::new(w, h);
    let mut job = Job::default();
    d.key(&prev).unwrap();
    assert!(!d
        .delta_bounded(&prev, Rect::screen(w, h), &image, &mut job, 200_000)
        .unwrap());
    assert!(job.charge() <= 200_000);
    // The caller replaces the oversized job with the intact screen.
    d.key(&image).unwrap();
    assert!(d
        .delta_bounded(&image, Rect::screen(w, h), &image, &mut job, 200_000)
        .unwrap());
    assert!(job.is_repeat());
}

#[test]
#[ignore = "requires ffmpeg"]
fn noise_key_scroll_and_solid_key_cross_compression_levels() {
    let (w, h) = (768, 512);
    let mut enc = Encoder::new(w, h);
    let mut mux = Matroska::new(Cursor::new(Vec::new()), w, h, 60).unwrap();
    let noisy = texture(w, h);
    let shifted = shift(&noisy, w, h, 0, 7);
    let solid = vec![42; w * h * 4];
    let mut expected = Vec::new();
    for (i, image) in [&noisy, &shifted, &solid, &noisy].into_iter().enumerate() {
        let frame = if i == 1 {
            Frame::Delta {
                previous: &noisy,
                area: Rect::screen(w, h),
                pixels: image,
            }
        } else {
            Frame::Key(image)
        };
        let packet = enc.encode(frame).unwrap();
        if i == 0 {
            assert!(
                packet.len() >= image.len(),
                "high-entropy key should use stored blocks"
            );
        }
        mux.write(Duration::from_millis(17 * i as u64), packet)
            .unwrap();
        expected.extend(image.as_chunks::<4>().0.iter().flat_map(|p| &p[..3]));
    }
    decode(
        &mux.finish(Duration::from_millis(68)).unwrap().into_inner(),
        &expected,
        "levels",
    );
}

#[test]
fn repeated_desktop_elements_compress_across_a_large_cut() {
    // Many repeated, anti-aliased-looking UI dividers and short strokes.
    let (w, h) = (1280, 720);
    let before = vec![0; w * h * 4];
    let mut pixels = before.clone();
    for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let ink = (x % 12 < 2 || y % 23 < 3) && x % 320 < 240 && y % 96 < 80;
        let value = if ink {
            24 + ((x % 12) * 7 + y % 23) as u8
        } else {
            246
        };
        *p = [value, value, value, 0];
    }
    let mut encoder = Encoder::new(w, h);
    encoder.encode(Frame::Key(&before)).unwrap();
    let data = encoder
        .encode(Frame::Delta {
            previous: &before,
            area: Rect::screen(w, h),
            pixels: &pixels,
        })
        .unwrap();
    assert!(
        data.len() < before.len() / 100,
        "large repeated pattern used {} bytes",
        data.len()
    );
}

#[test]
fn committing_a_patch_preserves_unchanged_pixels_and_odd_edges() {
    use ul_record::{Differ, Job};
    let (w, h) = (419, 211);
    let mut previous = texture(w, h);
    let mut differ = Differ::new(w, h);
    let mut job = Job::default();
    differ.key(&previous).unwrap();
    // The packed patch ends partway through a tile in both dimensions.
    let area = Rect {
        x: 32,
        y: 32,
        w: w - 32,
        h: h - 32,
    };
    for frame in 0..7 {
        let mut expected = previous.clone();
        match frame {
            0 => {} // No change, including the full-width bands.
            1 => expected[(area.y * w + area.x) * 4] ^= 1,
            2 => expected[(w * h - 1) * 4 + 2] ^= 1,
            3 => {
                expected[((area.y + 5) * w + area.x + 1) * 4] ^= 1;
                expected[((area.y + 6) * w + w - 3) * 4 + 1] ^= 1;
            }
            4 | 5 => {
                // All comparisons must finish before committing any row.
                let (dx, dy) = if frame == 4 { (5, 6) } else { (-7, -8) };
                let moved = shift(&previous, w, h, dx, dy);
                for y in area.y..h {
                    let start = (y * w + area.x) * 4;
                    let end = (y * w + w) * 4;
                    expected[start..end].copy_from_slice(&moved[start..end]);
                }
            }
            _ => {}
        }
        let patch = (area.y..h)
            .flat_map(|y| &expected[(y * w + area.x) * 4..(y + 1) * w * 4])
            .copied()
            .collect::<Vec<_>>();
        assert!(differ
            .update_patch(&mut previous, area, &patch, &mut job)
            .unwrap());
        assert_eq!(job.is_repeat(), matches!(frame, 0 | 6));
        assert!(
            expected == previous,
            "incorrect reference after patch {frame}"
        );
    }

    // An over-budget delta leaves the last reference intact for make_key.
    let saved = previous.clone();
    let whole = Rect::screen(w, h);
    assert!(!differ
        .update_patch(&mut previous, whole, &vec![0; w * h * 4], &mut job)
        .unwrap());
    assert!(previous == saved);
    assert_eq!(job.charge(), 0);
}
