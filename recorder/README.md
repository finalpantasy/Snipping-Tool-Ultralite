# UL Record

UL Record is a standalone, silent screen recorder for Snipping Tool UL. It starts on demand and exits after saving. The launcher, picker, clipboard and editor do not link to it. The helper needs no account, service, FFmpeg installation or hardware video encoder.

**The saved format is Matroska (.mkv) with lossless ZMBV video.** RGB channels stay at their original 8-bit values. This is especially useful for text, code and interfaces with fine colored lines. Use a player with ZMBV support. For example, run `ffplay -autoexit clip.mkv` if FFmpeg is available. Some browsers, chat apps and default Windows players cannot preview this codec.

The optional UL Play viewer also opens these recordings locally. Open `viewer/ul-play.html` in a recent Edge or Chrome browser and choose the file. The viewer can step through saved frames, display text at 1:1 and export the displayed frame as a PNG. Neither the recorder nor Snipping Tool loads this page.

## Record

On Windows, extract the ZIP into a writable folder. Double-click `ul-record.exe`, press Enter to start, then press Enter again to finish. This creates a new `Recording-<timestamp>.mkv` in the current folder. Minimize the console or move it out of the selected area if you do not want it in the video.

For a timed capture, open a terminal in the extracted folder. The first example records the primary desktop for 30 seconds. The second records a 1920 × 1080 region with the mouse pointer until you press Enter. The last limits the clip to 10 MB.

```powershell
.\ul-record.exe clip.mkv --seconds 30
.\ul-record.exe detail.mkv --region 120,80,1920,1080 --cursor
.\ul-record.exe share.mkv --max-mb 10
```

The default Windows path uses GDI and three reusable top-down bitmaps. To try a smaller readback on an active desktop, add `--dxgi`. This experimental path asks Windows Desktop Duplication for the combined area of changed or moved rectangles, then reads that part of a D3D11 texture. Compression stays on the CPU. It requires a compatible display driver and a crop inside one unrotated monitor. Use the default path for pointer overlay or regions spanning monitors. A driver or display change may end the recording. This option has not been validated on physical Windows hardware.

On a local Linux X11 desktop, use `./ul-record`. The X11 backend needs MIT-SHM 1.2 and a 24-bit TrueColor screen with BGRX storage. XDamage and XFixes allow small captures when only part of the screen changes. Wayland desktop capture is outside this prototype.

| Option | Behavior |
| --- | --- |
| `--fps N` | Requests 1 to 240 samples per second. Defaults to 60. |
| `--region X,Y,W,H` | Selects physical pixels. On Windows, an origin on a monitor to the left or above the primary display can be negative. |
| `--seconds N` | Stops after 1 to 86,400 seconds. Ctrl+C stops early. |
| `--max-mb N` | Stops before the next complete packet would take the finished file over N × 1,000,000 bytes. There is no default cap. |
| `--cursor` | Includes the pointer. |
| `--dxgi` | Windows only. Tries Desktop Duplication. Incompatible with `--cursor`. |
| `--stats` | Prints a machine-readable timing summary to standard error after saving. |
| `--help` | Shows the available options without opening the display. |

The size cap shortens the clip while keeping the captured pixels lossless. The file may be smaller than the limit because the next complete picture would be too large. If the first image alone cannot fit, the command fails without creating a file.

Use a new filename. UL Record refuses to overwrite files. Let the recorder finish before copying the video. Pressing Enter or Ctrl+C writes the seek index and duration. Forcibly closing the console may leave an incomplete file. The recording is local and can include private content in the chosen area. There is no automatic redaction or upload.

## What lossless means here

The encoder stores a full reference image and then describes changes in blocks. For scrolling and moving windows it looks for a translation in the preceding image. A candidate can be copied only after an exact byte comparison. Remaining differences use XOR and DEFLATE. If a change would need more than 6 MiB of scratch data or most of a smaller picture, the recorder sends a fresh full frame. It can use stored DEFLATE blocks on noisy data to keep encoding work bounded. The fourth BGRX byte is padding. RGB values in the source image are the reference for verification.

For a partial update, the recorder finishes all comparisons before changing the reference image. Within each band of 16 rows it copies only the span from the first changed block through the last. During activity it writes a seekable reference frame about every 30 seconds. This refresh can move back by one sample to reuse a buffer that has already held a complete picture. The intervening sample still goes through the normal lossless encoder.

The recording clock is independent of the amount of compression work. When a slot is missed, the next video timestamp advances by the real number of slots. Playback holds the previous picture through the gap. A 60 fps target does not guarantee 60 fresh screen updates. When a screen stays unchanged, the encoder can hold the previous picture until the next update. It writes a final packet for a trailing pause. Timing statistics count sampled slots, saved frames, unchanged samples omitted and missed slots separately. Pixel fidelity and sampling rate are different measurements.

File size depends on how much changes. A static desktop or small edit is cheap. Full-screen videos, games, noise or frequent scene cuts can overwhelm a CPU and use substantial disk space. Uncompressed 3840 × 2160 BGRX at 60 fps moves nearly 2 GB each second. Check available disk space before long captures. Use a smaller area or lower rate for demanding material.

## Build

Use Rust 1.89 or later from this directory. The recorder has its own manifest and lockfile.

```sh
cargo build --release --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Run the Windows build with a Windows Rust toolchain, or cross-compile with the GNU target and its matching MinGW linker. The Linux binary supports X11. The launcher builds independently from the parent repository.

## Reproduce the measurements

The integration tests and fixture use generated pixels. Run these commands from the recorder directory on Linux with Xvfb, xauth, Python 3.11+, FFmpeg, ffprobe and DejaVu Sans, Bold and Mono fonts. Set `UL_FONT_DIR` if the DejaVu files are outside the distribution’s usual folder. The shell and Python runners create fresh private displays. Do not point the live fixture at a working desktop.

```sh
cargo test --locked --test roundtrip -- --include-ignored
tools/test-x11.sh
cargo build --locked --release --bins --examples
python3 tools/test-audit.py
python3 tools/bench.py run-short --mode mixed --seconds 12 --hz 120 --verify-every 1
python3 tools/bench.py run-long --mode mixed --seconds 600 --hz 120 --verify-every 113
python3 tools/bench.py run-hd --mode mixed --hd --seconds 60 --fps 30 --verify-every 60
python3 tools/bench.py run-full --mode full --seconds 60 --hz 75 --verify-every 30
python3 tools/compare.py codecs --mode drag --frames 120
```

Choose a new results folder for each run. The fixture publishes a checked source sequence number and the picture in one X11 copy. It runs independently of capture. The audit decodes every marker, checks presentation times, counts distinct updates and saves a compressed CSV. `--verify-every N` additionally reconstructs every Nth expected picture from its source number and compares every RGB byte. Full verification can take much longer than recording. Use `--capture-only` to time the recorder first and then `--audit-only --verify-every 1` with that same output folder for a complete check. Keep the same fixture build and fonts for capture and verification.

The `mixed` workload cycles through typing, a window drag and document scrolling. `full` repaints an entire scrolling 4K document. Other choices are `typing`, `drag`, `scroll` and `idle`. The separate `noise` case replaces the screen with deterministic random texture at changing offsets. A few seconds can produce hundreds of MB. The `--hd` switch captures a physical 1920 × 1080 crop of the same test surface with no scaling. The requested source update rate is independent of the recording rate. The video size and CPU figures in `result.json` cover the recorder process. The X server, load generator and offline decoder run separately. The codec comparison uses the same raw 4K images for each encoder, then verifies decoded RGB hashes. It needs about 4 GB of temporary space per 120 source images. Use `--temp` to choose a scratch directory.

### Checking long clips

For a full comparison without sending raw 4K frames through a pipe, there is an optional Linux test adapter. It uses a C compiler, pkg-config and development headers for the installed libavformat, libavcodec and libavutil. The adapter links only to the test utility. Run these commands from this directory, using the same build and system fonts for both steps.

```sh
cargo build --release --locked --bins --examples
python3 tools/fast-audit/build.py
python3 tools/fast-audit/test.py
taskset -c 0 python3 tools/bench.py run-one --mode mixed --seconds 600 --hz 120 --capture-only
python3 tools/bench.py run-one --audit-only --avcheck "${CARGO_TARGET_DIR:-target}/release/avcheck"
python3 tools/bench.py run-default --mode mixed --seconds 600 --hz 120 --capture-only
python3 tools/bench.py run-default --audit-only --avcheck "${CARGO_TARGET_DIR:-target}/release/avcheck"
```

Choose a permitted logical CPU number on the test machine. The taskset command constrains the entire recording workload, including the X server and load generator. The audit runs separately. To check the file using the FFmpeg CLI, omit `--avcheck` and use `--verify-every 1`. Both methods compare every red, green and blue value to the source and count visible updates with the three marker pixels excluded.

The adapter test checks that a marker change alone cannot boost the visual frame count and that unused BGRX padding is harmless. It also encodes two intentionally incorrect clips. The decoder has to flag the exact screen coordinate of one changed red bit at the bottom right and a damaged source marker at the top of the document.

In the resulting JSON, `sampled_fps` counts screen samples, `saved_fps` counts encoded packets and `distinct_fps` counts different source IDs. A complete RGB check also reports `visual_fps`, including the first image and every subsequent change outside the marker. A static scene intentionally has one visual update. The `audit_fps` value includes verification work and is independent of recording speed.
