# Screen recording plan (0.4.0)

## Contribution scope — updated 2026-12-27

The user confirmed that the current draft PR should deliver a fully validated Windows **60 FPS screen recording feature first**, with a 30 FPS fallback, optional microphone/system sound, Pause/Resume, region/window/full-screen capture, safe MP4 finalization, and clipboard file delivery. Preserve the ultralight design and the screenshot/voice-note regressions. Require synthetic decode/A-V tests, isolated live frame-rate acceptance, GPU-path/encoder verification, packaging and review. A nominal MP4 frame-rate field alone is not sufficient.

The remainder of the original 0.4.0 plan below (preview/trim, GIF export, Save As/upload, recording History and retention, voice-note recording bar, audio device selection/switching and pre-start meters) is explicitly deferred to later contributions. It is not a reason to expand this core PR or claim those capabilities are implemented. The broader plan remains as a backlog; version bump, publication and merging are separately authorized decisions for the maintainers. This draft uses 60 FPS by default rather than the original plan's 30 FPS default. The Windows capture indicator follows OS policy so older Windows versions can start the capture.

Approved 2026-12-16 as the release after 0.3.32. **Status:** voice notes (stage 1) are built on branch feat/voice-notes-20261216: hotkey and tray start/stop, microphone and PC-sound switches in Settings > Windows, file copied to the clipboard, notification. Not yet: the floating recording bar with level meters, preview/trim, History entries, cleanup of old notes, and all video. Windows first. macOS later through ScreenCaptureKit and AVFoundation. Linux later through the system's GStreamer, or not at all; no bundled encoder.

## What the user gets

The goal is quick clips and voice notes you paste straight into a chat, an email or a document, the same way snips work today.

### Three modes

| Mode | Output | Start |
| --- | --- | --- |
| **Video with sound** | MP4 (H.264 + AAC) | **Record** in home and tray, hotkey <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>R</kbd> |
| **Video only** | MP4 with no audio track | Same, with both sound switches off |
| **Voice note** | M4A (AAC, mono, 96 kbps: about 0.7 MB a minute; 96 kbps is the lowest rate Windows' AAC encoder accepts) | **Voice note** in home and tray, hotkey <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>V</kbd> |

Both hotkeys can be changed or turned off in Settings. The defaults avoid <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>R</kbd>, which browsers use for a hard reload.

### Sound sources

Two switches, shown on the recording bar and in **Settings > Recording**. The last choice is remembered per mode.

- **Microphone**: your voice. A device menu lists every input; the default follows Windows.
- **PC sound**: what the computer is playing (WASAPI loopback), for recording a video call, a demo with sound, or a clip.

Any mix works: microphone only, PC sound only, both (mixed into one track), or neither (video only). A voice note needs at least one source on. A live level meter beside each switch shows that sound is coming in before you start.

### Recording

- Video uses the same area picker as snips: drag an area, click a window, or pick the whole screen. Countdown and Esc to cancel, as for snips.
- A small floating bar shows the timer, **Pause**, **Stop**, the two sound switches and their level meters. The bar is left out of the video.
- A voice note opens only the bar (no picker) and starts at once.

### After Stop: ready to paste

- The file is **on the clipboard as a file** the moment you press Stop (CF_HDROP with a copy drop effect, the same as Copy in File Explorer). Pasting into Slack, Teams, Discord, WhatsApp, Gmail, Outlook, Word or a folder attaches it. A toast says "Voice note copied (0:42, 340 KB)".
- A preview window plays it and offers **Trim** (start and end handles; trimming copies the new file again), **Save as**, **Save as GIF** (video only), **Copy** and **Upload** (Catbox; the size limit is checked first).
- A note under the size shows when a file is over common chat limits (Discord free 10 MB, email 25 MB).
- Recordings live in `Videos\Snipping Tool UL` so pasted links keep working. Unsaved ones older than 7 days are removed; History lists them beside snips when History is on.

## How it works (Windows)

- Capture: `Windows.Graphics.Capture` (GraphicsCaptureItem for a monitor or window, Direct3D11CaptureFramePool). The cursor is included and the yellow border is turned off where Windows allows it (Windows 11).
- Crop and color conversion on the GPU (D3D11 video processor, BGRA to NV12).
- Encode: Media Foundation `IMFSinkWriter` to MP4. Hardware H.264 when available, otherwise the software encoder. 30 fps by default, 60 as an option. Variable frame rate: no frames are written while the screen is still.
- Audio: WASAPI capture for the microphone and WASAPI loopback for PC sound, resampled to 48 kHz and mixed in one thread, encoded as AAC by the same sink writer. A voice note uses a sink writer with only the audio stream (M4A), so no D3D device or capture session is created.
- Clipboard: `CF_HDROP` plus `Preferred DropEffect = DROPEFFECT_COPY`, published through the existing clipboard queue so a later snip or recording wins.
- GIF: decode the trimmed MP4 range with `IMFSourceReader`, take 10–15 fps, quantize each frame to a shared palette and write it with the `gif` crate. Capped at 30 seconds or 1280 px wide, with a warning.
- Every recording module loads only when Record is pressed. The D3D device and sink writer are released when the preview closes.

## Budgets (checked by the release)

| | Budget |
| --- | --- |
| Executable growth | 1.5 MB or less |
| Idle CPU and memory, snip speed | No change from 0.3.32 (same benchmark) |
| Time from pressing Stop on the picker to recording | 300 ms or less |
| Voice note: hotkey to recording | 150 ms or less |
| Stop to file on the clipboard (1-minute voice note / 1-minute 1080p video) | 200 ms / 500 ms or less |
| CPU while recording 1080p at 30 fps with the hardware encoder | 5% or less on the test PC |
| Extra memory while recording | 150 MB or less |
| Dropped frames over a short 10–20-second target-resolution capture | under 1% |

## Tests (all headless)

- Encode a synthetic frame sequence and audio tone to MP4, read it back, check the duration, frame count, resolution and audio length.
- Trim and GIF export on a fixture clip: frame count, palette size, file size limit.
- A/V sync: a flash in the frames and a click in the audio must line up within 50 ms.
- Mixing: microphone only, PC sound only, both and neither produce the right tracks; a voice note with both off is refused with a message.
- Clipboard: after Stop the clipboard holds one CF_HDROP path to the finished file with the copy drop effect, and a newer snip replaces it.
- Settings round-trip for the microphone, system sound, frame rate and hotkey.
- Live capture is checked only on a hidden desktop or a GitHub runner, never on the working desktop.

## Not in 0.4.0

Webcam overlay, drawing during recording, editing beyond trim, and recording on macOS or Linux.
## Implementation update — 2026-12-26

A development-only video capture MVP is being built on feat/60fps-screen-recording: primary-monitor Windows Graphics Capture, timestamped video-only H.264 MP4, 30/60 FPS selection, tray/Home start-stop, clipboard file delivery, and a 2 GiB start / 1 GiB stop free-space guard. It is not yet the complete 0.4.0 scope. See docs/60FPS-IMPLEMENTATION-STATUS.md for implemented work, local verification and release blockers. In particular, audio muxing, region/window selection, the floating recording bar, GPU conversion, preview/trim, isolated live capture and performance benchmarks remain outstanding. Do not publish 0.4.0 based on the MVP alone.
