#!/usr/bin/env python3
"""Generate the LWE (Lightweight Wallpaper Engine) logo as assets/lwe.ico + a preview PNG.

Design: dark indigo rounded tile; "LWE" in a blocky monoline built only from
square-ended rectangles so it stays crisp at 16px. The W is two full-height
stems joined at the bottom with a shorter teal middle stem, like an audio meter bar.

Shapes are defined on pixel grids (16 for small icons, 32 for large) and
supersampled, so edges land on whole pixels at 16/32/48/64/256.

Usage: python3 tools/make_icon.py   (no third-party packages needed)
"""
import os
import struct
import zlib

TILE_TOP = (0x2C, 0x33, 0x58)
TILE_BOTTOM = (0x0E, 0x10, 0x1E)
BORDER = (0x4A, 0x55, 0x8C)
INK = (0xEE, 0xF0, 0xF6)
ACCENT = (0x2E, 0xE6, 0xC8)

# (grid, corner radius, letter rects [(x0, y0, x1, y1, color)]) in grid units.
SMALL = (16, 3, [
    # L
    (1, 5, 2, 11, INK), (1, 10, 4, 11, INK),
    # W: outer stems + bottom bar, short teal middle stem
    (5, 5, 6, 11, INK), (9, 5, 10, 11, INK), (5, 10, 10, 11, INK), (7, 7, 8, 10, ACCENT),
    # E
    (11, 5, 12, 11, INK), (11, 5, 14, 6, INK), (11, 7, 13, 8, INK), (11, 10, 14, 11, INK),
])
LARGE = (32, 6, [
    # L
    (3, 10, 5, 22, INK), (3, 20, 9, 22, INK),
    # W
    (11, 10, 13, 22, INK), (19, 10, 21, 22, INK), (11, 20, 21, 22, INK), (15, 14, 17, 20, ACCENT),
    # E
    (23, 10, 25, 22, INK), (23, 10, 29, 12, INK), (23, 15, 28, 17, INK), (23, 20, 29, 22, INK),
])
SIZES = [16, 20, 24, 32, 48, 64, 256]
SS = 8  # supersamples per axis


def in_round_rect(x, y, size, r):
    """Point inside a size x size square with corner radius r?"""
    cx = min(max(x, r), size - r)
    cy = min(max(y, r), size - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r


def render(px):
    grid, radius, rects = SMALL if px < 32 else LARGE
    scale = px / grid
    border_w = 1.0 if px >= 32 else 0.0  # grid units; hairline only when there's room
    out = bytearray()
    for py in range(px):
        out.append(0)  # PNG filter: none
        for qx in range(px):
            acc = [0.0, 0.0, 0.0, 0.0]  # premultiplied rgb + alpha
            for sy in range(SS):
                for sx in range(SS):
                    gx = (qx + (sx + 0.5) / SS) / scale
                    gy = (py + (sy + 0.5) / SS) / scale
                    if not in_round_rect(gx, gy, grid, radius):
                        continue
                    t = gy / grid
                    color = tuple(TILE_TOP[i] + (TILE_BOTTOM[i] - TILE_TOP[i]) * t for i in range(3))
                    if border_w and not in_round_rect(gx - border_w / 2, gy - border_w / 2, grid - border_w, radius - border_w / 2):
                        # Highlight rim, strongest at the top, fading out by mid-height.
                        k = max(0.0, 1.0 - gy / (grid * 0.6))
                        color = tuple(color[i] + (BORDER[i] - color[i]) * k for i in range(3))
                    for (x0, y0, x1, y1, c) in rects:
                        if x0 <= gx < x1 and y0 <= gy < y1:
                            color = c
                    for i in range(3):
                        acc[i] += color[i]
                    acc[3] += 1
            n = SS * SS
            a = acc[3] / n
            if acc[3]:
                rgb = [round(acc[i] / acc[3]) for i in range(3)]
            else:
                rgb = [0, 0, 0]
            out += bytes(rgb + [round(a * 255)])
    return bytes(out)


def png(px, raw):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    ihdr = struct.pack(">IIBBBBB", px, px, 8, 6, 0, 0, 0)  # 8-bit RGBA
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def ico(images):
    header = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries, blobs = b"", b""
    for px, data in images:
        dim = 0 if px >= 256 else px
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        blobs += data
        offset += len(data)
    return header + entries + blobs


def main():
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets")
    os.makedirs(root, exist_ok=True)
    images = [(px, png(px, render(px))) for px in SIZES]
    with open(os.path.join(root, "lwe.ico"), "wb") as f:
        f.write(ico(images))
    # Raw 64x64 RGBA for the settings window icon (no PNG decoder needed at runtime).
    raw = render(64)
    with open(os.path.join(root, "lwe-64.rgba"), "wb") as f:
        f.write(b"".join(raw[r * (64 * 4 + 1) + 1:(r + 1) * (64 * 4 + 1)] for r in range(64)))
    for px, data in images:
        if px in (16, 32, 256):
            with open(os.path.join(root, f"lwe-{px}.png"), "wb") as f:
                f.write(data)
    print("wrote assets/lwe.ico and previews")


if __name__ == "__main__":
    main()
