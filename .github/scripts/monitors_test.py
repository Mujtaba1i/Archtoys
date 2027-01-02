#!/usr/bin/env python3
"""Archtoys on 2 and 3 monitors, each at its own scale (v1.3.6, a CI step).

    dbus-run-session -- python3 .github/scripts/monitors_test.py bin/archtoys --kde --case 2
    dbus-run-session -- python3 .github/scripts/monitors_test.py bin/archtoys --gnome --case 4
    python3 .github/scripts/monitors_test.py --list        (every case and layout)

A headless KWin or GNOME Shell starts with the case's monitors, each layout in
turn (sizes, scales, rotation, positions, which one is the main one). The
layout the desktop reports is read back and compared with the one asked for:
a desktop that laid it out differently fails the layout, with both.

Archtoys is then used as a person would, on every monitor: everyday use first
(the Color Picker's frozen screen covers each monitor, picks in the middle and
around, Esc, the Screen Ruler and Text Extractor on each monitor), then the
edges (corners, the last pixel of each outer edge, the arrow keys and
Shift+Arrow across every edge two monitors share, there and back).

The screen Archtoys is handed (ARCHTOYS_TEST_SCREENSHOT, a headless desktop
can't take screenshots) is the whole desktop at its highest scale, as KWin
gives it: solid blocks for the everyday picks, and elsewhere every pixel's
color says where it is (red: x, green: y, blue: the monitor and the high bits),
so a pick says which pixel Archtoys took. What counts as right comes from the
monitors alone (the screen pixels under the pointer), never from Archtoys' own
math. Every check prints what was asked and what came back, and the run fails
on any failed or skipped check, or none at all.

KDE's headless monitors all have one pixel size (its virtual outputs have one
mode), so the size mixes (1080p, 1440p, 4K) run on GNOME, and KDE's cases mix
scales on monitors of one size. Weird scales are real ones: KWin takes any
1/120 step (122.5 %, 123.33 %, 137.5 %), GNOME only its own list per size
(133.33 %, 166.67 %, 250 %).
"""
import json
import math
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ARTIFACTS = os.environ.get("MONITORS_ARTIFACTS", "/tmp/monitors-artifacts")


# ---------------------------------------------------------------- layouts (no desktop needed)
class Mon:
    """One monitor: its own pixels, scale, rotation (0 or 90), place (logical) and if it's the main one."""

    def __init__(self, w, h, scale, rot=0, x=0, y=0, main=False):
        self.w, self.h, self.scale, self.rot, self.x, self.y, self.main = w, h, scale, rot, x, y, main
        self.name = ""

    @property
    def own(self):
        """Its screen pixels as it stands (portrait swaps them)."""
        return (self.h, self.w) if self.rot else (self.w, self.h)

    @property
    def lw(self):
        return self.own[0] / self.scale

    @property
    def lh(self):
        return self.own[1] / self.scale

    def describe(self):
        turn = ", portrait" if self.rot else ""
        main = ", main" if self.main else ""
        return f"{self.name or '?'} {self.w}x{self.h} at {self.scale * 100:g}%{turn} at ({self.x}, {self.y}){main}"


def P1080(scale, rot=0):
    return Mon(1920, 1080, scale, rot)


def P1440(scale, rot=0):
    return Mon(2560, 1440, scale, rot)


def P4K(scale, rot=0):
    return Mon(3840, 2160, scale, rot)


def row(mons, align="top", main=0):
    """Side by side, left to right. KWin rounds a monitor's logical size up, so the next starts there."""
    tall = max(math.ceil(m.lh) for m in mons)
    x = 0
    for i, m in enumerate(mons):
        m.x = x
        m.y = {"top": 0, "bottom": tall - math.ceil(m.lh), "center": (tall - math.ceil(m.lh)) // 2}[align]
        m.main = i == main
        x += math.ceil(m.lw)
    return mons


def stack(mons, align="left", main=0):
    """One above the other, top to bottom."""
    wide = max(math.ceil(m.lw) for m in mons)
    y = 0
    for i, m in enumerate(mons):
        m.y = y
        m.x = {"left": 0, "right": wide - math.ceil(m.lw), "center": (wide - math.ceil(m.lw)) // 2}[align]
        m.main = i == main
        y += math.ceil(m.lh)
    return mons


def ell(a, b, c, main=0):
    """An L: a and b side by side (bottom-aligned), c under b."""
    row([a, b], "bottom")
    c.x, c.y = b.x, max(math.ceil(a.lh), math.ceil(b.lh))
    for i, m in enumerate((a, b, c)):
        m.main = i == main
    return [a, b, c]


def K(_, scale, rot=0, size=(1920, 1080)):
    return Mon(size[0], size[1], scale, rot)


# KDE: one pixel size per layout (its virtual outputs have one mode). 1.225, 148/120 and 1.375 are KWin's 1/120 steps.
def kde_cases():
    Q = (3840, 2160)
    W = (2560, 1440)
    return {
        1: ("2 monitors, same size, same scale", [
            ("2x 1920x1080 at 100%, side by side", row([K(0, 1), K(0, 1)])),
            ("2x 2560x1440 at 100%, one above the other", stack([K(0, 1, size=W), K(0, 1, size=W)])),
            ("2x 1920x1080 at 125%, the main one on the right", row([K(0, 1.25), K(0, 1.25)], main=1)),
        ]),
        2: ("2 monitors, same size, weird scales", [
            ("1920x1080 at 100% + 122.5%, bottom-aligned", row([K(0, 1), K(0, 1.225)], "bottom")),
            ("1920x1080 portrait at 123.33% + landscape at 100%, centered", row([K(0, 148 / 120, 90), K(0, 1)], "center")),
            ("2 portrait 1920x1080, 137.5% and 100%, the main one on the right", row([K(0, 1.375, 90), K(0, 1, 90)], main=1)),
        ]),
        3: ("2 monitors, 4K, same scale (KDE: one pixel size)", [
            ("2x 3840x2160 at 200%, side by side", row([K(0, 2, size=Q), K(0, 2, size=Q)])),
            ("2x 3840x2160 at 150%, portrait + landscape", row([K(0, 1.5, 90, Q), K(0, 1.5, size=Q)], "top")),
        ]),
        4: ("2 monitors, 4K, weird scales (KDE: one pixel size)", [
            ("3840x2160 at 200% + 122.5%, top-aligned", row([K(0, 2, size=Q), K(0, 1.225, size=Q)])),
            ("3840x2160 portrait at 137.5% + landscape at 175%, the main one on the right",
             row([K(0, 1.375, 90, Q), K(0, 1.75, size=Q)], "bottom", main=1)),
            ("3840x2160 at 150% above 123.33%, offset", stack([K(0, 1.5, size=Q), K(0, 148 / 120, size=Q)], "center")),
        ]),
        5: ("3 monitors, same size, same scale", [
            ("3x 1920x1080 at 100% in a row", row([K(0, 1), K(0, 1), K(0, 1)])),
            ("3x 1920x1080 at 100%, 2 portrait + 1 landscape", row([K(0, 1, 90), K(0, 1, 90), K(0, 1)], "bottom")),
            ("3x 1920x1080 at 100%, 1 portrait + 2 landscape, the main one in the middle",
             row([K(0, 1), K(0, 1, 90), K(0, 1)], "center", main=1)),
        ]),
        6: ("3 monitors, same size, weird scales", [
            ("1920x1080 at 100% + 122.5% + 137.5% in a row, not top-aligned", row([K(0, 1), K(0, 1.225), K(0, 1.375)], "center")),
            ("2 portrait (123.33%, 100%) + 1 landscape at 122.5%, the main one on the right",
             row([K(0, 148 / 120, 90), K(0, 1, 90), K(0, 1.225)], "top", main=2)),
            ("1 portrait at 137.5% + 2 landscape (100%, 123.33%) in an L", ell(K(0, 1.375, 90), K(0, 1), K(0, 148 / 120), main=1)),
        ]),
    }


# GNOME: sizes mixed. Its scales are its own list per size (1080p: 1 1.25 1.3333 1.5 1.6667 2), matched to the nearest.
def gnome_cases():
    return {
        1: ("2 monitors, same size, same scale", [
            ("2x 1920x1080 at 100%, side by side", row([P1080(1), P1080(1)])),
            ("2x 2560x1440 at 100%, one above the other", stack([P1440(1), P1440(1)])),
            ("2x 1920x1080 at 125%, the main one on the right", row([P1080(1.25), P1080(1.25)], main=1)),
        ]),
        2: ("2 monitors, same size, weird scales", [
            ("1920x1080 at 100% + 133.33%, bottom-aligned", row([P1080(1), P1080(4 / 3)], "bottom")),
            ("1920x1080 portrait at 166.67% + landscape at 100%", row([P1080(5 / 3, 90), P1080(1)], "center")),
            ("2 portrait 1920x1080, 133.33% and 100%, the main one on the right", row([P1080(4 / 3, 90), P1080(1, 90)], main=1)),
        ]),
        3: ("2 monitors, 1080p + 4K, same scale", [
            ("1920x1080 + 3840x2160 at 100%", row([P1080(1), P4K(1)])),
            ("1920x1080 + 3840x2160 at 200%", row([P1080(2), P4K(2)])),
            ("1920x1080 + 3840x2160 portrait at 125%", row([P1080(1.25), P4K(1.25, 90)], "bottom")),
        ]),
        4: ("2 monitors, 1080p + 4K, weird scales", [
            ("3840x2160 at 200% + 1920x1080 at 100%", row([P4K(2), P1080(1)])),
            ("3840x2160 at 150% + 1920x1080 at 100%", row([P4K(1.5), P1080(1)], "bottom")),
            ("3840x2160 portrait at 166.67% + 1920x1080 at 133.33%, the main one on the right, not top-aligned",
             row([P4K(5 / 3, 90), P1080(4 / 3)], "center", main=1)),
            ("3840x2160 at 250% above 1920x1080 at 125%", stack([P4K(2.5), P1080(1.25)], "center")),
        ]),
        5: ("3 monitors, 1080p + 1440p + 4K, same scale", [
            ("1920x1080 + 2560x1440 + 3840x2160 at 100% in a row", row([P1080(1), P1440(1), P4K(1)])),
            ("the same at 125%, 2 portrait + 1 landscape", row([P1080(1.25, 90), P1440(1.25, 90), P4K(1.25)], "bottom")),
            ("the same at 100%, 1 portrait + 2 landscape, the main one in the middle",
             row([P1080(1), P1440(1, 90), P4K(1)], "center", main=1)),
        ]),
        6: ("3 monitors, 1080p + 1440p + 4K, weird scales", [
            ("a laptop 1920x1080 at 125% + 2560x1440 at 100% + 3840x2160 at 166.67%", row([P1080(1.25), P1440(1), P4K(5 / 3)], "bottom")),
            ("1920x1080 at 133.33% + 2 portrait (2560x1440 at 250%, 3840x2160 at 200%)",
             row([P1080(4 / 3), P1440(2.5, 90), P4K(2, 90)], "top", main=2)),
            ("2560x1440 at 166.67% + 3840x2160 at 150% + 1920x1080 at 100% in an L, the main one not on the left",
             ell(P1440(5 / 3), P4K(1.5), P1080(1), main=1)),
        ]),
    }


# ---------------------------------------------------------------- the picture and what counts as right (no desktop needed)
class Picture:
    """The desktop as KWin shoots it: the monitors' bounding box at the highest scale. Each
    monitor's part is where the middles of its pixels are."""

    def __init__(self, mons):
        self.mons = mons
        self.bx = min(m.x for m in mons)
        self.by = min(m.y for m in mons)
        self.bw = max(m.x + m.lw for m in mons) - self.bx
        self.bh = max(m.y + m.lh for m in mons) - self.by
        self.top = max(m.scale for m in mons)
        self.W, self.H = round(self.bw * self.top), round(self.bh * self.top)
        self.sx, self.sy = self.W / self.bw, self.H / self.bh

    def span(self, m, nx, ny):
        """Monitor m's own pixel (nx, ny) in the picture: [x0, x1) x [y0, y1), not rounded."""
        lx, ly = m.x - self.bx + nx / m.scale, m.y - self.by + ny / m.scale
        return lx * self.sx, (lx + 1 / m.scale) * self.sx, ly * self.sy, (ly + 1 / m.scale) * self.sy

    def region(self, m):
        """Monitor m's picture pixels (inclusive), the ones whose middle is on it."""
        x0, _, y0, _ = self.span(m, 0, 0)
        _, x1, _, y1 = self.span(m, m.own[0] - 1, m.own[1] - 1)
        return math.ceil(x0 - 0.5), math.ceil(y0 - 0.5), math.ceil(x1 - 0.5) - 1, math.ceil(y1 - 0.5) - 1

    def code(self, i, px, py):
        """The color of picture pixel (px, py) on monitor i (0-based) outside the blocks."""
        return px & 255, py & 255, ((i + 1) << 4) | (((px >> 8) & 3) << 2) | ((py >> 8) & 3)

    def decode(self, rgb, near):
        """Which picture pixel has this color, the one nearest `near` (the low 10 bits are in the color)."""
        r, g, b = rgb
        i = (b >> 4) - 1
        if not 0 <= i < len(self.mons):
            return None
        fx, fy = r | (((b >> 2) & 3) << 8), g | ((b & 3) << 8)
        best = lambda low, want: min((low + 1024 * k for k in range(-1, int(max(self.W, self.H) / 1024) + 2)),
                                     key=lambda v: abs(v - want))
        return i, best(fx, near[0]), best(fy, near[1])

    def own_at(self, m, gx, gy):
        """The own pixel of monitor m under the pointer at (gx, gy), desktop coordinates."""
        return math.floor((gx - m.x) * m.scale + 1e-9), math.floor((gy - m.y) * m.scale + 1e-9)

    def holds(self, m, nx, ny, px, py):
        """Does picture pixel (px, py) show part of m's own pixel (nx, ny)? (Its square overlaps the own pixel's.)"""
        x0, x1, y0, y1 = self.span(m, nx, ny)
        e = 1e-6
        return px + 1 > x0 + e and px < x1 - e and py + 1 > y0 + e and py < y1 - e

    def point(self, m, nx, ny):
        """Desktop coordinates of the middle of m's own pixel (nx, ny)."""
        return m.x + (nx + 0.5) / m.scale, m.y + (ny + 0.5) / m.scale


BLOCKS = [(0xE0, 0x40, 0x30), (0x20, 0xA0, 0x60), (0x33, 0x66, 0xCC), (0xF0, 0xC0, 0x20), (0x90, 0x30, 0xB0),
          (0x10, 0xB0, 0xB0), (0xB0, 0x70, 0x10), (0x70, 0x70, 0x70), (0xC0, 0xE0, 0x40), (0x50, 0x10, 0x30),
          (0x30, 0x50, 0x10), (0xA0, 0xA0, 0xF0), (0xF0, 0x80, 0xA0), (0x40, 0x20, 0x90), (0x80, 0xF0, 0xD0)]
WORDS = ["ALPHA", "BRAVO", "DELTA"]
SPOTS = [("middle", 0.5, 0.5), ("top left quarter", 0.25, 0.25), ("top right quarter", 0.75, 0.25),
         ("bottom left quarter", 0.25, 0.75), ("bottom right quarter", 0.75, 0.75)]


def block_color(i, k):
    return BLOCKS[(i * len(SPOTS) + k) % len(BLOCKS)]


def block_rect(m, k):
    """Block k of monitor m, in its own pixels: 12 % of its width, square, around its spot."""
    _, fx, fy = SPOTS[k]
    side = max(40, int(min(m.own) * 0.12))
    cx, cy = int(m.own[0] * fx), int(m.own[1] * fy)
    return cx - side // 2, cy - side // 2, side, side


def ruler_rect(m):
    """The Screen Ruler's white square (own pixels): in the third row, left of the middle."""
    side = max(80, int(min(m.own) * 0.15))
    return int(m.own[0] * 0.12), int(m.own[1] * 0.5) - side // 2, side, side


def word_rect(m):
    """Text Extractor's word on white (own pixels): under the middle block."""
    w, h = max(360, int(m.own[0] * 0.3)), max(110, int(m.own[1] * 0.1))
    return int(m.own[0] * 0.5) - w // 2, int(m.own[1] * 0.62), w, h


def paint(pic, path):
    """Writes the picture: coordinates everywhere, then blocks, the ruler's square and the words."""
    from PIL import Image, ImageChops, ImageDraw, ImageFont
    W, H = pic.W, pic.H
    red = Image.frombytes("L", (W, H), bytes(x & 255 for x in range(W)) * H)
    green = Image.frombytes("L", (W, H), b"".join(bytes([y & 255]) * W for y in range(H)))
    bx = Image.frombytes("L", (W, H), bytes(((x >> 8) & 3) << 2 for x in range(W)) * H)
    by = Image.frombytes("L", (W, H), b"".join(bytes([(y >> 8) & 3]) * W for y in range(H)))
    mon = Image.new("L", (W, H), 0)
    d = ImageDraw.Draw(mon)
    for i, m in enumerate(pic.mons):
        x0, y0, x1, y1 = pic.region(m)
        d.rectangle([x0, y0, x1, y1], fill=(i + 1) << 4)
    blue = ImageChops.add(ImageChops.add(bx, by), mon)
    img = Image.merge("RGB", (red, green, blue))
    d = ImageDraw.Draw(img)

    def own_box(m, x, y, w, h, fill):
        a = pic.span(m, x, y)
        b = pic.span(m, x + w - 1, y + h - 1)
        d.rectangle([math.ceil(a[0] - 0.5), math.ceil(a[2] - 0.5), math.ceil(b[1] - 0.5) - 1, math.ceil(b[3] - 0.5) - 1], fill=fill)
        return math.ceil(a[0] - 0.5), math.ceil(a[2] - 0.5), math.ceil(b[1] - 0.5) - 1, math.ceil(b[3] - 0.5) - 1

    font_path = find_font()
    for i, m in enumerate(pic.mons):
        for k in range(len(SPOTS)):
            own_box(m, *block_rect(m, k), block_color(i, k))
        x, y, w, h = ruler_rect(m)
        own_box(m, x - 8, y - 8, w + 16, h + 16, (0, 0, 0))
        own_box(m, x, y, w, h, (255, 255, 255))
        x, y, w, h = word_rect(m)
        box = own_box(m, x, y, w, h, (255, 255, 255))
        font, size = word_font(font_path, WORDS[i], box[2] - box[0] + 1, box[3] - box[1] + 1)
        d.text((box[0] + size // 3, box[1] + (box[3] - box[1] - size) // 2), WORDS[i], fill=(0, 0, 0), font=font)
    img.save(path)
    return img


def word_font(font_path, word, box_w, box_h):
    """The biggest font (up to 60 % of the box's height) whose word fits the box with a margin: a portrait
    monitor's box is narrow, and a cut-off letter read as another word (v1.3.6, a harness bug)."""
    from PIL import ImageFont
    size = int(box_h * 0.6)
    while size > 8:
        font = ImageFont.truetype(font_path, size) if font_path else ImageFont.load_default()
        if font.getlength(word) + size * 2 // 3 <= box_w:
            return font, size
        size -= 2
    return font, size


SHARP_GREY = (127, 127, 127)  # (no 0x80 flag) a lower-scale monitor's part of the shared screenshot in the sharp checks


def sharp_code(i, nx, ny):
    """Own pixel (nx, ny) of monitor i in its own screenshot: every pixel differs from its neighbours (a
    resample or a shift shows) and the 0x80 flag keeps it from reading as a shared-picture color."""
    return nx & 255, ny & 255, 0x80 | (i << 4) | (((nx >> 8) & 3) << 2) | ((ny >> 8) & 3)


def sharp_decode(rgb, near):
    """(monitor, own x, own y) of an own-screenshot color, the one nearest `near`, else None."""
    r, g, b = rgb
    if not b & 0x80:
        return None
    best = lambda low, want: min((low + 1024 * k for k in range(0, 5)), key=lambda v: abs(v - want))
    return (b >> 4) & 7, best(r | (((b >> 2) & 3) << 8), near[0]), best(g | ((b & 3) << 8), near[1])


def paint_own(i, m, path):
    """Monitor i's own screenshot, exactly its own pixel size, every pixel its sharp_code."""
    from PIL import Image, ImageChops
    W, H = m.own
    red = Image.frombytes("L", (W, H), bytes(x & 255 for x in range(W)) * H)
    green = Image.frombytes("L", (W, H), b"".join(bytes([y & 255]) * W for y in range(H)))
    bx = Image.frombytes("L", (W, H), bytes(((x >> 8) & 3) << 2 for x in range(W)) * H)
    by = Image.frombytes("L", (W, H), b"".join(bytes([(y >> 8) & 3]) * W for y in range(H)))
    blue = ImageChops.add(ImageChops.add(bx, by), Image.new("L", (W, H), 0x80 | (i << 4)))
    Image.merge("RGB", (red, green, blue)).save(path)


def grey_shared(pic, src, path, lower):
    """The shared picture with each lower-scale monitor's part flat grey: what a fallback to it shows."""
    from PIL import Image, ImageDraw
    img = Image.open(src).convert("RGB")
    d = ImageDraw.Draw(img)
    for m in lower:
        x0, y0, x1, y1 = pic.region(m)
        d.rectangle([x0, y0, x1, y1], fill=SHARP_GREY)
    img.save(path)


def find_font():
    for path in ("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
                 "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf"):
        if os.path.exists(path):
            return path
    out = subprocess.run(["fc-match", "-f", "%{file}", "DejaVu Sans:bold"], capture_output=True, text=True).stdout
    return out if out and os.path.exists(out) else None


def shared_edges(mons):
    """(a, b, direction, a's own pixel to start from, the desktop point there): every edge two monitors share."""
    out = []
    for ia, a in enumerate(mons):
        for ib, b in enumerate(mons):
            if ia == ib:
                continue
            # b right of a, rows in common
            if abs((a.x + a.lw) - b.x) < 1.0:
                lo, hi = max(a.y, b.y), min(a.y + a.lh, b.y + b.lh)
                if hi - lo > 4:
                    y = (lo + hi) / 2
                    out.append((ia, ib, "Right", (a.own[0] - 1, math.floor((y - a.y) * a.scale))))
            # b under a, columns in common
            if abs((a.y + a.lh) - b.y) < 1.0:
                lo, hi = max(a.x, b.x), min(a.x + a.lw, b.x + b.lw)
                if hi - lo > 4:
                    x = (lo + hi) / 2
                    out.append((ia, ib, "Down", (math.floor((x - a.x) * a.scale), a.own[1] - 1)))
    return out


def neighbour_beyond(mons, m, gx, gy, dx, dy):
    """A monitor past m's side from the point (gx, gy) on it, across a gap of up to 2 logical pixels: the arrow
    keys cross that sliver (KWin's whole-pixel places at 137.5%), so a pick pushed there moves on (v1.3.6)."""
    for reach in (0.5, 1.0, 1.5, 2.0):
        px, py = gx + dx * (0.5 / m.scale + reach), gy + dy * (0.5 / m.scale + reach)
        if any(k is not m and k.x <= px < k.x + k.lw and k.y <= py < k.y + k.lh for k in mons):
            return True
    return False


def cover_problems(rects, mons):
    """What the frozen windows (x, y, width, height, logical) leave live: one window per monitor, at its place,
    as big as it (a window a logical pixel short leaves its last screen pixel or two live, and a click there
    goes to the window beside it)."""
    out = []
    if len(rects) != len(mons):
        out.append(f"{len(rects)} frozen windows for {len(mons)} monitors (a monitor without one stays live)")
    for m in mons:
        mine = [r for r in rects if (r[0], r[1]) == (m.x, m.y)]
        if not mine:
            out.append(f"{m.name}: no frozen window at ({m.x}, {m.y})")
            continue
        w, h = mine[0][2], mine[0][3]
        short_w, short_h = m.lw - w, m.lh - h
        if kwin_limit(m, mine[0]):
            continue  # KWin's limit: its own named check, a warning
        if short_w >= 1 or short_h >= 1:
            out.append(f"{m.name}: its frozen window is {w}x{h} but it is {m.lw:.2f}x{m.lh:.2f} logical "
                       f"({m.own[0]}x{m.own[1]} at {m.scale * 100:g}%): {short_w * m.scale:.1f}x{short_h * m.scale:.1f} "
                       "screen pixels at its right and bottom stay live")
        elif w - m.lw >= 1.5 or h - m.lh >= 1.5:
            out.append(f"{m.name}: its frozen window is {w}x{h}, bigger than its {m.lw:.2f}x{m.lh:.2f}")
    return out


def kwin_limit(m, r):
    """A frozen window short of its monitor only at the right and bottom, by at most 2 screen pixels, at a whole
    logical size: KWin configures fullscreen windows in whole logical pixels (784 of 785.45 at 137.5%) and no
    app can be bigger than that, so those last screen pixels stay live. The live pixels (x, y), or None."""
    if (r[0], r[1]) != (m.x, m.y) or r[2] != int(r[2]) or r[3] != int(r[3]):
        return None
    live = (max(m.lw - r[2], 0) * m.scale, max(m.lh - r[3], 0) * m.scale)
    return live if 0 < max(live) <= 2 + 1e-6 else None


def kwin_limits(rects, mons):
    """The KWin limit text for each monitor its window leaves a little of (see kwin_limit)."""
    out = []
    for m in mons:
        for r in rects:
            live = kwin_limit(m, r)
            if live:
                out.append(f"the last {live[0]:.2f} screen px at the right and {live[1]:.2f} at the bottom of {m.name} "
                           f"({m.own[0]}x{m.own[1]}) at {m.scale * 100:g}% stay live (window {r[2]}x{r[3]} of "
                           f"{m.lw:.2f}x{m.lh:.2f} logical)")
    return out


def layout_differs(asked, got):
    """What the desktop laid out differently from what was asked (empty: the same). Positions exact,
    logical sizes to 1 (KWin rounds them up), scales to 0.001."""
    if len(got) != len(asked):
        return [f"asked for {len(asked)} monitors, the desktop has {len(got)}"]
    out = []
    for a, g in zip(asked, got):
        if (a.x, a.y) != (g["x"], g["y"]):
            out.append(f"{a.name}: at ({g['x']}, {g['y']}), asked ({a.x}, {a.y})")
        if abs(a.lw - g["w"]) >= 1 or abs(a.lh - g["h"]) >= 1:
            out.append(f"{a.name}: {g['w']}x{g['h']} logical, asked {a.lw:.2f}x{a.lh:.2f}")
        if abs(a.scale - g["scale"]) > 0.001:
            out.append(f"{a.name}: scale {g['scale']:.4f}, asked {a.scale:.4f}")
        if g.get("main") is not None and bool(g["main"]) != bool(a.main):
            out.append(f"{a.name}: {'the main monitor' if g['main'] else 'not the main monitor'}, asked {'main' if a.main else 'not main'}")
        elif g.get("main") is None:
            out.append(f"{a.name}: the desktop didn't say whether it is the main monitor")
    return out


# ---------------------------------------------------------------- the desktops
def desktops(e):
    """The KWin and GNOME Shell sessions of e2e_test.py, with several monitors."""

    class MultiKDE(e.KDE):
        def __init__(self, mons):
            self.mons = mons
            super().__init__()
            for i, m in enumerate(mons):
                m.name = f"Virtual-{i}"
            args = []
            for m in mons:
                args += [f"output.{m.name}.rotation.{'left' if m.rot else 'none'}", f"output.{m.name}.scale.{m.scale:.6f}",
                         f"output.{m.name}.position.{m.x},{m.y}"]
            main = next(m for m in mons if m.main)
            args.append(f"output.{main.name}.priority.1")
            env = dict(os.environ, QT_QPA_PLATFORM="wayland")
            self.doctor = subprocess.run(["kscreen-doctor", *args], capture_output=True, text=True, env=env, timeout=30)

        def outputs_args(self):
            return ["--width", str(self.mons[0].w), "--height", str(self.mons[0].h), "--output-count", str(len(self.mons))]

        def draw(self):
            pass  # the picture comes once the layout is read back

        def layout(self):
            got = self.script("OUT(JSON.stringify(workspace.screens.map(s => ({name: s.name, x: s.geometry.x, y: s.geometry.y,"
                              " w: s.geometry.width, h: s.geometry.height, scale: s.devicePixelRatio}))));")
            try:
                screens = {s["name"]: s for s in json.loads(got)}
            except ValueError:
                return None, f"KWin's screens didn't come back ({got!r}), kscreen-doctor said {self.doctor.stderr.strip()[-300:]!r}"
            # the main monitor: kscreen-doctor's priority 1 (CodeRabbit, PR #100: it wasn't compared)
            doctor = subprocess.run(["kscreen-doctor", "-j"], capture_output=True, text=True, timeout=30,
                                    env=dict(os.environ, QT_QPA_PLATFORM="wayland"))
            try:
                first = {o["name"]: o.get("priority") == 1 for o in json.loads(doctor.stdout)["outputs"]}
            except (ValueError, KeyError, TypeError):
                return None, f"kscreen-doctor -j didn't say which monitor is the main one: {doctor.stdout[-200:]!r} {doctor.stderr[-200:]!r}"
            for s in screens.values():
                s["main"] = first.get(s["name"])
            return [screens.get(m.name, {"x": None, "y": None, "w": 0, "h": 0, "scale": 0, "main": None}) for m in self.mons], ""

    class MultiGnome(e.GnomeShell):
        def __init__(self, mons):
            self.mons = mons
            e.run("gsettings", "set", "org.gnome.mutter", "experimental-features", "['scale-monitor-framebuffer']")
            e.run("gsettings", "set", "org.gnome.desktop.interface", "enable-hot-corners", "false")
            e.run("gsettings", "set", "org.gnome.mutter", "edge-tiling", "false")
            super().__init__()
            self.applied = self.apply()

        def outputs_args(self):
            args = []
            for m in self.mons:
                args += ["--virtual-monitor", f"{m.w}x{m.h}"]
            return args

        def draw(self):
            pass

        def state(self):
            from gi.repository import Gio
            bus = Gio.bus_get_sync(Gio.BusType.SESSION)
            return bus.call_sync("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig", "org.gnome.Mutter.DisplayConfig",
                                 "GetCurrentState", None, None, Gio.DBusCallFlags.NONE, 5000, None).unpack(), bus

        def apply(self):
            from gi.repository import Gio, GLib
            (serial, monitors, _, _), bus = self.state()
            modes = {}
            for (conn, *_), mlist, _props in monitors:
                for mode in mlist:
                    if "is-current" in mode[6]:
                        modes[conn] = mode
            conns = sorted(modes, key=lambda c: int(c.split("-")[-1]))
            if len(conns) != len(self.mons):
                return f"GNOME made {len(conns)} monitors ({conns}), asked {len(self.mons)}"
            logical = []
            for conn, m in zip(conns, self.mons):
                m.name = conn
                mode = modes[conn]
                scale = min(mode[5], key=lambda s: abs(s - m.scale))
                if abs(scale - m.scale) > 0.001:
                    return f"{conn} {mode[0]} has no {m.scale * 100:.2f}% (its scales: {[round(s * 100, 2) for s in mode[5]]})"
                m.scale = scale  # GNOME's own float
                logical.append((m.x, m.y, scale, 1 if m.rot else 0, m.main, [(conn, mode[0], {})]))
            try:
                bus.call_sync("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig", "org.gnome.Mutter.DisplayConfig",
                              "ApplyMonitorsConfig", GLib.Variant("(uua(iiduba(ssa{sv}))a{sv})", (serial, 1, logical, {})),
                              None, Gio.DBusCallFlags.NONE, 5000, None)
            except GLib.Error as err:
                return f"GNOME refused the layout: {err.message}"
            return ""

        def layout(self):
            if self.applied:
                return None, self.applied
            (_, monitors, logical, _), _ = self.state()
            sizes = {}
            for (conn, *_), mlist, _props in monitors:
                for mode in mlist:
                    if "is-current" in mode[6]:
                        sizes[conn] = (mode[1], mode[2])
            by_conn = {}
            for x, y, scale, transform, _primary, mons, _props in logical:
                for conn, *_ in mons:
                    w, h = sizes[conn]
                    if transform % 2:
                        w, h = h, w
                    by_conn[conn] = {"x": x, "y": y, "w": round(w / scale), "h": round(h / scale), "scale": scale,
                                     "main": bool(_primary)}
            return [by_conn.get(m.name, {"x": None, "y": None, "w": 0, "h": 0, "scale": 0, "main": None}) for m in self.mons], ""

    return MultiKDE, MultiGnome


# ---------------------------------------------------------------- the checks on one layout
results = []  # (layout, check, ok, detail). ok: True, False, None (a skip) or "warn" (passed with a warning)


def record(layout, check, ok, detail=""):
    results.append((layout, check, ok, detail))
    mark = {True: "PASS", False: "FAIL", None: "SKIP", "warn": "WARN"}[ok]
    print(f"[{mark}] {layout}: {check}" + (f"\n         {detail}" if detail and ok is not True else f" ({detail})" if detail else ""), flush=True)


def run_layout(e, session_class, desktop, case, title, mons):
    from PIL import Image
    name = f"{desktop}, case {case}: {title}"
    print(f"\n=== {name}", flush=True)
    try:
        wl = session_class(mons)
    except SystemExit as err:
        record(name, "the desktop starts with these monitors", False, f"it didn't start: {err}")
        return
    except Exception as err:
        record(name, "the desktop starts with these monitors", False, f"it didn't start: {type(err).__name__}: {err}")
        return
    e.wl = wl
    app = None
    failed_before = sum(1 for r in results if r[2] is False)
    try:
        # until the desktop says it has the asked layout (it applies it a moment after it's told), up to 20 s
        asked = " + ".join(m.describe() for m in mons)
        state = {}

        def settled():
            state["got"], state["why"] = wl.layout()
            return state["got"] is not None and not layout_differs(mons, state["got"])
        e.wait_for(settled, 20)
        got, why = state["got"], state["why"]
        if got is None:
            record(name, "the desktop lays out the monitors as asked", False, f"{why}. Asked: {asked}")
            return
        differs = layout_differs(mons, got)
        told = " + ".join(f"{m.name} at ({g['x']}, {g['y']}) {g['w']}x{g['h']} logical, scale {g['scale']:.4f}" for m, g in zip(mons, got))
        record(name, "the desktop lays out the monitors as asked", not differs,
               (". ".join(differs) + f". The desktop has: {told}") if differs else told)
        if differs:
            return
        for m, g in zip(mons, got):
            # GNOME's logical sizes are whole: its scale is exactly own pixels over them (its float is a hair off)
            if isinstance(wl, e.GnomeShell) and g["w"]:
                m.scale = m.own[0] / g["w"]
        pic = Picture(mons)
        paint(pic, wl.shot)
        checks(e, wl, name, pic)
    finally:
        if sum(1 for r in results if r[2] is False) > failed_before:
            keep(wl, name)
        try:
            wl.close()
        except Exception:
            pass
        time.sleep(1)


def keep(wl, name):
    """A failed layout's picture and logs, for the run's artifacts."""
    import shutil
    folder = os.path.join(ARTIFACTS, "".join(c if c.isalnum() else "-" for c in name)[:90])
    os.makedirs(folder, exist_ok=True)
    for path in (getattr(wl, "shot", ""), getattr(wl, "log_path", "")):
        if path and os.path.exists(path):
            shutil.copy(path, folder)
    for app_log in getattr(wl, "app_logs", []):
        if os.path.exists(app_log):
            shutil.copy(app_log, os.path.join(folder, "app-" + os.path.basename(os.path.dirname(app_log)) + ".log"))


def checks(e, wl, name, pic):
    mons = pic.mons
    app = e.App({"text_enabled": True})  # Text Extractor is off until turned on
    wl.app_logs = [os.path.join(app.home, "app.log")]
    if not app.win:
        record(name, "Archtoys starts", False, "its window never showed: " + app.output()[-400:])
        return
    gnome = isinstance(wl, e.GnomeShell)

    # Every step waits for the app to say it's done (its log), never for a time: a frozen screen
    # ready, the pointer seen there, a pick's outcome (v1.3.6, CI has no luck in it)
    frozen = {"since": None}  # where the log was when the frozen screen that's up now opened

    def log_mark():
        return len(app.output())

    def log_wait(since, test, timeout):
        """The first line of the app's log after `since` that test() accepts, waiting up to `timeout` s."""
        return e.wait_for(lambda: next((line for line in app.output()[since:].splitlines() if test(line)), None), timeout)

    def close_frozen():
        e.xdo("key", "Escape")
        e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 6)
        frozen["since"] = None

    def frozen_up(open_it, what):
        """Opens a frozen screen and waits until it's laid out (its "ready after" line): (windows, why not)."""
        since = log_mark()
        wins = open_it()
        if not wins:
            return None, f"the {what} didn't open ({getattr(app, 'why_not', 'no reason given')}): " + app.output()[-300:]
        if not log_wait(since, lambda line: line.startswith("freeze picker: ready after"), 10):
            close_frozen()
            return None, f"the {what}'s windows showed, but it never said it was ready (no 'ready after' line in 10 s)"
        frozen["since"] = since
        return wins, ""

    def seen_at(mark, m, pos):
        """Waits until the app saw the pointer at pos (desktop) in m's frozen window, after `mark`."""
        lx, ly = pos[0] - m.x, pos[1] - m.y

        def there(line):
            got = POINTER_LINE.search(line)
            return bool(got) and got.group(3) == "true" and abs(float(got.group(1)) - lx) < 0.5 and abs(float(got.group(2)) - ly) < 0.5
        if not log_wait(mark, there, 5):
            print(f"  (Archtoys never said it saw the pointer at ({lx:.2f}, {ly:.2f}) in {m.name}'s window within 5 s: "
                  "the check below uses wherever it last saw it)", flush=True)

    def pointer(gx, gy, m=None, sync=True):
        """The pointer to (gx, gy), kept on monitor m, and where it really is (both desktops put a fake pointer
        on whole logical pixels). With a frozen screen up (and sync), once the app saw it there."""
        synced = sync and frozen["since"] is not None and m
        if gnome and m:
            # GNOME: a hop to a place away from here and from the target, then the step, each seen
            # before the next: Slint tells a move once a frame, so hops back to where the frozen screen
            # first saw the mouse within one frame told nothing (v1.3.6)
            x, y = whole_point(gx, gy, m)
            here = tuple(wl.eval("global.get_pointer().slice(0, 2)") or ())
            away = next(p for p in ((int(m.x + m.lw / 2), int(m.y + m.lh / 2)), (int(m.x + m.lw / 4), int(m.y + m.lh / 4)),
                                    (int(m.x + m.lw * 3 / 4), int(m.y + m.lh * 3 / 4)))
                        if p != here and abs(p[0] - x) + abs(p[1] - y) > 4)
            for hop in (away, (x + step_side(m, x), y)):
                mark = log_mark()
                wl.send(f"move {hop[0]} {hop[1]}")
                if synced:
                    seen_at(mark, m, hop)
        mark = log_mark()
        pos = move_pointer(gx, gy, m)
        if synced:
            seen_at(mark, m, pos)
        return pos

    def move_pointer(gx, gy, m):
        x, y = whole_point(gx, gy, m)
        if gnome:
            got = None
            # a real move, as a hand makes: Archtoys on GNOME picks nothing until the mouse moves (the
            # place GNOME gives when the frozen screen opens is off, v1.3.6). A step inside m, then there
            # the hops away and the step came first (pointer()): GNOME didn't move a pointer along the
            # top edge from one top corner to the other, and a move needs a place to come from (v1.3.6)
            if not m:
                wl.send(f"move {x + 1} {y}")
            for _ in range(4):  # relative moves with GNOME's acceleration can stop short or overshoot
                wl.send(f"move {x} {y}")
                got = wl.eval("global.get_pointer().slice(0, 2)")
                if got and tuple(got) == (x, y):
                    break
            if not got or tuple(got) != (x, y):
                print(f"  (the pointer was asked to ({x}, {y}) and GNOME put it at {got}: the check below is at where it is)", flush=True)
            return tuple(got) if got else (x, y)
        # a step on the way first (a move to where it already is isn't seen), from inside the same monitor:
        # a step over the edge would enter the neighbour's window last
        side = step_side(m, x)
        wl.send(f"move {x + side} {y}")
        wl.send(f"move {x} {y}")
        # where KWin really put it (v1.3.6: a pick one pixel right of a corner was the pointer or the app?)
        got = wl.script("const p = workspace.cursorPos; OUT(p.x + ',' + p.y);")
        try:
            real = tuple(float(v) for v in got.split(","))
        except ValueError:
            print(f"  (KWin didn't say where the pointer is: {got!r}, the check below is at where it was asked to)", flush=True)
            return x, y
        if real != (x, y):
            print(f"  (the pointer was asked to ({x}, {y}) and KWin put it at {real}: the check below is at where it is)", flush=True)
        return real

    def aim(m, nx, ny):
        """A frozen screen is up: the pick onto m's own pixel (nx, ny), the pointer there, then (the
        pointer is on whole logical pixels) the arrow keys the rest of the way. Returns (pointer, own pixel there, keys)."""
        g = pointer(*pic.point(m, nx, ny), m)
        own = pic.own_at(m, *g)
        keys = ["Right" if nx > own[0] else "Left"] * abs(nx - own[0]) + ["Down" if ny > own[1] else "Up"] * abs(ny - own[1])
        for k in keys:
            e.xdo("key", k)
            time.sleep(0.05)
        return g, own, keys

    def pick_up():
        return frozen_up(app.start_pick, "picker")

    def outcome():
        """This pick's outcome line: "picked #RRGGBB" or "cancelled". Never ended in 10 s: closed with Esc
        and that outcome, so it can't end during the next check. None when even Esc got none."""
        since = frozen["since"] if frozen["since"] is not None else log_mark()
        line = log_wait(since, PICK_LINE.match, 10)
        if not line:
            # closed so it can't end during the next check, but this check failed: the cleanup's
            # "cancelled" isn't its outcome (CodeRabbit, PR #100)
            e.xdo("key", "Escape")
            log_wait(since, PICK_LINE.match, 5)
        e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 6)
        frozen["since"] = None
        return PICK_LINE.match(line) if line else None

    def picked(_before=None):
        """The color this pick picked (from the app's log), None when nothing was."""
        got = outcome()
        hexa = got.group(2) if got else None
        return tuple(int(hexa[k:k + 2], 16) for k in (0, 2, 4)) if hexa else None

    def here(m):
        return f"{m.describe()}"

    def where(m, g, own):
        off = not (m.x <= g[0] < m.x + m.lw and m.y <= g[1] < m.y + m.lh)
        return (f"pointer ({g[0]:.2f}, {g[1]:.2f}) on the desktop, own pixel {own} of {m.name}"
                + (f" (OFF {m.name}: the pointer never got there, a test problem)" if off else ""))

    def seen(color, near):
        if not color:
            return "nothing was picked"
        d = pic.decode(color, near)
        if not d:
            return f"color {e.hexcolor(color)} (not a coordinate color: a block, the ruler's square or a word?)"
        i, px, py = d
        return f"color {e.hexcolor(color)} = picture pixel ({px}, {py}) of {mons[i].name}"

    # ---------------- everyday: the frozen screen on every monitor
    wins, why = pick_up()
    if not wins:
        record(name, "the Color Picker's frozen screen opens", False, why)
        return
    rects = [r for r in (wl.geometry(w) for w in wins) if r]
    problems = cover_problems(rects, mons)
    record(name, "the Color Picker's frozen screen covers every monitor", not problems,
           (". ".join(problems) + ". " if problems else "") + f"frozen windows (x, y, width, height) {sorted(rects)}")
    limits = kwin_limits(rects, mons)
    if limits:
        text = ". ".join(limits)
        print(f"::warning title=KWin limit, {name}::fullscreen windows are whole logical pixels, {text}", flush=True)
        record(name, "KWin limit: fullscreen windows are whole logical pixels", "warn",
               text + ". At most 2 screen px at the right and bottom, so it passes with this warning. The picks there "
               "use the window's last whole pixel and the arrow keys")
    for m in mons:
        mine = [r for r in rects if (r[0], r[1]) == (m.x, m.y)]
        m.win = mine[0] if mine else None
    e.xdo("key", "Escape")
    e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)

    for i, m in enumerate(mons):
        # ---------------- everyday: picks in the middle and around
        for k, (spot, _, _) in enumerate(SPOTS):
            x, y, w, h = block_rect(m, k)
            before = e.last_color(app)
            wins, why = pick_up()
            if not wins:
                record(name, f"{m.name}: a click on the {spot} block picks its color", False, why)
                continue
            g = pointer(*pic.point(m, x + w // 2, y + h // 2), m)
            e.xdo("click", 1)
            got = picked(before)
            wanted = block_color(i, k)
            own = pic.own_at(m, *g)
            ok = got == wanted
            record(name, f"{m.name}: a click on the {spot} block picks its color", ok,
                   f"{here(m)}: {where(m, g, own)}, want {e.hexcolor(wanted)}, got "
                   + (e.hexcolor(got) if got else "nothing") + ("" if ok else f" ({seen(got, (0, 0)) if got else 'the pick never finished'})"))

        # ---------------- everyday: Esc
        wins, why = pick_up()
        if wins:
            pointer(*pic.point(m, m.own[0] // 2, m.own[1] // 2), m)
            e.xdo("key", "Escape")
            got = outcome()
            closed = not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$")
            ok = closed and bool(got) and got.group(1) == "cancelled"
            record(name, f"{m.name}: Esc closes the picker without picking", ok,
                   f"picker closed {closed}, its outcome: {got.group(1) if got else 'none'}")
        else:
            record(name, f"{m.name}: Esc closes the picker without picking", False, why)

        # ---------------- edges: the 4 corners
        corners = [("top left", 0, 0), ("top right", m.own[0] - 1, 0), ("bottom left", 0, m.own[1] - 1),
                   ("bottom right", m.own[0] - 1, m.own[1] - 1)]
        for label, nx, ny in corners:
            edge_pick(e, app, name, pic, i, m, label, nx, ny, aim, pick_up, picked, seen, where)

    # ---------------- edges: every edge two monitors share, there and back
    for ia, ib, key, (nx, ny) in shared_edges(mons):
        a, b = mons[ia], mons[ib]
        back = {"Right": "Left", "Down": "Up"}[key]
        label = f"{a.name} to {b.name} ({key}) and back"
        # where the pick starts
        before = e.last_color(app)
        wins, why = pick_up()
        if not wins:
            record(name, f"arrow keys: {label}", False, why)
            continue
        g, own, _ = aim(a, nx, ny)
        e.xdo("key", "Return")
        first = picked(before)
        own = (nx, ny)
        # one step over, Return: the first own pixel of b in that row or column
        before = e.last_color(app)
        pick_up()
        aim(a, nx, ny)
        e.xdo("key", key)
        time.sleep(0.2)
        e.xdo("key", "Return")
        over = picked(before)
        # over and back, Return: the same pixel as the first pick
        before = e.last_color(app)
        pick_up()
        aim(a, nx, ny)
        e.xdo("key", key)
        time.sleep(0.2)
        e.xdo("key", back)
        time.sleep(0.2)
        e.xdo("key", "Return")
        again = picked(before)
        near = ((g[0] - pic.bx) * pic.sx, (g[1] - pic.by) * pic.sy)
        d_over = pic.decode(over, near) if over else None
        ok_over = bool(d_over) and d_over[0] == ib
        if ok_over:
            # b's first own pixel on that side, in a row (or column) that shares the start's
            _, px, py = d_over
            a_span = pic.span(a, *own)
            if key == "Right":
                col_ok = any(pic.holds(b, 0, ny2, px, py) for ny2 in range(b.own[1]))
                line_ok = py + 1 > a_span[2] - 1 and py < a_span[3] + 1
            else:
                col_ok = any(pic.holds(b, nx2, 0, px, py) for nx2 in range(b.own[0]))
                line_ok = px + 1 > a_span[0] - 1 and px < a_span[1] + 1
            ok_over = col_ok and line_ok
        record(name, f"arrow keys: one {key} from {a.name}'s last pixel lands on {b.name}'s first, same line", ok_over,
               f"{here(a)} to {here(b)}: start {where(a, g, own)} ({seen(first, near)}), after {key}: {seen(over, near)}"
               + ("" if ok_over else ". Want a picture pixel of " + b.name + "'s first own "
                  + ("column" if key == "Right" else "row") + " in the start's " + ("row" if key == "Right" else "column")))
        ok_back = bool(first) and again == first
        record(name, f"arrow keys: {label} comes back to the same pixel", ok_back,
               f"start {seen(first, near)}, after {key} then {back}: {seen(again, near)}"
               + ("" if ok_back else ". A different pixel means the way back lost a row or column (rounding across scales)"))

        # Shift+Arrow: 10 screen pixels in all, from 5 before the edge
        sx5 = (nx - 5, ny) if key == "Right" else (nx, ny - 5)
        before = e.last_color(app)
        wins, why = pick_up()
        if not wins:
            record(name, f"Shift+{key}: 10 screen pixels across {a.name} to {b.name}", False, why)
            continue
        g5, _, _ = aim(a, *sx5)
        e.xdo("key", f"shift+{key}")
        time.sleep(0.2)
        e.xdo("key", "Return")
        moved = picked(before)
        own5 = sx5
        left_on_a = (a.own[0] - 1 - own5[0]) if key == "Right" else (a.own[1] - 1 - own5[1])
        land = 10 - left_on_a - 1  # b's own pixel index along the move
        near5 = ((g5[0] - pic.bx) * pic.sx, (g5[1] - pic.by) * pic.sy)
        d = pic.decode(moved, near5) if moved else None
        ok = False
        if d and d[0] == ib:
            _, px, py = d
            if key == "Right":
                ok = any(pic.holds(b, land, ny2, px, py) for ny2 in range(b.own[1]))
            else:
                ok = any(pic.holds(b, nx2, land, px, py) for nx2 in range(b.own[0]))
        record(name, f"Shift+{key}: 10 screen pixels across {a.name} to {b.name}", ok,
               f"start {where(a, g5, own5)} ({left_on_a} own pixels before the edge), want {b.name}'s own "
               + ("column" if key == "Right" else "row") + f" {land}, got {seen(moved, near5)}")

    # ---------------- GNOME: a picker opened under a still mouse picks nothing until it moves (v1.3.6)
    if gnome:
        m = mons[0]
        g = pointer(*pic.point(m, m.own[0] // 3, m.own[1] // 3), m, sync=False)  # the mouse put there before it opens
        check = f"{m.name}: a picker opened under a still mouse picks nothing until the mouse moves"
        wins, why = pick_up()
        if not wins:
            record(name, check, False, why)
        else:
            # Return then Esc, in that order on the same keyboard: the first outcome must be Esc's
            e.xdo("key", "Return")
            e.xdo("key", "Escape")
            got = outcome()
            record(name, check, bool(got) and got.group(1) == "cancelled",
                   f"{here(m)}: the mouse still at {where(m, g, pic.own_at(m, *g))}, Return then Esc gave "
                   f"{got.group(1) if got else 'no outcome'!r}. GNOME gives a place for a still mouse that is off "
                   "(the frozen window first opens lower), so a pick there is a wrong pixel")
            if e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"):
                record(name, f"{m.name}: the picker closes with Esc", False, "its frozen windows were still up 6 s after Esc")

    # ---------------- everyday: Screen Ruler and Text Extractor on each monitor
    ruler_history = os.path.join(app.home, ".local", "share", "archtoys", "ruler-history.json")
    for i, m in enumerate(mons):
        x, y, w, h = ruler_rect(m)
        e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)
        wins, why = frozen_up(lambda: app.start_toy("ctrl+super+m", "--measure"), "ruler")
        if not wins:
            record(name, f"{m.name}: Screen Ruler measures a square in its own pixels", False, why)
        else:
            mine = window_on(wins, [wl.geometry(w) for w in wins], m)
            e.xdo("windowfocus", "--sync", mine)
            g = pointer(*pic.point(m, x + w // 2, y + h // 2), m)
            count = len(read_json(ruler_history, []))
            e.xdo("click", 1)
            want_w, want_h = size_range(pic, m, x, w, "x"), size_range(pic, m, y, h, "y")
            # the copy is saved to the ruler's history right after: a new entry, then the clipboard is this one's
            # no new entry: the clipboard may still hold the last monitor's copy (CodeRabbit, PR #100)
            copied = e.wait_for(lambda: len(read_json(ruler_history, [])) > count, 4)
            text = e.clipboard().strip()
            nums = [int(n) for n in text.replace("×", " ").replace("px", " ").split() if n.isdigit()]
            ok = bool(copied) and len(nums) == 2 and nums[0] in want_w and nums[1] in want_h
            record(name, f"{m.name}: Screen Ruler measures a square in its own pixels", ok,
                   f"{here(m)}: a {w} x {h} own-pixel square, click at {where(m, g, pic.own_at(m, *g))}, want "
                   f"{'/'.join(map(str, sorted(want_w)))} x {'/'.join(map(str, sorted(want_h)))} px, clipboard {text!r}"
                   + ("" if copied else ". The click copied nothing new (no new ruler history entry in 4 s)"))
            # closed before the next toy (GNOME gives Esc only to the focused window): one left open takes the next drag
            e.xdo("windowfocus", "--sync", mine)
            e.xdo("key", "Escape")
            if not e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 6):
                record(name, f"{m.name}: Screen Ruler closes with Esc", False,
                       "its frozen windows were still up 6 s after Esc: " + app.output()[-200:])

    if not shutil_which("tesseract"):
        record(name, "Text Extractor reads a word on each monitor", False, "tesseract isn't installed in this job")
    else:
        for i, m in enumerate(mons):
            x, y, w, h = word_rect(m)
            e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)
            wins, why = frozen_up(lambda: app.start_toy("ctrl+super+t", "--extract"), "capture")
            if not wins:
                record(name, f"{m.name}: Text Extractor reads its word", False, why)
                continue
            # no pointer lines to wait for: a text capture's drag is Slint's own (CodeRabbit, PR #100).
            # The moves and the button go in order, and the word read is the check
            a = pointer(*pic.point(m, x + 4, y + 4), m, sync=False)
            e.xdo("mousedown", 1)
            pointer(*pic.point(m, x + w // 2, y + h // 2), m, sync=False)
            b = pointer(*pic.point(m, x + w - 4, y + h - 4), m, sync=False)
            e.xdo("mouseup", 1)
            e.xdo("windowfocus", "--sync", window_on(wins, [wl.geometry(w) for w in wins], m))
            e.xdo("key", "Return")
            got = e.wait_for(lambda: WORDS[i].lower() in e.clipboard().lower(), 15)
            still = ""
            if not got:  # still open: closed, so it doesn't take the next monitor's drag
                still = "its frozen windows were still up after Return, " if e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$") else "it closed, "
                e.xdo("key", "Escape")
                e.wait_for(lambda: not e.xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 6)
            record(name, f"{m.name}: Text Extractor reads its word", bool(got),
                   f"{here(m)}: dragged ({a[0]:.1f}, {a[1]:.1f}) to ({b[0]:.1f}, {b[1]:.1f}), want {WORDS[i]!r}, clipboard {e.clipboard()!r}"
                   + ("" if got else f", {still}app said: {app.output()[-300:]!r}"))
    app.quit()

    # ---------------- sharp, not blurry: a monitor below the top scale shows its own screenshot (KDE only,
    # capture_screens). Its part of the shared one is flat grey here, so a fallback to it shows as grey.
    lower = [m for m in mons if m.scale < pic.top - 1e-6]
    if gnome or not lower:
        return
    folder = os.path.dirname(wl.shot)
    shared = os.path.join(folder, "sharp-shared.png")
    grey_shared(pic, wl.shot, shared, lower)
    owns = []
    for m in lower:
        path = os.path.join(folder, f"sharp-{m.name}.png")
        paint_own(mons.index(m), m, path)
        owns.append(f"{m.name}={path}")

    def sharp_pick(app, m, nx, ny, arrows=()):
        """Picks m's own pixel (nx, ny) (then the arrow keys): the color, the pointer and the own pixel there."""
        wins, why = pick_up()
        if not wins:
            return None, None, None, why
        g, own, keys = aim(m, nx, ny)
        for k in arrows:
            e.xdo("key", k)
        e.xdo("key", "Return")
        return picked(), g, own, ""

    def source(color, i, near):
        if not color:
            return "nothing was picked"
        if tuple(color) == SHARP_GREY:
            return f"{e.hexcolor(color)}, the shared screenshot's grey: it fell back to the shared (blurry) one"
        d = sharp_decode(color, near)
        if d and d[0] < len(mons):  # a solid block's color can carry the flag bit too
            return f"{e.hexcolor(color)} = own pixel ({d[1]}, {d[2]}) of {mons[d[0]].name}'s own screenshot"
        return f"{e.hexcolor(color)} = {seen(color, near)} (the shared screenshot)"

    # the control: without own screenshots the same pick must be the grey (proves the check can fail)
    m = lower[0]
    i = mons.index(m)
    app = e.App({"text_enabled": True}, extra_env={"ARCHTOYS_TEST_SCREENSHOT": shared})
    wl.app_logs.append(os.path.join(app.home, "app.log"))
    cx, cy = m.own[0] // 2, m.own[1] // 2
    got, g, own, why = sharp_pick(app, m, cx, cy)
    record(name, f"sharp check control: without own screenshots {m.name} shows the shared grey", got is not None and tuple(got) == SHARP_GREY,
           why or f"{m.describe()}: own pixel ({cx}, {cy}), want {e.hexcolor(SHARP_GREY)}, got {source(got, i, (cx, cy))}. "
           "Not grey means the sharp check can't tell the two apart")
    app.quit()

    app = e.App({"text_enabled": True}, extra_env={"ARCHTOYS_TEST_SCREENSHOT": shared, "ARCHTOYS_TEST_SCREENS": ",".join(owns)})
    wl.app_logs.append(os.path.join(app.home, "app.log"))
    for m in lower:
        i = mons.index(m)
        W, H = m.own
        for label, nx, ny, arrows in (("middle", W // 2, H // 2, ()), ("top left corner", 0, 0, ()),
                                      ("top right corner", W - 1, 0, ()), ("bottom left corner", 0, H - 1, ()),
                                      ("bottom right corner", W - 1, H - 1, ()),
                                      ("middle, then 3 Right and 2 Down", W // 2, H // 2, ("Right",) * 3 + ("Down",) * 2)):
            got, g, own, why = sharp_pick(app, m, nx, ny, arrows)
            wx, wy = (nx + 3, ny + 2) if arrows else (nx, ny)
            ok = got is not None and tuple(got) == sharp_code(i, wx, wy)
            record(name, f"{m.name}: sharp, the {label} pick is its own screenshot's pixel", ok,
                   why or f"{m.describe()}: {where(m, g, own)}, want own pixel ({wx}, {wy}) of its own screenshot = "
                   f"{e.hexcolor(sharp_code(i, wx, wy))}, got {source(got, i, (wx, wy))}")
    for m in mons:
        if m in lower:
            continue
        cx, cy = 3, m.own[1] // 2  # near the left edge: the middle has a solid block, not coordinates
        got, g, own, why = sharp_pick(app, m, cx, cy)
        near = ((g[0] - pic.bx) * pic.sx, (g[1] - pic.by) * pic.sy) if g else (0, 0)
        d = pic.decode(got, near) if got else None
        ok = bool(d) and d[0] == mons.index(m) and pic.holds(m, cx, cy, d[1], d[2])
        record(name, f"{m.name}: at the top scale the pick still reads the shared screenshot", ok,
               why or f"{m.describe()}: {where(m, g, own)}, want the shared picture's pixel of own ({cx}, {cy}), got {source(got, 0, (cx, cy))}")
    app.quit()


def edge_pick(e, app, name, pic, i, m, label, nx, ny, aim, pick_up, picked, seen, where):
    """A pick at m's own corner pixel (nx, ny): the pointer there (GNOME: the nearest whole logical pixel on m,
    then the arrow keys)."""
    before = e.last_color(app)
    wins, why = pick_up()
    check = f"{m.name}: the {label} corner picks that corner's pixel"
    if not wins:
        record(name, check, False, why)
        return
    g, own, keys = aim(m, nx, ny)
    # then 3 more toward each outer side the corner touches (no monitor there): the pick must stay put
    gx, gy = pic.point(m, nx, ny)
    outward = []
    for key, dx, dy in (("Left", -1, 0), ("Right", 1, 0), ("Up", 0, -1), ("Down", 0, 1)):
        at_side = (dx < 0 and nx == 0) or (dx > 0 and nx == m.own[0] - 1) or (dy < 0 and ny == 0) or (dy > 0 and ny == m.own[1] - 1)
        if at_side and not neighbour_beyond(pic.mons, m, gx, gy, dx, dy):
            outward += [key] * 3
    for k in outward:
        e.xdo("key", k)
        time.sleep(0.05)
    keys = keys + outward
    e.xdo("key", "Return")
    got = picked(before)
    near = ((g[0] - pic.bx) * pic.sx, (g[1] - pic.by) * pic.sy)
    d = pic.decode(got, near) if got else None
    ok = bool(d) and d[0] == i and pic.holds(m, nx, ny, d[1], d[2])
    x0, x1, y0, y1 = pic.span(m, nx, ny)
    record(name, check, ok,
           f"{m.describe()}: {where(m, g, own)}" + (f" then {len(keys)} arrow keys" if keys else "")
           + f", want own pixel ({nx}, {ny}) = picture x {x0:.2f} to {x1:.2f}, y {y0:.2f} to {y1:.2f}, got {seen(got, near)}")


def size_range(pic, m, start, length, axis):
    """What the ruler may say for `length` own pixels from `start`: the picture pixels painted there, in own pixels, rounded either way."""
    if axis == "x":
        a, b = pic.span(m, start, 0)[0], pic.span(m, start + length - 1, 0)[1]
        step = pic.sx / m.scale
    else:
        a, b = pic.span(m, 0, start)[2], pic.span(m, 0, start + length - 1)[3]
        step = pic.sy / m.scale
    painted = (math.ceil(b - 0.5) - 1) - math.ceil(a - 0.5) + 1
    true = painted / step
    return {math.floor(true + 1e-9), math.ceil(true - 1e-9)}


def whole_point(gx, gy, m=None):
    """The whole logical pixel nearest (gx, gy), kept on m. KWin and GNOME both put a fake pointer on whole
    logical pixels: 1535.6 went to 1536, the next monitor's first column (v1.3.6, a harness bug)."""
    x, y = round(gx), round(gy)
    if m:
        x = min(max(x, m.x), m.x + math.ceil(m.lw) - 1)
        y = min(max(y, m.y), m.y + math.ceil(m.lh) - 1)
        win = getattr(m, "win", None)  # its frozen window's whole pixels: past them the pointer is on no window
        if win:
            x = min(max(x, win[0]), win[0] + win[2] - 1)
            y = min(max(y, win[1]), win[1] + win[3] - 1)
    return x, y


def window_on(wins, rects, m):
    """Of a toy's frozen windows, the one on monitor m (by its rect), else the first. The windows come in
    any order: a key sent to wins[0] went to another monitor's window (v1.3.6, a harness bug)."""
    cx, cy = m.x + m.lw / 2, m.y + m.lh / 2
    for w, r in zip(wins, rects):
        if r and r[0] <= cx < r[0] + r[2] and r[1] <= cy < r[1] + r[3]:
            return w
    return wins[0]


# the app's log (ARCHTOYS_DEBUG_POINTER): a pointer place it got, and a Color Picker pick's outcome
POINTER_LINE = re.compile(r"freeze picker: pointer event: window \d+ at \((-?[\d.]+), (-?[\d.]+)\).*laid out (true|false)")
PICK_LINE = re.compile(r"picker: (picked #([0-9A-F]{6})|cancelled)")


def step_side(m, gx):
    """Which way the pointer's little step goes before a move to gx: toward the inside of m. A step over
    m's edge entered the neighbour's window last, and a pick then started there (v1.3.6, a harness bug)."""
    return 1 if not m or gx - m.x < m.lw / 2 else -1


def read_json(path, default):
    try:
        with open(path) as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def shutil_which(name):
    import shutil
    return shutil.which(name)


def report(desktop, case, title):
    fails = [r for r in results if r[2] is False]
    skips = [r for r in results if r[2] is None]
    passed = sum(1 for r in results if r[2] is True or r[2] == "warn")
    warned = [r for r in results if r[2] == "warn"]
    ok = results and not fails and not skips
    head = f"### Monitors, {desktop}, case {case} ({title}): " + ("✅ passed" if ok else "❌ failed")
    line = (f"{passed} passed" + (f" ({len(warned)} with a warning)" if warned else "")
            + f", {len(fails)} failed, {len(skips)} skipped (a skip fails the run too).")
    print(f"\n{head}\n{line}")
    for r in fails + skips + warned:
        print(f"  {'FAIL' if r[2] is False else 'SKIP' if r[2] is None else 'WARN'} {r[0]}: {r[1]}\n       {r[3]}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        cell = lambda s: str(s).replace("|", "\\|").replace("\n", " ")
        with open(summary, "a") as f:
            f.write(f"{head}\n\n{line}\n\n| Layout | Check | Result | Details |\n|---|---|---|---|\n")
            for lay, check, res, detail in results:
                mark = {True: "✅", False: "❌", None: "⚠️ skipped", "warn": "🟡 passed with a warning"}[res]
                f.write(f"| {cell(lay.split(': ', 1)[-1])} | {cell(check)} | {mark} | {cell(detail)} |\n")
            f.write("\n")
    if not results:
        print("no check ran: that is a failure, not a pass")
    return 0 if ok else 1


def main():
    argv = sys.argv[1:]
    # the app logs each pointer place with its window's size (to tell a test problem from an app one)
    os.environ["ARCHTOYS_DEBUG_POINTER"] = "1"
    if "--list" in argv:
        for desktop, cases in (("KDE", kde_cases()), ("GNOME", gnome_cases())):
            for n, (title, layouts) in cases.items():
                print(f"{desktop} case {n}: {title}")
                for lt, mons in layouts:
                    print(f"    {lt}: " + " + ".join(m.describe() for m in mons))
        return 0
    if "--case" not in argv[:-1]:
        print("usage: monitors_test.py BINARY --kde|--gnome --case N")
        return 2
    case = int(argv[argv.index("--case") + 1])
    gnome = "--gnome" in argv
    desktop = "GNOME (Wayland)" if gnome else "KDE Plasma (Wayland)"
    title, layouts = (gnome_cases() if gnome else kde_cases())[case]
    # e2e_test.py reads its arguments when it's loaded: the binary and the desktop
    flags_with_values = {argv[i + 1] for i, a in enumerate(argv[:-1]) if a in ("--case", "--layout")}
    binary = next((a for a in argv if not a.startswith("-") and a not in flags_with_values), "target/release/archtoys")
    sys.argv = [os.path.join(HERE, "e2e_test.py"), binary, "--gnome" if gnome else "--wayland"]
    sys.path.insert(0, HERE)
    import e2e_test as e
    if not os.access(e.BIN, os.X_OK):
        print(f"no binary at {e.BIN}")
        return 2
    missing = [t for t in (["gdbus"] if gnome else ["kwin_wayland", "kscreen-doctor", "wayland-input", "wl-paste"]) if not shutil_which(t)]
    if missing:
        record(f"{desktop}, case {case}", "the tools the test needs are there", False, "missing: " + ", ".join(missing))
        return report(desktop, case, title)
    kde_class, gnome_class = desktops(e)
    only = [int(n) for n in argv[argv.index("--layout") + 1].split(",")] if "--layout" in argv[:-1] else None
    for n, (lt, mons) in enumerate(layouts, 1):
        if only and n not in only:
            continue
        run_layout(e, gnome_class if gnome else kde_class, desktop, case, lt, mons)
    return report(desktop, case, title)


if __name__ == "__main__":
    sys.exit(main())
