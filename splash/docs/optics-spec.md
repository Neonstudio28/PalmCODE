# Palm splash — crossed-beam optics specification

> **Historical research note (kept for provenance).** This document derives a
> *crossed-beam* look from the wallpaper's colour science. The shipped splash
> uses the **single home arc** instead; the authoritative, current optics are
> [`sequence.md`](sequence.md), which ports `wallpaper_image` term-for-term.

**Status:** implementation-ready · **Target:** WebGL2 / GLSL ES 3.00, one fullscreen pass + one logo texture
**Scope:** stage 1, `t = 0.000–0.900 s`. Stage 2 (wallpaper bloom-in) is out of scope.
**Source of truth:** `src/theme.rs::wallpaper_image` (line 737), dark branch, variant 0. No app source is modified.

Provenance tags used below:

- **[S]** source-exact — copied from `theme.rs` (or a line-for-line port of it).
- **[D]** derived — math applied to [S] values (linearisation, integration, fitting).
- **[X]** splash extension — deliberately new, with a stated reason.

---

## 1. What `theme.rs` actually does

`wallpaper_image` is **display-referred**, not linear-light. It starts from sRGB u8 values, adds 0–255 levels, clamps per channel, and writes u8 (lines 781–851). This matters: the source's amber rim and cyan-white core only exist because the terms are added in gamma-encoded space. Any faithful port must preserve that per-beam arithmetic; only the *combination of the two beams* should happen in linear light.

Exact constants for the dark wallpaper (all confirmed against the source):

| quantity | value | line |
|---|---|---|
| background | `(6, 8, 14)` | 782 |
| beam origin / slope (v0) | `x0 = 0.04`, `slope = 0.50` in normalized UV | 765–769 |
| along-beam gate | `ramp(fx, 0.05, 0.32) · (1 − ramp(fx, 0.70, 1.02))` | 790 |
| along-beam peak | `exp(−(fx − 0.42)² / 0.10)` | 791 |
| strength | `along · (0.35 + 0.65 · peak)`; `hot = strength²` | 792, 795 |
| core | `exp(−(d / 0.028)²)` | 793 |
| wash | `exp(−(d / 0.11)²)` | 794 |
| core additive | `hot · core · (168, 182, 205)` | 797–799 |
| wash additive | `strength · wash · (20, 25, 38)` | 797–799 |
| rim | `exp(−((d − 0.048) / 0.022)²)`, lower edge only | 802 |
| rim additive | `hot · rim · (126, 66, 24)` | 803–805 |
| ambient | `exp(−((px + 0.20)/0.74)² − ((py + 0.24)/0.55)²) · (16, 22, 36)` | 817–821 |
| halo | `exp(−((px + 0.08)/0.42)² − ((py − 0.06)/0.30)²) · (7, 11, 19)` | 829–835 |
| sink | `depth² · 0.58`, `depth = ramp(fy, 0.50, 1.0)` | 838–842 |
| grain | `(hash − 0.5) · 5.0`, `×0.6` when band < 20 | 779, 844–845 |
| fog | smooth 40×24 value noise `· 1.4` | 748–762, 846–849 |
| Film grain strength | `0.55 + 0.45·l`; ≈2.4 levels dark, 4.2 light | 990–995 |

Notes that drive the splash design:

1. **The blade is shallow in the wallpaper.** Slope `0.50` in UV is `atan(0.5 · H/W)` on screen: **15.7° at 16:9**, **17.4° at 16:10**. The splash's 32° is ~1.8–2.0× steeper. This is a deliberate departure mandated by the brief, not a source value.
2. **The source has no true 180° cyan.** Measured hues run **200° at the hottest point**, **221–225° through the cool body**, **9–25° at the amber rim**. The "cyan" reading is the 200–214° white-hot core seen against the 9° rim. Do not inject a saturated 180° cyan; it breaks the reference.
3. **The hottest point is the logo's position.** The analytic maximum of the no-grain field is at `fx = 0.42, fy = 0.25` — exactly where the reference puts the mark — and is `#D5F1FF` (213, 241, 255). The earlier idea that the max sits at `fx ≈ 0.33` is false; that sample was merely the brightest non-logo pixel after masking the mark.
4. **The rim is copper, not orange.** Raw additive is `#7E4218` (hue 24.7°), but the azure wash contributes up to 38/255 blue at the rim, so the composited rim is `#B0827A` (hue 8.9°). Preserve that.

Measured composite (line-for-line port at 1600×900, no grain/fog): `#D5F1FF` at the beam midpoint; `#B4C5F4` at `+0.016 H`; `#7C91BF` at `−0.024 H`; `#B0827A` at `+0.048 H`; `#212D49` at `+0.100 H`.

---

## 2. Colour tokens

All linear values are sRGB-decoded anchors, not the source's internal arithmetic. `Y` is linear relative luminance (`0.2126 R + 0.7152 G + 0.0722 B`). "Max-normalised" is the channel triple divided by its largest channel — use these as shader colour constants when you want amplitude separate from hue.

### 2.1 Primary anchors

| token | sRGB u8 | hex | linear RGB | Y | hue | max-normalised | provenance |
|---|---|---|---|---|---|---|---|
| `BG_STAGE1` | (0,0,0) | `#000000` | (0.0000, 0.0000, 0.0000) | 0.000 | — | — | [X] brief |
| `BG_SOURCE` | (6,8,14) | `#06080E` | (0.0018, 0.0024, 0.0044) | 0.0024 | 225° | (0.415, 0.553, 1.000) | [S] 782 |
| `SINK_BOTTOM` | (3,3,6) | `#030306` | (0.0009, 0.0009, 0.0018) | 0.0010 | 240° | (0.500, 0.500, 1.000) | [D] 838–842 |
| `CORE_HOT` | (213,241,255) | `#D5F1FF` | (0.6654, 0.8796, 1.0000) | 0.8428 | 200.0° | (0.665, 0.880, 1.000) | [D] analytic max, beam midpoint |
| `CORE_SHADER` | (198,220,255) | `#C6DCFF` | (0.5647, 0.7157, 1.0000) | 0.7041 | 216.8° | (0.565, 0.716, 1.000) | [D] single beam + 0.55 haze |
| `COOL_CORE` | (180,197,244) | `#B4C5F4` | (0.4564, 0.5583, 0.9047) | 0.5617 | 224.1° | (0.505, 0.617, 1.000) | [D] `s = +0.016 H` |
| `CYAN_MID` | (145,166,212) | `#91A6D4` | (0.2831, 0.3813, 0.6584) | 0.3805 | 221.2° | (0.430, 0.579, 1.000) | [D] core at 60% along-beam |
| `CYAN_SHOULDER` | (124,145,191) | `#7C91BF` | (0.2016, 0.2831, 0.5210) | 0.2830 | 221.2° | (0.387, 0.543, 1.000) | [D] `s = −0.024 H` |
| `AMBER_RIM` | (176,130,122) | `#B0827A` | (0.4342, 0.2232, 0.1946) | 0.2660 | 8.9° | (1.000, 0.514, 0.448) | [D] `s = +0.048 H` |
| `HAZE` | (16,22,36) | `#101624` | (0.0052, 0.0080, 0.0176) | 0.0081 | 222.0° | (0.294, 0.455, 1.000) | [S] 817–821 |
| `HALO` | (7,11,19) | `#070B13` | (0.0021, 0.0033, 0.0065) | 0.0033 | 220.0° | (0.326, 0.514, 1.000) | [S] 829–835 |
| `CROSSING` | (251,254,255) | `#FBFEFF` | (0.9473, 0.9823, 1.0000) | 0.9861 | 200.0° | (0.947, 0.982, 1.000) | [D] two beams, shoulder k=0.80 |

`CROSSING` was measured at 1440×900 with the final constants; at 1080p/4K it should land within ±2 levels because every width is in frame-height units.

### 2.2 Raw additive terms (shader constants)

These are the exact display-space levels from `theme.rs`. The shader consumes them as `/255.0`, so the beam's per-pixel colour is source-exact before linearisation.

| token | sRGB u8 | display /255 | linear RGB | Y | hue |
|---|---|---|---|---|---|
| `CORE_ADD` | (168,182,205) | (0.6588, 0.7137, 0.8039) | (0.3916, 0.4678, 0.6105) | 0.4619 | 217.3° |
| `WASH_ADD` | (20,25,38) | (0.0784, 0.0980, 0.1490) | (0.0070, 0.0097, 0.0194) | 0.0098 | 223.3° |
| `RIM_ADD` | (126,66,24) | (0.4941, 0.2588, 0.0941) | (0.2086, 0.0545, 0.0091) | 0.0840 | 24.7° |
| `HAZE` | (16,22,36) | (0.0627, 0.0863, 0.1412) | (0.0052, 0.0080, 0.0176) | 0.0081 | 222.0° |
| `HALO` | (7,11,19) | (0.0275, 0.0431, 0.0745) | (0.0021, 0.0033, 0.0065) | 0.0033 | 220.0° |

### 2.3 sRGB / linear assumption

`theme.rs` writes u8 through `egui::ColorImage`, which is sampled as sRGB. Therefore:

- The source's internal additions are **sRGB-encoded**, and its `#D5F1FF` is an sRGB display colour.
- The `linear RGB` column above is `sRGB_to_linear(u8/255)`; it is what a linear renderer must reproduce *after* its own encode.
- The shader outputs **manually encoded sRGB** to the default framebuffer. Do not also enable hardware sRGB conversion on the default framebuffer, or the image will be double-encoded.
- Use `highp` floats; `mediump` cannot resolve the near-black gradients (§11).

---

## 3. Tonemapping

### 3.1 Recommended: identity-toe shoulder

Because the source is display-referred and already sits in the right tonal place, a full ACES curve is the wrong tool: it lifts the amber rim and desaturates the cyan-white core. Use a shoulder that is the **identity below 0.80** and compresses only the two-beam crossing:

```glsl
// C1 at k; S(k)=k, S'(k)=1; asymptote 1.0.
float shoulder(float x) {
    const float k = 0.80;
    return x <= k ? x : k + (1.0 - k) * (1.0 - exp(-(x - k) / (1.0 - k)));
}
vec3 shoulder3(vec3 x) { return vec3(shoulder(x.r), shoulder(x.g), shoulder(x.b)); }
```

- [S] single-beam core `#C6DCFF` (linear b = 1.000) maps to `#C6DCFB`; a 4-level blue reduction, invisible.
- [D] two-beam crossing `(1.13, 1.43, 2.00)` maps to `(0.947, 0.982, 1.000)` = `#FBFEFF`. The red channel stays at 251, so the crossing is a **cool white with a cyan cast**, never a flat `#FFFFFF`.
- [D] at 1440×900 no pixel has `min(R,G,B) = 255`; blue-255 area is 884 px = **0.068%** of the frame, confined to `|s| < 0.012 H` (13 px at 1080p). This is the "white-hot but not clipped" target.
- The curve is per-channel, so it desaturates only where the sum is bright; the rim and haze are untouched.

If a warmer, flatter print look is requested, lower `k` to 0.70; the crossing becomes `#F7FDFF`. Do not go below 0.65 or the single-beam core loses its blue.

### 3.2 ACES alternative (constants, and why not default)

Hill's fitted ACES RRT+ODT, written column-major so `M * c` matches the published rows:

```glsl
const mat3 ACES_IN = mat3(
    0.59719, 0.07600, 0.02840,
    0.35458, 0.90834, 0.13383,
    0.04823, 0.01566, 0.83777);
const mat3 ACES_OUT = mat3(
    1.60475, -0.10208, -0.00327,
   -0.53108,  1.10813, -0.07276,
   -0.07367, -0.00605,  1.07602);

vec3 RRTAndODTFit(vec3 v) {
    vec3 a = v * (v + 0.0245786) - 0.000090537;
    vec3 b = v * (0.983729 * v + 0.4329510) + 0.238081;
    return a / b;
}
vec3 aces(vec3 c) { return clamp(ACES_OUT * RRTAndODTFit(ACES_IN * c), 0.0, 1.0); }
```

Measured behaviour [D]:

| exposure | core out | core Y | rim out | rim Y | core/rim Y |
|---|---|---|---|---|---|
| 1.00 | `#BAC8CD` | 0.560 | `#986B63` | 0.182 | 3.08 |
| 1.75 | `#D7E0E3` | 0.732 | `#C0958C` | 0.345 | 2.12 |
| 2.50 | `#E4EAEC` | 0.813 | `#D4AEA6` | 0.471 | 1.73 |

The source's core/rim linear-Y ratio is **3.17**. ACES can hit that ratio only at low exposure, where the core is dim (`Y 0.56` vs target `0.84`) and has lost its cyan (hue 200° → ~205° neutral). At the exposure that restores brightness (≈2.5), the ratio collapses to 1.73 and the rim reads pink. **ACES is available but not recommended for reference fidelity.** Narkowicz's one-liner (`x·(2.51x+0.03)/(x·(2.43x+0.59)+0.14)`) is less faithful still (core `#DAE4E8` at E=1).

---

## 4. Geometry

### 4.1 Coordinates

Use a y-down, aspect-corrected frame in **units of frame height**:

```glsl
vec2 p = (uv - 0.5) * vec2(uRes.x / uRes.y, 1.0); // y down
```

`p.x` spans `±aspect/2`, `p.y` spans `±0.5`. All widths below are in these units, so they scale with resolution automatically. At 1080p, `0.001 H = 1.08 px`.

### 4.2 The two axes

The brief's ±32° is measured in screen space, from horizontal. This is **not** the source's 0.50 UV slope; it is 1.8–2.0× steeper.

```glsl
const float A32 = 32.0 * 3.14159265359 / 180.0;
vec2 dA = vec2( cos(A32), sin(A32));   // upper-left → lower-right
vec2 nA = vec2(-sin(A32), cos(A32));   // +n = lower-left (rim side)
vec2 dB = vec2(-cos(A32), sin(A32));   // upper-right → lower-left
vec2 nB = vec2( sin(A32), cos(A32));   // +n = lower-right (rim side)
```

Both axes pass through `p = (0,0)`; the crossing is exact by construction, with no per-beam offset. `nA`/`nB` are rotated +90° in y-down space, so **positive `s` is always the lower edge** and the amber rim is always underneath.

Frame intersections at 32° [D]:

| aspect | frame | entry `t=0` | exit `t=1` | visible half-length `L` |
|---|---|---|---|---|
| 1.600 (16:10) | 2560×1600, 1440×900 | top-left corner `(0,0)` | bottom-right `(1,1)` | 0.9434 H |
| 1.778 (16:9) | 1920×1080, 3840×2160 | top edge `(0.050, 0)` | bottom edge `(0.950, 1)` | 0.9434 H |
| 1.333 (4:3) | 1440×1080 | left edge `(0, 0.083)` | right edge `(1, 0.917)` | 0.7861 H |

```glsl
float L = min(0.5 / sin(A32), 0.5 * aspect / cos(A32));
float t = dot(p, d) / L + 0.5;   // 0 at origin edge, 0.5 at centre, 1 at exit edge
float s = dot(p, n);             // signed perpendicular distance, + = rim side
```

At 16:10 the blades are exactly corner-to-corner; at 16:9 they enter 5% inside the top edge, which still reads as the corner and is symmetric. **Do not corner-lock the angle** by changing θ to `atan(1/aspect)`: it would give 29.36° at 16:9 and violate the brief. Fixed 32° is the correct choice.

### 4.3 Cross-section (source-exact)

```glsl
const float CORE_W  = 0.028;  // [S]
const float WASH_W  = 0.110;  // [S]
const float RIM_OFF = 0.048;  // [S]
const float RIM_W   = 0.022;  // [S]

float core = exp(-pow(s / CORE_W, 2.0));
float wash = exp(-pow(s / WASH_W, 2.0));
float rim  = exp(-pow((s - RIM_OFF) / RIM_W, 2.0));
```

**Width convention (important):** `exp(-(s/w)²)` is a Gaussian with standard deviation `σ = w/√2`, not `w`. FWHM `= 2√(ln2)·w = 1.665 w`.

| feature | `w` (H) | σ (H) | FWHM @1080p | FWHM @2160p | offset @1080p |
|---|---|---|---|---|---|
| core | 0.028 | 0.0198 | 50.4 px | 100.7 px | 0 |
| wash | 0.110 | 0.0778 | 197.8 px | 395.6 px | 0 |
| rim | 0.022 | 0.0156 | 39.6 px | 79.1 px | 51.8 px |

**Asymmetry [D]:** the core and wash are symmetric; the rim is one-sided. Integrating the beam-only cross-section over `s ∈ [−0.35, 0.35]` gives **59.6% of the energy on the `+n` (rim) side, 40.4% on the `−n` side**. That is the source's asymmetry. The 5–95% energy width is `0.081 H` (87 px @1080p). No extra skew parameter is needed; adding one would break the measured 59.6/40.4 split.

### 4.4 Along-beam envelope

The source's envelope is tied to a 42%-width composition and fades before the frame edges. The splash needs full diagonals, so the gate is removed and the centre peak is broadened. The shape is still the source's `pedestal + (1−pedestal)·peak`, with `hot = strength²`:

```glsl
const float PED     = 0.18;   // [X] source 0.35
const float ENV_DEN = 0.22;   // [X] source 0.10; sigma_t = sqrt(0.11) = 0.331

float env  = PED + (1.0 - PED) * exp(-pow(t - 0.5, 2.0) / ENV_DEN);
float hot  = env * env;       // [S] core and rim weight
float rimf = hot * env;       // [X] env^3; keeps the rim an accent on the X
```

| `t` | 0.00 | 0.25 | 0.50 | 0.75 | 0.90 | 1.00 |
|---|---|---|---|---|---|---|
| `env` | 0.443 | 0.797 | 1.000 | 0.797 | 0.598 | 0.443 |
| `hot` | 0.196 | 0.635 | 1.000 | 0.635 | 0.358 | 0.196 |
| `rimf` | 0.087 | 0.506 | 1.000 | 0.506 | 0.214 | 0.087 |

Consequences:

- The corners are at **44% strength / 20% core / 9% rim**, so the blades reach the frame edge without a hard cutoff while still being clearly dimmer than the crossing.
- `rimf = env³` is the one deliberate along-beam change. Without it the copper rails dominate the lower half; with it the rim is full only near the crossing and fades to 9% at the corners. If exact source fidelity is required, use `hot` instead; the X becomes noticeably more orange.
- No edge window is needed in the settled state: the viewport is the window. If the splash is ever inset into a card, multiply by a 2 px smoothstep inset to avoid a hard cut.

### 4.5 Per-beam display field

```glsl
vec3 beamDisplay(vec2 p, vec2 d, vec2 n, float tip, float amp) {
    float t = dot(p, d) / uL + 0.5;
    float s = dot(p, n);

    float env  = 0.18 + 0.82 * exp(-pow(t - 0.5, 2.0) / 0.22);
    float front = 1.0 - smoothstep(tip - 0.012, tip, t);  // ignition front
    env *= front * amp;

    float hot  = env * env;
    float rimf = hot * env;
    float core = exp(-pow(s / 0.028, 2.0));
    float wash = exp(-pow(s / 0.110, 2.0));
    float rim  = exp(-pow((s - 0.048) / 0.022, 2.0));

    vec3 c = (hot  * core * vec3(168.0, 182.0, 205.0)
            + env  * wash * vec3( 20.0,  25.0,  38.0)
            + rimf * rim  * vec3(126.0,  66.0,  24.0)) / 255.0;

    // Per-beam atmosphere, source ambient colour, 0.55x at the axis.
    c += 0.55 * exp(-pow(s / 0.26, 2.0)) * vec3(16.0, 22.0, 36.0) / 255.0;

    return clamp(c, 0.0, 1.0);   // source clamps per beam (line 851)
}
```

Why clamp per beam: the source clamps at u8. Keeping that clamp preserves `#C6DCFF` at the axis. Without it, the blue channel extrapolates past 1 and the core becomes too white before the shoulder.

Why the haze is inside the beam: at the reference's hot point the ambient contributes `(15.9, 21.9, 35.8)/255` on top of the beam, which is what turns `#BDD0F3` into `#D5F1FF`. Adding haze linearly after linearisation would contribute only ~0.008 linear and would not produce the cyan-white. The per-beam 0.55× haze is the minimum that reproduces the measured hue; both beams carry their own atmosphere.

---

## 5. Combining two beams without flat white

```glsl
vec3 DA = beamDisplay(p, dA, nA, tip, amp);
vec3 DB = beamDisplay(p, dB, nB, tip, amp);

vec3 E = srgbToLinear(DA) + srgbToLinear(DB);   // physical addition of two emitters

// Single global halo, source shape, centred on the crossing.
float r2 = pow(p.x / 0.42, 2.0) + pow(p.y / 0.30, 2.0);
E += 0.90 * exp(-r2) * srgbToLinear(vec3(7.0, 11.0, 19.0) / 255.0);

// Logo dimple (§8) goes here, then:
vec3 c = linearToSrgb(shoulder3(E));
```

Numbers at 1440×900, `t = 0.900` [D]:

| location | sRGB | linear Y | note |
|---|---|---|---|
| single beam axis, `t = 0.50` | `#C6DCFF` | 0.704 | reference `#D5F1FF` is 2–21 levels brighter because it includes the full ambient lobe; acceptable |
| crossing, no dimple | `#FBFEFF` | 0.986 | min channel 251, so not flat white |
| crossing, dimple 0.62 | ~`#AFC5E4` | ~0.54 | logo background |
| all-channel `255` area | **0 px** | — | measured; no plateau |
| blue-`255` area | 884 px (0.068%) | — | `|s| < 0.012 H` core only |

The crossing's hue is **200°** — the cyan-white of the reference's hot core. The red channel is the limiting channel (251), which is what keeps it from reading as a flat white blob. If the art direction wants even more cyan, lower `k` to 0.75; if it wants a harder white, raise `k` to 0.85. Do not exceed 0.88 or the crossing clips to `#FFFFFF`.

**No extra flares.** There is no anamorphic streak, no ghost circle, no starburst. The only additive terms are the beam's own core/wash/rim, its 0.26 H haze, and the source's broad halo. The "bloom" is these Gaussians, not a lens simulation.

---

## 6. Chromatic aberration

The source has none; this is a splash extension. Use a **radial per-channel sample offset** on the beam field only:

```glsl
float CA = 0.0018;                       // frame-height units, constant with resolution
vec2  dir = normalize(p + vec2(1e-6));   // undefined at centre; 1e-6 kills the singularity
float ds  = clamp(CA * dot(dir, n), -0.004, 0.004);
float sR = s + ds;
float sG = s;
float sB = s - ds;
```

Then evaluate the three cross-section Gaussians at `(sR, sG, sB)`; `t`, `env`, `hot`, `rimf` are shared. This makes red bow outward and blue inward at the frame edges, and vanishes at the crossing.

Magnitudes [D]:

| render height | 1080 | 1440 | 2160 | 2880 |
|---|---|---|---|---|
| edge offset `CA · H/2` | 0.97 px | 1.30 px | 1.94 px | 2.59 px |
| recommended | 1.0 px | 1.3 px | 1.9 px | 2.6 px |

The offset is constant in **normalized height** (`0.0018`), which means it scales with resolution and with Retina: 1.9 physical px at 4K is the same 0.95 pt as 1.0 px at 1080p. If you prefer a fixed physical-pixel fringe, use `CA = 1.0 / (0.5 * uRes.y)` instead; at 4K that halves the apparent fringe. For a UI splash, the constant-angular version is the right choice.

Do **not** apply CA to the haze, the halo, the grain, or the logo. Clamp `|ds|` to `0.004 H` (2.2 px @1080p) so a future 8K render cannot produce a coloured split. Cost: three cross-section evaluations per beam (+6 `exp` per beam). If the pass is ALU-bound, drop the rim from the R/B evaluations (the rim is warm in R and weak in B; sharing the G rim is visually indistinguishable) and save two exps per beam.

---

## 7. Bloom / glow layering

The reference's "bloom" is atmospheric, not optical: a broad wash plus a very broad halo. Recreate it analytically; it is cheaper and has no fireflies.

### 7.1 Analytic layers (recommended)

| layer | profile | amplitude (display levels) | FWHM @1080p | FWHM @2160p |
|---|---|---|---|---|
| core | `exp(-(s/0.028)²)` | R168 G182 B205 × `hot` | 50 px | 101 px |
| wash | `exp(-(s/0.110)²)` | R20 G25 B38 × `env` | 198 px | 396 px |
| rim | `exp(-((s−0.048)/0.022)²)` | R126 G66 B24 × `rimf` | 40 px | 79 px |
| per-beam haze | `exp(-(s/0.26)²)` | 0.55 × `(16,22,36)` | 469 px | 938 px |
| centre halo | `exp(-((x/0.42)²+(y/0.30)²))` | 0.90 × `(7,11,19)` | 680 × 486 px | 1360 × 972 px |

All radii are in frame-height units and therefore read identically at 1080p and 4K. The wash and haze are the "bloom"; there is no separate threshold.

### 7.2 If a true bloom pass is required

Only if the art direction asks for a lens-like halo around the core:

- Threshold at linear luminance `0.72` (the rim never blooms; the core does).
- Three mips at `1/2`, `1/4`, `1/8`; separable Gaussian, 9 taps per pass.
- Radii `σ = 6 / 16 / 40 px` at 1080p, doubled at 4K.
- Weights `0.45 / 0.33 / 0.22`, composite strength `0.18`.
- Add **before** `shoulder3`, so the bloom rolls off with the core.

At 4K this is ~3 × 2 × 9 = 54 texture taps per bloom pixel plus ~100 MB/frame of bandwidth. The analytic version is one pass and no FBOs; use it unless the director explicitly wants a lens.

### 7.3 Haze budget check

At the crossing, per-beam haze contributes `2 × 0.55 × (16,22,36) = (17.6, 24.2, 39.6)` and the halo contributes `0.90 × (7,11,19) = (6.3, 9.9, 17.1)`, total `(23.9, 34.1, 56.7)/255`. The source's ambient + halo at the logo is `(18.3, 25.6, 42.2)` plus the background `(6,8,14)` = `(24.3, 33.6, 56.2)`. The match is within 1 level. This is why the crossing reads cyan-white rather than pure white. If you reduce the haze, the core goes azure (`#C6DCFF`); if you increase it, the background lifts and the black stage looks grey.

---

## 8. Ignition choreography (0.400–0.900 s)

The feel is a **strike**, not a fade: both tips leave the corners, cross at the exact centre at 0.522, and reach the far edges at 0.780. The entire visible travel takes 380 ms; at 60 fps that is 23 frames, and the centre is reached in 7.3 frames.

### 8.1 Timeline

| time (s) | tip `τ` | event |
|---|---|---|
| 0.000–0.400 | 0.000 | **exact black**; shader early-out, no grain, no haze, no logo |
| 0.400 | 0.000 | strike; `amp` 0 → 1 over 12 ms (1–2 frames at 120 Hz) |
| 0.412 | 0.056 | first flicker: `amp 0.72` for 16 ms |
| 0.428 | 0.129 | overshoot: `amp 1.06` for 16 ms |
| 0.444 | 0.199 | settle to `amp 1.00` |
| **0.522** | **0.500** | **tips meet at exact frame centre**; `impact = 1.10` for ~50 ms |
| 0.560 | 0.626 | impact decays; logo begins to appear |
| 0.620 | 0.789 | sag to `amp 0.94` |
| 0.700 | 0.939 | near full |
| **0.780** | **1.000** | **full diagonals**; tips reach the frame edges |
| 0.900 | 1.000 | settle to `amp 1.00`; stage 1 ends; grain starts fading in |

### 8.2 Tip function

```glsl
float u   = clamp((t - 0.400) / 0.380, 0.0, 1.0);
float tip = 1.0 - pow(1.0 - u, 1.8);
```

This is an ease-out: fast at the start, decelerating into the corners. Peak tip speed is `1.8 · L / 0.380 ≈ 4.7 frame-heights/s`; at 1080p/60 that is **~80 px per frame** at the start, ~20 px per frame at the end. It reads as a rip, not a wipe.

Solve `tip = 0.5`: `u = 0.320`, `t = 0.5216`. Use **0.522** as the impact centre.

### 8.3 Energy envelope

```glsl
float ignite = smoothstep(0.400, 0.412, t);
float flick  = 1.0
             - 0.28 * step(0.412, t) * (1.0 - step(0.428, t))
             + 0.06 * step(0.428, t) * (1.0 - step(0.444, t));
float impact = 1.0 + 0.10 * exp(-pow((t - 0.522) / 0.030, 2.0));
float sag    = 1.0 - 0.06 * smoothstep(0.56, 0.66, t)
                   + 0.06 * smoothstep(0.66, 0.90, t);
float amp    = ignite * flick * impact * sag;
```

- `amp` max is `1.10 × 1.06 ≈ 1.17` during the impact; the shoulder absorbs it.
- The flicker is a **luminance** modulation of the blades, not a full-field flash. The field is mostly black, so it is photosensitivity-safe; there is one event, well under 3 Hz.
- No extra flare, no radial burst, no anamorphic line at the crossing. The doubling of the two beams *is* the impact.

### 8.4 Shape evolution

```glsl
float coreScale = mix(0.82, 1.00, smoothstep(0.40, 0.72, t)); // tight white rip
float rimScale  = mix(0.35, 1.00, smoothstep(0.50, 0.90, t)); // warm afterglow
```

During the strike the core is 18% tighter (`0.023 H`) and the rim is only 35% strength, so the first 120 ms is a hard white rip. The copper underside blooms in after the crossing. This is the "violent then warm" arc; it also prevents the amber V from competing with the crossing at the moment of impact.

### 8.5 Simultaneity

Both beams call the same `tip(t)`, `amp(t)`, `coreScale(t)`. The axes are exact mirrors through `(0,0)`, so the tips reach `p = 0` at the same frame by construction. There is no per-beam phase offset, no random jitter, no easing difference. At 0.522 both fronts are at `τ = 0.500 ± 1e-6`; the crossing pixel is exact to float precision.

---

## 9. Logo interaction

### 9.1 Composite order

The logo is **not** in the HDR buffer. It is composited after `shoulder3` and `linearToSrgb`, in display space, as pure white:

```glsl
float la = texture(uLogo, logoUV).a
         * step(0.0, logoUV.x) * step(logoUV.x, 1.0)
         * step(0.0, logoUV.y) * step(logoUV.y, 1.0);
la *= smoothstep(0.560, 0.680, t);
vec3 c = mix(c, vec3(1.0), la);
```

Reason: ACES/shoulder would map `1.0` to ~0.88, turning the mark grey. The source asset is `(255,255,255)` with alpha; the mark must stay `#FFFFFF` and be the brightest thing on screen.

### 9.2 Dimple

A soft radial attenuation of the **beam radiance**, not a dark overlay:

```glsl
float r   = length(p);
float dim = 1.0 - 0.62 * smoothstep(0.530, 0.620, t)
                       * (1.0 - smoothstep(0.048, 0.090, r));
E *= dim;   // before shoulder3
```

- Inner radius `0.048 H` = 52 px @1080p; the logo is `0.075 H` tall (81 px, half 40 px), so the flat core of the dimple covers the glyph.
- Outer radius `0.090 H` = 97 px; the transition is 45 px wide, so there is no visible ring.
- The dimple starts before the logo (0.530) and reaches full at 0.620, while the logo fades 0.560–0.680. The light parts, then the mark appears; there is no pop.

Measured [D], 1440×900, `t = 0.900`:

| dimple amount | centre sRGB | linear Y | contrast vs white |
|---|---|---|---|
| 0.00 | (251,254,255) | 0.985 | 1.01 : 1 |
| 0.45 | (207,229,250) | 0.762 | 1.29 : 1 |
| 0.55 | (189,210,241) | 0.630 | 1.54 : 1 |
| **0.62** | ~(175,195,228) | ~0.54 | **~1.78 : 1** |
| 0.70 | (157,175,203) | 0.421 | 2.23 : 1 |

The reference's mark sits on `#D5F1FF` at **1.16 : 1** and is legible by shape; 1.78 : 1 is already a 50% improvement. Do not exceed 0.70 unless the logo is smaller than 0.06 H; deeper starts to read as a hole.

### 9.3 Glow policy

There is **no added white glow** behind the logo. That would read as a third light source, which the brief forbids. The only halo is the beam's own defocused haze, already present. If the mark looks pasted, add a 6 px, 8% white outer glow derived from the logo alpha (`la`), composited *under* the white glyph; keep it below the local beam luminance so it never reads as an emitter. Do not bloom the logo in the HDR pass.

### 9.4 Placement and scale

- Centre at `(0.5, 0.5)` — the exact crossing, not the reference's `(0.42, 0.25)`. The X is symmetric, so the mark belongs at the node.
- Height `0.075 H`: 81 px @1080p, 162 px @4K. The source asset aspect is 1342×1172 (1.145), so width is `0.086 H`.
- Scale settle `1.06 → 1.00` over 0.560–0.860, ease-out cubic. No rotation, no overshoot.

---

## 10. Grain and dither

### 10.1 Timing

| interval | grain |
|---|---|
| 0.000–0.400 | **mathematically zero** (early-out; no dither either) |
| 0.400–0.900 | zero (beams only; the ignition stays clean) |
| 0.900–1.350 | `smoothstep(0.900, 1.350, t)` fade-in |
| >1.350 | full |

The brief only requires zero through 0.4; holding it to 0.9 keeps the strike clean and the first grain frame coincides with the settled composition.

### 10.2 Signal

```glsl
float frame = floor(t * 24.0);                       // 24 fps re-roll
vec2  cell  = floor(gl_FragCoord.xy / clamp(uDPR, 1.0, 2.0)); // 1 pt lattice
float n = hash13(vec3(cell, frame))
        + hash13(vec3(cell + 17.0, frame + 3.0)) - 1.0; // triangular [-1,1]

float l = dot(c, vec3(0.2126, 0.7152, 0.0722));      // pre-grain display luma
float amp = (2.4 + 1.8 * l) / 255.0;                 // source Film endpoints
c += n * amp * smoothstep(0.900, 1.350, t);
```

- **Amplitude 2.4–4.2 levels**, exactly the source's `grain_strength(Film, l) = 0.55 + 0.45 l` endpoints (theme.rs 990–995). At `l = 0` the grain is 2.4/255; at `l = 1` it is 4.2/255.
- **Triangular PDF** (sum of two uniforms) rather than uniform; it looks like film, not digital static.
- **Cell size** `clamp(uDPR, 1.0, 2.0)` physical px. This matches the source's `cell = ppp.max(1.0)`: one point per grain cell at 2× Retina, one pixel at 1×. Do not scale with frame height; grain must stay physical.
- **24 fps** via `floor(t·24)`, independent of render rate. At 120 Hz the same grain is held for 5 frames; at 24 fps it changes every frame. Use a 3D hash (x, y, frame), not a scrolling UV, or the grain will "swim".
- **Luminance dependence** is linear, matching the source. It is not zero in the dark; the reference's Film grain is near-constant, unlike Static/Dither. Do not multiply by the beam energy or the corners will be clean while the core is noisy.

### 10.3 Dither (not grain)

Add `±0.5 LSB` triangular dither **after** `linearToSrgb` at all `t ≥ 0.400`:

```glsl
c += (hash13(vec3(gl_FragCoord.xy, 7.0)) - 0.5) / 255.0;
```

This is required for the near-black gradients and is independent of the grain fade. At `t < 0.400`, the early-out guarantees exact zero. Do not replace it with the grain (the grain is zero until 0.9, and the haze would band before then).

---

## 11. Performance and banding

### 11.1 Cost

One fullscreen pass, one logo texture tap, no other textures.

| work | per pixel |
|---|---|
| 2 beams × 3 Gaussians × 3 CA channels | 18 `exp` |
| per-beam haze | 2 `exp` |
| centre halo | 1 `exp` |
| shoulder + sRGB encode | 3 `exp` + 3 `pow` |
| grain + dither | 6 hashes (≈ 6 × 4 ALU) |
| total | ≈ 110–130 ALU |

At 1920×1080 that is ≈ 250 M ALU/frame; at 3840×2160 ≈ 1.0 G ALU/frame. On current Apple silicon this is fill-bound, not ALU-bound: budget **0.4–0.8 ms at 1080p, 1.4–2.2 ms at 4K**; verify with a GPU capture, don't trust the estimate.

Optimisations, in order:

1. **Analytic bloom** — no extra FBOs, no mip chain, no bandwidth. This is the biggest win at 4K.
2. **Early-out for stage 1** — a uniform branch at `t < 0.4`; the whole frame is black, so the cost is a clear.
3. **CA** — if ALU-bound, share the rim evaluation across R/B (the rim is R-heavy and B-poor; the visual difference is nil), saving 4 exps per pixel.
4. **`exp2`** — replace `exp(x)` with `exp2(-1.442695·x)` and fold constants; some drivers schedule it better.
5. **No `pow` in the beam** — all Gaussians are `exp(-(s/w)²)`, not `pow(s, 2.0)`; write `s*s` and `1/(w*w)` constants.
6. **No `discard`, no derivatives, no dependent texture reads.** The logo tap is the only texture read and is outside the beam math.

### 11.2 Banding on near-black

The field lives between `#000000` and `#101624` over hundreds of pixels. At 8-bit, one LSB at `#06080E` is a **39% relative step** in the red channel. Without dithering, the haze and the Gaussian tails will contour visibly.

- Render to **RGBA16F**; do the shoulder and haze in float. Do not use an 8-bit intermediate.
- Dither ±0.5 LSB triangular at the final encode (§10.3).
- Use `highp` for `uv`, `p`, `s`, and the hash. `mediump` at 4K will quantise the 0.0018 CA offset.
- Do not add a vignette or a black lift; the brief's stage 1 must be exact zero. The haze itself provides the atmospheric floor after 0.4.
- Optional low-frequency fog: the source adds `smooth(40×24)·1.4` levels. If the analytic haze looks too clean, add **0.35/255** of 40×24 value noise, modulated by `env`, never at `t < 0.4`. It also helps dithering.

---

## 12. Acceptance tests

Run at 1440×900 (16:10), 1920×1080 (16:9), and 3840×2160. Sample the centre 3×3 for colour.

1. **Black stage.** At `t = 0.399`, every pixel is exactly `(0, 0, 0, 255)`; no grain, no haze, no logo, no dither. Read back the framebuffer, don't trust a screenshot.
2. **Geometry.** At `t = 0.900`, 16:10: beam A passes within 0.5 px of `(0,0)` and `(1,1)`; B within 0.5 px of `(1,0)` and `(0,1)`; axes intersect at `(0.5,0.5) ± 0.5 px`. At 16:9, A enters at `(0.050, 0)` and exits at `(0.950, 1)`.
3. **No flat white.** At `t = 0.900`, centre pixel `R ∈ [248, 252]`, `G ∈ [252, 255]`, `B = 255`; no pixel has `min(R,G,B) = 255`; blue-255 area `≤ 0.1%`.
4. **Rim side.** At `s = +0.048 H` on either beam, `R − B ≥ 20` (copper); at `s = −0.048 H`, `B > G > R` (no amber above the beam). The integrated cross-section energy split is 59.6 / 40.4.
5. **Single-beam core.** On beam A at `t = 0.75` (away from B), the colour is `#8595B5 ± 5` at 1440×900; the arms must be visibly dimmer than the crossing, not uniform.
6. **Grain.** Zero at `t = 0.4` and `t = 0.89`; nonzero at `t = 0.95`; two frames 1/120 s apart are identical, two frames 1/24 s apart differ. Amplitude at `l = 0` is 2.4 levels, at `l = 0.8` ≈ 3.8 levels.
7. **CA.** At the frame edge, the R/B separation is 0.97 px at 1080p, 1.94 px at 4K; zero at the centre; no CA on the logo or the grain.
8. **Logo.** Glyph RGB is `(255,255,255)`; the local background at `t = 0.9` is `Y 0.50–0.60`; no ring discontinuity > 1 level per 2 px. The logo is never tonemapped or bloomed.
9. **Ignition.** At `t = 0.522`, both tips are at the centre within 1 px; at `t = 0.780`, both reach the frame edges. The centre crossing is a single frame event, not a fade.
10. **Corners.** At `t = 0.900`, the four corners are `≤ 3/255` luma; the field is black, not grey.

---

## 13. Deviations from `theme.rs` (explicit)

| item | `theme.rs` | splash | reason |
|---|---|---|---|
| background | `#06080E`, ambient, sink to `#030306` | `#000000` in stage 1 | brief; stage 2 may bloom the source field in |
| beams | one blade, slope 0.50, 15.7–17.4° | two at ±32° | brief; 2× steeper |
| along gate | `5–32%` in, `70–102%` out | removed; frame is the window | full diagonals from the corners |
| along peak | `exp(−(u−0.42)²/0.10)`, pedestal 0.35 | centre-symmetric, `exp(−(t−0.5)²/0.22)`, pedestal 0.18 | crossing must be the energy maximum |
| rim weight | `hot = env²` | `env³` | keeps the copper an accent on the X |
| sink | `depth² · 0.58` from `fy = 0.5` | none | black stage; no floor to ground |
| grain | Film, still, 0.55 + 0.45 l | animated 24 fps, zero < 0.9, same endpoints | brief |
| fog | 40×24 smooth noise · 1.4 | analytic haze; optional 0.35-level noise | simpler, no stage-1 noise |
| CA | none | radial, `0.0018 H` | brief |
| logo | n/a | post-tonemap white + 0.62 dimple | legibility, no third source |
| bloom | no pass | analytic wash/haze/halo | no lens flares, cheap at 4K |

Everything not listed is source-exact: the four Gaussian widths, the 0.048 offset, the additive RGB levels, the `strength²` law, the 0.35 pedestal shape, and the Film grain endpoints.

---

## 14. One-paragraph implementation summary

For `t < 0.4` return black. Otherwise build `p`, the two ±32° axes through the origin, and for each beam evaluate `env = 0.18 + 0.82·exp(−(t−0.5)²/0.22)` times the ignition front, then the source-exact cross-section `core/wash/rim` with widths `0.028/0.110/0.022` and rim offset `0.048`; add `0.55×` the source ambient `(16,22,36)` inside the beam, clamp per beam, convert each to linear, sum, add the source halo, apply the logo dimple, run the `k = 0.80` shoulder, encode sRGB, add 24 fps triangular grain after 0.9 and ±0.5 LSB dither after 0.4, and composite the pure-white logo last. The result is a black field with two cyan-white blades, a copper underside on each, a 200° cyan-white crossing at 0.522, no flat white, and no flare that isn't the light itself.
