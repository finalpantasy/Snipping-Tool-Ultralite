# Snipping Tool UL 0.3.31: parallel PNG encoding, CLI output fix

PNG encoding now splits large images into row strips that are filtered and deflated on separate threads, then joined at the bit level into one zlib stream with merged Adler-32 checksums. The result is byte-identical to the single-thread `image` encoder it replaces (fast preset, adaptive filter). Images below 512 x 512 keep the single-thread path. Every PNG the app writes goes through it: clipboard, drag-out, History, Pin, Save, auto-save and upload.

When the app attached to the parent console for `--help`, `--version`, CLI commands or argument errors, Windows replaced standard handles that a parent had redirected to a file or pipe, so the text was lost. The inherited handles are restored after attaching, and logs go to stderr.

## Verification

- Windows: 464 locked tests pass, 2 ignored. Linux (Ubuntu under WSL): 432 pass, 1 ignored. GitHub Actions passes on Windows, Ubuntu and macOS.
- PNG encoder equality: byte for byte against the old encoder for every size from 1 x 1 to 19 x 9, odd widths up to 1001, 1 to 16 strips, random noise (which takes the stored-block fallback), all-zero and all-white images, and 4K and 8K frames. Files decode to the input pixels with the `png` and `image` crates and contain only IHDR, IDAT and IEND, so History Copy still publishes History files as is.
- PNG encode time, release build, median of 5 runs on a 32-core PC under load from other work:
  - First measurement: 1080p 4.1-5.4 to 1.3-1.5 ms; 4K 20.7-21.1 to 3.7-5.5 ms; 8K 84-107 to 13-15 ms.
  - Second measurement, heavier load: 1080p 10.9 to 5.4 ms; 4K 50.1 to 11.8 ms; 8K 321 to 200 ms.
- Peak heap during the encode (`examples/png_peak_memory.rs`): 1080p 2.30 to 2.19 MB; 4K 9.12 to 8.68 MB; 8K 36.4 to 34.7 MB.
- A pixel buffer whose length does not match the image size returns an error instead of panicking on a worker thread.
- CLI output: new tests run the real binary with stdout and stderr piped. `--version` prints exactly `snipping-tool-ul <version>`, `--help` prints its usage text, and an unknown flag exits with code 2 and its error on stderr. All three tests failed on 0.3.30. A `cmd /c ... > file` redirect was also checked by hand.
- Not shipped: a DXGI Desktop Duplication capture path. On this PC, creating the D3D11 device alone took 160 to 220 ms against about 36 ms for a GDI 4K capture, and a live device costs about 54 MB. On GitHub's Windows runner it matched GDI with 0 differing pixels but was no faster (first capture 21.1 ms against 23.5 ms, later captures 17.4 ms against 14.8 ms).
- Not verified: the encode speedup on machines with fewer cores; end-to-end Copy and Save times in the native window; the Linux and macOS builds on a real desktop.
- Identity scans of the diff and commit metadata before publication.
