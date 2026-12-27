# Changelog

## Unreleased

- **Screen recording (Windows, preview).** Record a region, a window or a full display at 30 or 60 FPS with optional microphone and PC audio, pause/resume, and capture-excluded controls. The recorder uses hardware-accelerated H.264/NV12 where supported, with fallback capture paths. Recordings are saved in `Videos\Snipping Tool UL`; stopping requests a clipboard copy without replacing newer snips. This feature is awaiting final review and real-device acceptance.

- **Voice notes (Windows, preview).** Press <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>V</kbd> or choose **Record voice note** in the tray menu, talk, then press it again. The note is saved as an M4A in `Videos\Snipping Tool UL` and copied to the clipboard as a file, so pasting into Slack, Teams, Discord, an email or a folder attaches it. **Settings > Windows > Voice notes** chooses the microphone, PC sound (what the computer is playing) or both, and turns the shortcut off.
- **Tools for AI agents and scripts.** `snipping-tool-ul mcp` is a built-in MCP server with screenshot (screen, monitor, region, window or focused window), OCR, window and monitor lists, copy-any-file and voice-note tools. The command line gains `--monitor`, `--window`, `--foreground` and `--json` for `capture`, plus `ocr`, `copy`, `monitors`, `windows` and `voice-note`. See [docs/AGENT-TOOLS.md](docs/AGENT-TOOLS.md).
- **`cargo xtask check`** formats, checks translations, lints and tests only what changed, with one line per step (`--json` for agents).
- `scripts\Install-CurrentUser.ps1` and `scripts\Register-StartMenu.ps1` work again when run by hand with Windows PowerShell 5.1 (`powershell -File`). They found the app next to them only when the path was passed in. The in-app **Use as my Snipping Tool** button was not affected.

## 0.3.32 preview

- **Snips reach the clipboard more reliably.** Some apps hold the clipboard open for a moment, and Snipping Tool UL used to give up after 25 ms. It now keeps trying for up to about one second. If another app replaces your snip right after it was copied, the editor says so and offers Copy again instead of claiming it was copied.
- **The editor comes to the front more reliably**, including after timed snips, full-screen snips and repeated-area snips. When Windows refuses to bring a window forward, Snipping Tool UL now asks it a second way before falling back to flashing the taskbar button. The editor also opens on the monitor you snipped, sized to fit it.
- A new copy no longer waits behind an older one that is still being encoded.
- The editor no longer stays invisible if its first frame fails to draw.
- The countdown window is hidden before the screen is captured, so it never shows up in a timed snip, and Esc works right after the countdown.
- A hidden Settings or History window no longer stops the editor from staying on top.
- **16 languages.** The interface follows your system language, or pick one in **Settings > App > Language**: English, 简体中文, 繁體中文, Español, Français, Português (Brasil), Русский, 日本語, Deutsch, Bahasa Indonesia, Türkçe, Tiếng Việt, 한국어, Italiano, Polski and Українська. Labels that are too long for their button are shortened to fit.
- One wrong value in `config.toml` now resets only that setting instead of all of them. The old file is kept as `config.toml.bad` (then `.bad2` and so on, so earlier backups are not overwritten).
- **Save as** no longer overwrites an existing file without asking when it adds `.png` to the name you typed; it picks `name (2).png` instead.
- Editor shortcuts no longer fire when you type a character with AltGr (Ctrl+Alt) on European keyboards.
- History loads thumbnails on up to four cores and reuses its drawing buffer, and it no longer checks for old-format history files on every refresh.
- **macOS (beta):** a real `Snipping Tool UL.app` (universal, ad-hoc signed) with the Screen Recording prompt text, ⌘ shortcuts in the editor, notifications when a capture fails, and Chinese, Japanese and Korean text drawn with the system fonts.
- **Linux (beta):** a tray icon that works (GTK), an `install.sh` that adds a menu entry for your user only, clipboard text and images that survive until another app takes them, notifications when a capture fails, and a clear message on Wayland instead of a black snip.


## 0.3.31 preview

- Copy, Save, auto-save, History, Pin, drag-out and Upload encode PNGs on several CPU cores. A 4K snip encodes about 4 times faster (21 ms to 5 ms on a 32-core PC), and the files are byte-identical to before. The encode uses no more memory than the old one.
- `--version` and `--help` print their text when their output is redirected to a file or pipe, and `--version` prints only the version. Log lines now go to stderr.

## 0.3.30 preview

- The picker opens faster: its first frame takes 36 ms instead of 66 ms on a 4K screen.
- **Copy** in History takes 56 ms instead of 250 ms for a 4K snip. It puts the saved PNG on the clipboard as is instead of encoding the image again.
- Uploading a large snip starts sooner: the check on a 24 MB request takes 17 ms instead of 345 ms.
- Text recognition prepares a 4K snip in 7 ms instead of 12 ms.
- Dragging in the editor draws each frame in 4.8 ms instead of 6.3 ms on a 1080p snip.
- The app is 583 KB smaller because the icons no longer need an SVG parser. They look the same, and each new snip's toolbar draws in half the time.

## 0.3.29 preview

- **Linux and macOS builds (preview).** Linux needs an X11 session; Wayland is not supported yet. The macOS build is experimental and unsigned, and it asks for Screen Recording permission on first use. Both were tested only on GitHub's build machines, where the automated tests pass and a full-screen capture saves a correct PNG. Nobody has used the editor on a real Linux or Mac desktop yet, so please report what you find.
- **The editor comes to the front after every snip.** Windows sometimes refused to bring it forward and left it behind the app you were using.
- **Keep editor on top after a snip**, a new switch in **Settings > App**, off by default. While Settings, History, About or Save As is open, the editor steps back so it does not cover them.
- Cancelling the picker keeps the open editor and its annotations.
- **Hide private info** now finds IPv4 addresses with three-digit parts, such as 192.168.100.200.
- Auto-save writes to a temporary file and gives it the final name only when the write is complete, so a crash never leaves a half-written image under that name.
- Clicking the countdown cancels a delayed snip.
- Editing a text box again no longer changes the color you draw with.
- Resizing a Pencil stroke follows the pointer.
- Settings no longer undoes a **Start on login** change made from the tray menu.
- `--help` and `--version` print their text, and a startup error shows a message instead of closing silently.
- Copying a 4K snip to the clipboard takes 38 ms instead of 54 ms. Copy and Upload keep the window busy for 7 to 12 ms instead of 22 to 29 ms.
- Less memory:
  - With the editor open, taking another snip frees the editor's image cache while you select: 74 MB on a 4K screen.
  - Typing Chinese, Japanese or Korean loads 3.5 MB of font data for the first character instead of 17 MB.
  - Saving or copying a 4K snip with annotations peaks at 52 MB instead of 85 MB.
  - Home, Settings and About drop a spare copy of their window image.
  - Pin windows keep no PNG copy until you choose Reveal, and pin files left over from a crash are removed at startup.

## 0.3.28 preview

- **Type in Japanese, Chinese or Korean.** The Text tool accepts input-method text. The word you are composing shows in place, and the candidate list opens beside it. Characters Open Sans lacks are drawn with Windows' own Yu Gothic, Microsoft YaHei, Malgun Gothic or Segoe UI Symbol, which load only when first needed.
- **Esc cancels a delayed snip.** Before, the countdown ignored the keyboard until you clicked it.
- **JPEG saves keep transparent areas white.** Saving an image with transparency as JPEG used to fill those areas with black.
- **One letter per tool.** If you give a tool a shortcut another tool already uses, the two swap letters.
- **Pixelate and spotlight cover every pixel they touch.** A box drawn at a fractional position (for example while zoomed) left a 1 to 2 pixel strip on its right and bottom edge unredacted. Preview, Copy, Save, Upload and Pin all agree.
- **Snip the same area again** now opens the picker when part of that area is no longer on a monitor (after unplugging or rearranging displays, or across the gap beside a smaller monitor), instead of copying black pixels.
- A failed weekly update check no longer counts as done. The network is often not ready at login, so the app retries after 2 and 10 minutes and, failing that, at the next start.
- Pins open faster. Building the window for a 4K snip takes 9.8 ms on the UI thread instead of 41 ms.
- Saving as `shot.bmp` or any name without a PNG, JPEG or WebP extension adds `.png`, so the name matches the file.
- Clear history also removes the partial file a crash or power loss can leave behind mid-save.
- Opening Snipping Tool UL again while an Explorer window shows its pictures folder now brings Home to the front; the old lookup could hand focus to Explorer, whose window has the same title.
- History tiles no longer stay highlighted after the pointer leaves. While you scroll, the highlight follows the pointer.
- Settings shows and saves the line thickness the editor actually uses when `config.toml` holds an out-of-range value.
- Clicking the color an annotation already has no longer adds an empty undo step or clears Redo.

## 0.3.27 preview

- **Copy knows what is on the clipboard.** The button says *Copied* while the clipboard still holds your snip exactly as shown, and turns back into *Copy* after you edit or another app copies something. It flashes briefly when a copy lands.
- **Drag your snip into other apps.** Press **Copy** and drag into Explorer, a chat or an email to drop the image as a PNG file; a plain click still copies. On a pinned snip, Ctrl+drag does the same.
- **Snip the same area again** with the capture shortcut plus Alt (Ctrl+Shift+Alt+S by default), or from the tray menu. No picker; if that area is no longer on screen, the picker opens instead. The shortcut never takes a Windows combination such as Alt+F4.
- **Size while you select.** The picker shows the exact size of your selection in pixels.
- **Hide private info** (Tools menu): finds email addresses, phone, card and account numbers, IP addresses and key-like tokens with Windows' built-in text recognition and pixelates them in one undoable step. Dates, times, prices and ordinary text are left alone. Check the result before sharing.
- **Hold Space and click-drag to pan**, for trackpads without a middle button. Tapping Space still fits the image with the Select tool.
- Cleaner editor: the snip sits on the frosted workspace with a thin edge and soft shadow, there is one hint line instead of two, and navigation help moved to the status row. The home window hides Upload until there is something to upload.
- The image reaches the clipboard sooner: 42 ms instead of 50 ms in a live test on three 4K monitors.

## 0.3.26 preview

- Faster snips: the screen is captured once and drawn as it is, and only the area you select is converted. In a live test on three 4K monitors, the selection screen appeared in 141 ms instead of 241 ms, and the image reached the clipboard in 54 ms instead of 83 ms, on the same busy PC.
- The clipboard is filled before the frozen screen is freed or the editor opens, and peak memory during a snip drops from about 288 MB to about 211 MB on three 4K monitors.
- Hotkey snips no longer wait a display frame when no Snipping Tool UL window was on screen; they still wait right after any UL window closes, so it never appears in the snip.

## 0.3.25 preview

- About now has a **Support on Ko-fi** button that opens ko-fi.com/finalpantasy in your browser.

## 0.3.24 preview

- Weekly update check, on by default: at most once every 7 days, at start, the app asks GitHub whether a newer version exists and shows an **Update available** link in Home and the tray menu. It never downloads or installs anything. Turn it off in **Settings > General > Check for updates weekly**.
- Fixed a possible crash when the editor was minimized from the keyboard with the annotation menu open.
- Fixed right-click during a text edit selecting, deleting or resizing the wrong annotation.
- Region drags that reach the right or bottom screen edge now include the last pixel column or row.
- The shortcut recorder accepts Ctrl+Shift+digit and digits on AZERTY keyboards.
- Switching tools mid-drag no longer leaves a ghost shape; the eyedropper no longer picks colors from outside the image; a failed history copy now says why.
- The editor holds about 5 MB less memory at the default size (33 MB less at 4K), and Copy, Save, Upload and Pin without annotations use half the peak memory.
- Copying an image prepares it fully before opening the clipboard, so other apps never see it locked or empty mid-copy. A 4K copy is about 20% faster to prepare and uses about 33 MB less temporary memory.
- Alignment pass: toolbar labels share one baseline, dropdown, gear, Undo/Redo, zoom, Settings title, host menu, upload notice and History grid are centred. See [the pass notes](docs/POLISH-PASS-2026-10-14.md).

## 0.3.23 preview

- Fixed an older instance, still running after an upgrade, reclaiming Start on login when Settings were saved. Startup now keeps a registration that points at a newer installed version.
- Fixed region snips growing past the drawn area when the mouse kept moving after release. The picker now uses each mouse message's own position instead of the live cursor; in a release-then-flick test, captures went from 1 of 10 correct to 15 of 15.

## 0.3.22 preview

- The canvas grows with annotations beyond the image and shrinks when they are moved, resized or deleted. Undo and redo restore the matching canvas; original image pixels stay intact.
- Copy, Save, Upload and Pin include the expanded canvas. The size label follows the live canvas, with white margins around overflow.
- Fixed fractional pixelation and spotlight boundaries changing source pixels after canvas expansion.
- Corrected expanded-pin positioning, including negative monitor coordinates. Oversized exports report an actionable error and keep the image for editing.
- Stabilized the OCR panic-cleanup test under parallel CI load without changing the application's timeout.
- 348 headless tests pass, including 20 canvas regressions and repeated rendering/effect stress cases. Native interaction acceptance remains pending isolation.

## 0.3.21

- Route Escape to an open menu before dismissing upload feedback underneath it, in both home and editor.

## 0.3.20

- Acknowledge Upload before preparing the image, show progress in the button and place a larger result directly underneath it.
- Distinguish link copied, upload succeeded but link copy failed, cached-link reuse and upload failure. Feedback never enters screenshot exports.

## 0.3.19

- Use light mode for new or unspecified preferences while preserving saved dark-mode choices.
- Show labelled light-mode app renders on GitHub; remove the separate product page and video.

## 0.3.18

- Open the empty launcher as a compact capture toolbar with the registered hotkey visible underneath. Expand dropdowns while open, then collapse on dismissal; captured images still open the full editor.

## 0.3.17

- Bring a completed capture's preview to the foreground after its first frame is presented. Ordinary redraws do not request focus.

## 0.3.16

- Minimize and hide the canvas and UL dialogs before capture or countdown; retain the previous preview when a timer is cancelled.
- Suppress capture-window fade transitions and keep hidden controls cloaked against late redraws or reopen events during selection.
- Show the actual registered screenshot hotkey in the tray tooltip and capture menu, including fallback and unavailable states.

## 0.3.15 preview

- Keep one active History copy and only the newest pending request, instead of decoding obsolete images in parallel.
- Transfer RGBA image storage without cloning it; reject oversized History images before allocating full pixel buffers.
- Make clipboard admission cancellable and bound all Quit stages with one shared deadline.
- Retain native OCR image ownership and the single-flight lease until Windows reports a terminal state, including status-query failures.
- Publish real capture and annotation screenshots, a short native UI demo, and a portable Windows preview.

## 0.3.14 preview

- Prepare ordinary PNG History thumbnails a row at a time, cancel obsolete refresh work and keep only one active loader plus the newest pending request. Preserve full-resolution clipboard copies.
- Reduce repeated opaque zoom and pixelation rendering work without adding image buffers; include pending History copies in graceful shutdown.
- Integrate direct Windows OCR with supervised cancellation and timeout handling, avoiding the per-request PowerShell bridge.
- Include coordinated annotation, settings, history, upload and installer reliability fixes verified by the headless regression suite.

- Freeze the desktop when selection starts, then copy the selected pixels from that same snapshot. Region and window selection show a still image; full-screen capture reuses the snapshot. Timers freeze after the countdown.
- Draw the snapshot without another full-screen CPU pixel copy, release it after selection/cancellation, and report allocation/display failures. Include layered windows already visible at capture time.

## 0.3.13 preview

- Replace the tray About notification with an on-demand themed window containing the logo, version and license information. Reopening About focuses the existing window; Close, X and Escape dismiss only About.
- Add an offline Windows Sandbox preparation kit with an isolated results folder, read-only app input and host clipboard/device sharing disabled. It prepares files only; Sandbox enablement and native workflow acceptance remain pending.
- Verify the minimum Rust 1.89 toolchain and exercise home/About native presentation on a guarded private desktop, keeping the user's working desktop untouched.

## 0.3.12 preview

- Move Capture history to the top of Options and show Currently off/on. Load history thumbnails in the background and preserve PNG/JPEG/WebP formats with collision-safe, complete-file publication.
- Reuse unchanged annotated viewport pixels with bounded metadata; accelerate pixelation export with direct pixel fills and clip oversized regions to the source image.
- Keep Settings open with an explanation when saving fails. Preserve the working hotkey if a replacement fails, pending clipboard work when capture is cancelled, and the selected capture mode after a tray window capture.
- Schedule the earliest timer/render deadline so an idle branch cannot erase countdown ticks. Close startup registry handles on failures and clean partial OCR temporary files.
- Remove full-image copies from OCR/pin encoding and allow longer bounded upload writes on slow connections. Declare Rust 1.89 to match the resolved Windows dependency requirement.

## 0.3.11 preview

- Render Capture History text, borders and thumbnails at native display resolution instead of stretching a 600 x 400 image. Refresh on display scaling changes while retaining logical click targets.
- Explain when history is off versus enabled but empty. History remains optional, stores up to 20 images locally and is separate from Auto-save.
- Isolate history storage tests in a temporary directory so pruning never touches the user's saved images.

## 0.3.10 preview

- Start a new editor capture after releasing New, and ignore leftover mouse releases in the picker, so one click starts a new selection.
- Speed up edited zoom with precomputed bilinear coordinates, a 1 MiB pixelation color cache, and visible-pixel drawing instead of millions of block rectangles. Original capture/export pixels stay unchanged.
- Space recenters and fits the image only with Select active, outside text entry, menus and active drags. Show the shortcut in the Select hint.

## 0.3.9 preview

- Give arrows broader heads and clean pointed tips at every stroke width. Draw one silhouette so the shaft cannot protrude through the head or darken translucent joins.
- Keep short arrowheads within the arrow length, and include the full head in selection bounds and click targets.

## 0.3.8 preview

- Add Catbox, Freeimage.host and four temporary Litterbox expiry choices in a no-setup host picker, with public-upload disclosures and expiring link reuse.
- Pan the image by dragging with the middle mouse button; wheel scrolling remains pointer-centered zoom.
- Rename Move to Select, enlarge annotation click targets consistently across zoom/DPI, and center tool hints and toolbar labels.

- Space new upload attempts at least five seconds apart, including retries, without hourly or daily caps. Cached links remain instant; confirmation and cancellation do not consume the cooldown.

## 0.3.7 preview

- Use one embedded Open Sans typeface for interface and annotations, remove the font selector, and load glyphs lazily.
- Reduce runtime SVG features, idle countdown redraws and unnecessary capture-buffer copies.

- Use bold saturated annotation colors instead of pastel defaults, with matching editor and Settings swatches and accurate tooltips.
- Preserve custom hex colors, highlight transparency and the teal frosted interface.

## 0.3.6 preview

- Keep Options open while changing preferences and show On/Off switches.
- Replace upload-confirmation toasts with Upload publicly and Cancel controls.
- Reuse links for the eight most recent successful images and destinations during this session; changed pixels require another upload.
- Clarify the auto-save folder in General settings, honor custom destinations and create missing folders.
- Avoid overwriting captures with identical timestamps.
- Open the manual Save chooser before rendering annotations or encoding the image; save on a worker after choosing a filename.

## 0.3.5 preview

- Show Snipping Tool UL as the Windows process description in Task Manager.
- Add a separate Quit command to Options and the editor gear menu.
- Offer Keep in tray or Quit completely for the main close button in General settings.
- Clarify Options groups, toggle states and image host; preserve the frosted workspace.
- Update TLS, Windows notification and memory-map dependencies after advisory checks.
- Prepare publication checks and distinguish headless evidence from native acceptance gaps.

## 0.3.4 preview

- Keep the native caption and command band the same themed color with acrylic or fallback.
- Use teal charcoal in the default dark theme and pale teal neutrals in optional light mode.
- Remove the ivory tile from app, title and taskbar icons; keep the faceted teal bird.
- Use adaptive teal tray silhouettes, prepared offline with all app icon sizes.

## 0.3.3 preview

- Use the supplied teal bird/scissors app icon, preserving all nine Windows ICO sizes.
- Use the dedicated tray silhouette with a light/dark Windows taskbar tint chosen at startup.
- Embed prepared icon pixels to keep SVG parsing and PNG decoding out of startup.

## 0.3.2 preview

- Replace blue interface accents with teal inspired by the scissors color reference.
- Keep primary labels readable and adapt aqua selection/focus to each theme.
- Preserve frosted surfaces, annotation colors and the temporary shell icon.

## 0.3.1 preview

- Center icon/text button content together and enlarge toolbar labels.
- Clarify Zoom and hide empty confirmation icons.
- Add stronger selection and keyboard-focus outlines across themes.
- Redraw correctly when switching from keyboard focus back to the pointer.

## 0.3.0 preview

- Live width, text font/size, step size and pixelation controls.
- Rounded pencil curves, glyph-aware text bounds and centered button labels.
- Delete numbered steps with automatic renumbering and grouped undo.
- Pixelate/highlight guides, eyedropper feedback and clearer tool help.
- Cached viewport editing, input coalescing and original-resolution exports.
- Stronger light/dark frosted surfaces, translucent command bar and native acrylic caption integration.
- Standalone repository and pinned Windows CI prepared; publication awaits final identity.

## 0.2.2

- Physical-DPI settings rendering, clearer tools and cached assets.

## 0.2.1

- Opt-in current-user Snipping Tool replacement and Start integration.

## 0.2.0

- Frosted native home/editor, pointer-centered zoom and Catbox upload.
## Unreleased — 60 FPS screen recording development

- Added an experimental Windows video-only primary-monitor capture path with timestamped H.264 MP4 output, 30/60 FPS selection, tray/Home start-stop, global shortcut and clipboard file delivery.
- Added frame timestamp/duration handling, faster-than-target frame dropping, final-sample duration finalization, resolution-aware bitrate, settings migration tests, and a 2 GiB start / 1 GiB stop disk-space guard.
- Added translations for all new screen-recording strings in the 15 supported non-English catalogs; removed stale voice-note labels.
- Not a release entry: audio muxing, region/window selection, recording bar, pause/resume, GPU conversion, preview/trim, isolated live capture, performance acceptance and GitHub checks remain outstanding.
