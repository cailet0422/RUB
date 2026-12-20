#!/usr/bin/env python3
"""Build the optional last-resort Hangul face from the pinned Debian font."""
import hashlib
from pathlib import Path
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

SOURCE = "b76b0433203017ca80401b2ee0dd69350349871c4b19d504c34dbdd80541690a"
FAMILY = "RUB Hangul Fallback"
POSTSCRIPT = "RUBHangulFallback-Regular"
OUTPUT = Path(__file__).with_name("hangul.woff2")


def build(source):
    if hashlib.sha256(source.read_bytes()).hexdigest() != SOURCE:
        raise ValueError("Expected the Noto Sans CJK collection from fonts-noto-cjk 1:20240730+repack1-1")
    font = TTFont(source, fontNumber=1, recalcTimestamp=False)
    assert font["name"].getDebugName(1) == "Noto Sans CJK KR"
    options = subset.Options()
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
    options.desubroutinize = True
    options.hinting = False
    options.layout_features = ["*"]
    worker = subset.Subsetter(options=options)
    worker.populate(unicodes=subset.parse_unicodes(
        "0020,1100-11FF,302E-302F,3130-318F,3200-321E,3260-327E,A960-A97F,AC00-D7A3,D7B0-D7FF,FFA0-FFDC"))
    worker.subset(font)
    names = {1: FAMILY, 3: POSTSCRIPT + "-2.004", 4: FAMILY + " Regular", 6: POSTSCRIPT}
    for record in font["name"].names:
        if record.nameID in names:
            record.string = names[record.nameID].encode(record.getEncoding())
    cff = font["CFF "].cff
    cff.fontNames[0] = POSTSCRIPT
    top = cff.topDictIndex[0]
    top.FamilyName, top.FullName = FAMILY, names[4]
    for index, dictionary in enumerate(top.FDArray):
        dictionary.FontName = f"{POSTSCRIPT}-{index}"
    font.flavor = "woff2"
    font.save(OUTPUT)
    result = TTFont(OUTPUT)
    cmap = result.getBestCmap()
    assert set(range(0xAC00, 0xD7A4)) <= cmap.keys()
    assert set(range(0x3131, 0x3164)) <= cmap.keys()
    assert result["name"].getDebugName(1) == FAMILY
    print(len(cmap), "code points,", OUTPUT.stat().st_size, "bytes,", hashlib.sha256(OUTPUT.read_bytes()).hexdigest())


if __name__ == "__main__":
    build(Path(sys.argv[1] if len(sys.argv) > 1 else "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"))
