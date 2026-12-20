#!/usr/bin/env python3
"""Check document layout on real pixels in a disposable Linux profile and Xvfb.

Run python3 -B tests/platform/viewer.py target/debug/rub.
Requires Pillow, ImageMagick import, xauth, xvfb-run and xdotool.
"""
import argparse
from io import BytesIO
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import time
from zipfile import ZipFile, ZIP_DEFLATED

from PIL import Image, ImageChops

from fixtures import pdf

harness = runpy.run_path(str(Path(__file__).parents[1] / "tools/memory.py"))


def powerpoint(path, width=12192000, height=6858000):
    p = "http://schemas.openxmlformats.org/presentationml/2006/main"
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    rel = "http://schemas.openxmlformats.org/package/2006/relationships"
    with ZipFile(path, "w", compression=ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
          <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
          <Default Extension="xml" ContentType="application/xml"/>
          <Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>
          <Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>
          <Override PartName="/ppt/slides/slide2.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>
          </Types>""")
        z.writestr("_rels/.rels", f'<Relationships xmlns="{rel}"><Relationship Id="rId1" Type="{r}/officeDocument" Target="ppt/presentation.xml"/></Relationships>')
        z.writestr("ppt/presentation.xml", f"""<p:presentation xmlns:p="{p}" xmlns:r="{r}">
          <p:sldIdLst><p:sldId id="256" r:id="rId1"/><p:sldId id="257" r:id="rId2"/></p:sldIdLst>
          <p:sldSz cx="{width}" cy="{height}"/><p:notesSz cx="{height}" cy="{width}"/></p:presentation>""")
        z.writestr("ppt/_rels/presentation.xml.rels", f"""<Relationships xmlns="{rel}">
          <Relationship Id="rId1" Type="{r}/slide" Target="slides/slide1.xml"/>
          <Relationship Id="rId2" Type="{r}/slide" Target="slides/slide2.xml"/></Relationships>""")
        for i, bg in enumerate(("2266AA", "109586"), 1):
            z.writestr(f"ppt/slides/slide{i}.xml", f"""<p:sld xmlns:p="{p}" xmlns:a="{a}">
            <p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="{bg}"/></a:solidFill></p:bgPr></p:bg>
            <p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name="Tree"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>
            <p:sp><p:nvSpPr><p:cNvPr id="2" name="Marker"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
            <p:spPr><a:xfrm><a:off x="{width//10}" y="{height//10}"/><a:ext cx="{width//2}" cy="{height*3//10}"/></a:xfrm>
            <a:prstGeom prst="rect"><a:avLst/></a:prstGeom>
            <a:solidFill><a:srgbClr val="EDCE54"/></a:solidFill>
            <a:ln w="63500"><a:solidFill><a:srgbClr val="BB3164"/></a:solidFill></a:ln></p:spPr>
            <p:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/>
            <a:r><a:rPr sz="4200" b="1"><a:solidFill><a:srgbClr val="18112D"/></a:solidFill></a:rPr>
            <a:t>RUB {i}</a:t></a:r></a:p></p:txBody></p:sp>
            </p:spTree></p:cSld></p:sld>""")


def word(path):
    with ZipFile(path, "w") as z:
        z.writestr("word/document.xml", """<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:body><w:p><w:r><w:rPr><w:color w:val="18112D"/><w:sz w:val="64"/></w:rPr>
        <w:t>RUB One</w:t></w:r></w:p></w:body></w:document>""")


def workbook(path):
    with ZipFile(path, "w") as z:
        z.writestr("xl/workbook.xml", """<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
        <sheets><sheet name="One" sheetId="1" r:id="rId1"/><sheet name="Two" sheetId="2" r:id="rId2"/></sheets></workbook>""")
        z.writestr("xl/_rels/workbook.xml.rels", """<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/>
        <Relationship Id="rId2" Target="worksheets/sheet2.xml"/></Relationships>""")
        for n, value in enumerate(("1", "987654321123"), 1):
            z.writestr(f"xl/worksheets/sheet{n}.xml",
                       f'<worksheet><sheetData><row r="1"><c r="A1"><v>{value}</v></c></row></sheetData></worksheet>')


def bounds(image, color):
    # Ignore similarly colored browser chrome and menus above the document.
    image = image.crop((0, 166, image.width, image.height))
    difference = ImageChops.difference(image, Image.new("RGB", image.size, color))
    r, g, b = difference.split()
    return ImageChops.lighter(r, ImageChops.lighter(g, b)).point(lambda v: 255 if v < 4 else 0).getbbox()


def width(box):
    return box[2] - box[0] if box else 0


def require(test, detail):
    if not test:
        raise RuntimeError(detail)


def measure(browser, kind):
    def xd(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, timeout=10)

    def frame():
        browser.alive()
        png = subprocess.check_output(["import", "-window", browser.window, "png:-"], timeout=8)
        return Image.open(BytesIO(png)).convert("RGB")

    def expect(label, test):
        def poll():
            image = frame()
            return image if test(image) else None
        return harness["wait_until"](poll, f"{kind} {label}", timeout=20)

    def click(x, y):
        xd("mousemove", "--window", browser.window, x, y, "click", 1)

    def separator(image):
        # The divider after + moves with the locale, fonts and document type.
        for x in range(image.width):
            if all(image.getpixel((x, y)) == (226, 229, 234) for y in (131, 139, 147)):
                return x

    def zoom(steps):
        image = frame()
        plus = separator(image) - 25
        def label(im):
            return im.crop((plus - 65, 128, plus - 23, 150)).tobytes()
        # Wait for each acknowledgement. Repeating button events on a busy
        # software compositor can leave the document at an intermediate scale.
        for _ in range(abs(steps)):
            before = label(image)
            click(plus if steps > 0 else plus - 88, 139)
            image = expect("zoom label", lambda im: label(im) != before)
        xd("mousemove", "--window", browser.window, 15, 175)

    def sweep(button, horizontal=False):
        xd("mousemove", "--window", browser.window, 510, 390)
        if horizontal:
            xd("keydown", "Shift_L")
        try:
            xd("click", "--repeat", 6, "--delay", 130, button)
        finally:
            if horizontal:
                xd("keyup", "Shift_L")

    xd("windowfocus", "--sync", browser.window)
    expect("toolbar", lambda im: im.size == (1280, 820) and separator(im))
    # Toolbar labels are localized after the initial document paint.
    time.sleep(2)
    if kind == "pptx":
        deck = lambda im: bounds(im, "#2266AA")
        shape = lambda im: bounds(im, "#BB3164")
        title = lambda im: bounds(im, "#18112D")
        first = expect("visible slide", lambda im: width(deck(im)) > 1000)
        x, y, right, bottom = deck(first)
        require(abs((right - x) * 9 / 16 - (bottom - y)) < 2, f"Wrong slide aspect ratio {deck(first)}")
        require(abs(width(shape(first)) - 550) < 2 and width(title(first)) > 60, "Missing marker or title")
        zoom(3)
        larger = expect("130% shape", lambda im: abs(width(shape(im)) - 715) < 2)
        require(1.2 < width(title(larger)) / width(title(first)) < 1.4, "Title did not scale")
        sweep(5, True)
        expect("right edge", lambda im: deck(im) and deck(im)[2] < im.width - 5)
        sweep(4, True)
        expect("left edge", lambda im: deck(im) and deck(im)[0] > 30)
        sweep(5)
        expect("second slide", lambda im: width(bounds(im, "#109586")) > 1000)
        sweep(4)
        zoom(-6)
        expect("70% slide", lambda im: abs(width(deck(im)) - 770) < 2)
        xd("windowsize", browser.window, 850, 720)
        expect("resize", lambda im: im.width == 850 and 490 < width(deck(im)) < 530)
    elif kind == "pdf":
        red = lambda im: width(bounds(im, "#FF0000"))
        blue = lambda im: width(bounds(im, "#0000FF"))
        expect("page 1", lambda im: abs(red(im) - 533) < 2)
        zoom(3)
        expect("130% page 1", lambda im: abs(red(im) - 693) < 2)
        click(710, 212)
        expect("130% page 2", lambda im: abs(blue(im) - 693) < 2)
        zoom(-6)
        expect("70% page 2", lambda im: abs(blue(im) - 373) < 2)
    else:
        def ink(im):
            top = 234 if kind == "xlsx" else 190
            content = im.crop((0, top, im.width, im.height))
            return width(content.convert("L").point(lambda v: 255 if v < 95 else 0).getbbox())
        if kind == "xlsx":
            one = ink(frame())
            click(110, 207)
            expect("sheet 2", lambda im: ink(im) > one + 40)
        original = ink(frame())
        require(50 < original < 500, f"Unexpected original text width {original}")
        zoom(3)
        expect("larger text", lambda im: ink(im) > original * 1.15)
        zoom(-6)
        expect("smaller text", lambda im: 0 < ink(im) < original * 0.87)
    print("PASS", kind, flush=True)


def main():
    cases = {"pptx": powerpoint, "pdf": lambda path: path.write_bytes(pdf()), "docx": word,
             "xlsx": workbook, "txt": lambda path: path.write_text("MMMM abc 999")}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--only", choices=cases)
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    for kind in ([args.only] if args.only else cases):
        with tempfile.TemporaryDirectory(prefix="rub-viewer-") as tmp:
            directory = Path(tmp)
            browser = harness["Browser"](args, directory, None)
            browser.settings.update(default_asked=True, show_bookmark_bar=True, theme="light")
            (directory / "settings.json").write_text(json.dumps(browser.settings))
            path = directory / f"RUB.{kind}"
            if kind == "txt":
                # File paths can contain literal URL delimiters on Linux.
                path = directory / "자료 #1" / "한글 #2 100%?.txt"
                path.parent.mkdir()
            cases[kind](path)
            with browser.running(path):
                measure(browser, kind)
        time.sleep(1)


if __name__ == "__main__":
    main()
