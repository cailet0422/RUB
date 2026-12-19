"""Deterministic synthetic font for testing width-axis metrics, only one rectangular glyph."""
from pathlib import Path
import tempfile
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.designspaceLib import DesignSpaceDocument, AxisDescriptor, SourceDescriptor
from fontTools.varLib import build

def make(path, advance):
    font = FontBuilder(1000, isTTF=True)
    font.setupGlyphOrder([".notdef", "A"])
    font.setupCharacterMap({65: "A"})
    pen = TTGlyphPen(None)
    pen.moveTo((0, 0))
    pen.lineTo((0, 700))
    pen.lineTo((advance-40, 700))
    pen.lineTo((advance-40, 0))
    pen.closePath()
    font.setupGlyf({".notdef": TTGlyphPen(None).glyph(), "A":pen.glyph()})
    font.setupHorizontalMetrics({".notdef":(500,0),"A":(advance,0)})
    font.setupHorizontalHeader(ascent=800,descent=-200)
    font.setupNameTable({"familyName":"RUB Test", "styleName":"Regular", "fullName":"RUB Test Regular",
                         "psName":"RUBTest", "uniqueFontIdentifier":"RUB Test 1"})
    font.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800,usWinDescent=200)
    font.setupPost()
    font.setupMaxp()
    font.font["head"].created=font.font["head"].modified=3850000000
    font.save(str(path))

def create(destination):
    with tempfile.TemporaryDirectory() as temp:
        design=DesignSpaceDocument()
        axis=AxisDescriptor()
        axis.name,axis.tag="Width","wdth"
        axis.minimum,axis.default,axis.maximum=50,100,150
        design.addAxis(axis)
        for width in (50,100,150):
            font=Path(temp) / f"{width}.ttf"
            make(font,6*width)
            source=SourceDescriptor()
            source.path=str(font)
            source.location={"Width":width}
            design.addSource(source)
        var,_,_=build(design)
        var.recalcTimestamp=False
        var.save(str(destination))

if __name__=="__main__":
    create(Path(__file__).with_name("axis.ttf"))
