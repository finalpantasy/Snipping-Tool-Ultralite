#!/usr/bin/env python3
"""Negative controls for the pixel and visual cadence measurements."""
import os
from pathlib import Path
import subprocess as sp

desktop = Path(os.getenv("CARGO_TARGET_DIR", "target")) / "release/examples/desktop"


def verify(frames, hd=False):
    cmd = [desktop, "verify-hd" if hd else "verify-bgrx", "idle", "60"]
    return sp.run(cmd, input=frames, stdout=sp.PIPE, stderr=sp.PIPE)


def main():
    frame = bytearray(sp.check_output([desktop, "raw", "idle", "60", "1"]))
    offset = (384 * 3840 + 832) * 4
    changed = frame.copy()
    changed[offset] ^= 1
    changed[offset + 4] ^= 1
    result = verify(frame + changed)
    assert result.returncode == 0 and b"Visual updates 1\n" in result.stdout

    # Padding is outside the RGB promise. One red bit is part of it.
    frame[-1] ^= 1
    assert verify(frame).returncode == 0
    frame[-2] ^= 1
    corrupt = verify(frame)
    assert corrupt.returncode and b"3839,2159" in corrupt.stderr
    assert verify(frame[:-1]).returncode

    hd = b"".join(frame[i:i + 1920 * 4]
                  for i in range(offset, offset + 1080 * 3840 * 4, 3840 * 4))
    assert verify(hd, hd=True).returncode == 0
    print("Passed marker-only, padding, single-bit corruption, truncation and HD crop checks")


if __name__ == "__main__":
    main()
