# Snipping Tool UL 0.3.32: reliable copy and focus, 16 languages, macOS and Linux betas

Snips copied after another app had the clipboard open were sometimes lost: the clipboard was tried for 25 ms, then given up. It is now retried for about one second, encodes happen outside the clipboard lock, and a newer copy no longer waits behind an older one. If another app replaces the snip right after it was copied, the editor says so and offers Copy again.

The editor sometimes stayed behind other windows because Windows refused the foreground request. A second request now goes through the foreground thread's input queue before the app falls back to flashing the taskbar button. The editor also opens on the monitor that was snipped.

The interface is translated into 15 languages besides English. English text is the key, `cargo xtask i18n` collects every string from the source, and a test fails if a catalog is missing a string or changes a `{placeholder}`.

## Verification

- Windows: three full runs of the locked release test suite. Runs 1 and 3: 482 pass, 3 ignored, 0 fail. Run 2: one flaky test, described below.
- Linux (Ubuntu under WSL, Xvfb): two full runs, 449 pass, 1 ignored, 0 fail each.
- A flaky test was found on the second Windows pass: in `atomic_save_tests`, the reader thread could get "Access is denied" while another save was replacing the file. All six saves succeeded. Windows briefly refuses to open a file while a rename replaces it, so the reader now retries that error. The test then passed 200 runs in a row.
- Translations: `cargo xtask i18n` reports 370 strings and 0 missing, 0 stale for all 15 catalogs. Tests check every catalog for complete keys, matching placeholders and valid TOML, and check that the string scanner finds literals that rustfmt moved onto the next line. The scanner had missed 24 strings that way before.
- Layout: `examples/language_preview.rs` draws Settings (all four tabs), Home, the editor and History without opening a window. Checked by eye in English, German, Russian, Japanese, Simplified and Traditional Chinese, Vietnamese, Spanish, French, Polish and Korean. Buttons grow to fit their labels, long sentences wrap, and toolbar labels shrink and then end in "..." when they still do not fit (Russian and Polish do this for a few tools).
- Status matching: "Copied" and failure messages are recognized in every language, not only English (unit tests in `editor_ui`).
- Config: one bad value resets only that setting, and the old file is kept as `config.toml.bad`, `.bad2` and so on (`tests/config_lenient_tests.rs`).
- Identity scans of the diff and commit metadata before publication.
- Not verified: the macOS and Linux builds on a real desktop (only GitHub runners and WSL); clipboard behavior against every app that holds the clipboard open; right-to-left and complex scripts (Arabic, Hindi, Bengali, Thai), which are not offered because the text renderer does not shape them.
