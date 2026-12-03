"""Build Palm's app icon from the logo artwork (assets/brand/palm-logo-source.png):
the white palm is lifted off its black field and set on a macOS squircle."""
import os
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageOps

here = os.path.dirname(os.path.abspath(__file__))
out_dir = sys.argv[1] if len(sys.argv) > 1 else here
src = Image.open(os.path.join(here, "palm-logo-source.png")).convert("L")

# White-on-black art: luminance is the mark's alpha.
mask = src.point(lambda v: 0 if v < 40 else (255 if v > 215 else int((v - 40) * 255 / 175)))
mask = mask.crop(mask.getbbox())

SS = 4
N = 1024 * SS
inset = 100 * SS  # 824px artwork on a 1024 canvas (Apple's grid)

def squircle(size, inset):
    m = Image.new("L", (size, size), 0)
    side = size - 2 * inset
    ImageDraw.Draw(m).rounded_rectangle([inset, inset, size - inset, size - inset], radius=side * 0.225, fill=255)
    return m

grad = Image.new("RGBA", (N, N))
gd = ImageDraw.Draw(grad)
for y in range(N):
    v = int(26 - 22 * y / N)
    gd.line([(0, y), (N, y)], fill=(v, v, v + 1, 255))
shape = squircle(N, inset)
icon = Image.new("RGBA", (N, N), (0, 0, 0, 0))
icon.paste(grad, (0, 0), shape)
rim = shape.filter(ImageFilter.FIND_EDGES).point(lambda a: 40 if a else 0)
rim_layer = Image.new("RGBA", (N, N), (255, 255, 255, 0))
rim_layer.putalpha(rim)
icon = Image.alpha_composite(icon, rim_layer)

# Fit the mark to ~60% of the artwork, optically centred.
art = N - 2 * inset
target = art * 0.60
scale = target / max(mask.size)
mw, mh = int(mask.width * scale), int(mask.height * scale)
mark_mask = mask.resize((mw, mh), Image.LANCZOS)
mark = Image.new("RGBA", (mw, mh), (255, 255, 255, 255))
mark.putalpha(mark_mask)
layer = Image.new("RGBA", (N, N), (0, 0, 0, 0))
layer.paste(mark, ((N - mw) // 2, (N - mh) // 2 + 4 * SS), mark)
icon = Image.alpha_composite(icon, layer).resize((1024, 1024), Image.LANCZOS)

iconset = os.path.join(out_dir, "Palm.iconset")
os.makedirs(iconset, exist_ok=True)
for size in (16, 32, 128, 256, 512):
    icon.resize((size, size), Image.LANCZOS).save(os.path.join(iconset, f"icon_{size}x{size}.png"))
    icon.resize((size * 2, size * 2), Image.LANCZOS).save(os.path.join(iconset, f"icon_{size}x{size}@2x.png"))
icon.save(os.path.join(out_dir, "Palm-1024.png"))
with open(os.path.join(out_dir, "Palm-256.rgba"), "wb") as f:
    f.write(icon.resize((256, 256), Image.LANCZOS).tobytes())
print("ok")

# ---- Clear variant ---------------------------------------------------------------
# macOS 26's "Clear" icon look: a frosted, see-through glass squircle with a
# bright specular rim, and the mark in milky white. The Dock shows whatever
# is behind it through the translucent body.
glass = Image.new("RGBA", (N, N), (0, 0, 0, 0))
body = Image.new("RGBA", (N, N))
bd = ImageDraw.Draw(body)
for y in range(N):
    t = y / N
    a = int(70 - 38 * t)  # brighter at the top, like light falling on glass
    bd.line([(0, y), (N, y)], fill=(255, 255, 255, a))
glass.paste(body, (0, 0), shape)

# Specular rim: a thin bright edge, strongest along the top-left.
edge = shape.filter(ImageFilter.FIND_EDGES).filter(ImageFilter.MaxFilter(5)).filter(ImageFilter.GaussianBlur(2 * SS))
light = Image.new("L", (N, N))
ld = ImageDraw.Draw(light)
for y in range(N):
    ld.line([(0, y), (N, y)], fill=int(255 - 150 * (y / N)))
rim_alpha = Image.composite(light, Image.new("L", (N, N), 0), edge.point(lambda v: 255 if v > 8 else 0))
rim_alpha = Image.eval(rim_alpha, lambda v: int(v * 0.85))
rim_alpha = Image.composite(rim_alpha, Image.new("L", (N, N), 0), shape)
rim = Image.new("RGBA", (N, N), (255, 255, 255, 0))
rim.putalpha(rim_alpha)
glass = Image.alpha_composite(glass, rim)

# A soft inner glow just inside the rim gives the slab some thickness.
inner = shape.filter(ImageFilter.GaussianBlur(28 * SS))
inner = ImageOps.invert(inner)
inner = Image.composite(inner.point(lambda v: int(v * 0.35)), Image.new("L", (N, N), 0), shape)
glow = Image.new("RGBA", (N, N), (255, 255, 255, 0))
glow.putalpha(inner)
glass = Image.alpha_composite(glass, glow)

# The mark: milky white with a faint drop shadow so it reads on any wallpaper.
mark_c = Image.new("RGBA", (mw, mh), (255, 255, 255, 0))
mark_c.putalpha(mark_mask.point(lambda v: int(v * 0.94)))
shadow = Image.new("RGBA", (mw, mh), (0, 0, 0, 0))
shadow.putalpha(mark_mask.point(lambda v: int(v * 0.22)))
mlayer = Image.new("RGBA", (N, N), (0, 0, 0, 0))
pos = ((N - mw) // 2, (N - mh) // 2 + 4 * SS)
slayer = Image.new("RGBA", (N, N), (0, 0, 0, 0))
slayer.paste(shadow, (pos[0], pos[1] + 10 * SS), shadow)
slayer = slayer.filter(ImageFilter.GaussianBlur(10 * SS))
mlayer.paste(mark_c, pos, mark_c)
clear = Image.alpha_composite(Image.alpha_composite(glass, slayer), mlayer).resize((1024, 1024), Image.LANCZOS)

clearset = os.path.join(out_dir, "PalmClear.iconset")
os.makedirs(clearset, exist_ok=True)
for size in (16, 32, 128, 256, 512):
    clear.resize((size, size), Image.LANCZOS).save(os.path.join(clearset, f"icon_{size}x{size}.png"))
    clear.resize((size * 2, size * 2), Image.LANCZOS).save(os.path.join(clearset, f"icon_{size}x{size}@2x.png"))
clear.save(os.path.join(out_dir, "Palm-Clear-1024.png"))

# Icon Composer layers (for builds with Xcode 26's actool): the bare mark.
icon_dir = os.path.join(out_dir, "Palm.icon", "Assets")
os.makedirs(icon_dir, exist_ok=True)
bare = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
mark_1k = mark.resize((mw // SS, mh // SS), Image.LANCZOS)
bare.paste(mark_1k, ((1024 - mark_1k.width) // 2, (1024 - mark_1k.height) // 2 + 4), mark_1k)
bare.save(os.path.join(icon_dir, "palm-mark.png"))
print("clear ok")
