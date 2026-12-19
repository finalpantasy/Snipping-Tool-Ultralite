# Agent tools

Snipping Tool UL can be driven by scripts and AI agents. Everything runs locally, and no window opens.

## MCP server

`snipping-tool-ul mcp` speaks the Model Context Protocol over stdin and stdout. Add it to any MCP client:

```json
{
  "mcpServers": {
    "snipping-tool-ul": {
      "command": "C:\\path\\to\\snipping-tool-ul.exe",
      "args": ["mcp"]
    }
  }
}
```

With Claude Code: `claude mcp add snipping-tool-ul -- C:\path\to\snipping-tool-ul.exe mcp`

| Tool | What it does |
|---|---|
| `screenshot` | Captures the screen, one monitor, a region, a window (by part of its title) or the focused window. Saves a PNG and returns its path plus a preview image (long edge 1568 px by default, `max_side` to change). `clipboard: true` also copies it. |
| `read_text` | Reads text with the built-in Windows OCR, from an image file (`path`) or a fresh capture of any target. `words: true` returns each word with its box. |
| `list_monitors` | Monitor numbers and their physical rectangles. |
| `list_windows` | Visible windows, front to back, with titles and rectangles. The focused one is marked. |
| `copy_to_clipboard` | Puts a file on the clipboard. Images go as pictures, and other files (audio, video, documents) go as the file. |
| `record_voice_note` | Records the microphone and/or PC sound for a set time to `.m4a`, then copies the file (Windows). |

Coordinates are physical desktop pixels. A window capture takes the pixels shown in that window's area, so anything on top of it is included.

## Command line

```
snipping-tool-ul capture --clipboard                    # whole desktop to the clipboard
snipping-tool-ul capture --save shot.png --monitor 1    # one monitor to a file
snipping-tool-ul capture --window "Notepad" --json      # a window; JSON result
snipping-tool-ul capture --foreground --save focus.png  # the focused window
snipping-tool-ul capture --region -1920,0,800,600       # physical x,y,width,height
snipping-tool-ul ocr shot.png [--words]                 # text, or words with boxes as JSON
snipping-tool-ul copy report.pdf                        # any file to the clipboard
snipping-tool-ul monitors                               # JSON
snipping-tool-ul windows                                # JSON
snipping-tool-ul voice-note --seconds 10 [--pc-sound] [--no-microphone] [--out note.m4a]
```

Results go to stdout. Errors go to stderr with exit code 1. A target given without `--save` copies to the clipboard.

## Working on Snipping Tool UL

`cargo xtask check` runs one low-priority pass over your changes and prints one line per step:

```
PASS format          0.9s  formatted
PASS translations    0.0s  15 languages complete
PASS lint            1.1s  no warnings in changed files
PASS tests          33.6s  505 passed, 0 failed, 4 ignored (all suites)
```

- **Lint** reports only warnings on lines you changed, plus any error.
- **Tests** run the library plus the integration suites that use a changed module. A change to `main.rs`, `lib.rs`, `Cargo.toml` or a shared test helper runs every suite, and so does `--full`.
- `--json` prints one JSON object for agents, and `--base REF` compares against a branch instead of `HEAD`.
- Full logs are written to `<target>/xtask-check/`.
