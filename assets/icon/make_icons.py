"""Builds every RUB icon from the 32x32 pixel-art master `ruby32.png`.

The master was made with Codex (GPT-6.2 Sol, image generation tool) and snapped
to a 32x32 grid. Run this after changing it:

    python assets/icon/make_icons.py

Outputs (all committed):
  incognito32.png, mobile32.png   window-kind variants (palette swap / phone badge)
  rub.ico                         exe icon (16-256 px), also used by the installer
  linux/rub-<size>.png            hicolor icons for the Linux packages
  ui/shared/rub.png, rub16.png    logo on internal pages and tabs
"""

from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
LINUX_SIZES = [16, 24, 32, 48, 64, 128, 256, 512]

# ruby -> amethyst for incognito windows
PURPLE = {
    (0x3A, 0x06, 0x10): (0x1B, 0x10, 0x33),
    (0xFF, 0x4B, 0x83): (0xC4, 0xB5, 0xFD),
    (0xFF, 0x23, 0x45): (0xA7, 0x8B, 0xFA),
    (0xE0, 0x11, 0x5F): (0x8B, 0x5C, 0xF6),
    (0xD0, 0x10, 0x2A): (0x7C, 0x3A, 0xED),
    (0xA6, 0x03, 0x2F): (0x5B, 0x21, 0xB6),
}

PHONE = [  # 10 x 15, bottom-right badge for mobile windows
    ".########.",
    "#wwwwwwww#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wssssssw#",
    "#wwwwwwww#",
    "#www##www#",
    "#wwwwwwww#",
    ".########.",
]
PHONE_COLORS = {"#": (0x11, 0x18, 0x27), "w": (0xF3, 0xF4, 0xF6), "s": (0x38, 0xBD, 0xF8)}


def variants(master: Image.Image):
    inc = master.copy()
    px = inc.load()
    for y in range(32):
        for x in range(32):
            r, g, b, a = px[x, y]
            if a and (r, g, b) in PURPLE:
                px[x, y] = PURPLE[(r, g, b)] + (a,)
    mob = master.copy()
    px = mob.load()
    ox, oy = 32 - len(PHONE[0]), 32 - len(PHONE)
    for j, row in enumerate(PHONE):
        for i, ch in enumerate(row):
            if ch in PHONE_COLORS:
                px[ox + i, oy + j] = PHONE_COLORS[ch] + (255,)
    return inc, mob


def scaled(master: Image.Image, size: int) -> Image.Image:
    """Crisp nearest-neighbour for multiples of 32, area-averaged otherwise."""
    if size % 32 == 0:
        return master.resize((size, size), Image.NEAREST)
    big = master.resize((32 * 8, 32 * 8), Image.NEAREST)
    return big.resize((size, size), Image.BOX)


def main():
    master = Image.open(HERE / "ruby32.png").convert("RGBA")
    inc, mob = variants(master)
    inc.save(HERE / "incognito32.png")
    mob.save(HERE / "mobile32.png")
    imgs = [scaled(master, s) for s in ICO_SIZES]
    imgs[-1].save(HERE / "rub.ico", format="ICO", sizes=[(s, s) for s in ICO_SIZES], append_images=imgs[:-1])
    out = HERE / "linux"
    out.mkdir(exist_ok=True)
    for s in LINUX_SIZES:
        scaled(master, s).save(out / f"rub-{s}.png")
    ui = HERE.parent.parent / "ui" / "shared"
    scaled(master, 64).save(ui / "rub.png")
    scaled(master, 16).save(ui / "rub16.png")
    print("icons written to", HERE)


if __name__ == "__main__":
    main()
