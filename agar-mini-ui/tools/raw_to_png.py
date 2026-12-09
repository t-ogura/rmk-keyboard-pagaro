#!/usr/bin/env python3
"""Turn the 480 x 480 RGB888 dumps of `examples/render.rs` into PNG files."""
import struct
import sys
import zlib
from pathlib import Path

W = H = 480


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


for raw in sorted(Path(sys.argv[1]).glob("*.rgb")):
    rgb = raw.read_bytes()
    assert len(rgb) == W * H * 3, f"{raw}: {len(rgb)} bytes"
    rows = b"".join(b"\x00" + rgb[y * W * 3:(y + 1) * W * 3] for y in range(H))
    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))
    raw.with_suffix(".png").write_bytes(png)
    print(raw.with_suffix(".png"))
