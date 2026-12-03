# Palm logo geometry

The splash mark is a single-color, filled silhouette: a leaning trunk and
**five** fronds, drawn as six closed sub-paths. It was traced from
`assets/brand/palm-logo-source.png` and is shipped as
[`../src/palm-logo.svg`](../src/palm-logo.svg).

> **Frond count.** The source artwork and the app icon both show **five**
> fronds (top, upper-left, upper-right, mid-left, mid-right), not seven.
> The repository's `src/ui/icon.rs` describes the mark as having "Five fronds", and a
> connected-component pass over the raster finds exactly six closed shapes:
> five fronds plus the trunk. The SVG follows the source.

---

## 1. Source raster

| Property | Value |
| --- | --- |
| File | `assets/brand/palm-logo-source.png` |
| Size | 1342 × 1172 px |
| Content | White mark on black |
| Alpha | Fully opaque; min = max = 255 |

Because alpha is constant, the alpha bounding box is the whole canvas:
`(0, 0)–(1341, 1171)` in pixel-center coordinates (all 1,342 × 1,172 pixels).
Alpha therefore cannot be used to isolate the mark. The silhouette was taken
from **luminance at the 50% level** (`127.5/255`), which is the antialiased
edge midpoint.

### Mark bounds

Measured on the 50% luminance contour, in source pixel coordinates:

| Bound | x | y |
| --- | ---: | ---: |
| Left | 297.8556 | — |
| Top | — | 141.9138 |
| Right | 1041.9115 | — |
| Bottom | — | 1024.4173 |

- Mark width: **744.0559 px**
- Mark height: **882.5035 px**
- Integer pixel bounding box: `(298, 142)–(1042, 1024)`

The fitted Bézier outline lands at
`(297.8645, 142.4061)–(1041.4426, 1024.4042)`, i.e. 743.578 × 881.998 px.
The sub-pixel difference is the fit tolerance around the source contour.

---

## 2. SVG frame

```xml
viewBox="0 0 778.86 917.28"
width="778.86" height="917.28"
```

| Property | Value |
| --- | --- |
| viewBox | `0 0 778.86 917.28` |
| Aspect ratio | 0.8491 (w/h) |
| Margin | 17.64 px on every side |
| Content bounds (local) | `(17.64, 17.64)–(761.22, 899.64)` |
| Source-frame equivalent | `280.22 124.77 778.86 917.28` |

The margin is 2% of the longest mark side (0.02 × 882.00 = 17.64 px), applied
equally on all four sides. The viewBox origin is normalized to `0 0` so the
file renders correctly in viewers that ignore nonzero `min-x`/`min-y`; local
coordinates are source pixels translated by `(280.2246, 124.7661)`.

### Path structure

| Property | Value |
| --- | --- |
| Paths | 1 |
| Sub-paths | 6 (trunk + 5 fronds) |
| Cubic Béziers | 22 |
| Anchors | 28 |
| Total nodes | 72 |
| Fill | `currentColor` |
| Fill rule | `evenodd` |
| Background / filters / raster | none |

Sharp tips and the trunk kink are explicit corner anchors; the sides between
them are fitted cubic Béziers. No node is rounded off into the silhouette.

---

## 3. Landmarks

Fractions are measured inside the true mark bounds, with the origin at the
top-left of that box and **y increasing downward**:

```text
fx = (x - 297.8556) / 744.0559
fy = (y - 141.9138) / 882.5035
```

| Landmark | Source x | Source y | Local x | Local y | fx | fy |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Crown (mean of frond inner tips) | 670.91 | 448.07 | 390.69 | 323.30 | 0.5014 | 0.3469 |
| Trunk crown notch | 671.31 | 461.76 | 391.09 | 336.99 | 0.5019 | 0.3624 |
| Trunk kink (left edge) | 628.03 | 517.10 | 347.81 | 392.33 | 0.4437 | 0.4251 |
| Trunk base center | 733.66 | 1012.64 | 453.44 | 887.87 | 0.5857 | 0.9867 |
| Trunk base left | 696.13 | 1024.41 | 415.91 | 899.64 | 0.5353 | 1.0000 |
| Trunk base right | 771.18 | 1000.90 | 490.96 | 876.13 | 0.6361 | 0.9734 |
| Top frond tip | 671.08 | 142.41 | 390.86 | 17.64 | 0.5016 | 0.0006 |
| Top frond base | 671.00 | 445.04 | 390.78 | 320.27 | 0.5015 | 0.3435 |
| Upper-left frond tip | 345.51 | 267.02 | 65.29 | 142.25 | 0.0640 | 0.1418 |
| Upper-left frond base | 669.99 | 448.02 | 389.77 | 323.25 | 0.5001 | 0.3469 |
| Upper-right frond tip | 995.12 | 267.69 | 714.90 | 142.92 | 0.9371 | 0.1425 |
| Upper-right frond base | 672.16 | 447.48 | 391.94 | 322.71 | 0.5031 | 0.3462 |
| Mid-left frond tip | 297.86 | 691.96 | 17.64 | 567.19 | 0.0000 | 0.6233 |
| Mid-left frond base | 668.17 | 450.00 | 387.95 | 325.23 | 0.4977 | 0.3491 |
| Mid-right frond tip | 1041.44 | 691.35 | 761.22 | 566.58 | 0.9994 | 0.6226 |
| Mid-right frond base | 673.21 | 449.81 | 392.99 | 325.04 | 0.5045 | 0.3489 |

The crown is the mean of the five frond inner tips. The frond "base" points are
where each frond meets the crown; they overlap inside the solid intersection
and are not separate visible edges.

---

## 4. Path data

```text
M347.81 392.33C367.87 475.75 378.78 560.44 383.94 645.91C389.10 731.38 388.51 817.62 415.91 899.64C440.84 891.66 466.35 884.72 490.96 876.13C466.32 787.38 463.80 695.22 452.34 604.32C440.88 513.42 420.48 423.78 391.09 336.99C375.31 354.01 360.66 372.78 347.81 392.33ZM392.99 325.04C513.58 408.35 653.63 465.48 761.22 566.58C738.89 491.42 692.20 416.26 625.21 373.39C558.23 330.52 470.95 319.94 392.99 325.04ZM17.64 567.19C126.23 466.30 264.90 406.05 387.95 325.23C309.69 318.62 221.89 329.71 154.72 373.00C87.55 416.29 41.01 491.78 17.64 567.19ZM65.29 142.25C124.72 160.36 177.76 193.66 231.03 225.82C284.29 257.98 337.77 288.99 389.77 323.25C363.76 262.57 323.69 197.29 265.30 162.73C206.91 128.17 130.22 124.34 65.29 142.25ZM391.94 322.71C443.49 288.36 496.78 257.63 549.70 225.53C602.62 193.44 655.18 159.99 714.90 142.92C650.55 124.65 573.96 128.34 515.73 162.70C457.49 197.06 417.61 262.09 391.94 322.71ZM390.78 320.27C403.92 219.89 398.68 118.23 390.86 17.64C382.60 118.07 378.95 219.93 390.78 320.27Z
```

All coordinates are SVG-local pixels (source pixels minus the translation
above), rounded to two decimals.

---

## 5. Verification

The SVG outline was rasterized back into the 1342 × 1172 source frame at 8×
supersampling and compared with the source at the 50% luminance threshold.

| Metric | Result |
| --- | --- |
| **IoU** | **0.97864** |
| Symmetric difference | 2,620 px (≈ 0.551 px per source boundary px) |
| Boundary distance, both directions | mean 0.537, p95 1.000, max 4.000 px |
| Source boundary → SVG boundary | max 4.00 px (top needle antialiasing) |
| SVG boundary → source boundary | max 2.00 px |
| Source contour → fitted path | mean 0.339, p95 0.811, max 1.281 px |
| Fitted path → source contour | mean 0.366, p95 0.736, max 1.248 px |
| Area | source 121,213 px → SVG 121,527 px (+314, +0.26%) |
| Coverage absolute error | mean 0.00229, p99 0.0235, max 0.992 |

The 4 px maximum is confined to the one-pixel-wide top needle, where source
antialiasing makes the 50% contour itself ambiguous. Everywhere else the
silhouette is within roughly one pixel of the source edge.

### Reproduce

```sh
python3 splash/tools/trace_logo.py    # re-trace, write SVG + geometry.json
python3 splash/tools/verify_logo.py   # IoU + deviation + QA images
```

QA renders and the machine-readable bounds are in `splash/tools/qa/`:
`preview.png`, `overlay.png`, `diff.png`, `render.png`, and `geometry.json`.
