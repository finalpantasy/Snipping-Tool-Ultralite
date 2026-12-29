#![cfg(target_os = "linux")]
//! Only run on the new, private Xvfb opened by tools/test-x11.sh.
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::xproto::{ConnectionExt, CreateGCAux, ImageFormat},
};

#[test]
#[ignore = "requires a disposable Xvfb server and ffmpeg"]
fn capture_clips_damage_and_keeps_single_pixel_changes() {
    assert_eq!(
        std::env::var("UL_TEST_DISPLAY").unwrap(),
        std::env::var("DISPLAY").unwrap()
    );
    assert!(std::env::var("XAUTHORITY").unwrap().contains("xvfb-run."));
    let (c, s) = x11rb::connect(None).unwrap();
    let screen = &c.setup().roots[s];
    assert_eq!(
        (screen.width_in_pixels, screen.height_in_pixels),
        (320, 200)
    );
    let root = screen.root;
    let gc = c.generate_id().unwrap();
    c.create_gc(gc, root, &CreateGCAux::new())
        .unwrap()
        .check()
        .unwrap();
    let put = |x, y, w, h, data: &[u8]| {
        c.put_image(ImageFormat::Z_PIXMAP, root, gc, w, h, x, y, 0, 24, data)
            .unwrap()
            .check()
            .unwrap();
    };
    let mut raw = vec![0_u8; 145 * 99 * 4];
    for (i, p) in raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p.copy_from_slice(&[i as u8, (i >> 3) as u8, (i >> 8) as u8, 0]);
    }
    put(7, 11, 145, 99, &raw);
    let bgr = |data: &[u8]| {
        data.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| p[..3].iter().copied())
            .collect::<Vec<_>>()
    };
    let mut known = vec![bgr(&raw)];
    let file = std::env::temp_dir().join(format!("ul-x11-{}.mkv", std::process::id()));
    let mut proc = Command::new(env!("CARGO_BIN_EXE_ul-record"))
        .arg(&file)
        .args(["--region", "7,11,145,99", "--seconds", "1", "--fps", "30"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut status = String::new();
    BufReader::new(proc.stdout.take().unwrap())
        .read_line(&mut status)
        .unwrap();
    assert!(status.starts_with("Recording"), "{status}");
    for (x, y) in [(144, 98), (0, 0), (64, 65), (124, 32)] {
        std::thread::sleep(Duration::from_millis(120));
        let pixel = [222, 81, 15, 0];
        let start = (y * 145 + x) * 4;
        raw[start..start + 4].copy_from_slice(&pixel);
        known.push(bgr(&raw));
        put(7 + x as i16, 11 + y as i16, 1, 1, &pixel);
        put(152, 110, 1, 1, &pixel);
    }
    assert!(proc.wait().unwrap().success());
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
    let mut states = Vec::new();
    for frame in decoded.stdout.chunks(145 * 99 * 3) {
        let id = known
            .iter()
            .position(|image| image == frame)
            .expect("unexpected captured pixels");
        if states.last() != Some(&id) {
            states.push(id);
        }
    }
    assert_eq!(states, [0, 1, 2, 3, 4]);
}

#[test]
#[ignore = "requires a disposable Xvfb server and ffmpeg"]
fn moving_pointer_is_clipped_and_leaves_no_track_or_idle_full_reads() {
    assert_eq!(
        std::env::var("UL_TEST_DISPLAY").unwrap(),
        std::env::var("DISPLAY").unwrap()
    );
    assert!(std::env::var("XAUTHORITY").unwrap().contains("xvfb-run."));
    let (c, s) = x11rb::connect(None).unwrap();
    let screen = &c.setup().roots[s];
    assert_eq!(
        (screen.width_in_pixels, screen.height_in_pixels),
        (320, 200)
    );
    let root = screen.root;
    let gc = c.generate_id().unwrap();
    c.create_gc(gc, root, &CreateGCAux::new())
        .unwrap()
        .check()
        .unwrap();
    let raw = [80, 120, 160, 0].repeat(320 * 200);
    c.put_image(ImageFormat::Z_PIXMAP, root, gc, 320, 200, 0, 0, 0, 24, &raw)
        .unwrap()
        .check()
        .unwrap();
    let warp = |x, y| {
        c.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, x, y)
            .unwrap()
            .check()
            .unwrap()
    };
    warp(54, 68);
    let file = std::env::temp_dir().join(format!("ul-pointer-{}.mkv", std::process::id()));
    let mut proc = Command::new(env!("CARGO_BIN_EXE_ul-record"))
        .arg(&file)
        .args([
            "--cursor",
            "--stats",
            "--region",
            "24,24,240,144",
            "--seconds",
            "2",
            "--fps",
            "25",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut status = String::new();
    BufReader::new(proc.stdout.take().unwrap())
        .read_line(&mut status)
        .unwrap();
    assert!(status.starts_with("Recording"), "{status}");
    std::thread::sleep(Duration::from_millis(400));
    warp(209, 107);
    std::thread::sleep(Duration::from_millis(400));
    warp(24, 24);
    std::thread::sleep(Duration::from_millis(400));
    warp(310, 186);
    let result = proc.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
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
    assert!(decoded.status.success());
    let mut locations = Vec::new();
    for frame in decoded.stdout.chunks(240 * 144 * 3) {
        let mut mask = 0;
        for (i, pixel) in frame.as_chunks::<3>().0.iter().enumerate() {
            if *pixel != [80, 120, 160] {
                let (x, y) = (i % 240, i / 240);
                mask |= match (x, y) {
                    (8..=55, 22..=68) => 1,
                    (158..=215, 55..=108) => 2,
                    (0..=20, 0..=20) => 4,
                    _ => panic!("unexpected cursor pixel at {x},{y}"),
                }
            }
        }
        if locations.last() != Some(&mask) {
            locations.push(mask);
        }
    }
    assert_eq!(locations, [1, 2, 4, 0]);
    let log = String::from_utf8(result.stderr).unwrap();
    let pct: f64 = log
        .split("\"read_pct\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        pct < 30.0,
        "copied {pct}% of a full screen every tick with idle pointer"
    );
}

#[test]
#[ignore = "requires a disposable Xvfb server and ffprobe"]
fn enter_stops_and_closes_the_index_without_a_fixed_duration() {
    use std::io::Write;
    assert_eq!(
        std::env::var("UL_TEST_DISPLAY").unwrap(),
        std::env::var("DISPLAY").unwrap()
    );
    assert!(std::env::var("XAUTHORITY").unwrap().contains("xvfb-run."));
    let file = std::env::temp_dir().join(format!("ul-stop-{}.mkv", std::process::id()));
    let mut proc = Command::new(env!("CARGO_BIN_EXE_ul-record"))
        .arg(&file)
        .args(["--region", "0,0,32,32"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut status = String::new();
    BufReader::new(proc.stdout.take().unwrap())
        .read_line(&mut status)
        .unwrap();
    assert!(status.starts_with("Recording"), "{status}");
    std::thread::sleep(Duration::from_millis(300));
    proc.stdin.take().unwrap().write_all(b"\n").unwrap();
    let output = proc.wait_with_output().unwrap();
    assert!(output.status.success());
    let log = String::from_utf8(output.stderr).unwrap();
    assert!(log.contains("Saved"));
    assert!(!log.contains("UL_STATS"));
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&file)
        .output()
        .unwrap();
    fs::remove_file(file).unwrap();
    assert!(probe.status.success());
    let seconds = String::from_utf8(probe.stdout)
        .unwrap()
        .trim()
        .parse::<f64>()
        .unwrap();
    assert!((0.25..1.5).contains(&seconds), "duration {seconds} s");
}

#[test]
#[ignore = "requires a disposable Xvfb server and ffprobe"]
fn idle_screen_needs_only_one_full_capture() {
    assert_eq!(
        std::env::var("UL_TEST_DISPLAY").unwrap(),
        std::env::var("DISPLAY").unwrap()
    );
    assert!(std::env::var("XAUTHORITY").unwrap().contains("xvfb-run."));
    let file = std::env::temp_dir().join(format!("ul-idle-{}.mkv", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_ul-record"))
        .arg(&file)
        .args([
            "--region",
            "40,35,192,118",
            "--seconds",
            "1",
            "--fps",
            "25",
            "--stats",
        ])
        .output()
        .unwrap();
    let log = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{log}");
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
    fs::remove_file(file).unwrap();
    let times = String::from_utf8(probe.stdout)
        .unwrap()
        .lines()
        .map(|l| l.parse::<f64>().unwrap())
        .collect::<Vec<_>>();
    // A key and a final hold keep the complete playback duration. Nothing
    // between them needs to be compressed or decoded on a static screen.
    assert_eq!(times.len(), 3, "{times:?}");
    assert_eq!(times[0], 0.0);
    assert!(times[1] >= 0.85 && times[1] < 1.0);
    assert_eq!(times[2], 1.0);
    let pct: f64 = log
        .split("\"read_pct\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let count: f64 = log
        .split("\"samples\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        (count * pct - 100.0).abs() < 0.1,
        "unexpected screen read on a still image: {log}"
    );
}

#[test]
#[ignore = "requires a disposable Xvfb server, ffprobe and ffmpeg"]
fn file_limit_leaves_a_playable_prefix_below_one_decimal_mb() {
    assert_eq!(
        std::env::var("UL_TEST_DISPLAY").unwrap(),
        std::env::var("DISPLAY").unwrap()
    );
    assert!(std::env::var("XAUTHORITY").unwrap().contains("xvfb-run."));
    let (c, index) = x11rb::connect(None).unwrap();
    let screen = &c.setup().roots[index];
    let root = screen.root;
    assert_eq!(
        (screen.width_in_pixels, screen.height_in_pixels),
        (320, 200)
    );
    let gc = c.generate_id().unwrap();
    c.create_gc(gc, root, &CreateGCAux::new())
        .unwrap()
        .check()
        .unwrap();
    let file = std::env::temp_dir().join(format!("ul-cap-{}.mkv", std::process::id()));
    let mut recorder = Command::new(env!("CARGO_BIN_EXE_ul-record"))
        .arg(&file)
        .args(["--seconds", "8", "--fps", "20", "--max-mb", "1", "--stats"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(recorder.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.starts_with("Recording"));
    let mut state = 197u32;
    let mut changed = vec![0; 320 * 200 * 4];
    for _ in 0..50 {
        if recorder.try_wait().unwrap().is_some() {
            break;
        }
        for p in changed.as_chunks_mut::<4>().0 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *p = (state & 0xffffff).to_le_bytes();
        }
        c.put_image(
            ImageFormat::Z_PIXMAP,
            root,
            gc,
            320,
            200,
            0,
            0,
            0,
            24,
            &changed,
        )
        .unwrap()
        .check()
        .unwrap();
        std::thread::sleep(Duration::from_millis(85));
    }
    let result = recorder.wait_with_output().unwrap();
    let log = String::from_utf8(result.stderr).unwrap();
    assert!(
        result.status.success() && log.contains("\"capped\":true"),
        "{log}"
    );
    let size = fs::metadata(&file).unwrap().len();
    assert!((500_000..=1_000_000).contains(&size), "{size}");
    let decode = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(&file)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&file)
        .output()
        .unwrap();
    fs::remove_file(file).unwrap();
    assert!(decode.status.success() && decode.stderr.is_empty());
    let seconds = String::from_utf8(probe.stdout)
        .unwrap()
        .trim()
        .parse::<f64>()
        .unwrap();
    assert!((0.0..8.0).contains(&seconds));
}
