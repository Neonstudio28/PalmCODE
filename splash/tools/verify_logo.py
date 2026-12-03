#!/usr/bin/env python3
"""Verify splash/src/palm-logo.svg against the brand raster.

Metrics: IoU of the filled silhouette, symmetric boundary deviation, and
fitted-path vs source 50% contour deviation. Also writes QA overlays.
"""
from __future__ import annotations

import json
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "assets/brand/palm-logo-source.png"
SVG = ROOT / "splash/src/palm-logo.svg"
QA = ROOT / "splash/tools/qa"
SS = 8

sys.path.insert(0, str(Path(__file__).resolve().parent))
import trace_logo as T


def parse_path(d: str, subsamples: int = 400):
    """Parse the M/C/Z subset emitted by trace_logo.py."""
    toks = re.findall(r"[MCZ]|-?\d+(?:\.\d+)?", d)
    i = 0
    polys, cur = [], None
    while i < len(toks):
        t = toks[i]
        if t == "M":
            if cur:
                polys.append(np.array(cur))
            cur = [np.array([float(toks[i + 1]), float(toks[i + 2])])]
            i += 3
        elif t == "C":
            p0 = cur[-1]
            p1 = np.array([float(toks[i + 1]), float(toks[i + 2])])
            p2 = np.array([float(toks[i + 3]), float(toks[i + 4])])
            p3 = np.array([float(toks[i + 5]), float(toks[i + 6])])
            for tt in np.linspace(1 / subsamples, 1, subsamples):
                mt = 1 - tt
                cur.append((mt ** 3) * p0 + 3 * (mt ** 2) * tt * p1
                           + 3 * mt * (tt ** 2) * p2 + (tt ** 3) * p3)
            i += 7
        elif t == "Z":
            if cur:
                cur.append(cur[0])
                polys.append(np.array(cur))
                cur = None
            i += 1
        else:
            i += 1
    if cur:
        polys.append(np.array(cur))
    return polys


def rasterize(polys, viewbox, origin, size, ss=SS):
    """Render local path coords back into the source-pixel frame at 1:1."""
    ox, oy = origin
    w, h = int(round(size[0] * ss)), int(round(size[1] * ss))
    im = Image.new("L", (w, h), 0)
    dr = ImageDraw.Draw(im)
    for p in polys:
        pts = [(x * ss + ox * ss, y * ss + oy * ss) for x, y in p]
        dr.polygon(pts, fill=255)
    return im.resize(size, Image.LANCZOS)


def boundary(mask):
    m = mask.astype(bool)
    b = np.zeros_like(m)
    b[1:, :] |= m[1:, :] & ~m[:-1, :]
    b[:-1, :] |= m[:-1, :] & ~m[1:, :]
    b[:, 1:] |= m[:, 1:] & ~m[:, :-1]
    b[:, :-1] |= m[:, :-1] & ~m[:, 1:]
    return b


def nearest_distances(A, B, chunk=256):
    out = []
    for i in range(0, len(A), chunk):
        q = A[i:i + chunk]
        dd = np.sqrt(((q[:, None, :] - B[None, :, :]) ** 2).sum(2)).min(1)
        out.append(dd)
    return np.concatenate(out)


def boundary_distance(a, b):
    A = np.column_stack(np.where(a)[::-1]).astype(float)
    B = np.column_stack(np.where(b)[::-1]).astype(float)
    fwd = nearest_distances(A, B)
    rev = nearest_distances(B, A)
    return np.concatenate([fwd, rev]), fwd, rev


def main():
    QA.mkdir(exist_ok=True)
    meta = json.loads((QA / "geometry.json").read_text())
    origin = meta["origin"]

    src = Image.open(SRC).convert("L")
    src_a = np.asarray(src, dtype=np.uint8)
    src_m = src_a >= 128

    root = ET.parse(SVG).getroot()
    vb = [float(v) for v in root.get("viewBox").split()]
    d = root.find("{http://www.w3.org/2000/svg}path").get("d")
    polys = parse_path(d)
    size = src.size
    im = rasterize(polys, vb, origin, size)
    a = np.asarray(im) / 255.0
    out_m = a >= 0.5

    inter = np.logical_and(src_m, out_m).sum()
    union = np.logical_or(src_m, out_m).sum()
    sym = np.logical_xor(src_m, out_m).sum()
    perimeter = boundary(src_m).sum()
    print(f"viewBox {vb}  origin {origin}")
    print(f"IoU {inter / union:.5f}  sym-diff {sym} px  "
          f"(~{sym / perimeter:.3f} px per boundary px)")
    print(f"area src {src_m.sum()}  svg {out_m.sum()}  delta {out_m.sum() - src_m.sum()}")
    ys, xs = np.where(src_m)
    print(f"source pixel bbox ({xs.min()},{ys.min()})-({xs.max()},{ys.max()})")

    dist, fwd, rev = boundary_distance(boundary(src_m), boundary(out_m))
    print(f"boundary distance: mean {dist.mean():.3f}  p95 {np.quantile(dist,.95):.3f}  "
          f"max {dist.max():.3f} px  (src->svg max {fwd.max():.2f}, svg->src max {rev.max():.2f})")

    diff = np.abs(a - src_a / 255.0)
    print(f"coverage abs error: mean {diff.mean():.5f}  p99 {np.quantile(diff, 0.99):.4f}  "
          f"max {diff.max():.3f}")

    # Directional fit error: source 50% contour vs emitted path.
    g = np.asarray(src, dtype=np.float64)
    loops = [l for l in T.trace_isocontours(g, T.LEVEL) if abs(T.signed_area(l)) > 20]
    flat = np.vstack(polys) + np.array(origin)
    contour = np.vstack(loops)
    d_fit = nearest_distances(contour, flat, chunk=500)
    print(f"source contour -> path: mean {d_fit.mean():.3f}  p95 {np.quantile(d_fit,.95):.3f}  "
          f"max {d_fit.max():.3f} px")
    d_rev = nearest_distances(flat, contour, chunk=500)
    print(f"path -> source contour: mean {d_rev.mean():.3f}  p95 {np.quantile(d_rev,.95):.3f}  "
          f"max {d_rev.max():.3f} px")

    # Overlay: source-only white, path-only red, both green.
    ov = np.zeros((size[1], size[0], 3), dtype=np.uint8)
    ov[src_m] = [255, 255, 255]
    ov[out_m] = [255, 40, 40]
    ov[np.logical_and(src_m, out_m)] = [40, 255, 40]
    Image.fromarray(ov).save(QA / "overlay.png")
    Image.fromarray((255 * (1 - np.clip(diff * 3, 0, 1))).astype(np.uint8)).save(QA / "diff.png")
    im.save(QA / "render.png")

    # Cinematic preview: cream mark on a near-black field.
    fg = Image.new("RGB", size, (247, 244, 236))
    bg = Image.new("RGB", size, (7, 9, 11))
    Image.composite(fg, bg, im).save(QA / "preview.png")


if __name__ == "__main__":
    main()
