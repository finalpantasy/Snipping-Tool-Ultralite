#!/usr/bin/env python3
"""Optional native test adapter. Build from the recorder directory on Linux."""
import json
import os
from pathlib import Path
import shlex
import subprocess as sp
import tempfile

tools = Path(__file__).resolve().parent
root = tools.parent.parent
output = Path(os.getenv("CARGO_TARGET_DIR", "target")).absolute() / "release/avcheck"


def main():
    compiler = os.getenv("CC", "cc")
    names = ["libavformat", "libavcodec", "libavutil"]
    includes = shlex.split(sp.check_output(["pkg-config", "--cflags", *names], text=True))
    libs = shlex.split(sp.check_output(["pkg-config", "--libs", *names], text=True))
    # Reuse Cargo's locked font rasterizer and its transitive dependencies.
    build = sp.check_output(["cargo", "build", "--release", "--locked", "--example",
                             "desktop", "--message-format=json"], cwd=root, text=True)
    search = set()
    fontdue = None
    for line in build.splitlines():
        obj = json.loads(line)
        if obj.get("reason") != "compiler-artifact":
            continue
        for path in map(Path, obj.get("filenames", [])):
            if path.suffix == ".rlib":
                search.add(str(path.parent))
                if obj["target"]["name"] == "fontdue":
                    fontdue = path
    if not fontdue:
        raise RuntimeError("Cargo did not report the fixture font library")
    with tempfile.TemporaryDirectory() as tmp:
        adapter = Path(tmp) / "reader.o"
        sp.run([compiler, "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", *includes,
                "-c", tools / "reader.c", "-o", adapter], check=True)
        link = [arg for lib in libs for arg in ("-C", "link-arg=" + lib)]
        dirs = [arg for path in sorted(search) for arg in ("-L", "dependency=" + path)]
        sp.run(["rustc", "--edition=2021", "-C", "opt-level=3", "-C", "panic=abort",
                "-C", "strip=symbols", "--extern", f"fontdue={fontdue}", *dirs,
                "-C", f"link-arg={adapter}", *link, *shlex.split(os.getenv("RUSTFLAGS", "")),
                tools / "main.rs", "-o", output], check=True)
    print(output)


if __name__ == "__main__":
    main()
