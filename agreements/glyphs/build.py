#!/usr/bin/env python3
"""Build the code-runes glyph font and its agreement.

    python3 build.py

Reads registry.json (names, code points, meanings), draws the 11 core-intent
glyphs from the shape helpers below, writes glyphs/*.svg, compiles them with
fontTools into runes-glyphs.ttf, and writes preview.html and the agreement
(../runes-glyphs.json). Only fontTools is needed: the SVG sources are plain
polygons, so no SVG renderer or stroke-to-outline library is involved.

The PUA code points are a private agreement, not a Unicode assignment: the
font is what gives them a picture, and the agreement is what gives them a
name. An empty or uninstalled font leaves the code points meaningless, which
is the point.
"""
import json
import math
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

HERE = Path(__file__).resolve().parent
EM = 1000
BASELINE = 800  # SVG y of the font baseline
STROKE = 80


# ---------------------------------------------------------------- shapes
# Every shape is a list of points in SVG coordinates (y down). Curves are
# sampled: at this size the difference is invisible, and a polygon keeps the
# whole pipeline dependency-free.

def circle(cx, cy, r, n=64):
    return [(cx + r * math.cos(2 * math.pi * i / n), cy + r * math.sin(2 * math.pi * i / n)) for i in range(n)]


def ring(cx, cy, r, w, n=64):
    """A circle of radius r drawn with a stroke of width w: outer, then hole."""
    return [circle(cx, cy, r + w / 2, n), circle(cx, cy, r - w / 2, n)]


def bar(p1, p2, w, n=16):
    """A line from p1 to p2 with round caps, as one stadium outline."""
    (x1, y1), (x2, y2) = p1, p2
    dx, dy = x2 - x1, y2 - y1
    length = math.hypot(dx, dy)
    ux, uy = dx / length, dy / length
    nx, ny = -uy, ux
    h = w / 2
    a = math.atan2(ny, nx)
    pts = [(x1 + nx * h, y1 + ny * h), (x2 + nx * h, y2 + ny * h)]
    for i in range(1, n + 1):  # cap at p2, through +u
        t = a - math.pi * i / n
        pts.append((x2 + h * math.cos(t), y2 + h * math.sin(t)))
    pts += [(x2 - nx * h, y2 - ny * h), (x1 - nx * h, y1 - ny * h)]
    for i in range(1, n + 1):  # cap at p1, through -u
        t = a + math.pi - math.pi * i / n
        pts.append((x1 + h * math.cos(t), y1 + h * math.sin(t)))
    return pts


def rrect(x, y, w, h, r, n=8):
    pts = []
    for cx, cy, a0, a1 in [
        (x + w - r, y + r, -90, 0),
        (x + w - r, y + h - r, 0, 90),
        (x + r, y + h - r, 90, 180),
        (x + r, y + r, 180, 270),
    ]:
        for i in range(n + 1):
            a = math.radians(a0 + (a1 - a0) * i / n)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def arc_band(cx, cy, r, a0, a1, w, n=48):
    """A thick arc: outer edge a0..a1, inner edge back, closed at both ends."""
    ro, ri = r + w / 2, r - w / 2
    pts = []
    for i in range(n + 1):
        a = math.radians(a0 + (a1 - a0) * i / n)
        pts.append((cx + ro * math.cos(a), cy + ro * math.sin(a)))
    for i in range(n, -1, -1):
        a = math.radians(a0 + (a1 - a0) * i / n)
        pts.append((cx + ri * math.cos(a), cy + ri * math.sin(a)))
    return pts


def bowl(cx, cy, rx, ry, n=24):
    """A pan: the lower half of an ellipse, closed along its top chord."""
    return [(cx + rx * math.cos(math.pi * i / n), cy + ry * math.sin(math.pi * i / n)) for i in range(n + 1)]


def lens(cx, cy, hw, hh, n=32):
    """An eye shape: two quadratic arcs meeting at the corners."""
    def quad(p0, c, p1, t):
        return (
            (1 - t) ** 2 * p0[0] + 2 * (1 - t) * t * c[0] + t * t * p1[0],
            (1 - t) ** 2 * p0[1] + 2 * (1 - t) * t * c[1] + t * t * p1[1],
        )
    left, right = (cx - hw, cy), (cx + hw, cy)
    top = [quad(left, (cx, cy - 2 * hh), right, i / n) for i in range(n + 1)]
    bottom = [quad(right, (cx, cy + 2 * hh), left, i / n) for i in range(n + 1)]
    return top + bottom[1:-1]


def trim(a, b, ra, rb):
    """A bar between two circles, from a's edge to b's edge (no overlap)."""
    dx, dy = b[0] - a[0], b[1] - a[1]
    length = math.hypot(dx, dy)
    ux, uy = dx / length, dy / length
    return (a[0] + ux * ra, a[1] + uy * ra), (b[0] - ux * rb, b[1] - uy * rb)


# ---------------------------------------------------------------- the glyphs
# One drawing per core intent, all on the same grid: x 160..840, cap y 240..
# 780, baseline y 800. Shapes nest deliberately (a hole inside an outline,
# a mark inside a hole) and never overlap: the font builder fixes winding by
# nesting depth, so an accidental overlap would turn into a hole.

def draw_search():
    return ring(450, 420, 150, STROKE) + [bar((584, 554), (700, 670), 90)]


def draw_plan():
    return [
        circle(230, 340, 35), bar((300, 340), (620, 340), 60),
        circle(230, 480, 35), bar((300, 480), (700, 480), 60),
        circle(230, 620, 35), bar((300, 620), (760, 620), 60),
    ]


def draw_reason():
    nodes = [(280, 340, 65), (500, 290, 65), (720, 350, 65), (500, 650, 85)]
    edges = [bar(*trim((x, y), (500, 650), r, 85), 38) for x, y, r in nodes[:3]]
    return [circle(*n) for n in nodes] + edges


def draw_compare():
    return [
        circle(500, 300, 45),
        bar((230, 340), (770, 340), 50),
        bar((500, 340), (500, 690), 50),
        bar((360, 700), (640, 700), 55),
        bar((250, 365), (250, 430), 18), bowl(250, 430, 80, 55),
        bar((750, 365), (750, 430), 18), bowl(750, 430, 80, 55),
    ]


def draw_verify():
    return ring(500, 520, 230, 70) + [[
        (380, 520), (440, 580), (630, 390), (665, 425), (440, 650), (345, 555),
    ]]


def draw_reflect():
    return [lens(500, 520, 320, 140), lens(500, 520, 230, 85), circle(500, 520, 70)]


def draw_recall():
    return [
        rrect(220, 260, 560, 480, 45),
        rrect(540, 300, 160, 130, 10),
        rrect(320, 520, 360, 160, 15),
    ]


def draw_create():
    return [[
        (500, 240), (560, 440), (760, 500), (560, 560),
        (500, 760), (440, 560), (240, 500), (440, 440),
    ]]


def draw_execute():
    return [[(560, 240), (340, 540), (480, 540), (420, 760), (680, 440), (530, 440)]]


def draw_ask():
    bubble = rrect(170, 260, 660, 400, 60)
    tail = [(340, 780), (480, 660), (400, 660)]
    hook = arc_band(500, 390, 90, 180, 450, 55)
    stem = bar((500, 507.5), (500, 545), 55)
    dot = circle(500, 600, 38)
    return [bubble, tail, hook, stem, dot]


def draw_summarize():
    return [[(220, 300), (780, 300), (560, 560), (560, 720), (440, 720), (440, 560)]]


DESIGNS = {
    "search": draw_search,
    "plan": draw_plan,
    "reason": draw_reason,
    "compare": draw_compare,
    "verify": draw_verify,
    "reflect": draw_reflect,
    "recall": draw_recall,
    "create": draw_create,
    "execute": draw_execute,
    "ask": draw_ask,
    "summarize": draw_summarize,
}


# ---------------------------------------------------------------- font geometry

def codepoint(s):
    return int(s[2:], 16)


# The three Private Use Areas. A code point outside them would be a real
# Unicode character that someone else already owns.
PUA = [(0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x100000, 0x10FFFD)]


def validate(registry):
    seen_cp, seen_name = set(), set()
    for e in registry["glyphs"]:
        cp = codepoint(e["codepoint"])
        assert any(a <= cp <= b for a, b in PUA), f"{e['codepoint']} is not private use"
        assert cp not in seen_cp, f"{e['codepoint']} assigned twice"
        assert e["name"] not in seen_name, f"{e['name']} named twice"
        seen_cp.add(cp)
        seen_name.add(e["name"])
        for c in DESIGNS[e["name"]]():
            for x, y in c:
                assert 0 <= x <= EM and 0 <= y <= EM, f"{e['name']} leaves the em box at {x},{y}"


def inside(pt, poly):
    x, y = pt
    hit = False
    j = len(poly) - 1
    for i in range(len(poly)):
        xi, yi = poly[i]
        xj, yj = poly[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi) + xi:
            hit = not hit
        j = i
    return hit


def area(poly):
    s = 0.0
    for (x1, y1), (x2, y2) in zip(poly, poly[1:] + poly[:1]):
        s += x1 * y2 - x2 * y1
    return s / 2


def to_font(contours):
    """SVG (y down) to font units (y up), rounded to integers."""
    return [[(round(x), round(BASELINE - y)) for x, y in c] for c in contours]


def fix_winding(contours):
    """Outer contours clockwise, holes counter-clockwise (TrueType).

    Depth is how many other contours contain the contour; even is an outer
    shape, odd is a hole. This is the same rule as SVG's even-odd fill, which
    is how the sources are drawn.
    """
    out = []
    for i, c in enumerate(contours):
        depth = sum(1 for j, o in enumerate(contours) if j != i and inside(c[0], o))
        a = area(c)
        want_clockwise = depth % 2 == 0
        if (a < 0) != want_clockwise:
            c = c[::-1]
        out.append(c)
    return out


def build_glyphs(registry):
    glyphs, metrics, cmap, order = {}, {}, {}, [".notdef"]
    for entry in registry["glyphs"]:
        name = entry["name"]
        contours = to_font(DESIGNS[name]())
        contours = fix_winding(contours)
        pen = TTGlyphPen(None)
        for c in contours:
            pen.moveTo(c[0])
            for p in c[1:]:
                pen.lineTo(p)
            pen.closePath()
        glyphs[name] = pen.glyph()
        xmin = min(x for c in contours for x, _ in c)
        metrics[name] = (EM, xmin)
        cmap[codepoint(entry["codepoint"])] = name
        order.append(name)
    glyphs[".notdef"] = TTGlyphPen(None).glyph()
    metrics[".notdef"] = (EM, 0)
    return order, cmap, glyphs, metrics


def build_font(registry, path):
    order, cmap, glyphs, metrics = build_glyphs(registry)
    fb = FontBuilder(EM, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({
        "familyName": registry["font"]["family"],
        "styleName": "Regular",
        "uniqueFontIdentifier": f"{registry['font']['postscript']};1.0",
        "fullName": registry["font"]["family"],
        "psName": registry["font"]["postscript"],
        "version": "Version 1.0",
        "copyright": "Copyright 2026 the code-runes authors. Licensed under the SIL Open Font License 1.1.",
        "licenseDescription": "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
        "licenseInfoURL": "https://openfontlicense.org",
    })
    fb.setupOS2(
        sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200,
        sCapHeight=560, sxHeight=420, achVendID="CRUN",
    )
    fb.setupPost()
    # A fixed timestamp (the registry's date), so a rebuild is byte-identical.
    from fontTools.misc.timeTools import timestampFromString
    stamp = timestampFromString("Thu Dec 10 00:00:00 2026")
    fb.font["head"].created = fb.font["head"].modified = stamp
    fb.save(path)


def check_font(registry, path):
    from fontTools.ttLib import TTFont
    f = TTFont(path)
    cmap = f.getBestCmap()
    for entry in registry["glyphs"]:
        cp = codepoint(entry["codepoint"])
        assert cmap.get(cp) == entry["name"], f"{entry['codepoint']} missing"
        g = f["glyf"][entry["name"]]
        assert g.numberOfContours > 0, f"{entry['name']} is empty"
    print(f"checked {len(registry['glyphs'])} glyphs in {path.name}")


# ---------------------------------------------------------------- outputs

def write_svgs(registry):
    (HERE / "glyphs").mkdir(exist_ok=True)
    for entry in registry["glyphs"]:
        contours = DESIGNS[entry["name"]]()
        d = " ".join(
            "M " + " L ".join(f"{x:.1f} {y:.1f}" for x, y in c) + " Z" for c in contours
        )
        svg = (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {EM} {EM}" '
            f'width="{EM}" height="{EM}" role="img" aria-label="{entry["name"]}">'
            f'<path fill="currentColor" fill-rule="evenodd" d="{d}"/></svg>\n'
        )
        (HERE / "glyphs" / f"{entry['name']}.svg").write_text(svg)


def write_agreement(registry):
    agreement = {
        "name": registry["name"],
        "doc": "The code-runes glyph font: the 11 core intents at U+EE00..U+EE0A, one meaning each.",
        "glyphs": {e["intent"]: chr(codepoint(e["codepoint"])) for e in registry["glyphs"]},
    }
    (HERE.parent / f"{registry['name']}.json").write_text(json.dumps(agreement, indent=2) + "\n")


def write_preview(registry):
    rows = []
    for e in registry["glyphs"]:
        ch = chr(codepoint(e["codepoint"]))
        svg = (HERE / "glyphs" / f"{e['name']}.svg").read_text()
        rows.append(
            f'<tr><td class="cp"><span class="font">{ch}</span><div class="svg">{svg}</div></td>'
            f'<td><code>{e["codepoint"]}</code><br><b>{e["intent"]}</b> <span class="n">{e["name"]}</span>'
            f'<br><span class="m">{e["meaning"]}</span></td></tr>'
        )
    line = "".join(chr(codepoint(e["codepoint"])) for e in registry["glyphs"])
    (HERE / "preview.html").write_text(f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>{registry["name"]} preview</title>
<style>
@font-face {{ font-family: "Code Runes"; src: url("{registry["font"]["file"]}"); }}
body {{ font: 16px/1.5 system-ui, sans-serif; margin: 2rem; color: #14110f; background: #fff; }}
h1 {{ font-size: 1.4rem; }}
.font {{ font-family: "Code Runes", monospace; font-size: 96px; line-height: 1; }}
.line {{ font-family: "Code Runes", monospace; font-size: 48px; margin: 1rem 0 2rem; }}
table {{ border-collapse: collapse; }}
td {{ border-top: 1px solid #ddd; padding: .6rem 1rem; vertical-align: middle; }}
.cp {{ width: 140px; text-align: center; }}
.svg svg {{ width: 48px; height: 48px; }}
code {{ background: #f2f2f6; padding: .1rem .3rem; border-radius: 4px; }}
.n {{ color: #666; }} .m {{ color: #444; }}
</style></head><body>
<h1>{registry["font"]["family"]}: {len(registry["glyphs"])} core intents in the private use area</h1>
<p>Agreement <b>{registry["name"]}</b>, block {registry["block"]["start"]}..{registry["block"]["end"]}, licensed {registry["license"]}.
The top glyph is the font; the small one is the SVG source.</p>
<p class="line">{line}</p>
<table>{"".join(rows)}</table>
</body></html>
""")


def main():
    registry = json.loads((HERE / "registry.json").read_text())
    validate(registry)
    write_svgs(registry)
    build_font(registry, HERE / registry["font"]["file"])
    check_font(registry, HERE / registry["font"]["file"])
    write_agreement(registry)
    write_preview(registry)
    print(f"wrote glyphs/, {registry['font']['file']}, preview.html and ../{registry['name']}.json")


if __name__ == "__main__":
    main()
