"""Palm IDE's artwork, made from Palm's own logo (assets/brand).

    python3 ide/brand.py <out-dir>

writes:
  letterpress-{light,dark,hcLight,hcDark}.svg   the logo in an empty editor
  code-icon.svg                                 the app icon inside the window
  document.icns                                 the icon for files Palm IDE opens

Each SVG carries its artwork as an embedded PNG, so nothing is loaded from
outside the app.
"""

import base64
import io
import os
import shutil
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFilter

here = os.path.dirname(os.path.abspath(__file__))
brand = os.path.join(here, "..", "assets", "brand")
out = sys.argv[1]
os.makedirs(out, exist_ok=True)

mark = Image.open(os.path.join(brand, "Palm.icon", "Assets", "palm-mark.png")).convert("RGBA")
mark = mark.crop(mark.getbbox())
alpha = mark.getchannel("A")


def png_uri(img):
    buf = io.BytesIO()
    img.save(buf, "PNG", optimize=True)
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()


def tinted(rgb, opacity=1.0, size=512):
    """The mark alone, in one colour, fitted to a square."""
    w, h = mark.size
    scale = size / max(w, h)
    a = alpha.resize((max(1, round(w * scale)), max(1, round(h * scale))), Image.LANCZOS)
    if opacity < 1:
        a = a.point(lambda v: int(v * opacity))
    layer = Image.new("RGBA", (size, size), rgb + (0,))
    solid = Image.new("RGBA", a.size, rgb + (255,))
    solid.putalpha(a)
    layer.alpha_composite(solid, ((size - a.size[0]) // 2, (size - a.size[1]) // 2))
    return layer


def svg(img, w, h):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" '
        f'width="{w}" height="{h}" viewBox="0 0 {w} {h}">'
        f'<image width="{w}" height="{h}" xlink:href="{png_uri(img)}" href="{png_uri(img)}"/></svg>\n'
    )


# The empty-editor logo, quiet like Cursor's: a soft grey mark.
letterpress = {
    "letterpress-light.svg": ((0, 0, 0), 0.16),
    "letterpress-dark.svg": ((255, 255, 255), 0.16),
    "letterpress-hcLight.svg": ((0, 0, 0), 0.6),
    "letterpress-hcDark.svg": ((255, 255, 255), 0.6),
}
for name, (rgb, opacity) in letterpress.items():
    with open(os.path.join(out, name), "w") as f:
        f.write(svg(tinted(rgb, opacity), 512, 512))

# The app icon as the window shows it.
icon = Image.open(os.path.join(brand, "Palm-1024.png")).convert("RGBA").resize((256, 256), Image.LANCZOS)
with open(os.path.join(out, "code-icon.svg"), "w") as f:
    f.write(svg(icon, 256, 256))


def document(size):
    """A white page with a folded corner and Palm's mark."""
    ss = 4
    n = size * ss
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    left, right = round(n * 0.19), round(n * 0.81)
    top, bottom = round(n * 0.08), round(n * 0.92)
    fold = round(n * 0.17)
    page = [(left, top), (right - fold, top), (right, top + fold), (right, bottom), (left, bottom)]
    shadow = Image.new("L", (n, n), 0)
    ImageDraw.Draw(shadow).polygon([(x, y + ss * 2) for x, y in page], fill=70)
    shadow = shadow.filter(ImageFilter.GaussianBlur(ss * 3))
    img.alpha_composite(Image.merge("RGBA", (Image.new("L", (n, n), 0),) * 3 + (shadow,)))
    d = ImageDraw.Draw(img)
    d.polygon(page, fill=(252, 252, 253, 255), outline=(206, 206, 210, 255), width=ss)
    d.polygon([(right - fold, top), (right - fold, top + fold), (right, top + fold)], fill=(226, 226, 230, 255), outline=(206, 206, 210, 255), width=ss)
    m = tinted((24, 24, 26), 1.0, round(n * 0.36))
    img.alpha_composite(m, ((n - m.size[0]) // 2, round(n * 0.40)))
    return img.resize((size, size), Image.LANCZOS)


iconset = tempfile.mkdtemp(suffix=".iconset")
for base in (16, 32, 128, 256, 512):
    document(base).save(os.path.join(iconset, f"icon_{base}x{base}.png"))
    document(base * 2).save(os.path.join(iconset, f"icon_{base}x{base}@2x.png"))
subprocess.run(["iconutil", "-c", "icns", iconset, "-o", os.path.join(out, "document.icns")], check=True)
shutil.rmtree(iconset)
print("Palm IDE artwork in", out)
