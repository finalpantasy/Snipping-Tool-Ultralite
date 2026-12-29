#!/usr/bin/env python3
"""Record a private 4K X11 fixture, independently audit its time and pixels."""
import argparse
import csv
import gzip
import hashlib
import json
import os
from pathlib import Path
import resource
import subprocess as sp
import sys
import tempfile
import time

MODES = ["idle", "typing", "drag", "scroll", "mixed", "full", "noise"]


def run(command, **options):
    return sp.run(command, check=True, **options)


def fixture(args, action):
    return [args.target / "examples/desktop", action, args.mode, str(args.hz)]


def origin(mode):
    return (0, 0) if mode in ("full", "noise") else (832, 384)


def cpu_ticks():
    # Linux reports guest time stolen by a busy host independently of
    # process CPU time. It helps interpret long pauses on shared runners.
    allowed = {f"cpu{i}" for i in os.sched_getaffinity(0)}
    total = stolen = 0
    for line in Path("/proc/stat").read_text().splitlines():
        parts = line.split()
        if parts and parts[0] in allowed:
            total += sum(int(value) for value in parts[1:9])
            stolen += int(parts[8])
    return total, stolen


def capture(args):
    assert "xvfb-run." in os.environ["XAUTHORITY"]
    os.environ["UL_TEST_DISPLAY"] = os.environ["DISPLAY"]
    producer = sp.Popen(fixture(args, "live"), stdout=sp.PIPE)
    try:
        if producer.stdout.readline() != b"READY\n":
            raise RuntimeError("Test desktop failed to start")
        exe = args.target / "ul-record"
        x, y = origin(args.mode)
        region = ["--region", f"{x},{y},1920,1080"] if args.hd else []
        size = ["--max-mb",str(args.max_mb)] if args.max_mb else []
        ticks_before, stolen_before = cpu_ticks()
        start = time.monotonic()
        proc = sp.run([exe, args.output / "sample.mkv", "--seconds", str(args.seconds),
                    "--fps", str(args.fps), "--stats", *region, *size],
                      stderr=sp.PIPE, text=True, timeout=args.seconds + 30)
        if proc.returncode:
            raise RuntimeError(proc.stderr.strip())
        wall = time.monotonic() - start
        ticks_after, stolen_after = cpu_ticks()
        # The fixture is still running. Only the recorder child has exited.
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        if producer.poll() is not None:
            raise RuntimeError("The source closed during recording")
    finally:
        producer.terminate()
        producer.wait()
    print(proc.stderr, end="", flush=True)
    stats = json.loads(proc.stderr.split("UL_STATS ")[-1])
    if args.max_mb:
        assert stats["bytes"] <= args.max_mb * 1_000_000
        stats["max_mb"] = args.max_mb
    steal = 100*(stolen_after-stolen_before)/max(1,ticks_after-ticks_before)
    stats.update(affinity_cpus=len(os.sched_getaffinity(0)), guest_cpu_steal_pct=round(steal, 3),
                 mode=args.mode, source_hz=args.hz, wall_seconds=round(wall, 6),
                 recorder_cpu_seconds=round(usage.ru_utime + usage.ru_stime, 6),
                 recorder_cpu_cores=round((usage.ru_utime + usage.ru_stime) / wall, 4),
                 peak_rss_bytes=usage.ru_maxrss * 1024,
                 executable_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                 executable_bytes=exe.stat().st_size)
    (args.output / "capture.json").write_text(json.dumps(stats, indent=2) + "\n")


def decode(args, video):
    base = ["ffmpeg", "-v", "error", "-xerror", "-nostdin", "-threads", "1", "-i", video]
    fmt = ["-fps_mode", "passthrough", "-pix_fmt", "bgr24", "-f", "rawvideo", "pipe:1"]
    x, y = (0, 0) if args.hd else origin(args.mode)
    pos = f"{x}:{y}"
    start = time.monotonic()
    visible = None
    if args.avcheck:
        # Long recordings can move over a TB through a raw video pipe.
        # The optional adapter borrows each decoded frame in-process.
        result = run([args.avcheck, video, args.mode, str(args.hz)], stdout=sp.PIPE)
        visible = int.from_bytes(result.stdout[:8], "little")
        raw = result.stdout[8:]
        assert 1 <= visible <= len(raw)//9
        print("Compared every RGB byte with the generated reference", flush=True)
    elif args.verify_every:
        # Decode once. Save only the nine-byte ID for each frame, streaming
        # the selected full-resolution pictures to the independent renderer.
        with tempfile.TemporaryDirectory() as tmp:
            stamps = Path(tmp) / "markers.bgr"
            filters = ("[0:v]split[all][sample];[all]crop=3:1:" + pos +
                       f"[markers];[sample]select=not(mod(n\\,{args.verify_every}))[verify]")
            pixels = ["-fps_mode", "passthrough", "-pix_fmt", "bgr0", "-f", "rawvideo", "pipe:1"]
            cmd = base + ["-filter_complex_threads", "1", "-filter_complex", filters,
                          "-map", "[markers]", *fmt[:-1], stamps, "-map", "[verify]", *pixels]
            with sp.Popen(cmd, stdout=sp.PIPE) as ff:
                result = run(fixture(args, "verify-hd" if args.hd else "verify-bgrx"), stdin=ff.stdout, stdout=sp.PIPE, text=True)
                ff.stdout.close()
                if ff.wait():
                    raise RuntimeError("FFmpeg failed during full RGB verification")
            print(result.stdout, end="", flush=True)
            raw = stamps.read_bytes()
            checked = int(result.stdout.split()[1])
            if args.verify_every == 1:
                visible = int(result.stdout.split("Visual updates ")[1])
                assert 1 <= visible <= checked
            assert checked == len(range(0,len(raw)//9,args.verify_every))
    else:
        frames = run(base + ["-vf", "crop=3:1:" + pos] + fmt, stdout=sp.PIPE, stderr=sp.PIPE)
        if frames.stderr:
            raise ValueError(f"Decoder error {frames.stderr!r}")
        raw = frames.stdout
    elapsed = time.monotonic() - start
    if len(raw) % 9:
        raise ValueError("Truncated marker data")
    ids = []
    for idx in range(0, len(raw), 9):
        b = raw[idx:idx+9]
        ident, inverse, tag = (int.from_bytes(b[i:i+3], "little") for i in (0, 3, 6))
        if ident ^ inverse != 0xFFFFFF or tag != 0x314159 or (ids and ident < ids[-1]):
            raise ValueError(f"Invalid source marker at frame {idx // 9}: {b.hex()}")
        ids.append(ident)
    return ids, elapsed, visible


def audit(args):
    capture_stats = json.loads((args.output / "capture.json").read_text())
    args.mode, args.hz = capture_stats["mode"], capture_stats["source_hz"]
    video = args.output / "sample.mkv"
    probe = run(["ffprobe", "-v", "error", "-show_entries",
                 "stream=codec_name,width,height:packet=pts_time,size,flags:format=duration",
                 "-of", "json", video], stdout=sp.PIPE, stderr=sp.PIPE)
    if probe.stderr:
        raise ValueError(probe.stderr)
    meta = json.loads(probe.stdout)
    w, h = capture_stats["width"], capture_stats["height"]
    assert (w, h) in [(3840, 2160), (1920, 1080)]
    args.hd = w == 1920
    assert meta["streams"] == [{"codec_name": "zmbv", "width": w, "height": h}]
    seconds = float(meta["format"]["duration"])
    assert abs(seconds - capture_stats["seconds"]) < 0.0001
    ids, elapsed, visible = decode(args, video)
    packets = meta["packets"]
    assert len(ids) == len(packets) == capture_stats["frames"]
    timestamps = [float(packet["pts_time"]) for packet in packets]
    assert timestamps[0] == 0 and timestamps[-1] < seconds
    assert all(a < b for a,b in zip(timestamps, timestamps[1:]))
    with gzip.open(args.output / "frames.csv.gz", "wt", newline="") as f:
        rows = csv.writer(f)
        rows.writerow(["pts_seconds", "source_id", "payload_bytes", "key"])
        for pts, ident, packet in zip(timestamps, ids, packets):
            rows.writerow([pts, ident, packet["size"], int("K" in packet["flags"])])
    expected = int(round(seconds * capture_stats["fps"]))
    unique = len(set(ids))
    samples = capture_stats.get("samples",len(ids))
    if capture_stats.get("capped"):
        scheduled = samples + capture_stats["missed"]
        capture_seconds = capture_stats["capture_seconds"]
    else:
        scheduled = expected
        capture_seconds = seconds
    assert scheduled - samples == capture_stats["missed"]
    assert samples - len(ids) == capture_stats.get("held",0) + capture_stats.get("discarded",0)
    verified = len(ids[::args.verify_every]) if args.verify_every else 0
    stats = dict(capture_stats, expected=expected, decoded=len(ids), distinct_ids=unique,
                 repeated=len(ids)-unique, sampled_fps=round(samples/capture_seconds, 4),
                 saved_fps=round(len(ids)/seconds, 4),
                 distinct_fps=round(unique/seconds, 4),
                 missing_pct=round(100*(scheduled-samples)/scheduled, 4),
                 longest_pts_gap_ms=round(max(b-a for a,b in zip(timestamps,timestamps[1:]+[seconds]))*1e3, 3),
                 audit_fps=round(len(ids)/elapsed, 3), rgb_verified_frames=verified,
                 rgb_verified_bytes=verified*w*h*3,
                 file_MB_per_minute=round(video.stat().st_size*60/1e6/seconds, 4),
                 keyframes=sum("K" in p["flags"] for p in packets))
    if visible is not None:
        assert visible <= unique
        stats.update(visual_updates=visible, visual_fps=round(visible/seconds, 4))
        if args.mode != "idle":
            stats["visual_missing_pct"] = round(100*(expected-visible)/expected,4)
    assert video.stat().st_size == stats["bytes"]
    stats["decoder"] = "FFmpeg libraries" if args.avcheck else "FFmpeg CLI"
    summary = json.dumps(stats, indent=2) + "\n"
    (args.output / "result.json").write_text(summary)
    print(summary, end="", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--mode", choices=MODES, default="mixed")
    parser.add_argument("--hd", action="store_true",
                        help="Capture a 1920x1080 region starting at the fixture marker.")
    parser.add_argument("--seconds", type=int, default=15)
    parser.add_argument("--max-mb", type=int, help="Stop before the recording exceeds this many MB")
    parser.add_argument("--fps", type=int, default=60)
    parser.add_argument("--hz", type=int, default=120)
    parser.add_argument("--target", type=Path, default=Path(os.getenv("CARGO_TARGET_DIR","target"))/"release")
    parser.add_argument("--verify-every", type=int, default=0,
                        help="Compare every Nth frame in full. Zero checks only IDs and timing.")
    parser.add_argument("--avcheck", type=Path, help="Path to the optional full FFmpeg audit adapter")
    parser.add_argument("--audit-only", action="store_true")
    parser.add_argument("--capture-only", action="store_true")
    parser.add_argument("--private", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    assert 1 <= args.fps <= 240 and 1 <= args.hz <= 240
    assert 1 <= args.seconds <= 86400 and args.verify_every >= 0
    assert args.max_mb is None or args.max_mb > 0
    if args.avcheck:
        args.verify_every = 1
    if args.private:
        capture(args)
        return
    if not args.audit_only:
        args.output.mkdir(exist_ok=False, parents=True)
        env = {k:v for k,v in os.environ.items() if k not in ("DISPLAY","WAYLAND_DISPLAY","XAUTHORITY")}
        run(["xvfb-run","-a","-s","-screen 0 3840x2160x24 -noreset -nolisten tcp",
             sys.executable,*sys.argv,"--private"],env=env)
    if not args.capture_only:
        audit(args)


if __name__ == "__main__":
    main()
