# Snipping Tool UL 0.3.29: Linux and macOS preview builds, editor on top, memory pass

New: an X11 capture backend for Linux and an experimental macOS backend (CGDisplayCreateImage per active display, with a Screen Recording permission check first). The editor is raised after every snip with a TOPMOST then NOTOPMOST z-order step before SetForegroundWindow, and a new setting keeps it always on top, stepping down while Settings, History, About or Save As is open. A swarm review found 20 candidate bugs; an adversarial pass confirmed 15, and 14 were fixed (the 15th, a tray icon lost when Explorer restarts, is already handled by the tray library). A second pass fixed four memory findings and one window-buffer finding. Six latency findings from that pass were set aside for a later release.

## Verification

- Windows: 441 locked tests pass, 2 ignored. Rustfmt is clean and Clippy reports no warning on a changed line.
- Linux (Ubuntu under WSL, X11 backend): 413 locked tests pass, 1 ignored.
- GitHub Actions on all three systems: Windows tests and package build; Ubuntu tests under Xvfb plus a real capture through the release binary that saved a 1280 x 720 PNG of the virtual screen; macOS tests, a universal (Apple Silicon and Intel) binary, and a capture that saved a 1024 x 768 PNG of the runner's screen.
- Measured on this PC before and after each change:
  - Copy of a 4K snip: clipboard ready in 38 ms instead of 54 ms; the UI thread is busy for 7 to 12 ms instead of 22 to 29 ms for Copy and Upload.
  - While the picker is up over an open editor, the editor's caches drop from 73.7 MB to 0.05 MB on a 4K screen.
  - Fallback fonts: the first CJK character keeps 3.5 MB instead of 17.4 MB; 40 CJK blocks keep 45.6 MB instead of 95.1 MB.
  - Save and Copy of an annotated 4K snip peak at 51.6 MB instead of 84.8 MB during the encode.
  - Home, Settings and About no longer keep a second BGRA frame (0.3 MB, 1.06 MB and 0.53 MB).
- Not verified: the editor, tray and hotkeys on a real Linux or Mac desktop (nobody on the project has one; CI runners only prove capture and the tests); Wayland (not supported); the always-on-top setting with every combination of open windows; mixed-scaling monitors.
- Identity scans of the diff, commit metadata and Windows package before publication.
