#!/usr/bin/env python3
"""Generates colrv1-test.ttf, a tiny COLRv1 font used by the colour-glyph tests (crates/termira/src/font_colr.rs).

Needs fontTools (MIT): python3 -m venv ~/.cache/fonttools-venv && ~/.cache/fonttools-venv/bin/pip install fonttools
Run: python3 make_colrv1_font.py colrv1-test.ttf
Code points: U+E000 solid, E001 linear, E002 radial (one centre), E003 radial (two circles), E004 sweep,
E005 transform, E006 composite SRC_IN, E007 layers.  1000 units per em, drawing in 100..900.
"""
import sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.colorLib.builder import buildCOLR, buildCPAL
from fontTools.ttLib.tables import otTables as ot

P = ot.PaintFormat


def square():
    pen = TTGlyphPen(None)
    pen.moveTo((100, 100)); pen.lineTo((100, 900)); pen.lineTo((900, 900)); pen.lineTo((900, 100)); pen.closePath()
    return pen.glyph()


def circle():
    import math
    pen = TTGlyphPen(None)
    n, r, c = 8, 400, 500
    pts = [(c + r * math.cos(2 * math.pi * i / n) / math.cos(math.pi / n), c + r * math.sin(2 * math.pi * i / n) / math.cos(math.pi / n)) for i in range(n)]
    on = [(c + r * math.cos(2 * math.pi * (i + .5) / n), c + r * math.sin(2 * math.pi * (i + .5) / n)) for i in range(n)]
    pen.moveTo((round(on[-1][0]), round(on[-1][1])))
    for i in range(n):
        pen.qCurveTo((round(pts[i][0]), round(pts[i][1])), (round(on[i][0]), round(on[i][1])))
    pen.closePath()
    return pen.glyph()


def solid(i, a=1.0):
    return {"Format": P.PaintSolid, "PaletteIndex": i, "Alpha": a}


def glyph(name, paint):
    return {"Format": P.PaintGlyph, "Glyph": name, "Paint": paint}


def stops(*cols):
    n = len(cols) - 1
    return {"ColorStop": [{"StopOffset": i / n, "PaletteIndex": c, "Alpha": 1.0} for i, c in enumerate(cols)]}


# palette: 0 red, 1 blue, 2 green, 3 yellow
RED, BLUE, GREEN, YELLOW = 0, 1, 2, 3

color = {
    "g0": glyph("sq", solid(RED)),
    "g1": glyph("sq", {"Format": P.PaintLinearGradient, "ColorLine": stops(RED, BLUE), "x0": 100, "y0": 500, "x1": 900, "y1": 500, "x2": 100, "y2": 900}),
    "g2": glyph("circ", {"Format": P.PaintRadialGradient, "ColorLine": stops(YELLOW, GREEN), "x0": 500, "y0": 500, "r0": 0, "x1": 500, "y1": 500, "r1": 400}),
    "g3": glyph("sq", {"Format": P.PaintRadialGradient, "ColorLine": stops(RED, BLUE), "x0": 350, "y0": 500, "r0": 100, "x1": 500, "y1": 500, "r1": 400}),
    "g4": glyph("sq", {"Format": P.PaintSweepGradient, "ColorLine": stops(RED, BLUE), "centerX": 500, "centerY": 500, "startAngle": 0.0, "endAngle": 180.0}),
    "g5": {"Format": P.PaintTransform, "Transform": (0.5, 0, 0, 0.5, 0, 0), "Paint": glyph("sq", solid(BLUE))},
    "g6": {"Format": P.PaintComposite, "CompositeMode": "SRC_IN", "BackdropPaint": glyph("sq", solid(RED)), "SourcePaint": glyph("circ", solid(BLUE))},
    "g7": {"Format": P.PaintColrLayers, "Layers": [glyph("sq", solid(GREEN)), glyph("circ", solid(RED))]},
}

names = [".notdef", "sq", "circ"] + list(color)
fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder(names)
fb.setupCharacterMap({0xE000 + i: f"g{i}" for i in range(8)})
glyphs = {".notdef": TTGlyphPen(None).glyph(), "sq": square(), "circ": circle()}
for n in color:
    glyphs[n] = square()  # fallback outline (monochrome renderers)
fb.setupGlyf(glyphs)
fb.setupHorizontalMetrics({n: (1000, 100) for n in names})
fb.setupHorizontalHeader(ascent=900, descent=-100)
fb.setupNameTable({"familyName": "ColrV1 Test", "styleName": "Regular"})
fb.setupOS2(sTypoAscender=900, sTypoDescender=-100, usWinAscent=900, usWinDescent=100)
fb.setupPost()
fb.font["CPAL"] = buildCPAL([[(1, 0, 0, 1), (0, 0, 1, 1), (0, 1, 0, 1), (1, 1, 0, 1)]])
fb.font["COLR"] = buildCOLR(color, version=1)
fb.save(sys.argv[1] if len(sys.argv) > 1 else "colrv1-test.ttf")
