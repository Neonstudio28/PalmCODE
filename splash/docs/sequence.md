# palm cold-boot — sequence specification

The sequence is **3.2 seconds**, 16:9, and time-driven. Every frame is a pure
function of `t` seconds; nothing accumulates between frames. That makes the
sequence seekable, loopable, captureable at any DPR, and easy to port to a
native renderer later.

The composition is the **home screen's own wallpaper**: the single diagonal
blade of cool light with its warm lower rim, over the navy field. The held
final frame is that wallpaper exactly, pre-UI — so the splash hands off to the
home surface with no visual seam.

Source of truth: [`../src/splash.js`](../src/splash.js) (`TIMELINE`, `stateAt`,
`FRAG`) and [`../../src/theme.rs`](../../src/theme.rs) (`wallpaper_image`,
dark, variant 0). This document is the human-readable companion.

---

## 0. Frame and coordinate system

The shader works in the wallpaper's own space, ported from `theme.rs`:

```glsl
vec2 uv = gl_FragCoord.xy / uRes;
float fx = uv.x;            // 0 left → 1 right
float fy = 1.0 - uv.y;      // 0 top → 1 bottom (theme.rs convention)
float px = (fx - 0.5) * (uRes.x / uRes.y);   // aspect-corrected pair
float py = fy - 0.5;
```

The blade is a distance field in `fy` units:

```glsl
float dist = fy - (BEAM_X0 + fx * BEAM_SLOPE);   // 0.04, 0.50 — variant 0
```

- `dist = 0` on the beam line; positive is **below** it on screen.
- The line enters 4% below the top-left corner and drops half a frame height
  across the width — the home arc. On a 16:9 stage that is ~15.7° below
  horizontal in true angle; the wallpaper measures it vertically, so every
  width below is in `fy` units (at 1080p, `0.01` = 10.8 px).
- There is **one blade**. Its settled brightness window, colours and rim are
  the wallpaper's, exactly.

---

## 1. Absolute void — `0.000 – 0.400`

- Shader writes **exactly zero** (`uField = 0`, `uEnergy = 0`, `uGrain = 0`,
  `uMark = 0`); the navy field, its fog, the beam and the mark are all dark.
- Background is `#000000`.
- No grain, no dither, no glow, no mark.

This is not a fade-up from black. Nothing exists until 0.4 s.

---

## 2. Ignition — `0.400 – 0.900`

The appearance is an **extension event**, not an opacity fade. The blade is at
full intensity as soon as it exists; it *tears* into the void, upper-left to
lower-right, along the home arc.

### 2.1 Reveal front

```js
q    = clamp((t - 0.400) / 0.460, 0, 1);
grow = 1 - Math.pow(1 - q, 2.6);            // ease-out power
```

```glsl
front    = mix(-0.08, 1.24, grow);
revealed = 1.0 - smoothstep(front - 0.015, front + 0.050, fx);
```

- `t = 0.400` → `front = -0.08`, nothing visible.
- `t ≈ 0.425` → a short burning segment appears at the upper left.
- **`t = 0.490`** → the tip lands on the blade's bright crest (`fx = 0.42`),
  the exact seat where the mark will materialize.
- `t = 0.860` → `front = 1.24`; the full settled window is lit.
- `0.860 – 0.900` → the tip extinguishes; the blade locks.

### 2.2 Energy

```js
on        = smoothstep(0.400, 0.425, t);
overshoot = 0.30 * Math.exp(-Math.pow((t - 0.490) / 0.135, 2));
energy    = t < 0.400 ? 0 : on * (1 + overshoot);
if (t >= 0.900) energy = 1;
```

- 25 ms ignition ramp; a short `+30%` overshoot as the tip lands on the crest.
- From `0.900 s` onward, energy is exactly `1.0` — no breathing, no shimmer.

### 2.3 Field dawn

The navy field (base, cool air, halo, fog) fades up with the ignition and is
fully present by `0.88 s`:

```js
field = smoothstep(0.400, 0.88, t);
```

Stage 1 is pure black; the hold is the wallpaper. The dawn is the bridge.

### 2.4 Tip

The tip is a moving hot spot riding just ahead of the reveal front, and it dies
before the blade reaches the far edge so the settled frame is perfectly still:

```glsl
tip      = exp(-pow((fx - front) / 0.040, 2.0));
headFade = 1.0 - smoothstep(0.80, 0.985, grow);
strength = along * (0.35 + 0.65 * peak) * revealed
         * (1.0 + 1.7 * tip * headFade) * energy;
```

The tip multiplies `strength`, and the beam's light terms scale with
`strength²`, so the tip rolls to clipped white while the trailing blade keeps
the wallpaper's values.

### 2.5 Grain

Grain does not exist in the void. It condenses as the blade settles:

```js
grain = t < 0.46 ? 0 : smoothstep(0.46, 0.82, t) * 0.9;
```

---

## 3. Stabilization + mark materialization — `0.900 – 2.400`

### 3.1 Blade

From `0.900 s` to the end, the blade is frozen: same window, energy, colours
and rim. The only movement is the mark fade and film grain (24 fps).

### 3.2 Mark timing

The mark is the exact vector brand silhouette. It materializes at the home
watermark's seat — centred horizontally, 33% of the stage height from the top,
on the blade's bright crest — and is never a cut or pop.

```js
p  = clamp((t - 0.920) / (2.220 - 0.920), 0, 1);
op = Math.pow(p, 1.8);                      // slow, organic ease-in
scale = 0.958 + 0.042 * (1 - Math.pow(1 - p, 3));
blurPx = 0.014 * stageHeight * Math.pow(1 - p, 2);
```

| t | p | opacity | scale | blur (at 1080p) |
| --- | --- | --- | --- | --- |
| 0.92 | 0.000 | 0.000 | 0.958 | 15.1 px |
| 1.20 | 0.215 | 0.062 | 0.978 | 9.3 px |
| 1.60 | 0.523 | 0.312 | 0.992 | 5.1 px |
| 2.00 | 0.831 | 0.717 | 0.999 | 1.6 px |
| 2.22 | 1.000 | 1.000 | 1.000 | 0 px |

The mark is above the canvas. Its soft arrival is a CSS blur + opacity + scale;
there are no hard alpha edges. Its own bloom is a set of `drop-shadow` layers,
not an external light source. The SVG has a near-white vector gradient so the
silhouette has a gentle internal falloff at large sizes.

### 3.3 The mark takes the light

A soft radial dimple is tied to the mark alpha so the white silhouette remains
legible against the blade passing behind it. It reads as the mark focusing the
light, not as a black plate:

```glsl
vec2 q = (vec2(px, -py) - markCenter) / markRadius;   // shader p-space, y up
dimple = 1.0 - markAlpha * (0.42 * exp(-2.0 * dot(q,q)) +
                            0.18 * exp(-8.0 * dot(q,q)));
hdr *= dimple;
```

`markCenter` / `markRadius` come from the DOM mark's box each resize, so the
absorption and the silhouette always agree.

---

## 4. Final hold — `2.400 – 3.200`

- Blade locked; mark locked; no camera move, no breathing, no pulse.
- Film grain continues at 24 fps (it is the only living texture in the frame).
- At `3.200` the one-shot renderer draws the final tick and **stops**. The
  frame is a true still until replay.
- `palmsplash:complete` fires once with `{ duration: 3.2 }`.
- In `?loop=1`, time wraps to 0 at 3.2 s; the 0.4 s void becomes the cut to the
  next ignition.
- The held frame is the home wallpaper (dark, variant 0) plus the mark: the
  app can lift it straight into the home surface.

---

## 5. Optical stack (settled blade = the wallpaper)

All values are ported from `wallpaper_image` (dark). Beam terms are added in
**linear** light after the field; the settled sums match the wallpaper's
display-space sums to within ~2/255.

| Layer | Colour (0–255 add) | Profile | Gain |
| --- | --- | --- | --- |
| Field base | `(6, 8, 14)` | flat | 1 |
| Cool air | `(16, 22, 36)` | Gaussian at `px −0.20, py −0.24`, σ `0.74 / 0.55` | 1 |
| Composer halo | `(7, 11, 19)` | Gaussian at `px −0.08, py +0.06`, σ `0.42 / 0.30` | 1 |
| Field fog | `+1.4` grey | 40×24 value noise (wallpaper hash) | 1 |
| Core | `(168, 182, 205)` | `exp(−(dist/0.028)²)` | `hot` |
| Wash | `(20, 25, 38)` | `exp(−(dist/0.110)²)` | `strength` |
| Warm rim | `(126, 66, 24)` | `exp(−((dist−0.048)/0.022)²)` | `hot` |
| Volumetric lift | `(107, 133, 179)` linear | `exp(−(dist/0.160)²)` | `0.045 · strength` |

Where `strength = along · (0.35 + 0.65·peak) · revealed · (1 + tip) · energy`
and `hot = strength²`, with the wallpaper's own window:

```glsl
along = smoothstep(0.05, 0.32, fx) * (1.0 - smoothstep(0.70, 1.02, fx));
peak  = exp(-(fx - 0.42)² / 0.10);
```

The rim is deliberately on the **lower** edge only: the blade is asymmetric, as
in the app.

### 5.1 Bottom sink

```glsl
depth = smoothstep(0.50, 1.0, fy);
hdr  *= 1.0 - depth * depth * 0.58;
```

The field sinks toward the bottom, grounding the composer that will fade in
over it.

---

## 6. Post and grain

```glsl
vec3 color = toSRGB(hdr);    // linear field + linear beam → sRGB transfer
```

- No tonemap: the settled blade must equal the wallpaper's colours exactly.
  The ignition tip is the only thing allowed to clip, and only while moving.
- Grain is applied in display space **after** the transfer:
  - re-rolled at 24 fps (`floor(uTime * 24.0)`),
  - triangular noise from two hashes,
  - physical grain size `clamp(renderHeight / 1440, 1, 3)` pixels,
  - luminance weighting `0.42 + 0.58 * sqrt(luma)`,
  - amplitude `0.055 * grainState`.
- A `1/255` dither is added only once the sequence is lit, to prevent banding
  in the near-black field gradients.

Stage 1 has both grain and dither at exactly zero.

---

## 7. Resolution and 8K intent

- All spatial values are in `fx`/`fy` units; the composition is identical at
  any resolution.
- The mark is SVG, so it is resolution-independent; the raster fallback has a
  transparent alpha cut.
- DPR defaults to `min(devicePixelRatio, 2.5)`. `?dpr=4` on a 1920×1080 stage
  produces a 7680×4320 backing store, i.e. 8K intent. The shader is analytic
  and has no textures or render targets, so it scales without a quality switch.
- Grain size grows with render height so it remains fine at 4K/8K instead of
  disappearing into subpixel noise.

---

## 8. Frame-by-frame pseudocode

```js
const s = stateAt(t);                 // grow, energy, field, grain, markOpacity…
resizeIfNeeded();
gl.uniform1f(uGrow,   s.grow);
gl.uniform1f(uEnergy, s.energy);
gl.uniform1f(uField,  s.field);
gl.uniform1f(uGrain,  s.grain);
gl.uniform1f(uMark,   s.markOpacity);
gl.uniform2f(uMarkCenter, markMetrics.cx, markMetrics.cy);
gl.uniform2f(uMarkRadius, markMetrics.rx, markMetrics.ry);
gl.drawArrays(gl.TRIANGLES, 0, 3);

mark.style.opacity   = s.markOpacity;
mark.style.transform = `translate(-50%,-50%) scale(${s.markScale})`;
mark.style.filter    = `blur(${s.markBlur * stageH}px) ` +
                       `drop-shadow(...) drop-shadow(...) drop-shadow(...)`;
```

The mark's DOM box is centred at `(0, +0.17)` in the shader's y-up p-space —
33% of the stage height from the top. The shader's dimple uses the same
`markOpacity`, so the light absorption and the silhouette appear together.

---

## 9. Invariants

1. **Stage 1 is mathematically zero.** No grain, dither, field, blade or mark.
2. **No fades in Stage 2.** The blade extends; its intensity does not ramp in.
3. **One blade.** The arc is the home wallpaper's single diagonal of light;
   there is no crossing and no second streak.
4. **The hold is the wallpaper.** At `t ≥ 0.9` the settled blade, field, sink
   and fog equal `wallpaper_image` (dark, variant 0) within ~2/255.
5. **No third light.** Every bright thing belongs to the blade, the tip that
   rides it, or the mark's own glow.
6. **No UI.** The only optional chrome is the `?debug=1` HUD.
7. **Stillness is real.** In one-shot mode the clock stops at 3.2 s; the last
   frame is not animating.
