#!/usr/bin/env python3
"""Generate NitroClip's icons from the Nitro constellation mark (pure Python).

The Nitro mark lives on a 32x32 grid (the same geometry as the Lattice/Nitro
constellation favicon): ink-navy plate (#070a10), meridian (#86d8c6) crosshair
and four-point star, and a small amber (#d9a45c) centre. Renders the app icon
(.ico + 1024 png), Linux glyph icons, tray images for idle/clipping/recording/
streaming, the macOS tray masks and the empty-library glyph. No third-party
image libraries are needed.
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "crates" / "app" / "assets"

INK = (0x07, 0x0A, 0x10)
LINE_STRONG = (0x2A, 0x3B, 0x50)
MERIDIAN = (0x86, 0xD8, 0xC6)
AMBER = (0xD9, 0xA4, 0x5C)
WHITE = (0xFF, 0xFF, 0xFF)
REC = (0xF0, 0x71, 0x67)
STREAM = (0x9B, 0x8C, 0xFF)
COLORS = {"ink": INK, "meridian": MERIDIAN, "amber": AMBER, "white": WHITE, "rec": REC, "stream": STREAM, "line": LINE_STRONG}

STAR = [(16, 9.5), (17.9, 14.1), (22.5, 16), (17.9, 17.9), (16, 22.5), (14.1, 17.9), (9.5, 16), (14.1, 14.1)]
STAR_EDGES = [(STAR[i], STAR[(i + 1) % len(STAR)]) for i in range(len(STAR))]
TICKS = [((16, 5), (16, 11)), ((16, 21), (16, 27)), ((5, 16), (11, 16)), ((21, 16), (27, 16))]
SEGMENTS = STAR_EDGES + TICKS
DOT_C = (16.0, 16.0)
DOT_R = 1.15


def png_bytes(width: int, height: int, pixels: list[tuple[int, int, int, int]]) -> bytes:
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for r, g, b, a in pixels[y * width : (y + 1) * width]:
            raw.extend((r, g, b, a))

    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def dib_icon(width: int, height: int, pixels: list[tuple[int, int, int, int]]) -> bytes:
    """Uncompressed 32-bit ICO bitmap (DIB), the format Windows shell/taskbar
    consumes most reliably for small icon sizes."""
    header = struct.pack("<IiiHHIIiiII", 40, width, height * 2, 1, 32, 0, width * height * 4, 0, 0, 0, 0)
    xor = bytearray()
    for y in range(height - 1, -1, -1):
        for r, g, b, a in pixels[y * width : (y + 1) * width]:
            xor.extend((b, g, r, a))
    stride = ((width + 31) // 32) * 4
    and_mask = bytearray()
    for y in range(height - 1, -1, -1):
        row = bytearray(stride)
        for x in range(width):
            if pixels[y * width + x][3] < 128:
                row[x // 8] |= 0x80 >> (x % 8)
        and_mask.extend(row)
    return header + bytes(xor) + bytes(and_mask)


def write_ico(path: Path, images: list[tuple[int, bytes]]) -> None:
    count = len(images)
    header = struct.pack("<HHH", 0, 1, count)
    entries = bytearray()
    data = bytearray()
    offset = 6 + 16 * count
    for size, payload in images:
        w = 0 if size >= 256 else size
        entries.extend(struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(payload), offset))
        data.extend(payload)
        offset += len(payload)
    path.write_bytes(header + entries + data)


def seg_dist(px: float, py: float, ax: float, ay: float, bx: float, by: float) -> float:
    vx, vy = bx - ax, by - ay
    wx, wy = px - ax, py - ay
    c2 = vx * vx + vy * vy
    t = 0.0 if c2 == 0 else max(0.0, min(1.0, (wx * vx + wy * vy) / c2))
    return math.hypot(px - (ax + t * vx), py - (ay + t * vy))


def rr(x: float, y: float, x0: float, y0: float, x1: float, y1: float, r: float) -> bool:
    cx = x0 + r if x < x0 + r else (x1 - r if x > x1 - r else x)
    cy = y0 + r if y < y0 + r else (y1 - r if y > y1 - r else y)
    return math.hypot(x - cx, y - cy) <= r


def mark_sample(x: float, y: float, stroke: tuple[int, int, int], dot: tuple[int, int, int], key: tuple[int, int, int] | None, half: float) -> tuple[int, int, int, float] | None:
    d = 1e9
    for (ax, ay), (bx, by) in SEGMENTS:
        dd = seg_dist(x, y, ax, ay, bx, by)
        if dd < d:
            d = dd
    dot_d = math.hypot(x - 16.0, y - 16.0)
    if dot_d <= DOT_R:
        return (*dot, 1.0)
    if d <= half:
        return (*stroke, 1.0)
    if key is not None and min(d, max(0.0, dot_d - DOT_R)) <= half + 0.6:
        return (*key, 0.88)
    return None


def render_transparent(size: int, stroke: tuple[int, int, int], dot: tuple[int, int, int], key: tuple[int, int, int] | None, ss: int = 2, mark_size: int | None = None, canvas: int | None = None, offset: float = 0.0) -> list[tuple[int, int, int, int]]:
    canvas = canvas or size
    inner = mark_size or size
    ox = offset + (canvas - inner) / 2.0
    oy = offset + (canvas - inner) / 2.0
    scale = inner / 32.0
    if mark_size is not None:
        width = 2.0 if inner <= 36 else 1.7
    else:
        width = 2.6 if inner <= 20 else (2.1 if inner <= 32 else 1.7)
    half = width * 0.5
    samples = ss * ss
    out: list[tuple[int, int, int, int]] = []
    for py in range(canvas):
        for px in range(canvas):
            # Quick reject using the mark's bounding box (ticks span 5..27).
            if px + 1 <= ox + 4.0 * scale or px >= ox + 28.0 * scale or py + 1 <= oy + 4.0 * scale or py >= oy + 28.0 * scale:
                out.append((0, 0, 0, 0))
                continue
            ar = ag = ab = aa = 0.0
            for sy in range(ss):
                for sx in range(ss):
                    fx = px + (sx + 0.5) / ss
                    fy = py + (sy + 0.5) / ss
                    u = (fx - ox) * 32.0 / inner
                    v = (fy - oy) * 32.0 / inner
                    m = mark_sample(u, v, stroke, dot, key, half)
                    if m is not None:
                        ar += m[0] * m[3]
                        ag += m[1] * m[3]
                        ab += m[2] * m[3]
                        aa += m[3]
            if aa > 0:
                out.append((round(ar / aa), round(ag / aa), round(ab / aa), round(255 * aa / samples)))
            else:
                out.append((0, 0, 0, 0))
    return out


def render_plate(size: int, ss: int = 2) -> list[tuple[int, int, int, int]]:
    # Render the mark on the plate; large sizes use 1 sample (still crisp when
    # shown smaller).
    scale = size / 32.0
    out: list[tuple[int, int, int, int]] = []
    half = 1.35 * 0.5
    for py in range(size):
        for px in range(size):
            ar = ag = ab = aa = 0.0
            for sy in range(ss):
                for sx in range(ss):
                    u = (px + (sx + 0.5) / ss) * 32.0 / size
                    v = (py + (sy + 0.5) / ss) * 32.0 / size
                    if not rr(u, v, 0.6, 0.6, 31.4, 31.4, 6.4):
                        continue
                    col = INK
                    if not rr(u, v, 1.02, 1.02, 30.98, 30.98, 6.0):
                        col = LINE_STRONG
                    else:
                        m = mark_sample(u, v, MERIDIAN, AMBER, None, half)
                        if m is not None:
                            col = (m[0], m[1], m[2])
                    ar += col[0]
                    ag += col[1]
                    ab += col[2]
                    aa += 1.0
            if aa > 0:
                n = aa
                out.append((round(ar / n), round(ag / n), round(ab / n), round(255 * aa / (ss * ss))))
            else:
                out.append((0, 0, 0, 0))
    return out


def save_png(path: Path, pixels: list[tuple[int, int, int, int]], width: int, height: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(png_bytes(width, height, pixels))


def main() -> None:
    # App icon: ink-navy plate with meridian constellation mark and amber core.
    save_png(ASSETS / "icon-1024.png", render_plate(1024, ss=1), 1024, 1024)
    ico_images = []
    for s in (16, 24, 32, 48, 64, 128, 256):
        pix = render_plate(s, ss=2)
        # Windows shell expects uncompressed bitmaps for small sizes; PNG is
        # only standard for the 256 px entry.
        payload = png_bytes(s, s, pix) if s >= 256 else dib_icon(s, s, pix)
        ico_images.append((s, payload))
    write_ico(ASSETS / "icon.ico", ico_images)

    # Linux icon theme / window icons (glyph-icon/N.png): the plate icon.
    for s in (16, 22, 24, 32, 48, 64, 96, 128, 192, 256):
        save_png(ASSETS / "glyph-icon" / f"{s}.png", render_plate(s, ss=2), s, s)

    # Tray images (Windows/Linux): transparent background, dark keyline for
    # contrast on light and dark taskbars. Idle is white with meridian dot;
    # clipping/recording/streaming use the state colour from theme.rs.
    for s in (16, 20, 24, 28, 32, 40, 48, 64):
        ss = 2 if s <= 32 else 1
        save_png(ASSETS / "tray" / f"glyph-{s}.png", render_transparent(s, WHITE, MERIDIAN, INK, ss=ss), s, s)
        save_png(ASSETS / "tray" / f"clipping-{s}.png", render_transparent(s, MERIDIAN, WHITE, INK, ss=ss), s, s)
        save_png(ASSETS / "tray" / f"recording-{s}.png", render_transparent(s, REC, WHITE, INK, ss=ss), s, s)
        save_png(ASSETS / "tray" / f"streaming-{s}.png", render_transparent(s, STREAM, WHITE, INK, ss=ss), s, s)

    # macOS menu bar: 32px mark centred in 36x36, and the centre-dot mask.
    save_png(ASSETS / "tray-mac.png", render_transparent(32, WHITE, WHITE, None, ss=2, mark_size=32, canvas=36), 36, 36)
    dot_mask = []
    for py in range(36):
        for px in range(36):
            u = px + 0.5 - 2.0
            v = py + 0.5 - 2.0
            a = 1.0 if math.hypot(u - 16.0, v - 16.0) <= DOT_R + 0.4 else 0.0
            dot_mask.append((255, 255, 255, int(255 * a)))
    save_png(ASSETS / "tray-mac-dot.png", dot_mask, 36, 36)

    # Empty library glyph: white transparent mark on a 768 canvas (512 mark).
    mark512 = render_transparent(512, WHITE, WHITE, None, ss=1, mark_size=512)
    canvas = [(0, 0, 0, 0)] * (768 * 768)
    for y in range(512):
        for x in range(512):
            canvas[(y + 128) * 768 + (x + 128)] = mark512[y * 512 + x]
    save_png(ASSETS / "glyph.png", canvas, 768, 768)

    # The separate NitroWake tray app uses the same app icon.
    wake_ico = ROOT / "wake" / "NitroWake" / "assets" / "NitroWake.ico"
    wake_ico.parent.mkdir(parents=True, exist_ok=True)
    wake_ico.write_bytes((ASSETS / "icon.ico").read_bytes())
    print("NitroClip icons generated")


if __name__ == "__main__":
    main()
