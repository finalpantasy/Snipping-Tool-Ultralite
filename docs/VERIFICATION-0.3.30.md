# Snipping Tool UL 0.3.30: latency pass

Six latency findings set aside in 0.3.29 are fixed: region capture goes through the frozen-desktop DIB route; History Copy publishes a plain RGBA PNG file as is; the upload boundary check compares only where the first byte matches; text recognition converts a row at a time; the editor preview skips a per-pixel path for opaque blocks; and the icons are baked paths drawn without an SVG parser, with the rendered icons kept across snips.

## Verification

- Windows: 452 locked tests pass, 2 ignored. Rustfmt is clean and Clippy reports no warning on a changed line.
- Linux (Ubuntu under WSL, X11 backend): 420 locked tests pass, 1 ignored.
- Each change has a test against the code it replaces:
  - Icons: all 36 icons at sizes 1 to 96 px in 14 colors, 150,966,144 pixels, match the old SVG renderer with no channel difference.
  - Region capture: the old and new routes give identical pixels, offsets and scale on 32 and 24 bpp sources with random alpha bytes.
  - Editor preview: the new block color equals the old function for every block in 5 sources (opaque, every alpha, a hole, extremes, white).
  - Upload: the boundary search agrees with the old full window scan on random input with many partial and overlapping matches.
  - History Copy: a file written the way History writes it gives the clipboard exactly the bytes the old re-encode produced.
  - Text recognition: the row conversion equals the per-pixel conversion for all 256 alpha values.
- Measured on this PC, release build, median of 5 runs, before and after:
  - First picker frame: 800 x 600 3.37 to 2.10 ms; 1080p 11.4 to 10.0 ms; 4K 66.5 to 35.8 ms.
  - History Copy preparation: 1080p 42.6 to 9.8 ms; 4K 250 to 55.5 ms.
  - Upload boundary check: 2 MB 8.17 to 1.18 ms; 8 MB 42.3 to 5.42 ms; 24 MB 345 to 17.3 ms.
  - Text recognition input: 1080p 2.23 to 1.62 ms; 4K 11.5 to 6.75 ms.
  - Editor drag, per frame on a 1080p source: 6.3 to 4.8 ms.
  - Editor controls, first frame: 1.82 to 1.18 ms cold, 0.94 ms on later snips.
  - Windows executable: 10,231,808 to 9,648,640 bytes.
- Not verified: the editor drag on a 4K source (one round faster, one slower, on a busy machine); History Copy timing comes from a model of the private clipboard preparation step; capture timing used an in-memory source instead of the screen; no end-to-end run in the native window; the Linux and macOS builds on a real desktop.
- Release tooling has no Python: the Windows ZIP, the CI capture checks, the dependency notices, the comparison chart and the design concepts come from a Rust `xtask` crate. The notices, chart and concept files are byte-identical to the old scripts' output, and every ZIP entry has the same name, order and bytes. Packaging takes 444 ms instead of 678 ms.
- Identity scans of the diff and commit metadata before publication.
