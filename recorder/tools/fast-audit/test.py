#!/usr/bin/env python3
"""Negative controls for the in-process decoder and its RGB comparison."""
import os
from pathlib import Path
import subprocess as sp
import tempfile


def main():
    release = Path(os.getenv("CARGO_TARGET_DIR", "target")) / "release"
    desktop = release / "examples/desktop"
    pack = release / "examples/pack"
    check = release / "avcheck"
    frame = bytearray(sp.check_output([desktop, "raw", "idle", "60", "1"]))
    offset = (384 * 3840 + 832) * 4
    assert len(frame) == 3840 * 2160 * 4

    with tempfile.TemporaryDirectory() as tmp:
        def audit(name, images):
            raw = Path(tmp) / (name + ".bgr0")
            clip = raw.with_suffix(".mkv")
            with raw.open("xb") as f:
                for image in images:
                    f.write(image)
            sp.run([pack, raw, clip], check=True, capture_output=True)
            return sp.run([check, clip, "idle", "60"], capture_output=True)

        marked = frame.copy()
        marked[offset] ^= 1
        marked[offset + 4] ^= 1
        marked[-1] ^= 1  # unused BGRX byte
        result = audit("only-id-and-padding", [frame, marked])
        result.check_returncode()
        expected = b"".join(bytes(image[i:i + 3]) for image in (frame, marked)
                            for i in range(offset, offset + 12, 4))
        assert result.stdout == (1).to_bytes(8, "little") + expected

        # A valid stream with one wrong red bit, far from the source ID.
        marked[-2] ^= 1
        result = audit("one-bit-error", [frame, marked])
        assert result.returncode != 0 and b"(3839,2159), frame 1" in result.stderr
        frame[offset + 8] ^= 1
        result = audit("wrong-tag", [frame])
        assert result.returncode != 0 and b"(834,384), frame 0" in result.stderr
    print("FFmpeg adapter passed ID-only, padding, final-pixel and marker corruption checks")


if __name__ == "__main__":
    main()
