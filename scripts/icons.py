#!/usr/bin/env python3
"""Writes the icon PNGs. Same drawing as crates/app/src/icon.rs."""
import struct, zlib
from pathlib import Path

def rgba(size):
    ss = 4
    out = bytearray()
    for py in range(size):
        out.append(0)  # PNG filter: none
        for px in range(size):
            disc = arrow = 0
            for sy in range(ss):
                for sx in range(ss):
                    x = (px + (sx + 0.5) / ss) / size
                    y = (py + (sy + 0.5) / ss) / size
                    if (x - 0.5) ** 2 + (y - 0.5) ** 2 <= 0.25:
                        disc += 1
                        shaft = abs(x - 0.5) <= 0.075 and 0.2 <= y < 0.56
                        head = 0.48 <= y < 0.8 and abs(x - 0.5) <= (0.8 - y) * 0.85
                        arrow += shaft or head
            a = arrow / max(disc, 1)
            mix = lambda blue: int(blue + (255 - blue) * a)
            out += bytes([mix(0), mix(120), mix(212), int(disc / ss / ss * 255)])
    return bytes(out)

def png(path, size):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(rgba(size), 9)) + chunk(b"IEND", b"")
    Path(path).write_bytes(data)

root = Path(__file__).resolve().parent.parent
png(root / "assets/nidm.png", 256)
for s in (16, 32, 48, 128):
    png(root / f"extension/public/icon/{s}.png", s)
