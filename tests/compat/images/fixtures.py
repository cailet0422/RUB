"""Generate tiny, deterministic image fixtures in memory. No external assets."""
from io import BytesIO

from PIL import Image

RED, GREEN, BLUE, YELLOW = (224, 32, 64), (32, 192, 96), (32, 64, 224), (240, 192, 32)
QUADS = (RED, GREEN, BLUE, YELLOW)


def pattern(w=64, h=32):
    image = Image.new("RGB", (w, h))
    for i, color in enumerate(QUADS):
        x, y = i % 2 * (w // 2), i // 2 * (h // 2)
        image.paste(color, (x, y, x + w // 2, y + h // 2))
    return image


def images():
    data = {}

    def add(name, image, fmt, mime=None, **options):
        output = BytesIO()
        image.save(output, format=fmt, **options)
        data["/" + name] = ("image/" + (mime or fmt.lower()), output.getvalue())

    img = pattern()
    add("quad.png", img, "PNG")
    mask = Image.new("RGBA", (64, 32))
    mask.paste((0, 0, 0, 255), (0, 0, 32, 32))
    add("mask.png", mask, "PNG")
    data["/mask.svg"] = ("image/svg+xml", (
        b'<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80" viewBox="0 0 80 80">'
        b'<path d="M0 0H40V80H0Z"/></svg>'))
    add("wide.png", pattern(128, 64), "PNG")
    add("indexed.png", img.quantize(colors=4), "PNG")
    add("quad.bmp", img, "BMP")
    add("icon.ico", pattern(32, 32), "ICO", "x-icon", sizes=[(32, 32)], bitmap_format="bmp")
    add("quad.gif", img, "GIF")
    add("quad.jpg", img, "JPEG", quality=95)
    add("progressive.jpg", img, "JPEG", quality=95, progressive=True)
    add("quad.webp", img, "WEBP", lossless=True)
    add("quad.avif", img, "AVIF", quality=95, speed=8, max_threads=1)
    add("alpha.avif", Image.new("RGBA", (64, 32), (240, 64, 32, 128)),
        "AVIF", quality=96, speed=8, max_threads=1)
    add("full.avif", img, "AVIF", quality=98, speed=8, max_threads=1, subsampling="4:4:4")
    add("alpha.png", Image.new("RGBA", (64, 32), (240, 64, 32, 128)), "PNG")
    add("alpha.webp", Image.new("RGBA", (64, 32), (240, 64, 32, 128)), "WEBP", lossless=True)
    for angle in range(1, 9):
        metadata = Image.Exif()
        metadata[274] = angle
        add(f"orient{angle}.jpg", img, "JPEG", quality=96, subsampling=0, exif=metadata)
        if angle in {5, 6}:
            add(f"orient{angle}.avif", img, "AVIF", quality=96, speed=8, max_threads=1, exif=metadata)
    for ext, fmt in (("gif", "GIF"), ("png", "PNG"), ("webp", "WEBP")):
        frames = [Image.new("RGB", (64, 32), color) for color in (RED, GREEN)]
        options = {"lossless": True} if fmt == "WEBP" else {}
        add("animate." + ext, frames[0], fmt, "apng" if fmt == "PNG" else ext,
            save_all=True, append_images=frames[1:], duration=280, loop=0, **options)

    svg = ('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32" viewBox="0 0 64 32">' +
           "".join(f'<rect x="{i % 2 * 32}" y="{i // 2 * 16}" width="32" height="16" '
                   f'fill="#{bytes(c).hex()}"/>' for i, c in enumerate(QUADS)) + '</svg>')
    data["/quad.svg"] = ("image/svg+xml", svg.encode())
    stretch = svg.replace('viewBox=', 'preserveAspectRatio="none" viewBox=')
    data["/stretch.svg"] = ("image/svg+xml", stretch.encode())
    for name, ratio in (("slice", "xMaxYMid slice"), ("bottom", "xMinYMax meet")):
        variant = stretch.replace('preserveAspectRatio="none"', f'preserveAspectRatio="{ratio}"')
        data[f"/{name}.svg"] = ("image/svg+xml", variant.encode())
    alpha_svg = ('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">'
                 '<rect width="64" height="32" fill="#f04020" fill-opacity="0.5"/></svg>')
    data["/alpha.svg"] = ("image/svg+xml", alpha_svg.encode())
    data["/invalid.svg"] = ("image/svg+xml", b'<svg width="80" height="20">')
    data["/cold.svg"] = data["/quad.svg"]
    data["/invalid.avif"] = ("image/avif", data["/quad.avif"][1][:16])
    data["/truncated.avif"] = ("image/avif", data["/quad.avif"][1][:-24])
    data["/invalid.png"] = ("image/png", b"not an image")
    return data


def extra_avif(data, ffmpeg):
    """Add generated high-depth and unusual plane-shape cases when requested."""
    from pathlib import Path
    import subprocess
    import tempfile

    checks = []
    for width, height in [(64, 32), (67, 33), (1, 1), (121, 1), (1, 127)]:
        size = (width, height)
        for label, mode, color, subsampling in [
            ("420", "RGB", RED, "4:2:0"),
            ("422", "RGB", RED, "4:2:2"),
            ("444", "RGB", RED, "4:4:4"),
            ("gray", "L", 93, "4:2:0"),
            ("alpha", "RGBA", (240, 64, 32, 128), "4:2:0"),
        ]:
            name = f"{label}-{width}x{height}.avif"
            output = BytesIO()
            Image.new(mode, size, color).save(output, format="AVIF", subsampling=subsampling,
                                             quality=97, speed=8, max_threads=1)
            data["/" + name] = ("image/avif", output.getvalue())
            expected = (93, 93, 93, 255) if mode == "L" else (*RED, 255) if mode == "RGB" else color
            checks.append((name, size, None, expected))

    for index, order in enumerate(("0123", "1032", "3210", "2301", "0213", "2031", "3120", "1302"), 1):
        name = f"orient{index}.avif"
        if "/" + name in data:
            continue
        metadata = Image.Exif()
        metadata[274] = index
        output = BytesIO()
        pattern().save(output, format="AVIF", quality=98, speed=8, max_threads=1, exif=metadata,
                       subsampling="4:4:4")
        data["/" + name] = ("image/avif", output.getvalue())
        checks.append((name, (64, 32) if index < 5 else (32, 64), order, None))

    with tempfile.TemporaryDirectory(prefix="rub-avif-") as folder:
        for depth in (10, 12):
            path = Path(folder) / f"depth{depth}.avif"
            subprocess.run([str(ffmpeg), "-nostdin", "-loglevel", "error", "-i", "pipe:0",
                            "-c:v", "libaom-av1", "-threads", "1", "-cpu-used", "8",
                            "-pix_fmt", f"yuv420p{depth}le", "-still-picture", "1",
                            "-crf", "10", str(path)], input=data["/quad.png"][1],
                           check=True, timeout=20)
            data["/" + path.name] = ("image/avif", path.read_bytes())
            checks.append((path.name, (64, 32), "0123", None))
    return checks
