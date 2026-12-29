#!/usr/bin/env python3
"""Same raw BGR0 frames for every encoder. Measure before verifying hashes."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time


def measure(cmd):
    before = time.monotonic()
    pid = os.fork()
    if not pid:
        try:
            os.execvp(str(cmd[0]), [str(x) for x in cmd])
        finally:
            os._exit(127)
    _, status, usage = os.wait4(pid, 0)
    elapsed = time.monotonic() - before
    if status:
        raise RuntimeError(f"child status {status}: {cmd}")
    return dict(wall_s=elapsed, cpu_s=usage.ru_stime+usage.ru_utime,
                peak_rss_bytes=usage.ru_maxrss*1024)


def rgb_hash(inputs):
    cmd = ["ffmpeg","-v","error","-xerror","-threads","1",*inputs,
           "-an","-pix_fmt","bgr24","-fps_mode","passthrough","-f","hash","-hash","sha256","-"]
    return sp.check_output(cmd,text=True).strip()


def compare(args, inputs, output):
    raw = ["-f","rawvideo","-pix_fmt","bgr0","-s","3840x2160","-r","60","-i",inputs]
    command = ["ffmpeg","-nostdin","-v","error","-xerror",*raw,"-an","-fps_mode","passthrough"]
    methods = {
        "ul-record": [args.target / "pack",inputs],
        "libx264rgb": command+["-c:v","libx264rgb","-qp","0","-preset","ultrafast",
                              "-threads","4","-g","1800"],
        "ffmpeg-zmbv": command+["-c:v","zmbv","-threads","1","-g","1800"],
        "ffv1": command+["-c:v","ffv1","-threads","4","-g","1800"],
    }
    results = []
    for name in args.encoders.split(","):
        path = output / (name + ".mkv")
        data = measure([*methods[name],path])
        data.update(encoder=name, scene=args.mode, frames=args.frames, bytes=path.stat().st_size,
                    frames_per_second=args.frames/data["wall_s"])
        print(data,flush=True)
        results.append(data)
    original = rgb_hash(raw)
    for data in results:
        actual = rgb_hash(["-i",output / (data["encoder"]+".mkv")])
        if actual != original:
            raise ValueError(f"RGB mismatch for {data['encoder']}: {actual} != {original}")
        data["rgb_sha256"] = actual.split("=")[1]
    (output/"results.json").write_text(json.dumps(results,indent=2)+"\n")
    print("All decoded RGB bytes verified",original,flush=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output",type=Path)
    parser.add_argument("--target",type=Path,default=Path(os.getenv("CARGO_TARGET_DIR","target"))/"release/examples")
    parser.add_argument("--mode",choices=["typing","scroll","drag","full","mixed"],default="drag")
    parser.add_argument("--frames",type=int,default=120)
    parser.add_argument("--encoders",default="ul-record,libx264rgb,ffmpeg-zmbv,ffv1")
    parser.add_argument("--temp",type=Path,help="Scratch folder with about 4 GB free for 120 frames")
    args=parser.parse_args()
    args.output.mkdir(exist_ok=False,parents=True)
    with tempfile.TemporaryDirectory(dir=args.temp) as tmp:
        path=Path(tmp)/"source.bgr0"
        with path.open("xb") as raw:
            sp.run([args.target/"desktop","raw",args.mode,"60",str(args.frames)],check=True,stdout=raw)
        compare(args,path,args.output)


if __name__ == "__main__":
    main()
