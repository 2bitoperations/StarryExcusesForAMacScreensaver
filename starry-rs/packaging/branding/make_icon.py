"""Draw the Starry Night app icon (pixel art on a 32x32 grid).

Writes starry.ico (16/24/32/48/64/128/256) and starry.png (256) next to
this script. Regenerate with:

    uv run --with pillow python starry-rs/packaging/branding/make_icon.py
"""

import random
from pathlib import Path

from PIL import Image, ImageDraw

GRID = 32
SKY_TOP, SKY_BOTTOM = (6, 8, 28), (28, 18, 58)
BUILDING = (10, 10, 16)
WINDOW = (255, 214, 120)
BEACON = (255, 40, 40)
MOON_LIT, MOON_DARK = (236, 232, 220), (40, 40, 56)

# (x, width, height) on the 32-wide grid; the tallest carries the beacon.
BUILDINGS = [(0, 6, 10), (5, 5, 15), (10, 7, 21), (17, 4, 12), (21, 6, 17), (27, 5, 9)]


def draw() -> Image.Image:
    rng = random.Random(42)
    img = Image.new("RGBA", (GRID, GRID))
    px = img.load()
    for y in range(GRID):
        t = y / (GRID - 1)
        c = tuple(round(a + (b - a) * t) for a, b in zip(SKY_TOP, SKY_BOTTOM))
        for x in range(GRID):
            px[x, y] = (*c, 255)

    # Stars, kept above the skyline.
    for _ in range(14):
        x, y = rng.randrange(GRID), rng.randrange(0, 12)
        px[x, y] = (*rng.choice([(200, 200, 255), (255, 220, 255), (180, 220, 255)]), 255)

    # Waxing crescent moon: lit disc minus a shifted dark disc.
    cx, cy, r = 23.5, 6.5, 4.6
    for y in range(GRID):
        for x in range(GRID):
            if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
                dark = (x - cx + 2.2) ** 2 + (y - cy) ** 2 <= r * r
                px[x, y] = (*(MOON_DARK if dark else MOON_LIT), 255)

    d = ImageDraw.Draw(img)
    for bx, bw, bh in BUILDINGS:
        d.rectangle([bx, GRID - bh, bx + bw - 1, GRID - 1], fill=BUILDING)
        for wy in range(GRID - bh + 2, GRID - 1, 2):
            for wx in range(bx + 1, bx + bw - 1, 2):
                if rng.random() < 0.45:
                    px[wx, wy] = (*WINDOW, 255)
    bx, bw, bh = max(BUILDINGS, key=lambda b: b[2])
    px[bx + bw // 2, GRID - bh - 1] = (*BEACON, 255)
    return img


def draw_wide_tile(icon: Image.Image) -> Image.Image:
    wide = Image.new("RGBA", (310, 150))
    px = wide.load()
    for y in range(150):
        t = y / 149
        c = tuple(round(a + (b - a) * t) for a, b in zip(SKY_TOP, SKY_BOTTOM))
        for x in range(310):
            px[x, y] = (*c, 255)
    tile = icon.resize((150, 150), Image.NEAREST)
    wide.paste(tile, ((310 - 150) // 2, 0), tile)
    return wide


def main() -> None:
    out = Path(__file__).resolve().parent
    icon = draw()
    big = icon.resize((256, 256), Image.NEAREST)
    big.save(out / "starry.png")
    big.save(out / "starry.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])

    msix_dir = out / "msix"
    msix_dir.mkdir(exist_ok=True)
    for filename, size in (
        ("StoreLogo.png", 50),
        ("Square44x44Logo.png", 44),
        ("Square150x150Logo.png", 150),
    ):
        icon.resize((size, size), Image.NEAREST).save(msix_dir / filename)
    draw_wide_tile(icon).save(msix_dir / "Wide310x150Logo.png")


if __name__ == "__main__":
    main()
