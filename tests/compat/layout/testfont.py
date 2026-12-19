"""Regenerate the test-only OpenType face with python3 -B testfont.py and fontTools."""
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen


def create(destination):
    # Advances, ink heights and the em deliberately differ. This catches
    # sizing all glyphs by the x-height even when the chosen basis is 'ch'.
    builder = FontBuilder(1000, isTTF=True)
    cells = {".notdef": (500, 0), "space": (300, 0), "A": (600, 700),
             "x": (550, 500), "H": (640, 700), "zero": (400, 700), "water": (800, 800)}
    builder.setupGlyphOrder(list(cells))
    builder.setupCharacterMap({32: "space", 65: "A", 120: "x", 72: "H", 48: "zero", 0x6C34: "water"})
    glyphs = {}
    for name, (advance, height) in cells.items():
        pen = TTGlyphPen(None)
        if height:
            pen.moveTo((0, 0))
            pen.lineTo((0, height))
            pen.lineTo((advance - 50, height))
            pen.lineTo((advance - 50, 0))
            pen.closePath()
        glyphs[name] = pen.glyph()
    builder.setupGlyf(glyphs)
    builder.setupHorizontalMetrics({key: (advance, 0) for key, (advance, _) in cells.items()})
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    builder.setupNameTable({"familyName": "RUB Metrics", "styleName": "Regular",
                            "fullName": "RUB Metrics Regular", "psName": "RUBMetrics-Regular",
                            "uniqueFontIdentifier": "RUB Metrics 1"})
    builder.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800,
                     usWinDescent=200, sxHeight=500, sCapHeight=700)
    builder.setupPost()
    builder.setupMaxp()
    builder.font["head"].created = builder.font["head"].modified = 3850000000
    builder.save(str(destination))


if __name__ == "__main__":
    create(Path(__file__).with_name("metrics.ttf"))
