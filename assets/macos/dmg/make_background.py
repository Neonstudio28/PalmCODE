#!/usr/bin/env python3
"""Draw the installer window's background: assets/macos/dmg/background.tiff.

The window is 407 x 564 points, Palm on top and Applications below. Above the
fold sit faint tiles wearing the marks of the coding agents Palm stands among
(Claude Code, Cursor, Codex, GitHub Copilot, Grok Build), with the middle one
left open for Palm's icon; below it a dithered fade funnels into a pixel
chevron that points down at Applications. The TIFF holds a 1x and a 2x image.

    python3 assets/macos/dmg/make_background.py      (needs Pillow, tiffutil and cargo)

The marks are Lobe Icons SVGs from assets/providers, drawn by Palm's own SVG
renderer (examples/render_svg.rs).
"""

import os
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFilter

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".."))

W, H = 407, 564
FOLD = 280
# Icon centres, matched by scripts/dmg_layout.py.
APP = (203, 148)
APPS = (203, 428)

TOP = (245, 245, 245)
BOTTOM = (236, 236, 236)
TILE = (251, 251, 251)
MARK = (226, 226, 226)
DOT = (198, 198, 198)
INK = (17, 17, 17)

# Tiles: centre, mark, and where the mark sits (points). The top row runs off
# the window's edge, so its marks sit in the part that shows. The middle of the
# second row is Palm's.
TILES = [
    ((64, 9), "codex", (64, 30)),
    ((203, 9), "githubcopilot", (203, 30)),
    ((342, 9), "grok", (342, 30)),
    ((64, 148), "claudecode", (64, 148)),
    ((342, 148), "cursor", (342, 148)),
]
TILE_SIZE, TILE_RADIUS, MARK_SIZE = 112, 28, 50

# Three chevrons, each starting where the one above it meets.
CHEVRON = [
    "X.....X",
    ".X...X.",
    "..X.X..",
    "X..X..X",
    ".X...X.",
    "..X.X..",
    "X..X..X",
    ".X...X.",
    "..X.X..",
    "...X...",
]
CHEV_CELL = 4
CHEV_LEFT, CHEV_TOP = 189, 292

BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]

def draw(scale: int, marks: dict[str, Image.Image]) -> Image.Image:
    """The background at `scale`, with each mark's alpha mask at that scale."""
    s = scale
    img = Image.new("RGB", (W * s, H * s), BOTTOM)
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, W * s - 1, FOLD * s - 1], fill=TOP)

    # A soft glow where Palm's icon sits.
    glow = Image.new("L", img.size, 0)
    ImageDraw.Draw(glow).ellipse([(APP[0] - 92) * s, (APP[1] - 92) * s, (APP[0] + 92) * s, (APP[1] + 92) * s], fill=22)
    glow = glow.filter(ImageFilter.GaussianBlur(28 * s))
    img.paste(Image.new("RGB", img.size, (255, 255, 255)), mask=glow)

    # Tiles, drawn 4x larger and scaled down for smooth corners and shadows.
    ss = 4 * s
    layer = Image.new("RGBA", (W * ss, FOLD * ss), (0, 0, 0, 0))
    shadow = Image.new("L", layer.size, 0)
    sd, ld = ImageDraw.Draw(shadow), ImageDraw.Draw(layer)
    for (cx, cy), _, _ in TILES:
        x0, y0 = (cx - TILE_SIZE / 2) * ss, (cy - TILE_SIZE / 2) * ss
        x1, y1 = x0 + TILE_SIZE * ss, y0 + TILE_SIZE * ss
        sd.rounded_rectangle([x0, y0 + 4 * ss, x1, y1 + 4 * ss], TILE_RADIUS * ss, fill=18)
        ld.rounded_rectangle([x0, y0, x1, y1], TILE_RADIUS * ss, fill=TILE + (255,), outline=(255, 255, 255, 255), width=ss)
    shadow = shadow.filter(ImageFilter.GaussianBlur(10 * ss))
    top = img.crop((0, 0, W * s, FOLD * s)).resize(layer.size)
    top.paste(Image.new("RGB", layer.size, (0, 0, 0)), mask=shadow)
    top.paste(layer, mask=layer)
    img.paste(top.resize((W * s, FOLD * s), Image.LANCZOS), (0, 0))
    d = ImageDraw.Draw(img)

    # The marks, faint, in their tiles.
    for _, name, (mx, my) in TILES:
        x, y = round(mx - MARK_SIZE / 2) * s, round(my - MARK_SIZE / 2) * s
        mask = marks[name]
        img.paste(Image.new("RGB", mask.size, MARK), (x, y), mask=mask)

    # The fold: a hairline, then a faint shade below it.
    d.rectangle([0, FOLD * s, W * s - 1, FOLD * s + max(1, s // 2) - 1], fill=(222, 222, 222))
    for k in range(6 * s):
        shade = round(8 * (1 - k / (6 * s)))
        c = tuple(v - shade for v in BOTTOM)
        y = FOLD * s + max(1, s // 2) + k
        d.line([0, y, W * s - 1, y], fill=c)

    # The dither: dense under the fold, narrowing to the chevron's point.
    chev_w = len(CHEVRON[0]) * CHEV_CELL
    ink = {
        (CHEV_LEFT + i * CHEV_CELL, CHEV_TOP + j * CHEV_CELL)
        for j, row in enumerate(CHEVRON)
        for i, ch in enumerate(row)
        if ch == "X"
    }

    def near_ink(x: int, y: int) -> bool:
        # A dot touching a chevron pixel would blur its edge.
        return any(cx - 2 <= x + 1 and x <= cx + CHEV_CELL + 1 and cy - 2 <= y + 1 and y <= cy + CHEV_CELL + 1 for cx, cy in ink)

    pitch, dot = 3, 2
    depth = 116
    centre = CHEV_LEFT + chev_w / 2
    for gy in range(FOLD + 3, FOLD + depth, pitch):
        t = (gy - FOLD) / depth
        half = 178 * (1 - t) ** 1.8 + 8
        for gx in range(1, W - 2, pitch):
            u = abs(gx + dot / 2 - centre) / half
            if u >= 1:
                continue
            density = (1 - t) ** 1.1 * (1 - u) ** 0.5
            if density * 16 <= BAYER[(gy // pitch) % 4][(gx // pitch) % 4] + 0.5:
                continue
            if near_ink(gx, gy):
                continue
            d.rectangle([gx * s, gy * s, (gx + dot) * s - 1, (gy + dot) * s - 1], fill=DOT)

    # The chevron.
    for j, row in enumerate(CHEVRON):
        for i, ch in enumerate(row):
            if ch == "X":
                x, y = (CHEV_LEFT + i * CHEV_CELL) * s, (CHEV_TOP + j * CHEV_CELL) * s
                d.rectangle([x, y, x + CHEV_CELL * s - 1, y + CHEV_CELL * s - 1], fill=INK)

    return img


def main() -> None:
    here = os.path.dirname(os.path.abspath(__file__))
    out = os.path.join(here, "background.tiff")
    subprocess.run(["cargo", "build", "--release", "--quiet", "--example", "render_svg"], cwd=REPO, check=True)
    render = os.path.join(REPO, "target", "release", "examples", "render_svg")
    with tempfile.TemporaryDirectory() as tmp:

        def marks(scale: int) -> dict[str, Image.Image]:
            out = {}
            for _, name, _ in TILES:
                png = os.path.join(tmp, f"{name}@{scale}x.png")
                svg = os.path.join(REPO, "assets", "providers", f"{name}.svg")
                subprocess.run([render, svg, png, str(MARK_SIZE * scale)], check=True)
                out[name] = Image.open(png).getchannel("A")
            return out

        one, two = os.path.join(tmp, "background.png"), os.path.join(tmp, "background@2x.png")
        draw(1, marks(1)).save(one, dpi=(72, 72))
        retina = draw(2, marks(2))
        retina.save(two, dpi=(144, 144))
        if len(sys.argv) > 1:
            retina.save(sys.argv[1])
        subprocess.run(["tiffutil", "-cathidpicheck", one, two, "-out", out], check=True, capture_output=True)
    print(out)


if __name__ == "__main__":
    main()
