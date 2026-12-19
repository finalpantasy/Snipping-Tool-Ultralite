<p align="center"><img src="assets/ul-icon.png" width="104" alt="Snipping Tool UL logo"></p>

<h1 align="center">Snipping Tool UL</h1>

<p align="center"><b>The fast, free screenshot tool for Windows 11, now in beta for macOS and Linux.</b><br>
Snip any part of your screen, mark it up, and paste it anywhere. One small app, no account, no ads.</p>

<p align="center">
  <a href="https://github.com/finalpantasy/Snipping-Tool-Ultralite/releases"><img src="https://img.shields.io/github/v/release/finalpantasy/Snipping-Tool-Ultralite?include_prereleases&label=latest&color=00849E" alt="Latest release"></a>
  <a href="https://github.com/finalpantasy/Snipping-Tool-Ultralite/actions/workflows/ci.yml"><img src="https://github.com/finalpantasy/Snipping-Tool-Ultralite/actions/workflows/ci.yml/badge.svg" alt="Build and tests"></a>
  <img src="https://img.shields.io/badge/Windows-11-0078D4?logo=windows11&logoColor=white" alt="Windows 11">
  <img src="https://img.shields.io/badge/macOS-beta-555?logo=apple&logoColor=white" alt="macOS beta">
  <img src="https://img.shields.io/badge/Linux-beta-555?logo=linux&logoColor=white" alt="Linux beta">
  <img src="https://img.shields.io/badge/size-10%20MB-00849E" alt="10 MB">
  <img src="https://img.shields.io/badge/languages-16-00849E" alt="16 languages">
  <img src="https://img.shields.io/badge/made%20with-Rust-B7410E?logo=rust&logoColor=white" alt="Made with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/finalpantasy/Snipping-Tool-Ultralite?color=555" alt="MIT license"></a>
  <a href="https://ko-fi.com/finalpantasy"><img src="https://img.shields.io/badge/Ko--fi-buy%20me%20a%20coffee-FF5E5B?logo=ko-fi&logoColor=white" alt="Support on Ko-fi"></a>
</p>

<p align="center">
  <a href="https://github.com/finalpantasy/Snipping-Tool-Ultralite/releases/download/v0.3.32-preview/Snipping-Tool-UL-0.3.32-Windows-x64.zip"><b>⬇ Download for Windows</b></a>
  &nbsp;·&nbsp; <a href="#download">macOS and Linux (beta)</a>
  &nbsp;·&nbsp; <a href="docs/USAGE.md">User guide</a>
  &nbsp;·&nbsp; <a href="CHANGELOG.md">What's new</a>
</p>

![Snipping Tool UL editor with an annotated screenshot](docs/media/editor-light.png)

<p align="center"><a href="#why-snipping-tool-ul">Why</a> · <a href="#how-it-compares">Benchmarks</a> · <a href="#features">Features</a> · <a href="#download">Download</a> · <a href="#keyboard-shortcuts">Shortcuts</a> · <a href="#languages">Languages</a> · <a href="#faq">FAQ</a> · <a href="#privacy">Privacy</a></p>

## Why Snipping Tool UL

Snipping Tool UL ("ultralight") is an open-source **Snipping Tool alternative** for people who take a lot of screenshots: support, QA, developers, writers, students.

- ⚡ **It's quick.** Press <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> and the selection screen is up in about 0.17 seconds. In our tests it beat the Snipping Tool built into Windows, ShareX and Greenshot.
- 📋 **Your snip is ready the moment you let go.** It is already on your clipboard, so you can paste it anywhere. The editor opens by itself, in front, on the screen you snipped.
- 🪶 **It's tiny.** One 10 MB file. No installer, no account, no ads.
- 💤 **It stays out of your way.** It uses no measurable CPU when idle and about 15 MB of memory while snipping. Windows' own tool uses close to 500 MB, ShareX close to 1 GB.
- 🔒 **Your screenshots stay on your computer.** A snip only leaves it when you press Upload.
- 🌍 **It speaks your language.** 16 languages, picked automatically from your system.

## How it compares

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/comparison-dark.svg">
  <img src="docs/media/comparison-light.svg" alt="Snipping Tool UL compared with Windows Snipping Tool, ShareX, Greenshot and Flameshot. Start a snip: UL 126 ms, Windows 416, ShareX 265, Greenshot 280. Image on clipboard: UL 51 ms, Windows 114, ShareX 158, Greenshot 63. Memory while snipping: UL 14 MB, Windows 474, ShareX 1,254, Greenshot 133. Memory in the background: UL 2 MB, Windows 0 (not running), ShareX 106, Greenshot 45, Flameshot 8. Space on disk: UL 9.6 MB, Windows 420, ShareX 517, Greenshot 9.0, Flameshot 95.">
</picture>

<sub>Snipping Tool UL 0.3.26, Windows Snipping Tool 11.2608.41.0, ShareX 21.0.0, Greenshot 1.3.323 and Flameshot 14.0.0 on the same Windows 11 PC with three 4K monitors, October 14, 2026. 30 test snips per app, typical (median) result shown, every snip checked pixel by pixel. <a href="docs/PERFORMANCE.md">How we measured</a></sub>

Flameshot asks which monitor to use before every snip on a PC with more than one screen, so its snip speed could not be measured the same way.

## Features

| Capture | Draw and edit | Share and keep |
| --- | --- | --- |
| Any area, a window or the whole screen | Pen, arrows, boxes, circles, highlighter | Copied to the clipboard automatically |
| Freezes the screen while you choose | Text, numbered steps, blur (pixelate) | Save as PNG, JPEG or WebP |
| 3, 5 or 10 second timer | Undo, redo, zoom in and out | One-click shareable link |
| Pick your own shortcut keys | Draw past the edges and the picture grows | Pin a snip on top of other windows |
| Snip the same area again with one shortcut | Hide emails, phone numbers and keys in one click | Drag the snip straight into another app |
| Exact size shown while you select | Copy the text out of any snip (OCR) | Optional history and auto-save |
| Light and dark mode | Hold Space and drag to move around | Copy button shows when the clipboard has your snip |

<details>
<summary><b>More screenshots</b></summary>
<br>

![Compact home window with the capture shortcut](docs/media/home-light.png)

![Upload progress and the copied link](docs/media/upload-light.png)

</details>

## Download

| System | Download | Status |
| --- | --- | --- |
| **Windows 10 and 11** (x64) | [Snipping-Tool-UL-0.3.32-Windows-x64.zip](https://github.com/finalpantasy/Snipping-Tool-Ultralite/releases/download/v0.3.32-preview/Snipping-Tool-UL-0.3.32-Windows-x64.zip) | Preview, used daily |
| **macOS 11 or newer** (Apple Silicon and Intel) | [Snipping-Tool-UL-0.3.32-macOS-universal-app.zip](https://github.com/finalpantasy/Snipping-Tool-Ultralite/releases/download/v0.3.32-preview/Snipping-Tool-UL-0.3.32-macOS-universal-app.zip) | Beta, untested on a real Mac |
| **Linux** (x64, X11) | [Snipping-Tool-UL-0.3.32-Linux-x64.tar.gz](https://github.com/finalpantasy/Snipping-Tool-Ultralite/releases/download/v0.3.32-preview/Snipping-Tool-UL-0.3.32-Linux-x64.tar.gz) | Beta, untested on a real desktop |

Every download has a `.sha256` checksum beside it on the [releases page](https://github.com/finalpantasy/Snipping-Tool-Ultralite/releases). The Windows ZIP is built by GitHub and carries a [build attestation](https://docs.github.com/actions/security-for-github-actions/using-artifact-attestations).

### Windows: get started in 30 seconds

1. Download the ZIP and unzip it anywhere.
2. Double-click `snipping-tool-ul.exe`.
3. Press <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd>, drag over what you want, and paste.

Nothing is installed. To close it completely, use **Options > Quit Snipping Tool UL**.

**Want it in your Start menu?** Open **Settings > Windows > Use as my Snipping Tool**. An optional box replaces Microsoft's Snipping Tool; ticking it **uninstalls Microsoft's version** for your account. You can get it back any time from the [Microsoft Store](https://apps.microsoft.com/detail/9mz95kl8mr0l). <kbd>Win</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> is not changed to open UL.

### macOS (beta)

1. Unzip and drag **Snipping Tool UL** to Applications.
2. The app is not notarized by Apple yet, so the first launch is blocked. Open **System Settings > Privacy & Security** and click **Open Anyway**, or run `xattr -dr com.apple.quarantine "/Applications/Snipping Tool UL.app"` in Terminal.
3. When asked, allow **Screen Recording** in **System Settings > Privacy & Security > Screen Recording**, then reopen the app.

### Linux (beta)

```sh
tar -xzf Snipping-Tool-UL-0.3.32-Linux-x64.tar.gz
cd Snipping-Tool-UL-0.3.32-Linux-x64
sh install.sh            # installs for your user only; sh install.sh --uninstall removes it
```

You need an **X11 (Xorg) session**; Wayland capture is not supported yet. The tray icon needs GTK 3 and an AppIndicator library (`libayatana-appindicator3-1` on Ubuntu and Debian).

<details>
<summary><b>What works on macOS and Linux in this beta</b></summary>
<br>

The beta builds pass every automated test and take a real screenshot on GitHub's Linux and macOS machines. Nobody on the project has used them on a real Mac or Linux desktop yet, so please [report what you find](https://github.com/finalpantasy/Snipping-Tool-Ultralite/issues).

| | Linux (X11) | macOS |
| --- | --- | --- |
| Snip, editor, copy, save, upload | Yes | Yes |
| Snip area picker | Whole screen opens in the editor; crop there | Main display only |
| Window snip, color picker, OCR, drag-out | Windows only for now | Windows only for now |
| Tray / menu bar icon | Yes (GTK) | Yes |
| Start at login | Yes | Not yet |
| Shortcuts in the editor | <kbd>Ctrl</kbd> | <kbd>⌘</kbd> or <kbd>Ctrl</kbd> |
| Wayland | Not yet; shows a clear message | — |

</details>

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| New snip | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> (change it in Settings) |
| Snip the same area again | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> |
| Cancel a snip or timer | <kbd>Esc</kbd> |
| Copy / Save | <kbd>Ctrl</kbd>+<kbd>C</kbd> / <kbd>Ctrl</kbd>+<kbd>S</kbd> |
| Undo / Redo | <kbd>Ctrl</kbd>+<kbd>Z</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd> |
| Move around a zoomed snip | Hold <kbd>Space</kbd> and drag |
| Reset zoom | <kbd>Ctrl</kbd>+<kbd>0</kbd> |
| Pick a drawing tool | Its letter (set your own in **Settings > Shortcuts**) |

## Languages

The interface follows your system language, or pick one in **Settings > App > Language**:

English · 简体中文 · 繁體中文 · Español · Français · Português (Brasil) · Русский · 日本語 · Deutsch · Bahasa Indonesia · Türkçe · Tiếng Việt · 한국어 · Italiano · Polski · Українська

Hindi, Arabic, Bengali, Urdu and Thai need a text-shaping engine to display correctly and are planned. Spotted a clumsy translation? Each language is one plain text file in [`locales/`](locales); pull requests are welcome.

## For AI agents and scripts

Snipping Tool UL has a built-in [MCP](https://modelcontextprotocol.io) server, so Claude, Codex, Cursor and other AI agents can take screenshots, read text on screen with OCR, list windows and copy files to the clipboard, all locally. Run `snipping-tool-ul mcp`, or use the same features from the command line (`capture`, `ocr`, `copy`, `monitors`, `windows`, `voice-note`). See [Agent tools](docs/AGENT-TOOLS.md).

## FAQ

<details>
<summary><b>Is Snipping Tool UL free?</b></summary>
<br>Yes. It is free and open source under the MIT license, with no ads, no account and no paid tier.
</details>

<details>
<summary><b>How is it different from the Windows Snipping Tool?</b></summary>
<br>It opens the selection screen about three times faster, uses a small fraction of the memory, adds numbered steps, blur, one-click redaction of private details, pinning and one-click upload links, and it can replace the built-in tool in your Start menu.
</details>

<details>
<summary><b>Is it a good ShareX or Greenshot alternative?</b></summary>
<br>If you want quick snips, markup and sharing without dozens of settings, yes: it is faster to start a snip and far lighter. ShareX does more (screen recording, upload to many services, workflows); UL focuses on the everyday screenshot.
</details>

<details>
<summary><b>Is there a Snipping Tool for Mac or Linux?</b></summary>
<br>Yes, in beta. Snipping Tool UL has macOS (Apple Silicon and Intel) and Linux X11 downloads. See <a href="#download">Download</a> for what works today.
</details>

<details>
<summary><b>The editor didn't come to the front, or my snip wasn't copied.</b></summary>
<br>Update to 0.3.32 or newer: it waits for apps that briefly lock the clipboard, warns when another app replaces your snip, and brings the editor forward even after a timed snip. If it still happens, <a href="https://github.com/finalpantasy/Snipping-Tool-Ultralite/issues">open an issue</a> with the apps you had open.
</details>

<details>
<summary><b>Does it upload my screenshots?</b></summary>
<br>Only when you press Upload. Everything else happens on your computer. See <a href="#privacy">Privacy</a>.
</details>

## Privacy

- No account and no tracking. The app goes online in two cases: when you press **Upload**, and at most once a week to ask GitHub whether a newer version exists. That check sends nothing about you or your snips, never downloads or installs anything, and only shows an "Update available" link. Turn it off in **Settings > General > Check for updates weekly**.
- Uploads go to Catbox, Freeimage.host or Litterbox (expires on its own). Those links are public, so anyone with the link can see the image. [Details](docs/UPLOAD-HOSTS.md)
- History and auto-save are off until you turn them on.
- Copying text out of a snip uses Windows' built-in text recognition, on your PC.

<details>
<summary><b>For the technical crowd</b></summary>
<br>

**How it's built**

- Native Rust drawing straight to the screen (Win32, GDI and Direct2D on Windows; winit and softbuffer elsewhere). No web view, no Electron, no .NET runtime.
- Event-driven: it sleeps until your hotkey fires. There is no render loop running in the background.
- The screen is frozen the instant you press the hotkey, across every monitor, with per-monitor DPI and negative coordinates handled.
- Snips are copied as PNG plus a standard bitmap, encoded on several threads, and saved at full resolution.
- Text recognition calls `Windows.Media.Ocr` directly: about 17 ms for a small snip and 48 ms for a dense 1080p screen.
- Translations are plain TOML files embedded in the binary; only the language in use is loaded.
- Hundreds of automated tests run on Windows, Linux and macOS on every push.

**How the comparison was measured**

- Hardware: one Windows 11 PC with three 3840 x 2160 monitors at 150% scaling.
- Snipping: a script pressed each app's own hotkey and dragged the same 1280 x 720 area over a known test pattern. It then read the result back from the clipboard and checked it pixel by pixel. Both apps ran with their normal settings, and each saved every snip to disk.
- Startup: each app was launched fresh on a hidden desktop so nothing could steal focus.
- Each test: 5 warm-up runs, then 30 measured runs, alternating which app went first.
- Memory figures are private bytes. Raw tables, p95 values and known limits are in [PERFORMANCE.md](docs/PERFORMANCE.md).

**Build it yourself** (Rust 1.89 or newer)

```powershell
cargo test --locked
./scripts/Build-Portable.ps1   # Windows portable ZIP
cargo xtask i18n               # list interface strings and what each language is missing
```

On Linux, install `libgtk-3-dev libxdo-dev libayatana-appindicator3-dev libxcb1-dev libxkbcommon-dev` first.

</details>

## Status

0.3.32 is a preview release for Windows and a beta for macOS and Linux. Not yet verified: monitors with mixed scaling, live uploads to every host, memory use over very long sessions, and any real Mac or Linux desktop. [Release checks](docs/VERIFICATION-0.3.32.md)

Found a bug? [Open an issue](https://github.com/finalpantasy/Snipping-Tool-Ultralite/issues) with your system, display scaling and the steps that cause it.

## Credits

Snipping Tool UL is based on the MIT-licensed [HydroShot](https://github.com/Real-Fruit-Snacks/HydroShot). Attribution is kept in [LICENSE](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md).

## Support

Free hobby project. If it helps you, you can [buy me a coffee on Ko-fi](https://ko-fi.com/finalpantasy). Thank you!

<sub>Keywords: screenshot tool, snipping tool alternative, screen capture, screen snip, Windows 11 screenshot, Mac screenshot tool, Linux screenshot tool, annotate screenshots, blur screenshot, OCR screenshot, ShareX alternative, Greenshot alternative, Lightshot alternative, Flameshot alternative, free, open source, Rust.</sub>
