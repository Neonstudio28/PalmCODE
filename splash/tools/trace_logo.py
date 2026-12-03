#!/usr/bin/env python3
"""Trace the Palm brand mark from its raster source into a clean SVG.

Pipeline:
  1. Marching squares at 50% luminance -> sub-pixel closed contours.
  2. Detect the sharp tips (and the small kink on the trunk's left edge).
  3. Fit each smooth side with a clamped cubic B-spline, using the fewest
     spans that stay within tolerance, then convert exactly to cubic Beziers.

Output: splash/src/palm-logo.svg
"""
from __future__ import annotations

import math
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "assets/brand/palm-logo-source.png"
OUT_SVG = ROOT / "splash/src/palm-logo.svg"

LEVEL = 127.5          # 50% coverage
FIT_TOL = 1.2          # px, against the smoothed 50% contour
SMOOTH_SIGMA = 0.8     # px, along the contour
MARGIN_FRAC = 0.02     # 2% of the longest side, on every side


# --------------------------------------------------------------------------
# Marching squares
# --------------------------------------------------------------------------

def trace_isocontours(img: np.ndarray, level: float):
    """Return closed iso-contours in pixel-center coordinates."""
    h, w = img.shape
    pts: dict[tuple, tuple[float, float]] = {}
    segs: list[tuple[tuple, tuple]] = []

    def cross(key, p0, v0, p1, v1):
        t = (level - v0) / (v1 - v0)
        t = min(1.0, max(0.0, t))
        pts[key] = (p0[0] + t * (p1[0] - p0[0]), p0[1] + t * (p1[1] - p0[1]))

    for y in range(h - 1):
        a = img[y]
        b = img[y + 1]
        for x in range(w - 1):
            v = (a[x], a[x + 1], b[x + 1], b[x])
            if (v[0] >= level) == (v[1] >= level) == (v[2] >= level) == (v[3] >= level):
                continue
            ek = [("h", x, y), ("v", x + 1, y), ("h", x, y + 1), ("v", x, y)]
            ep = [((x, y), (x + 1, y)), ((x + 1, y), (x + 1, y + 1)),
                  ((x + 1, y + 1), (x, y + 1)), ((x, y + 1), (x, y))]
            order = []
            for i in range(4):
                j = (i + 1) % 4
                if (v[i] >= level) != (v[j] >= level):
                    key = ek[i]
                    if key not in pts:
                        cross(key, ep[i][0], v[i], ep[i][1], v[j])
                    order.append(key)
            if len(order) == 2:
                segs.append((order[0], order[1]))
            elif len(order) == 4:
                # Saddle: use the cell-center value to choose the pairing.
                if 0.25 * sum(v) >= level:
                    segs.extend(((order[0], order[3]), (order[1], order[2])))
                else:
                    segs.extend(((order[0], order[1]), (order[2], order[3])))

    adj: dict[tuple, list[tuple]] = {}
    for ka, kb in segs:
        adj.setdefault(ka, []).append(kb)
        adj.setdefault(kb, []).append(ka)

    visited: set[tuple] = set()
    loops = []
    for start in adj:
        if start in visited:
            continue
        loop = [start]
        visited.add(start)
        prev = None
        cur = start
        while True:
            nxts = [n for n in adj[cur] if n != prev]
            if not nxts:
                break
            nxt = nxts[0]
            if nxt == start or nxt in visited:
                break
            visited.add(nxt)
            loop.append(nxt)
            prev, cur = cur, nxt
        if len(loop) >= 3:
            loops.append(np.array([pts[k] for k in loop], dtype=float))
    return loops


def signed_area(p):
    x, y = p[:, 0], p[:, 1]
    return 0.5 * np.sum(x * np.roll(y, -1) - np.roll(x, -1) * y)


def resample_closed(p: np.ndarray, step: float = 0.5) -> np.ndarray:
    q = np.vstack([p, p[:1]])
    d = np.linalg.norm(np.diff(q, axis=0), axis=1)
    s = np.concatenate([[0.0], np.cumsum(d)])
    n = max(8, int(round(s[-1] / step)))
    t = np.linspace(0, s[-1], n, endpoint=False)
    out = np.empty((n, 2))
    out[:, 0] = np.interp(t, s, q[:, 0])
    out[:, 1] = np.interp(t, s, q[:, 1])
    return out


def smooth_closed(p: np.ndarray, sigma_px: float, ds: float = 0.5) -> np.ndarray:
    r = max(1, int(round(3 * sigma_px / ds)))
    k = np.arange(-r, r + 1)
    ker = np.exp(-0.5 * (k * ds / sigma_px) ** 2)
    ker /= ker.sum()
    n = len(p)
    out = np.empty_like(p)
    for c in range(2):
        ext = np.r_[p[-r:, c], p[:, c], p[:r, c]]
        out[:, c] = np.convolve(ext, ker, mode="same")[r:r + n]
    return out


def corner_indices(p: np.ndarray, turn_deg: float = 17.5, win: int = 4) -> list[int]:
    """Sharp and soft corners via multi-scale turn angle, with NMS."""
    n = len(p)
    ang = np.zeros(n)
    for i in range(n):
        v1 = p[i] - p[(i - win) % n]
        v2 = p[(i + win) % n] - p[i]
        n1, n2 = np.linalg.norm(v1), np.linalg.norm(v2)
        if n1 < 1e-9 or n2 < 1e-9:
            continue
        c = float(np.clip(np.dot(v1, v2) / (n1 * n2), -1, 1))
        ang[i] = math.degrees(math.acos(c))
    corners = []
    for i in range(n):
        if ang[i] < turn_deg:
            continue
        lo, hi = max(0, i - 12), min(n, i + 13)
        if ang[i] >= ang[lo:hi].max() - 1e-9:
            corners.append(i)
    return corners


def merge_close_corners(p: np.ndarray, corners: list[int],
                        min_gap_px: float = 10.0) -> list[int]:
    """Collapse duplicate detections around one sharp tip."""
    n = len(p)
    idxs = sorted(set(corners))
    if len(idxs) < 2:
        return idxs
    changed = True
    while changed and len(idxs) > 2:
        changed = False
        for k in range(len(idxs)):
            i, j = idxs[k], idxs[(k + 1) % len(idxs)]
            gap = min((j - i) % n, (i - j) % n) * 0.5
            if gap < min_gap_px:
                idxs.pop((k + 1) % len(idxs))
                changed = True
                break
    return idxs


# --------------------------------------------------------------------------
# Clamped cubic B-spline fitting, exact conversion to Beziers
# --------------------------------------------------------------------------

def basis(kv, degree: int, u, n: int):
    u = np.clip(np.atleast_1d(np.asarray(u, dtype=float)), 0.0, 1.0 - 1e-12)
    N = np.zeros((len(u), n))
    for i in range(n):
        N[:, i] = ((u >= kv[i]) & (u < kv[i + 1])).astype(float)
    for p in range(1, degree + 1):
        Nn = np.zeros_like(N)
        for i in range(n):
            d1 = kv[i + p] - kv[i]
            d2 = kv[i + p + 1] - kv[i + 1]
            if d1 > 0:
                Nn[:, i] += (u - kv[i]) / d1 * N[:, i]
            if d2 > 0:
                Nn[:, i] += (kv[i + p + 1] - u) / d2 * N[:, i + 1]
        N = Nn
    return N


def knots_for(m: int):
    nseg = m - 3
    inner = [k / nseg for k in range(1, nseg)]
    return np.array([0.0, 0.0, 0.0, 0.0] + inner + [1.0, 1.0, 1.0, 1.0])


def bspline_eval(P, kv, u):
    return basis(kv, 3, u, len(P)) @ P


def bspline_eval_deriv(P, kv, u):
    m = len(P)
    N = basis(kv[1:-1], 2, u, m - 1)
    Q = np.array([3.0 * (P[i + 1] - P[i]) / (kv[i + 4] - kv[i + 1])
                  for i in range(m - 1)])
    return N @ Q


def fit_side(target: np.ndarray, t0: np.ndarray, t1: np.ndarray, nseg: int):
    """Least-squares clamped cubic B-spline with fixed ends and end tangents."""
    m = nseg + 3
    d = np.linalg.norm(np.diff(target, axis=0), axis=1)
    s = np.r_[0.0, np.cumsum(d)]
    u = s / s[-1]
    kv = knots_for(m)
    N = basis(kv, 3, u, m)
    p0, pn = target[0], target[-1]
    n_int = m - 4
    P = np.zeros((m, 2))
    # Slightly emphasize the tips so the fit does not drift there.
    w = np.ones(len(u))
    w[:3] = w[-3:] = 1.5
    for coord in range(2):
        A = np.zeros((len(u), 2 + n_int))
        rhs = target[:, coord].copy()
        A[:, 0] = N[:, 1] * t0[coord]
        A[:, 1] = N[:, m - 2] * t1[coord]
        rhs -= N[:, 1] * p0[coord] + N[:, m - 2] * pn[coord]
        rhs -= N[:, 0] * p0[coord] + N[:, m - 1] * pn[coord]
        for k in range(n_int):
            A[:, 2 + k] = N[:, 2 + k]
        sol, *_ = np.linalg.lstsq(A * w[:, None], rhs * w, rcond=None)
        P[0, coord] = p0[coord]
        P[1, coord] = p0[coord] + sol[0] * t0[coord]
        P[m - 2, coord] = pn[coord] + sol[1] * t1[coord]
        P[m - 1, coord] = pn[coord]
        for k in range(n_int):
            P[2 + k, coord] = sol[2 + k]
    err = np.linalg.norm(bspline_eval(P, kv, u) - target, axis=1)
    return P, kv, err


def to_beziers(P, kv):
    out = []
    nseg = len(P) - 3
    for j in range(nseg):
        a, b = kv[3 + j], kv[4 + j]
        pa = bspline_eval(P, kv, a)[0]
        pb = bspline_eval(P, kv, b)[0]
        da = bspline_eval_deriv(P, kv, a)[0]
        db = bspline_eval_deriv(P, kv, b)[0]
        out.append(np.array([pa, pa + da * (b - a) / 3,
                             pb - db * (b - a) / 3, pb]))
    return out


def fit_loop(p: np.ndarray, tol: float = FIT_TOL, sigma: float = SMOOTH_SIGMA):
    dense = resample_closed(p, 0.5)
    soft = smooth_closed(dense, sigma_px=sigma)
    corners = merge_close_corners(dense, corner_indices(dense))
    if len(corners) < 2:
        corners = [0, int(np.argmax(np.linalg.norm(dense - dense[0], axis=1)))]
    corners = sorted(corners)

    def raw_tangent(i, forward):
        k = min(8, len(dense) - 2)
        v = dense[(i + k) % len(dense)] - dense[i] if forward else dense[(i - k) % len(dense)] - dense[i]
        return v / (np.linalg.norm(v) + 1e-12)

    curves = []
    m = len(corners)
    for k in range(m):
        i0 = corners[k]
        i1 = corners[(k + 1) % m]
        idx = np.arange(i0, i1 + 1) if i1 > i0 else np.r_[np.arange(i0, len(dense)), np.arange(0, i1 + 1)]
        target = soft[idx].copy()
        target[0] = dense[i0]
        target[-1] = dense[i1]
        if len(target) < 4:
            continue
        t0 = raw_tangent(i0, True)
        t1 = raw_tangent(i1, False)
        best = None
        for nseg in range(1, 7):
            P, kv, err = fit_side(target, t0, t1, nseg)
            mx = float(err.max())
            if best is None or mx < best[3]:
                best = (P, kv, nseg, mx)
            if mx <= tol:
                break
        P, kv, nseg, mx = best
        bz = to_beziers(P, kv)
        bz[0][0] = dense[i0]
        bz[-1][3] = dense[i1]
        curves.extend(bz)
    return curves


# --------------------------------------------------------------------------
# Geometry / output
# --------------------------------------------------------------------------

def bezier(c, t):
    mt = 1 - t
    return (mt ** 3) * c[0] + 3 * (mt ** 2) * t * c[1] + 3 * mt * (t ** 2) * c[2] + (t ** 3) * c[3]


def exact_bounds(curves):
    xs, ys = [], []
    for c in curves:
        xs.extend([c[0][0], c[3][0]])
        ys.extend([c[0][1], c[3][1]])
        for axis, out in ((0, xs), (1, ys)):
            a, b, cc, d = c[0][axis], c[1][axis], c[2][axis], c[3][axis]
            # derivative of cubic: 3[(b-a)(1-t)^2 + 2(c-b)(1-t)t + (d-c)t^2]
            qa = -a + 3 * b - 3 * cc + d
            qb = 2 * (a - 2 * b + cc)
            qc = b - a
            roots = []
            if abs(qa) < 1e-12:
                if abs(qb) > 1e-12:
                    roots = [-qc / qb]
            else:
                disc = qb * qb - 4 * qa * qc
                if disc >= 0:
                    sq = math.sqrt(disc)
                    roots = [(-qb + sq) / (2 * qa), (-qb - sq) / (2 * qa)]
            for t in roots:
                if 0 < t < 1:
                    out.append(bezier(c, t)[axis])
    return min(xs), min(ys), max(xs), max(ys)


def flatten(curves, n=48):
    out = []
    for c in curves:
        for t in np.linspace(1 / n, 1, n):
            out.append(bezier(c, t))
    return np.array(out)


def fmt(v: float) -> str:
    s = f"{v:.2f}"
    return "0.00" if s == "-0.00" else s


def curve_path(curves, ox, oy):
    parts = [f"M{fmt(curves[0][0][0] - ox)} {fmt(curves[0][0][1] - oy)}"]
    for c in curves:
        p1, p2, p3 = c[1], c[2], c[3]
        parts.append(
            f"C{fmt(p1[0] - ox)} {fmt(p1[1] - oy)} "
            f"{fmt(p2[0] - ox)} {fmt(p2[1] - oy)} "
            f"{fmt(p3[0] - ox)} {fmt(p3[1] - oy)}"
        )
    parts.append("Z")
    return "".join(parts)


def main():
    g = np.asarray(Image.open(SRC).convert("L"), dtype=np.float64)
    loops = [l for l in trace_isocontours(g, LEVEL) if abs(signed_area(l)) > 20]
    loops.sort(key=lambda l: -abs(signed_area(l)))
    print(f"contours: {len(loops)}")
    for i, l in enumerate(loops):
        print(f"  {i}: pts={len(l)} area={abs(signed_area(l)):.1f} "
              f"bbox=({l[:,0].min():.2f},{l[:,1].min():.2f})-({l[:,0].max():.2f},{l[:,1].max():.2f})")

    shapes = [fit_loop(l) for l in loops]
    all_curves = [c for shape in shapes for c in shape]

    x0, y0, x1, y1 = exact_bounds(all_curves)
    print(f"path bounds: {x0:.3f},{y0:.3f} -> {x1:.3f},{y1:.3f}  "
          f"({x1-x0:.3f} x {y1-y0:.3f})")
    raw = np.vstack(loops)
    print(f"contour bounds: {raw[:,0].min():.3f},{raw[:,1].min():.3f} -> "
          f"{raw[:,0].max():.3f},{raw[:,1].max():.3f}")

    margin = MARGIN_FRAC * max(x1 - x0, y1 - y0)
    vx, vy = x0 - margin, y0 - margin
    vw, vh = (x1 - x0) + 2 * margin, (y1 - y0) + 2 * margin

    d = "".join(curve_path(s, vx, vy) for s in shapes)
    ncurves = len(all_curves)
    print(f"subpaths: {len(shapes)}  curves: {ncurves}  "
          f"anchors: {ncurves + len(shapes)}  nodes: {ncurves + len(shapes) + 2*ncurves}")
    print(f"margin: {margin:.3f}  source-frame viewBox: {vx:.2f} {vy:.2f} {vw:.2f} {vh:.2f}")
    print(f"svg viewBox: 0 0 {vw:.2f} {vh:.2f}  (local = source - {vx:.2f},{vy:.2f})")

    OUT_SVG.parent.mkdir(parents=True, exist_ok=True)
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {fmt(vw)} {fmt(vh)}" '
        f'width="{fmt(vw)}" height="{fmt(vh)}" role="img" aria-labelledby="palm-title">\n'
        f'  <title id="palm-title">Palm</title>\n'
        f'  <path fill="currentColor" fill-rule="evenodd" d="{d}"/>\n'
        f"</svg>\n"
    )
    OUT_SVG.write_text(svg)
    print(f"wrote {OUT_SVG} ({len(svg)} bytes)")

    # Geometry metadata for the verifier / docs (not part of the artwork).
    import json
    meta = {
        "source": str(SRC.relative_to(ROOT)),
        "level": LEVEL,
        "source_luma_bounds": [float(raw[:, 0].min()), float(raw[:, 1].min()),
                               float(raw[:, 0].max()), float(raw[:, 1].max())],
        "path_bounds": [float(x0), float(y0), float(x1), float(y1)],
        "margin": float(margin),
        "source_viewbox": [float(vx), float(vy), float(vw), float(vh)],
        "viewbox": [0.0, 0.0, float(vw), float(vh)],
        "origin": [float(vx), float(vy)],
        "subpaths": len(shapes),
        "curves": ncurves,
        "anchors": ncurves + len(shapes),
        "loops": [
            {"area": float(abs(signed_area(l))),
             "bounds": [float(l[:, 0].min()), float(l[:, 1].min()),
                        float(l[:, 0].max()), float(l[:, 1].max())]}
            for l in loops
        ],
        "shapes": [
            {"curves": len(s),
             "bounds": [float(b) for b in exact_bounds(s)]}
            for s in shapes
        ],
    }
    meta_path = Path(__file__).resolve().parent / "qa" / "geometry.json"
    meta_path.parent.mkdir(parents=True, exist_ok=True)
    meta_path.write_text(json.dumps(meta, indent=2) + "\n")
    print(f"wrote {meta_path}")


if __name__ == "__main__":
    main()
