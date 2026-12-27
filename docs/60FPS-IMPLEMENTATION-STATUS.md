# 60 FPS screen recording implementation status

Updated: 2026-12-27

## Current branch

- Branch: feat/60fps-screen-recording
- Base: upstream main at c11eed2
- Installed application: 0.3.32 remains unchanged. No installer, startup registration, or live app replacement was performed.
- Release target in the approved plan: 0.4.0.
- Current state: **development MVP only; not ready to publish or merge**.

## Implemented in the development branch

- Windows Graphics Capture session for the primary monitor, running on the crate's free-threaded capture worker.
- Video-only H.264 MP4 output through Media Foundation.
- 60 FPS default, with a 30 FPS fallback option in Settings.
- Source capture timestamps are retained in the MP4 timeline. The writer holds one sample until the next timestamp so frame durations and the final quiet interval can be finalized correctly.
- Frames arriving faster than the selected cadence are dropped and counted; large gaps remain gaps rather than speeding up playback.
- Resolution-aware target bitrate (bounded 4–60 Mbps) and Media Foundation hardware transforms requested where available. The actual encoder selected is not yet measured.
- Start/Stop from the Home Options menu and tray, with Ctrl+Shift+Alt+R by default.
- Recordings are written under the existing recordings folder, finalized from a partial path, and copied to the clipboard as a file.
- Stop and app-quit paths request capture shutdown and wait for finalization. Video recording and voice-note recording are mutually exclusive.
- Settings migration defaults old configs to 60 FPS and the new shortcut.
- Disk safety: refuse to start below 2 GiB free; automatically stop and finalize below a 1 GiB reserve; report disk-monitor failures and stop safely.
- Odd monitor dimensions are handled by cropping only the final row and/or column to an even H.264 4:2:0 frame size; the captured source dimensions remain checked for display-mode changes.
- Hand-edited or stale recording FPS values are normalized to the supported 60 FPS default; the supported 30 FPS and 60 FPS choices round-trip unchanged.
- A Media Foundation source-reader regression test opens a finalized MP4 and checks its H.264 subtype, encoded dimensions, nominal frame rate and sample count. Decoder output, seeking, authoritative duration and audio-track validation remain outstanding.
- The 2 GiB recording-start and 1 GiB stop-reserve boundaries have direct unit tests. Disk API failures and live reserve-crossing behavior still need isolated integration coverage.

## Local verification completed

- cargo fmt --all -- --check: passed.
- cargo check --locked: passed after the capture, writer, tray, home-menu, Settings, and disk-guard integration.
- cargo xtask i18n: 410 source strings; 0 missing and 0 stale entries across all 15 non-English catalogs.
- cargo test --lib --locked: 119 passed, 0 failed, 3 ignored at the last completed run (before the latest bitrate and config migration tests were added).
- cargo clippy --locked --all-targets: completed successfully; the repository emitted existing warnings. The current PR CI run must be treated as authoritative for the final revision.
- The initial cargo test --all-targets baseline completed with 506 passed, 0 failed; that run preceded the current UI integration and is not a release acceptance result.
- Latest local validation on 2026-12-27: `cargo xtask check --json` passed format, all 15 translation catalogs, changed-file lint and 133 tests across library + voice-note suites (0 failed, 4 ignored). This targeted command is not a substitute for the full hosted Windows workflow.
- A later full cargo test --locked local attempt exceeded the PC's available memory during linking and was stopped by the tool session. It is not counted as a pass.
- Local PC build jobs were limited to one or two to reduce memory pressure. No release build was run on the working PC after memory pressure was observed. The user prefers short, targeted capture checks rather than 30–60-minute sessions or an oversized testbench.

## Release blockers

1. **Capture selection:** current implementation captures the primary monitor only. It is not connected to the existing region/window/full-screen picker.
2. **Recording bar:** no floating timer/control bar, Pause/Resume, countdown, or Esc cancellation yet.
3. **Audio:** video mode is currently video-only. Microphone and WASAPI loopback are not muxed into the MP4. Existing voice notes remain a separate feature.
4. **GPU pipeline:** frame bytes are read back for the CPU H.264 writer. GPU crop and BGRA-to-NV12 conversion are not implemented or verified.
5. **Performance:** no sustained 1080p60/1440p60/4K benchmark, dropped-frame soak, memory budget, or idle-regression comparison has been completed.
6. **Live capture acceptance:** not run on the working desktop. It must run on an isolated hidden desktop or suitable Windows CI runner.
7. **After Stop:** no preview, trim, GIF export, upload, History entry, or 7-day cleanup integration.
8. **Packaging and release:** no final 0.4.0 version bump, portable package verification, signed/attested release, or upstream PR checks have passed yet.

## Required next steps

- Add region/window capture and crop/scale handling.
- Add a floating recording bar with Pause/Resume/Stop and safe cancellation.
- Decide and implement audio track support (mic, PC loopback, both, or neither) with A/V sync tests; otherwise explicitly scope the release to video-only and revise the approved plan.
- Use the D3D11 video processor or another verified GPU path for crop and NV12 conversion, then verify hardware/software encoder selection.
- Add read-back tests for MP4 duration, frame count, timestamps, resolution and audio where enabled.
- Run one short isolated 10–20-second live capture at the intended resolution; verify playback, duration, resolution, 60 FPS metadata, visible motion, and dropped-frame count. Spot-check CPU and compare idle snip responsiveness with 0.3.32. Avoid long soak tests and multi-resolution benchmark suites unless explicitly requested.
- Run all upstream CI steps, portable packaging, and GitHub bot checks on a draft PR. Do not merge or publish a release until all blockers are resolved and maintainers approve.
## Hosted CI status

- Fork-side draft validation PR: https://github.com/s66ql/Snipping-Tool-Ultralite/pull/1
- Upstream contribution draft PR: https://github.com/finalpantasy/Snipping-Tool-Ultralite/pull/4
- The upstream PR's first workflow run is blocked with action_required because the upstream maintainer must approve workflows from this fork. This cannot be approved by the fork author.
- For HEAD `33d02e15017033555939fdd3723e38a4481db0d5`, fork runs [51991301622](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/51991301622) and [51991307307](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/51991307307) both completed Windows/headless and Linux jobs successfully. Their macOS jobs were cancelled, making each workflow conclusion `failure`; do not call the full matrix green. The product plan is Windows-first and explicitly defers macOS.
- The first fork-side CI run failed only the translation-catalog test; all new strings have now been translated, stale keys removed, and cargo xtask i18n reports 0 missing/0 stale. A new push is required to rerun hosted CI.
- GitHub Actions workflows have now been enabled on the user's fork. A subsequent branch push will trigger fork-side CI; those results, not local-only checks, are the acceptance signal for this commit.

## Continuation checkpoint — 2026-12-27

- Recovered the previous session's uncommitted single-monitor region-selection implementation from its working-tree diff. Integrated the region picker, window-rectangle picker and full-screen monitor-under-pointer mode. Regions spanning monitors are explicitly rejected; the window picker is still a monitor crop, not an isolated WGC window target.
- Reused the existing countdown and Escape cancellation; the recording hotkey cancels a pending countdown. The normal event-proxy hotkey handler now recognizes the video shortcut. Release the frozen picker before live WGC begins and restore the prior canvas on cancellation or Stop.
- Added crop-offset, odd-size, invalid-rectangle and negative-monitor-origin unit coverage. This is still a CPU crop; GPU conversion and hardware encoder verification remain blockers.
- Commit `3f0250f` fixes frame throttling by anchoring cadence to capture timestamps rather than the preceding accepted frame, with jitter, duplicate and out-of-order timestamp regression tests. A simulated 60-second cadence at 30 and 60 FPS with ±0.9 ms jitter retained every expected slot; this is not a live recording benchmark.
- The prior HEAD `f4da603` fork CI run [52012583576](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52012583576) passed Windows/headless and Linux; the cancelled macOS job was requested to rerun. The cadence fix has a new [CI run](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52043341850); its format check passed, other checks were still running when recorded. The upstream run requires maintainer approval.
- A headless local check was attempted, but the remote connection failed to return a usable result. No local compile/test success is claimed for the picker changes. No live capture, installation, or app replacement was performed. The pre-existing local working tree was not overwritten; reconcile it with the remote branch after desktop connectivity returns.
- Remaining release blockers include isolated window capture, floating control bar and Pause/Resume, audio muxing and A/V sync, GPU conversion, decoded playback/seek/trim/GIF/History/retention, isolated capture acceptance, performance and final packaging. Keep both PRs in draft; do not merge or release.

### Audio and formatting checkpoint

- The first picker run failed the Windows format-only step; the exact rustfmt corrections from [run 52043543753](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52043543753) were applied before retrying compilation.
- The Media Foundation AAC stream setup and sample-count timestamp writer are shared between voice notes and the optional H.264/AAC MP4 sink writer. The capture path remains video-only until opt-in source controls and live WASAPI clock integration are implemented and validated.
- A deterministic headless MP4 fixture now writes a simultaneous video flash and audio pulse, decodes both streams, checks frame count and audio length, and asserts the measured synthetic A/V offset is under 50 ms. The video-only test also rejects accidental writes without an audio stream. Test code is committed for hosted validation; passing results are not claimed until the checks finish.

### GPU crop checkpoint

- Restored the exact formatting correction from the AAC commit's hosted Windows check ([run 52043806126](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52043806126)); the check had stopped at rustfmt, before compilation.
- Replaced the full-monitor CPU crop with the locked windows-capture 2.0.1 `Frame::buffer_crop` path. The dependency's 2.0.1 implementation uses D3D11 CopySubresourceRegion to copy only the selected, even-aligned rectangle into a staging texture. Full even-sized monitors still use the direct frame buffer. This removes the extra full-monitor CPU crop and skips staging readback completely for timestamp-rate-limited frames.
- Added headless tests for the GPU crop box coordinates, even dimensions, out-of-bounds/overflow rejection and pre-readback cadence. GPU crop output is not yet verified on a live desktop; the remaining BGRA-to-NV12 conversion and hardware H.264 encoder measurement stay open.

### Direct window capture checkpoint

- The picker now preserves each selected window's HWND and owning process ID and matches the clipped frozen-picker rectangle back to the front-most candidate. Window recording uses the actual WGC Window target instead of a monitor crop. It rejects a closed, minimized, invalid or process-mismatched target before starting.
- Window encoder dimensions are initialized from the first WGC frame (rather than GetWindowRect, which can contain invisible borders). Fixed-size recording refuses a resolution change instead of silently writing malformed frames. Moving the target window does not change its identity; resizing and target closure still require live acceptance coverage.
- Added headless matching coverage for overlapping clipped windows; the previous GPU crop remains for region/full-screen capture. No actual window/monitor capture was run on the user's working desktop.
- The preceding GPU-crop run [52043997290](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52043997290) stopped at a single rustfmt line before tests; the related setup code was updated in this checkpoint. The new draft still requires passing hosted Windows tests, Linux/macOS regressions and isolated live acceptance. No release version bump or installed-app replacement.

### Formatting follow-up

- The hosted Windows `headless` job for `22dbae9` stopped at rustfmt, before compilation. Applied its exact reported `record_target` call formatting; the next run must still compile and test the combined branch.

### Live audio integration checkpoint — 2026-12-27

- Windows remote connection recovered. Preserved the previous dirty checkout in a named Git stash, then fast-forwarded the local draft branch without dropping any changes. No installed app, startup registration, or desktop capture was changed.
- Prior combined branch run [52044406097](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52044406097) completed Windows cargo test and clippy and reached portable packaging. This validates the prior branch, not the new live audio code.
- Connected independent, default-off screen-recording microphone and PC sound choices to the shared WASAPI capture and H.264/AAC sink writer. Moved recording settings to a dedicated Windows tab so the source controls do not overflow the integration page.
- Mix WASAPI packets at their actual 100-ns QPC timestamps relative to the first WGC frame; handle pre-video audio, gaps, silence, overlapping packets and bounded source queues. Fail closed when an opted-in source cannot open or a device reports an invalid timestamp. Use a shared QPC stop time for video and audio finalization.
- For static capture with audio, occasionally repeat the last held frame without a new GPU readback to bound audio interleaving; a synthetic decoded static-frame/AAC fixture covers this path.
- Local focused Rust timing tests: 3 passed, 0 failed; rustfmt and git diff --check passed; i18n: 412 source strings, 0 missing and 0 stale across 15 catalogs. The initially launched baseline cargo check was intentionally stopped before project compilation because dependencies were rebuilding; combined branch validation must still run.
- Real microphone/loopback playback and A/V synchronization, pause/resume, floating bar, actual hardware encode and NV12, editing/export/history/retention, isolated GUI acceptance and release packaging remain unverified or incomplete. Keep the draft in review only.

### Shared pause timeline and floating controls checkpoint — 2026-12-27

- Added a common QPC-based pause timeline for video frames and WASAPI packets. Audio captured in a pause is discarded rather than encoded as silence; both streams use the same compressed timeline and stopping while paused does not extend the clip.
- Added a native floating timer, Pause/Resume and Stop, independent source level meters, and a pause/resume tray fallback. The bar is created hidden and shown only after Windows accepts and verifies `WDA_EXCLUDEFROMCAPTURE`. Its timer wakes only during recording; failure to create a protected bar leaves the tray controls available.
- Recording source selection is still in Settings; the bar's level meters are read-only and do not claim to enable previously unopened devices. The old video-only action label has been corrected to Record screen now that the draft supports optional audio.
- Added headless timeline and packet-boundary tests, including pause/resume across multiple gaps, stopping while paused, blocking pause before the first frame, preserving resumed packet tails and removing paused PCM samples. A deterministic pause/PCM simulation and 1,000 randomized interval simulations passed; all 15 locale catalogs match the 419-entry template in a static key check. Rust execution and full Windows compilation of this new checkpoint still require hosted CI.
- After pushing the audio checkpoint, the Windows PowerShell check timed out before creating its script. The PC coordination lock subsequently indicated another active task; no further local build, GUI test or lock release was attempted against that task. The local checkout remains at the audio commit. Keep all changes on the draft branch and reconcile the local repository only after the other task releases the PC lock.
- Still required: real isolated recording control/affinity/resume/level-meter tests (including a static scene on resume), live source-device selection or switching, GPU NV12 and actual encoder verification, preview/trim/GIF/History/retention, and final packaging plus short performance acceptance.

- The first pause/bar CI [52046240268](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52046240268) stopped at rustfmt before Windows compilation. Applied all 31 exact formatter hunks against their original source context. Full combined-branch tests remain required.

### Audio fixture result and correction

- Audio integration run [52045580923](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52045580923) compiled successfully on Windows. Its library suite reported 138 passed, 1 failed, 3 ignored; the actual decoded 60-frame flash/AAC pulse A/V sync test passed, as did independent audio configuration and timestamp-mixer tests.
- The static fixture submitted two held video frames, but Media Foundation expanded them to 90 decoded frames at the nominal 60 fps over 1.5 seconds. The original assertion of exactly two decoded frames was not portable across encoder policies. Preserve the assertion of two submitted frames and verify positive decoded sample durations, strictly increasing presentation timestamps, unchanged luma and a 1.5-second decoded video end time plus AAC length. This does not claim that the eventual bitstream or hardware encoder remains variable frame rate; isolated performance and encoder selection are still required.

- Applied the one exact Rustfmt correction from [52046493220](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52046493220); the static fixture's revised test still awaits execution.

### Latest combined Windows CI and DPI regression — 2026-12-27

- Run [52046612489](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52046612489) on `c9455a6`: Linux tests, release build, capture smoke test and install script passed. Windows compilation and rustfmt passed; all 145 library tests passed (3 ignored), including the corrected static MP4/AAC decode fixture, flash/pulse sync and pause timeline/PCM tests. Windows completed 446 passing tests, 1 failing test and 3 ignored tests before stopping at the Settings DPI suite. macOS was still queued when inspected.
- The sole observed failure was `settings_tabs_and_tool_toggles_keep_logical_hit_targets_at_every_dpi`: the previous fixed x=365 coordinate targeted the fourth tab of the old four-tab layout but now falls in the fifth (Recording) tab on Windows. Test logical centers of all four or five tabs at every existing DPI scale, without removing the toolbar and Save & Close assertions. No production hit-testing behavior was changed. Hosted CI must confirm this correction and execute the remaining tests, clippy, integration and portable packaging.
- No local build or desktop capture was started: the user's remaining usage is very limited and repository instructions forbid capture of the working desktop. `cargo xtask check` and short native recording acceptance remain pending; the earlier local build encountered memory pressure. No installation, merge, release or app replacement. Keep both PRs draft until the listed release blockers are cleared.

### DPI verification and Windows capture compatibility — 2026-12-27

- The corrected head `7ae2ebb` passed Windows [CI 52049003956](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52049003956): 533 passed, 0 failed, 4 ignored; the DPI regression, formatter, clippy, current-user integration and portable build passed. Linux all checks passed. macOS was cancelled by the runner; requested a rerun of that job only. Upstream PR remains open and draft with no unresolved inline threads at this inspection.
- Source review of locked windows-capture 2.0.1 found that explicitly setting optional minimum-update, dirty-region, cursor and border properties can reject capture startup on Windows versions that do not implement those properties. Use Windows defaults for these settings; the existing timestamp limiter still selects at most 60 or 30 slots per second and prevents unnecessary readback. The OS capture indicator remains under OS control. This also avoids double-throttling at refresh-rate boundaries. Reference: https://docs.rs/windows-capture/2.0.1/src/windows_capture/graphics_capture_api.rs.html
- Add a bounded first-frame timeout so a capture target that never supplies pixels does not remain stuck recording indefinitely. Add a 120-frame, two-second full-HD 60 fps synthetic encode/decode regression with presentation duration, dimensions, rate, sample count and visual content checks. It does not read a real desktop or verify actual hardware capture speed. The updated checks still need to execute on this revision.
- PC lock was free, but the working PC had only about 3 GiB of free physical memory; no local build or desktop capture was initiated. Use hosted CI for compilation and tests and keep installed app and unrelated local work untouched.

### GPU surfaces, compatible capture and full-HD verification checkpoint

- First compatibility commit `ee00138` CI [52066740692](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52066740692) stopped at one formatter-only hunk in the first-frame timeout. Applied the exact reported formatting; full-HD decoder results still await execution.
- Replaced the preferred live video path with D3D11 GPU rectangle copy into a reusable texture, D3D11 video processor conversion into separate BT.709 studio-range NV12 surfaces and direct Media Foundation DXGI surface samples via the same D3D11 device manager. No readback on this path. Enable multithread protection before sharing the capture device with MF; preserve unique NV12 surface ownership until the writer releases each sample; repeat immutable static surfaces without mapping. Reject software D3D adapters and fall back to the original BGRA path before submitting any frames if setup fails. Do not change media types mid-recording. Preserve 30/60 FPS timestamp pacing, audio mux and pause timing. Default sink backpressure is enabled to bound queued surfaces.
- Record the actual D3D adapter and whether the sink writer's video-encoder transform advertises a hardware URL. Absence is unknown, not proof of software or hardware. The graphics conversion route and hardware encoding must be verified separately. The previous CPU fallback still requests hardware transforms where available.
- Added an explicitly ignored physical-GPU test using only synthetic 1080p60 textures, checking cropped luminance, decoded count/rate/dimensions and timestamps; it does not read any desktop, clipboard, microphone or other application. The Windows push CI now prepares a short-lived standalone library-test executable for this check without a local build. Hosted CI must first compile and pass. A proposed isolated formatting call on the PC failed before execution because the Windows command line exceeded its length limit, so no PC lock or temporary files were created by that attempt.
- References: https://learn.microsoft.com/en-us/windows/win32/medfound/mf-sink-writer-d3d-manager and https://learn.microsoft.com/en-us/windows/win32/api/mfapi/nf-mfapi-mfcreatedxgisurfacebuffer . These are design changes, not a verified GPU performance claim. Actual live WGC acceptance, audio devices, further editing/history/retention, macOS and upstream approval remain open.

### Native acceptance and physical GPU probe checkpoint

- Successfully acquired the PC coordination lock for a lightweight rustfmt-only operation on three source copies downloaded to an isolated temporary directory. Applied the exact two GPU-test formatting hunks and one Media Foundation hunk; no project checkout, build, installed app or user desktop was changed. Temporary source copies were removed and the agent's lock released in the command's finally block.
- Added capture outcome metrics for actual unique frames submitted from WGC (excluding repeated held frames), skipped-by-cadence frames, final presentation duration and GPU-surface route. A nominal 60 fps MP4 alone is not sufficient acceptance evidence.
- Added an opt-in, ignored live WGC test on a disposable GitHub-hosted Windows runner only. It refuses execution before GUI creation unless GitHub Actions, hosted-runner and explicit probe environment flags are present. Paints a synthetic 640x360 window (no desktop capture, audio source, tray, clipboard or upload), pauses after four seconds, resumes two seconds later, stops at 12 seconds wall time and inspects decoded motion, final duration and delivered unique frame rate. The release threshold is at least 59.4 unique capture frames per active second; an unsupported/headless hosted runner or a lower result is a recorded acceptance gap, not a pass. This isolated diagnostic step is allowed to fail independently of normal headless CI and packaging; inspect its separate result before calling the feature ready.
- The physical GPU synthetic test now uses a 10-second paced 600-frame 1080p60 sequence, with GPU input crop, decoded color/motion and exact frame count. This allows measuring GPU engine activity without taking a real desktop recording. It remains an ignored test for deliberate invocation on a suitable physical GPU. Both test paths await execution.

### Confirmed contribution scope and acceptance checklist — 2026-12-27

The user explicitly confirmed: **finish the validated 60 FPS recording feature first; move extras to later PRs.** Supersedes the broad earlier release-gate list for this contribution, not the full 0.4.0 backlog.

Core acceptance remains: current-head Windows/Linux/macOS regression checks and portable packaging; isolated native 60 FPS source-frame test with pause/resume; actual physical GPU NV12 surface and hardware-encoder verification; optional audio and video sync; region/window/full-screen selection and safe failure/finalization. Never confuse nominal FPS metadata, synthetic decode, or GPU conversion with measured live frame delivery or measured hardware encoding.

Deferred to later PRs: preview/trim, GIF, Save As/upload, History/retention, voice-note bar, device menus/switching and pre-start meters. Upstream review/approval and any final package version or publication are separate decisions.

- Applied the exact single formatting hunk from the second isolated Windows rustfmt pass; GPU, video and capture source copies had no other formatting changes. Lock was released and copies removed. Physical GPU test now also muxes synthetic 48 kHz AAC with the GPU surface sequence and checks decoded flash/pulse alignment under 50 ms and 10-second audio length. It has no real audio input.
- At inspection Windows jobs for [GPU run 52067094398](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52067094398) and [native probe run 52067363074](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52067363074) were queued, Linux jobs building/testing, macOS queued. No current-head test success claimed. Physical PC reports AMD Radeon RX 6700 XT and 2.6 GiB free RAM, with the coordination lock free after the first formatting operation; do not rebuild the entire app locally. Prefer the exact CI-built probe executable.

### Exact-head verification and explicitly approved visible-window probe — 2026-12-27

- Previous head `7d7c638` [CI 52067647709](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52067647709): 534 Windows regression tests passed, 0 failed, 6 ignored. Formatting, clippy (warnings), current-user integration, portable build; Linux full job passed. macOS runner was cancelled before execution, failed-job-only retry requested. The separate non-blocking live test **failed**: Microsoft Basic Render Driver, GPU setup 0x80004002, CPU RGB32 fallback, 250 unique frames in 10.107 s (24.74 FPS), zero cadence-limited. Pause/resume, decoded motion and duration assertions passed before cadence check. Do not infer 60 FPS capture from nominal file rate.
- Exact-head physical synthetic GPU probe passed: AMD Radeon RX 6700 XT, D3D11 NV12, hardware encoder reported true, 600 frames in 10.01 s; decoded dimensions/rate/luma/count/timestamps and synthetic AAC alignment under 50 ms. Video-codec engine peak 52.06%. [Detailed evidence and verified PC lock release](https://github.com/s66ql/Snipping-Tool-Ultralite/pull/1#issuecomment-8113853832).
- User explicitly authorized a single narrow exception to the working-desktop restriction: allow a visible synthetic window on the physical PC for about 12 seconds, capture only the fixture's own HWND, no other windows, audio devices, clipboard, installation or app replacement. This does not authorize general working-desktop capture or GUI tests. Add a separate ignored-test local opt-in, refused before GUI creation, only when explicitly approved and the process-scoped `STUL_LOCAL_WINDOW_PROBE=I_APPROVE_SYNTHETIC_WINDOW` is supplied. No fake hosted-runner flags. Window does not activate; use a small moving bar rather than rapid whole-window flashes. Count completed source paints independently of unique WGC frames to distinguish source starvation. Local test additionally requires the actual GPU surface route. Correct the new unused-must-use warning by explicitly discarding the previous multithread-protection state. Rebuild and rerun checks from the new head before testing.
- Real audio devices and general region/full-monitor UI acceptance remain outside the narrow permission; do not claim validated on this PC. No install, merge, or release.

- Local temporary rustfmt operation succeeded and the coordination lock was released, but edition-2024 import ordering differs from the project's canonical formatter. Hosted [52069923251](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52069923251) stopped at four import-order-only formatter changes; apply exact CI diff before rebuilding. No test execution or visible window was initiated on the PC.

- `428963c` [52070045343](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52070045343) passed formatting and Windows normal test step, produced exact-head artifact 17959519622, Linux all checks passed. Ran explicitly authorized own-window fixture from that artifact on interactive session with PC lock, executable SHA-256 `84722F139471C4AA9BC4DE5383D53D2D59D4F9B4EB98FF1BC246B393B8FBACA5`. Test stopped in 0.06 s with exit 101 and “The selected window is no longer available”; no frames captured. Verified lock released and unique temp directory cleaned up. Source review confirmed windows-capture 2.0.1 Window::is_valid rejects WS_EX_TOOLWINDOW (https://docs.rs/windows-capture/2.0.1/src/windows_capture/window.rs.html). Remove that fixture-only flag; keep no-activation and topmost, exact own-window selection / no audio, no change to production window validation. New exact-head artifact required before retry.

- `31411b7` [52071316077](https://github.com/s66ql/Snipping-Tool-Ultralite/actions/runs/52071316077) passed Windows normal regression and Linux; artifact 17961670187 exact-head executable SHA-256 `488E3B02332DA16AE2FA9B84C5A8A73DF69BD2931A59151F11BB22B11FA79D35`. The local retry stopped in 0.43 s with exit 101: “Failed to convert item to GraphicsCaptureItem”; no frames captured. Temporary files cleaned up and lock released. Read-only check verified WinSta0 / Default active and thread desktops, WGC IsSupported=true; free RAM was 1,278 MiB after this attempt. Avoid full local compilation and enforce the 1.5 GiB safety threshold before a recording test.
- A lightweight user-approved own-window API-only diagnostic (no capture session or frames) called IGraphicsCaptureItemInterop::CreateForWindow on the same synthetic HWND with two styles. Special no-activate/topmost flags returned HRESULT 0x80070057 (no item), normal style succeeded (0x00000000, item created). Both RoGetActivationFactory calls succeeded. The temporary HWND was destroyed and PC lock released. Use a normal popup displayed with ShowWindow(SW_SHOWNOACTIVATE), without the incompatible extended flags. Preserve the actual production target-validation and encoder code. Reference: https://learn.microsoft.com/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createforwindow . This establishes the fixture style bug, not a successful live 60 FPS capture; new exact-head build and physically backed capture still needed.

- Physical ordinary-window probe on `fb7dfa7`, artifact 17961214040, executable SHA-256 `BD726B6FCF104740F33FB79AF1F95C550CA0496E21AF8CD2938033045873F265`: real WGC worked on AMD Radeon RX 6700 XT, D3D11 NV12, hardware encoder true, 602 unique frames submitted, 1377 intentionally rate-limited, 10.2900762 s active. Effective 58.50 FPS; MP4 source reader returned rate 10000000/170931 (~58.50), causing exact nominal-rate assertion to fail (exit 101, 12.90 s total). This is real hardware-backed capture but NOT a pass of the 59.4 FPS minimum, and later decode checks were not reached. No microphone/system sound or other windows captured. Temporary artifacts removed and coordination lock released. The initial approximately 0.275 s between first captured texture and encoder-ready state was included in the output timeline although the fixture's 10 active seconds target began at Ready. Exclude encoder initialization before recording starts: submit the initial retained image at the common QPC ready origin, drop queued older timestamps, align the existing audio mixer to the same origin on both GPU and CPU fallback. Subsequent capture timestamps and pause compression remain intact. Added headless regression for startup duration, stale-frame filtering and pre-start audio trimming. For real timestamp-preserving VFR, verify actual unique capture and decoded/media rate within the 60 FPS acceptance tolerance instead of requiring an exact 60/1 rational returned by the file reader. Never lower 59.4 unique FPS threshold; log metrics before decode assertions. Requires fresh Windows/Linux CI and physical acceptance.

- Checked temporary source copies with the project's confirmed Rust 2021 edition: exact two rustfmt-only hunks in capture and timeline, no fixture formatting diffs. Released PC lock and deleted temporary copies. No local compilation.


## 2026-12-27 — Reviewer remediation and portable uninstall

- CodeRabbit and Greptile reviewed the feature on the fork's review-only PR #2; that PR is not intended for merging. Upstream PR #4 remains the delivery PR.
- User authorized uninstalling the local portable Ultralite preview while development continues. Closed the installed process, removed its startup value, Start shortcut and three installation/rollback directories (39,535,116 file bytes), verified the install path, startup entry and shortcut were absent, and released the coordination lock. Recording folders, application settings, source code and other applications were not removed. The Microsoft Snipping Tool was not reinstalled.
- This remediation batch addresses normal and exceptional exit finalization, atomic per-recording path reservation and no-clobber publication, preserving completed partial files, recoverable audio-drain failures, stop timestamps, clipboard generation handling, Home/editor recording labels, non-Windows hotkey polling, options layout and directional FPS controls. New headless regression tests exercise path collisions, no-clobber publication, options hit-testing and the stop boundary.
- Previous physical 60 FPS evidence applies to the previously tested commit, not to these later source changes. Fresh CI and real-device testing are required before claiming the reviewed revision is ready to merge. No application was reinstalled or release published.
- Rustfmt completed for the six changed Rust files; formatting adjustments were applied. The live decoded-frame identity enhancement, dedicated device-failure injection and same-process HWND-reuse hardening remain follow-up review items. CI still needs to compile and test this batch.

## 2026-12-27 — Cross-platform test and second Greptile review

- Review remediation commit `cca6fe1`: Windows CI passed, Linux failed one Options keyboard navigation test because it assumed eight focusable rows after the Windows-only Record entry was hidden; macOS was cancelled by matrix fail-fast. The second Greptile review confirmed the six earlier findings were resolved and identified this platform-specific test and a missing clipboard reservation on target closure.
- The navigation test now walks the actual visible rows, checks Quit and both wrap directions. The WGC close callback reserves the clipboard generation at closure, without replacing a ticket from an earlier Stop. Added a deterministic first-stop reservation test and a headless synthetic H.264/AAC recovery test with an injected audio-drain error, which checks that the finalized video decodes.
- Fresh CI is required for this revision. The installed app remains removed, and no merge or release is authorized.

- Run 52097889257 stopped Windows at a single rustfmt line-wrap difference; applied the exact reported hunk. The new CI must complete before the newly authorized isolated physical-window test. No installation or general desktop capture.
