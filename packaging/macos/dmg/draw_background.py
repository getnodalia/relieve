#!/usr/bin/env python3
"""Draw the Finder window background of Relieve's DMG, as background.svg.

    pip install fonttools
    NODALIA_DESIGN_DIR=/path/to/nodalia-design python3 packaging/macos/dmg/draw_background.py

The layout, the lettering and the arrow's place are nodalia-design's own
(tools/dmg-background/draw_background.py): this file only adds Relieve to its table, with a
picture of what the app does (a ball, half mesh and half finished, and three materials) and
Relieve's accent, #96612F. When nodalia-design carries a Relieve entry of its own, delete this
file and regenerate with that one. The output is flat inks and outlined text, byte-for-byte
reproducible, and needs no fonts to render.
"""
import importlib.util
import math
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DESIGN = Path(os.environ.get("NODALIA_DESIGN_DIR", HERE.parents[3] / "nodalia-design"))
SOURCE = DESIGN / "tools" / "dmg-background" / "draw_background.py"
if not SOURCE.is_file():
    sys.exit(f"error: {SOURCE} not found; set NODALIA_DESIGN_DIR to a nodalia-design checkout")
spec = importlib.util.spec_from_file_location("ndl_dmg_background", SOURCE)
ndl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ndl)

WHITE = "#FFFFFF"
TILT, TURN = math.radians(24), math.radians(28)
SUN = (-0.45, 0.35, 0.82)


def unit(v):
    n = math.sqrt(sum(a * a for a in v))
    return tuple(a / n for a in v)


def ball():
    """A sphere of flat triangles: an icosahedron with each face split in four."""
    g = (1 + math.sqrt(5)) / 2
    v = [unit(p) for p in [(-1, g, 0), (1, g, 0), (-1, -g, 0), (1, -g, 0), (0, -1, g), (0, 1, g),
                           (0, -1, -g), (0, 1, -g), (g, 0, -1), (g, 0, 1), (-g, 0, -1), (-g, 0, 1)]]
    f = [(0, 11, 5), (0, 5, 1), (0, 1, 7), (0, 7, 10), (0, 10, 11), (1, 5, 9), (5, 11, 4),
         (11, 10, 2), (10, 7, 6), (7, 1, 8), (3, 9, 4), (3, 4, 2), (3, 2, 6), (3, 6, 8), (3, 8, 9),
         (4, 9, 5), (2, 4, 11), (6, 2, 10), (8, 6, 7), (9, 8, 1)]
    out = []
    for t in f:
        a, b, c = (v[i] for i in t)
        ab, bc, ca = (unit(tuple(p + q for p, q in zip(x, y))) for x, y in ((a, b), (b, c), (c, a)))
        out += [(a, ab, ca), (b, bc, ab), (c, ca, bc), (ab, bc, ca)]
    return out


def turned(p):
    """The point as the camera sees it: right, up, towards the eye."""
    x, y, z = p
    x, y = x * math.cos(TURN) - y * math.sin(TURN), x * math.sin(TURN) + y * math.cos(TURN)
    y, z = y * math.cos(TILT) + z * math.sin(TILT), -y * math.sin(TILT) + z * math.cos(TILT)
    return x, z, y


def mix(a, b, t):
    p = [round(int(a[i:i + 2], 16) * (1 - t) + int(b[i:i + 2], 16) * t) for i in (1, 3, 5)]
    return "#" + "".join(f"{v:02X}" for v in p)


def m_relieve(c, d):
    o = [f'<rect width="{ndl.AW}" height="{ndl.AH}" fill="{c}"/>']
    ink = ndl.INK
    cx, cy, r = 112, 132, 78
    # The floor of the scene: a grid seen from above, and the shadow on it.
    hz = 176
    o.append(f'<rect x="0" y="{hz}" width="{ndl.AW}" height="{ndl.AH - hz}" fill="{d}" opacity=".45"/>')
    for i in range(-11, 12):
        o.append(f'<line x1="{cx + i * 22}" y1="{hz}" x2="{cx + i * 74}" y2="{ndl.AH}" stroke="{WHITE}" stroke-width="1" opacity=".22"/>')
    y, step = hz, 7.0
    while y < ndl.AH:
        o.append(f'<line x1="0" y1="{y:.1f}" x2="{ndl.AW}" y2="{y:.1f}" stroke="{WHITE}" stroke-width="1" opacity=".22"/>')
        y += step
        step *= 1.32
    o.append(f'<ellipse cx="{cx}" cy="{cy + r + 14}" rx="66" ry="13" fill="{mix(d, ink, .35)}"/>')
    # A ball being made: its mesh on the left, the finished surface on the right.
    tones = [mix(d, ink, .45), mix(d, ink, .1), mix(c, WHITE, .25), mix(c, WHITE, .55), mix(c, WHITE, .8), WHITE]
    solid, wire = [], []
    sun = unit(SUN)
    for tri in ball():
        t = [turned(p) for p in tri]
        n = unit(tuple(sum(p[i] for p in t) for i in range(3)))
        if n[2] <= 0:
            continue
        pts = " ".join(f"{cx + p[0] * r:.1f},{cy - p[1] * r:.1f}" for p in t)
        if n[0] < 0.02:
            wire.append(f'<polygon points="{pts}" fill="{d}" stroke="{WHITE}" stroke-width="1.8" stroke-linejoin="round"/>')
        else:
            lit = (n[0] * -sun[0] + n[1] * sun[1] + n[2] * sun[2] + 0.25) / 1.25
            tone = tones[max(0, min(5, int(max(lit, 0) ** 1.7 * 6.2)))]
            solid.append(f'<polygon points="{pts}" fill="{tone}" stroke="{tone}" stroke-width=".8" stroke-linejoin="round"/>')
    o += solid + wire
    # Some of its corners are selected.
    seen = sorted({(round(p[0], 4), round(p[1], 4)) for tri in ball() for p in map(turned, tri)
                   if p[2] > 0.25 and p[0] < -0.2})
    for x, y in seen:
        o.append(f'<circle cx="{cx + x * r:.1f}" cy="{cy - y * r:.1f}" r="3.4" fill="{ink}" stroke="{WHITE}" stroke-width="1.6"/>')
    # The materials it can have: matt, polished, glass.
    y, q = 330, 21
    o.append(f'<rect x="16" y="{y - 34}" width="192" height="68" rx="12" fill="{WHITE}"/>')
    x = 52
    o.append(f'<circle cx="{x}" cy="{y}" r="{q}" fill="{c}"/><path d="M{x - 15},{y + 15} A{q},{q} 0 0 0 {x + 15},{y - 15} A{q + 9},{q + 9} 0 0 1 {x - 15},{y + 15} Z" fill="{d}"/>')
    x = 112
    o.append(f'<circle cx="{x}" cy="{y}" r="{q}" fill="{ink}"/><path d="M{x - q},{y} A{q},{q} 0 0 1 {x + q},{y} Q{x},{y + 9} {x - q},{y} Z" fill="{mix(c, WHITE, .55)}"/><circle cx="{x - 8}" cy="{y - 9}" r="4" fill="{WHITE}"/>')
    x = 172
    o.append(f'<circle cx="{x}" cy="{y}" r="{q - 1.2}" fill="{mix(c, WHITE, .82)}" stroke="{c}" stroke-width="2.4"/><path d="M{x - 12},{y - 6} A13.5,13.5 0 0 1 {x - 3},{y - 13}" fill="none" stroke="{c}" stroke-width="2.4" stroke-linecap="round"/><circle cx="{x + 7}" cy="{y + 8}" r="4" fill="{c}"/>')
    return "".join(o)


def a_relieve(c):
    """A form that gets rounder on its way."""
    al, ar, yc, ink = ndl.AL, ndl.AR, ndl.AYc, ndl.INK
    o = [f'<line x1="{al}" y1="{yc}" x2="{ar - 12}" y2="{yc}" stroke="{ink}" stroke-width="1.6" stroke-linecap="round"/>']
    for x, sides in ((al + 12, 4), (al + 36, 6), (al + 60, 12)):
        pts = []
        for i in range(sides):
            a = math.tau * (i + .5) / sides
            pts.append(f"{x + 8.5 * math.cos(a):.1f},{yc + 8.5 * math.sin(a):.1f}")
        o.append(f'<polygon points="{" ".join(pts)}" fill="{c}" stroke="{WHITE}" stroke-width="3" stroke-linejoin="round"/>')
    return "".join(o) + ndl.arrowhead(ar, yc, ink)


ndl.APPS["relieve"] = ("Relieve", "Modelado y render 3D", "#96612F", "#69411C", m_relieve, a_relieve)

if __name__ == "__main__":
    drawn = ndl.svg("relieve").replace(
        "Drawn by tools/dmg-background/draw_background.py in nodalia-design: change it there and regenerate.",
        "Drawn by packaging/macos/dmg/draw_background.py, on nodalia-design's DMG layout: change it there and regenerate.",
    )
    (HERE / "background.svg").write_text(drawn)
