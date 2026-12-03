# palm — cold-boot splash (standalone)

A self-contained, reference-matched cold-boot title sequence for **palm**.
Pure black void, the home screen's single blade of light tearing in from the
upper left, the palm mark breathed in on the arc, and a held final frame that
is exactly the home wallpaper, pre-UI.

This directory is deliberately **not wired into the Rust app**. It is a
standalone artifact that can be opened in a browser, captured, or embedded in
the launch surface later.

```
splash/
  index.html                  16:9 stage, mark layer, optional debug HUD
  src/splash.js               WebGL2 renderer + timeline + public API
  src/palm-logo.svg           vector brand mark
  src/palm-logo-fallback.png  transparent raster fallback (same geometry)
  docs/sequence.md            frame-by-frame timing + optical specification
  docs/optics-spec.md         colour/falloff derivation (research notes)
  docs/logo-geometry.md       mark bounds + trace verification
  tools/capture-preview.mjs   frame-accurate film capture (CDP + ffmpeg)
  preview/                    1080p30 film + poster
```

## Run it

No build, no dependencies, no network.

```sh
cd splash
open index.html
```

Or serve it if your browser treats `file://` unusually:

```sh
python3 -m http.server 8731
open http://127.0.0.1:8731/
```

The page starts on pure black for 0.4 s, then runs the 3.2 s sequence and holds.
It is resolution-independent: the shader works in height-normalized units and
the mark is SVG, so the same composition renders at 1080p, 4K or 8K.

## Sequence at a glance

| Time | Stage | What happens |
| --- | --- | --- |
| 0.00–0.40 | **Void** | Mathematical black. No grain, no glow, no mark. |
| 0.40–0.86 | **Ignition** | One blade tears in from the upper left along the home arc; the tip lands on the crest at 0.49 s and reaches the right edge at 0.86 s. The navy field dawns beneath it. |
| 0.86–0.90 | **Settle** | The tip extinguishes; the blade locks into the wallpaper's window. |
| 0.90–2.40 | **Materialize** | The palm mark breathes in on the blade at the home watermark's seat; opacity, scale, blur and light absorption resolve slowly. |
| 2.40–3.20 | **Hold** | Perfectly still final frame — the home wallpaper, pre-UI. The one-shot renderer stops to guarantee stillness. |

The exact curves, widths, colours and layer table are in
[`docs/sequence.md`](docs/sequence.md).

## Preview artifacts

- [`preview/palm-cold-boot-1080p30.mp4`](preview/palm-cold-boot-1080p30.mp4) — the
  exact sequence at 1920×1080, 30 fps (3.2 s plus a 0.1 s hold tail), captured
  frame-by-frame through `PalmSplash.seek(t)`.
- [`preview/palm-cold-boot-poster.png`](preview/palm-cold-boot-poster.png) — the
  held final frame.

The capture pipeline is [`tools/capture-preview.mjs`](tools/capture-preview.mjs);
it needs Microsoft Edge, Node 22+, and ffmpeg. It can render other sizes:

```sh
WIDTH=3840 HEIGHT=2160 FPS=60 DPR=2 OUT=preview/4k node tools/capture-preview.mjs
```

## Controls

There is no visible chrome. For preview only:

| Input | Action |
| --- | --- |
| `R` | replay from the void |
| `Space` | replay once the hold is reached / while paused |
| `F` | toggle fullscreen |
| click | replay after the final hold |
| `Esc` | leave fullscreen (browser native) |

## Preview / QA switches

Append to the URL:

| Query | Effect |
| --- | --- |
| `?t=2.8` | freeze on an exact time (seconds) |
| `?debug=1` | stage/time HUD and timeline bar |
| `?loop=1` | loop the 3.2 s sequence with its 0.4 s void |
| `?dpr=2` | override render scale (try `4` for an 8K-intent capture on a 1080p stage) |
| `?mark=fallback` | force the transparent PNG mark instead of the SVG |

Examples:

```sh
open 'index.html?t=0.49&debug=1'     # the tip landing on the crest
open 'index.html?t=3.2&dpr=4'       # 8K-intent final still
open 'index.html?loop=1'            # timing review
```

## Host API

The sequence is exposed as `window.PalmSplash`:

```js
PalmSplash.play(0);          // play from 0 s
PalmSplash.replay();         // same
PalmSplash.seek(2.8);        // pause on a frame
PalmSplash.finish();         // hold the last frame
PalmSplash.time;             // current seconds
PalmSplash.duration;         // 3.2
PalmSplash.running;          // boolean
PalmSplash.timeline;         // frozen timing constants
```

When the one-shot sequence completes it dispatches:

```js
window.addEventListener('palmsplash:complete', (event) => {
  // event.detail.duration === 3.2
  // hand off to the application UI here
});
```

The splash can also be layered over an app window: the stage is transparent-free
pure black and fills a 16:9 box; the application can fade or remove it after the
event.

## Motion / rendering notes

- **Time-driven, not frame-driven.** Every value is a pure function of `t`, so
  any frame can be reproduced at any resolution.
- **WebGL2** with a full-screen triangle. The blade, field, sink and fog are
  analytic; no mip chains, no render targets, no extra passes.
- **Home parity.** The blade's geometry, colours, window and the navy field are
  ported term-for-term from `src/theme.rs wallpaper_image` (dark, variant 0),
  so the held final frame is the home wallpaper the app will fade into.
- **Colour** is linear light → sRGB transfer, with the blade's terms composed
  in linear so the ignition tip rolls to white. No tonemap: the settled blade
  keeps the wallpaper's exact colours.
- **Mark** is DOM/SVG above the canvas so the silhouette is edge-crisp at 8K.
  It is hidden until Stage 3; its outer bloom is `drop-shadow`, its internal
  falloff is a vector gradient.
- **Void** is exactly `#000000`. At `t < 0.4` the shader writes zero, grain is
  zero and the mark is hidden.
- **No UI chrome, no text, no window frame, no cursor.** The debug HUD is opt-in
  via `?debug=1` and is never part of the composition.
- `prefers-reduced-motion: reduce` jumps to the composed still at 2.6 s.

## Files not touched

Nothing under `src/`, `assets/`, `Cargo.toml` or the application bundle was
modified. This is a new, isolated directory.
