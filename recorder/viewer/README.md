# UL Play

UL Play is an optional offline viewer for completed lossless clips made by UL Record. The recorder and Snipping Tool do not load this page. The page, including its decoder, has no external assets or dependencies.

Open `ul-play.html` in a recent desktop browser such as Chrome or Edge. Choose an MKV made by UL Record, or drag it onto the page. The file stays local. The page does not start playback until you press Play. The browser needs native raw DEFLATE support.

| Control | Action |
| --- | --- |
| Space or K | Play or pause |
| Left or Right | Move by five seconds |
| Comma or period | Step to the previous or next saved picture |
| Home or End | Jump to the start or end |
| Z or 1:1 | Show source pixels, then drag to pan. Press again to fit |
| F | Toggle full screen |
| Save frame | Download the displayed picture at the recording's original size as a PNG |

This viewer supports the specific Matroska and ZMBV layout produced by UL Record. It reads a rolling window of file data and keeps the frame index in memory. It rejects incomplete movies and clips with more than two million packets. A long jump or a backwards step may need to reconstruct up to about 30 seconds of delta frames. Playback and seeking can be slower on a busy machine. Full-size frames and the browser canvas use additional memory while the page is open. An installed player with ZMBV support can also open the recording.

## How it works

Each compressed packet ends at a DEFLATE sync flush. The reader supplies the preceding DEFLATE history as a stored block and adds an empty final block for the browser's stream decoder. It applies each movement and each XOR difference to the same prior image. Only the changed area is sent to the canvas. If the display skips an update, the next paint covers the union of all intervening changes.

## Checks

The checks below use Node 24, FFmpeg, ffprobe and Python 3.11 or newer. Only run the test harness on the trusted viewer source. It loads the decoder from the page into Node. The browser itself needs none of these tools.

From this directory, the first command checks dirty rectangles. The second copies the recorder project to a temporary directory and runs its Rust roundtrip tests, then verifies every picture with the browser decoder. Build the recorder and its tests first so Cargo can use its cache.

```sh
node merge.mjs ul-play.html
python3 edges.py .. ul-play.html
```

For a short UL Record clip, compare decoded RGBA hashes with FFmpeg. The first command checks the whole file, which can take much longer than playback. The second compares selected pictures, including seeks in both directions.

```sh
node check.mjs ul-play.html clip.mkv all negative
node check.mjs ul-play.html clip.mkv 0,1,-1,0
```

For the mixed desktop fixture from the recorder's README, simulate an overloaded display. The test applies only the reported rectangles to a second canvas buffer, checks it against the full picture after each update, and measures the area saved. The area threshold is specific to the mixed desktop workload.

```sh
node dirty.mjs ul-play.html ../run-short/sample.mkv
```
