/*
 * palm — cold-boot splash
 * Standalone, dependency-free, WebGL2.
 *
 * The sequence is time-driven, not frame-driven: every visual value is derived
 * from `t` (seconds), so it can be seeked, rendered offline or captured at 8K.
 *
 *   Stage 1   0.00 – 0.40   absolute void. The shader emits mathematical zero.
 *   Stage 2   0.40 – 0.90   one blade ignites at the upper left and tears
 *                            down-right along the home-screen arc.
 *   Stage 3   0.90 – 2.40   locked blade; the palm mark breathes in on the arc.
 *   Stage 4   2.40 – 3.20   perfect held frame — the home wallpaper, pre-UI.
 *
 * Reference optical DNA lives in src/theme.rs `wallpaper_image`: the home
 * screen's navy field and its single diagonal blade of cool light with a warm
 * lower rim. The held final frame is that wallpaper, exactly.
 */
(() => {
  'use strict';

  const STAGE = document.getElementById('stage');
  const CANVAS = document.getElementById('light');
  const MARK = document.getElementById('mark');
  const MARK_SVG = document.getElementById('mark-svg');
  const MARK_FALLBACK = document.getElementById('mark-fallback');
  const HUD = document.getElementById('hud');
  const HUD_TIME = document.getElementById('hud-time');
  const HUD_STAGE = HUD.querySelector('.stage');
  const HUD_FILL = document.getElementById('hud-fill');

  const params = new URLSearchParams(location.search);
  const DEBUG = params.get('debug') === '1';

  /* ---------------------------------------------------------------- timeline */

  const T = Object.freeze({
    voidStart: 0.0,
    ignite: 0.4,
    peak: 0.49,      // tip lands on the blade's bright crest — the mark's seat
    settled: 0.86,
    steady: 0.9,
    markStart: 0.92,
    markFull: 2.22,
    hold: 2.4,
    end: 3.2,
  });

  const DURATION = T.end;
  const clamp01 = (x) => Math.min(1, Math.max(0, x));
  const smoothstep = (a, b, x) => {
    const t = clamp01((x - a) / (b - a));
    return t * t * (3 - 2 * t);
  };
  const mix = (a, b, t) => a + (b - a) * t;

  function stateAt(time) {
    const t = Math.max(0, Math.min(DURATION, time));

    // Ignition length. Ease-out power: most of the distance is covered in the
    // first 100 ms, so the blades tear into the void instead of fading in.
    const q = clamp01((t - T.ignite) / 0.46);
    const grow = t < T.ignite ? 0 : 1 - Math.pow(1 - q, 2.6);

    // Energy appears within ~25 ms and overshoots once as the tip lands on
    // the blade's bright crest, where the mark will materialize.
    let energy = 0;
    if (t >= T.ignite) {
      const on = smoothstep(T.ignite, T.ignite + 0.025, t);
      const overshoot = 0.30 * Math.exp(-Math.pow((t - T.peak) / 0.135, 2));
      energy = on * (1 + overshoot);
      if (t >= T.steady) energy = 1;
    }

    // The navy field dawns with the ignition so Stage 1 stays pure black and
    // the hold lands on the exact home-screen wallpaper.
    const field = smoothstep(T.ignite, 0.88, t);

    // Grain: never in the void. It condenses as the blade settles.
    const grain = t < 0.46 ? 0 : smoothstep(0.46, 0.82, t) * 0.9;

    // Mark: slow alpha breath, no hard edge. The blur resolves as it arrives.
    const lp = t < T.markStart ? 0 : clamp01((t - T.markStart) / (T.markFull - T.markStart));
    const markOpacity = Math.pow(lp, 1.8);
    const markEase = 1 - Math.pow(1 - lp, 3);
    const markScale = 0.958 + 0.042 * markEase;
    const markBlur = Math.pow(1 - lp, 2) * 0.014; // of stage height

    return { t, grow, energy, field, grain, lp, markOpacity, markScale, markBlur };
  }

  function stageName(t) {
    if (t < T.ignite) return 'STAGE 1 · VOID';
    if (t < T.steady) return 'STAGE 2 · IGNITION';
    if (t < T.hold) return 'STAGE 3 · MATERIALIZE';
    if (t <= T.end) return 'STAGE 4 · HOLD';
    return 'COMPLETE';
  }

  /* ------------------------------------------------------------------ shader */

  const VERT = `#version 300 es
  precision highp float;
  out vec2 vUv;
  void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    vUv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
  }`;

  const FRAG = `#version 300 es
  precision highp float;
  precision highp int;

  in vec2 vUv;
  out vec4 outColor;

  uniform vec2  uRes;
  uniform float uTime;
  uniform float uGrow;
  uniform float uEnergy;
  uniform float uField;
  uniform float uGrain;
  uniform float uMark;
  uniform vec2  uMarkCenter;
  uniform vec2  uMarkRadius;

  // Wallpaper geometry, ported from src/theme.rs wallpaper_image
  // (dark, variant 0): the blade enters 4% below the top-left corner and
  // drops half a frame height across the width. Widths are in fy units.
  const float BEAM_X0    = 0.04;
  const float BEAM_SLOPE = 0.50;

  float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
  }

  float hash13(vec3 p3) {
    p3 = fract(p3 * 0.1031);
    p3 += dot(p3, p3.zyx + 31.32);
    return fract((p3.x + p3.y) * p3.z);
  }

  vec3 srgbToLinear(vec3 c) {
    vec3 lo = c / 12.92;
    vec3 hi = pow((c + 0.055) / 1.055, vec3(2.4));
    return mix(lo, hi, step(vec3(0.04045), c));
  }

  // The wallpaper's integer hash and coarse value-noise fog, ported exactly
  // from theme.rs so the navy field has the same organic unevenness.
  float wallHash(uvec2 xy) {
    uint n = xy.x * 374761393u + xy.y * 668265263u;
    n = (n ^ (n >> 13)) * 1274126177u;
    return float((n ^ (n >> 16)) & 0xffffu) / 65535.0;
  }

  float wallFog(vec2 uv) {
    vec2 g = uv * vec2(40.0, 24.0);
    uvec2 id = uvec2(floor(g));
    vec2 f = fract(g);
    vec2 s = f * f * (3.0 - 2.0 * f);
    float a = wallHash(id);
    float b = wallHash(id + uvec2(1u, 0u));
    float c = wallHash(id + uvec2(0u, 1u));
    float d = wallHash(id + uvec2(1u, 1u));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
  }

  vec3 toSRGB(vec3 c) {
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), c));
  }

  void main() {
    // Wallpaper space (theme.rs convention): fx rightward, fy DOWNWARD, both
    // 0..1 across the stage; px,py are the aspect-corrected pair.
    vec2 uv = gl_FragCoord.xy / uRes;
    float fx = uv.x;
    float fy = 1.0 - uv.y;
    float aspect = uRes.x / uRes.y;
    float px = (fx - 0.5) * aspect;
    float py = fy - 0.5;

    // The blade: vertical distance below the beam line, in fy units.
    float dist = fy - (BEAM_X0 + fx * BEAM_SLOPE);

    // Ignition: a reveal front sweeps along the blade from the upper left.
    // Ahead of the front there is nothing; behind it the blade is already at
    // full intensity. No opacity ramp — light tears into the void.
    float front = mix(-0.08, 1.24, uGrow);
    float revealed = 1.0 - smoothstep(front - 0.015, front + 0.050, fx);

    // The settled window is exactly the wallpaper's: fade in from fx 0.05,
    // brightest at fx 0.42, fade out toward the right edge.
    float along = smoothstep(0.05, 0.32, fx) * (1.0 - smoothstep(0.70, 1.02, fx));
    float peak = exp(-(fx - 0.42) * (fx - 0.42) / 0.10);

    // The moving hot spot rides just ahead of the reveal and dies before the
    // blade settles, so the held frame is the home wallpaper, perfectly still.
    float tip = exp(-pow((fx - front) / 0.040, 2.0));
    float headFade = 1.0 - smoothstep(0.80, 0.985, uGrow);
    float strength = along * (0.35 + 0.65 * peak) * revealed
                   * (1.0 + 1.7 * tip * headFade) * uEnergy;
    float hot = strength * strength;

    float core = exp(-(dist * dist) / (0.028 * 0.028));
    float wash = exp(-(dist * dist) / (0.110 * 0.110));
    float rim  = exp(-pow((dist - 0.048) / 0.022, 2.0));

    // The navy field itself: base, cool air above the blade, composer halo,
    // and the wallpaper's coarse fog. All of it dawns with uField so the
    // void stage stays mathematically black.
    vec3 W = vec3(6.0, 8.0, 14.0) / 255.0;
    float amb = exp(-(pow((px + 0.20) / 0.74, 2.0) + pow((py + 0.24) / 0.55, 2.0)));
    W += amb * vec3(16.0, 22.0, 36.0) / 255.0;
    float halo = exp(-(pow((px + 0.08) / 0.42, 2.0) + pow((py - 0.06) / 0.30, 2.0)));
    W += halo * vec3(7.0, 11.0, 19.0) / 255.0;
    W += wallFog(vec2(fx, fy)) * 1.4 / 255.0;
    W *= uField;

    // Beam light is composed in linear so the ignition tip can roll to white
    // while the settled blade keeps the wallpaper's exact values.
    vec3 hdr = srgbToLinear(clamp(W, vec3(0.0), vec3(1.0)));
    hdr += srgbToLinear(vec3(168.0, 182.0, 205.0) / 255.0) * (hot * core);
    hdr += srgbToLinear(vec3(20.0, 25.0, 38.0) / 255.0) * (strength * wash);
    hdr += srgbToLinear(vec3(126.0, 66.0, 24.0) / 255.0) * (hot * rim);

    // A quiet volumetric lift around the blade so it reads as light in air at
    // splash scale, not a texture gradient. It vanishes with the energy.
    hdr += srgbToLinear(vec3(0.42, 0.52, 0.70))
         * (strength * exp(-(dist * dist) / (0.160 * 0.160)) * 0.045);

    // The mark sits on the blade. Light is softly absorbed behind it so the
    // silhouette keeps its edge; tied to the same mark alpha, not a new light.
    vec2 q = (vec2(px, -py) - uMarkCenter) / max(uMarkRadius, vec2(0.001));
    float dimple = 1.0 - uMark * (0.42 * exp(-dot(q, q) * 2.0) +
                                  0.18 * exp(-dot(q, q) * 8.0));
    hdr *= dimple;

    // The field sinks toward the bottom, grounding the chrome to come.
    float depth = smoothstep(0.50, 1.0, fy);
    hdr *= 1.0 - depth * depth * 0.58;

    vec3 color = toSRGB(hdr);

    // Film grain, re-rolled at 24 fps, scaled with the render so its physical
    // grain size stays cinematic at 4K/8K. Zero in Stage 1.
    float luma = dot(color, vec3(0.2126, 0.7152, 0.0722));
    float gsz = clamp(uRes.y / 1440.0, 1.0, 3.0);
    vec2 gp = floor(gl_FragCoord.xy / gsz);
    float f = floor(uTime * 24.0);
    float n1 = hash13(vec3(gp, f));
    float n2 = hash13(vec3(gp + 31.7, f + 11.0));
    float tri = n1 + n2 - 1.0;
    float grain = tri * uGrain * 0.055 * (0.42 + 0.58 * sqrt(luma));
    color += grain;

    // Ordered-ish dither for the near-black field gradients. It only exists
    // once the sequence is lit.
    float dither = (hash12(gl_FragCoord.xy + 0.5) - 0.5) * (1.0 / 255.0);
    color += dither * step(0.001, uGrain);

    outColor = vec4(max(color, vec3(0.0)), 1.0);
  }`;

  /* --------------------------------------------------------------- webgl init */

  const gl = CANVAS.getContext('webgl2', {
    alpha: false,
    antialias: false,
    depth: false,
    stencil: false,
    premultipliedAlpha: false,
    preserveDrawingBuffer: false,
    powerPreference: 'high-performance',
    desynchronized: true,
  });

  if (!gl) {
    document.body.classList.add('debug');
    if (HUD_STAGE) HUD_STAGE.textContent = 'WEBGL2 UNAVAILABLE';
    console.error('palm splash: WebGL2 is required.');
    return;
  }

  function compile(type, source) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      const log = gl.getShaderInfoLog(shader);
      gl.deleteShader(shader);
      throw new Error(log || 'shader compile failed');
    }
    return shader;
  }

  let program;
  try {
    const vs = compile(gl.VERTEX_SHADER, VERT);
    const fs = compile(gl.FRAGMENT_SHADER, FRAG);
    program = gl.createProgram();
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(program) || 'program link failed');
    }
  } catch (err) {
    console.error('palm splash:', err);
    if (HUD_STAGE) HUD_STAGE.textContent = 'SHADER ERROR';
    return;
  }

  gl.useProgram(program);
  gl.bindVertexArray(gl.createVertexArray());
  gl.clearColor(0, 0, 0, 1);
  gl.disable(gl.BLEND);
  gl.disable(gl.DEPTH_TEST);

  const U = {
    res: gl.getUniformLocation(program, 'uRes'),
    time: gl.getUniformLocation(program, 'uTime'),
    grow: gl.getUniformLocation(program, 'uGrow'),
    energy: gl.getUniformLocation(program, 'uEnergy'),
    grain: gl.getUniformLocation(program, 'uGrain'),
    field: gl.getUniformLocation(program, 'uField'),
    mark: gl.getUniformLocation(program, 'uMark'),
    markCenter: gl.getUniformLocation(program, 'uMarkCenter'),
    markRadius: gl.getUniformLocation(program, 'uMarkRadius'),
  };

  /* ---------------------------------------------------------------- sizing */

  let renderW = 1;
  let renderH = 1;
  let stageW = 1;
  let stageH = 1;

  const queryDpr = Number.parseFloat(params.get('dpr') || '');
  const maxDpr = Number.isFinite(queryDpr)
    ? Math.min(4, Math.max(1, queryDpr))
    : Math.min(window.devicePixelRatio || 1, 2.5);

  function resize() {
    const rect = STAGE.getBoundingClientRect();
    stageW = Math.max(2, rect.width);
    stageH = Math.max(2, rect.height);
    const dpr = maxDpr;
    renderW = Math.max(2, Math.round(stageW * dpr));
    renderH = Math.max(2, Math.round(stageH * dpr));
    if (CANVAS.width !== renderW || CANVAS.height !== renderH) {
      CANVAS.width = renderW;
      CANVAS.height = renderH;
    }
    gl.viewport(0, 0, renderW, renderH);
    updateMarkMetrics();
  }

  let markMetrics = { cx: 0, cy: 0, rx: 0.075, ry: 0.066 };

  function updateMarkMetrics() {
    const r = MARK.getBoundingClientRect();
    const s = STAGE.getBoundingClientRect();
    if (!r.width || !s.height) return;
    // Convert the DOM mark's box into the shader's height-normalized space.
    markMetrics = {
      cx: (r.left + r.width / 2 - s.left - s.width / 2) / s.height,
      cy: -(r.top + r.height / 2 - s.top - s.height / 2) / s.height,
      rx: (r.width * 1.02 * 0.5) / s.height,
      ry: (r.height * 1.02 * 0.5) / s.height,
    };
    const w = r.width;
    MARK.style.setProperty('--mark-glow-near', `${Math.max(1.5, w * 0.023)}px`);
    MARK.style.setProperty('--mark-glow-far', `${Math.max(8, w * 0.135)}px`);
  }

  /* ------------------------------------------------------------------ mark */

  const useFallback = params.get('mark') === 'fallback';
  if (useFallback) MARK_SVG.style.display = 'none';
  MARK_SVG.addEventListener('load', () => {
    if (!useFallback) MARK_FALLBACK.style.display = 'none';
  });
  MARK_SVG.addEventListener('error', () => {
    MARK_SVG.style.display = 'none';
    MARK_FALLBACK.style.display = 'block';
  });
  MARK_FALLBACK.style.display = useFallback ? 'block' : 'none';
  // The image can finish before this script runs; do not rely on the event
  // alone to decide whether the fallback is needed.
  if (MARK_SVG.complete && !MARK_SVG.naturalWidth) {
    MARK_SVG.style.display = 'none';
    MARK_FALLBACK.style.display = 'block';
  }

  /* ---------------------------------------------------------------- drawing */

  let currentT = 0;

  function draw(time) {
    currentT = Math.max(0, Math.min(DURATION, time));
    const st = stateAt(currentT);

    gl.useProgram(program);
    gl.bindVertexArray(gl.getParameter(gl.VERTEX_ARRAY_BINDING));
    gl.clear(gl.COLOR_BUFFER_BIT);

    gl.uniform2f(U.res, renderW, renderH);
    gl.uniform1f(U.time, currentT);
    gl.uniform1f(U.grow, st.grow);
    gl.uniform1f(U.energy, st.energy);
    gl.uniform1f(U.grain, st.grain);
    gl.uniform1f(U.field, st.field);
    gl.uniform1f(U.mark, st.markOpacity);
    gl.uniform2f(U.markCenter, markMetrics.cx, markMetrics.cy);
    gl.uniform2f(U.markRadius, markMetrics.rx, markMetrics.ry);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    // The mark is pure white with a colour-matched bloom. It is DOM/SVG so the
    // silhouette is edge-crisp at any DPR, including 8K captures.
    if (st.markOpacity > 0.0001) {
      const blurPx = st.markBlur * stageH;
      const near = Math.max(1.5, stageW * 0.052 * 0.023);
      const far = Math.max(8, stageW * 0.052 * 0.135);
      MARK.style.opacity = st.markOpacity.toFixed(5);
      MARK.style.transform = `translate(-50%, -50%) scale(${st.markScale.toFixed(5)})`;
      MARK.style.filter =
        `blur(${blurPx.toFixed(2)}px) ` +
        `drop-shadow(0 0 ${(near * 1.35).toFixed(2)}px rgba(255,255,255,0.78)) ` +
        `drop-shadow(0 0 ${(far * 1.45).toFixed(2)}px rgba(144,201,255,0.42)) ` +
        `drop-shadow(0 0 ${(far * 2.4).toFixed(2)}px rgba(104,172,255,0.18))`;
      MARK.style.visibility = 'visible';
    } else {
      MARK.style.opacity = '0';
      MARK.style.visibility = 'hidden';
    }

    if (DEBUG) {
      HUD_TIME.textContent = `${currentT.toFixed(3)} s`;
      HUD_STAGE.textContent = stageName(currentT);
      HUD_FILL.style.width = `${(currentT / DURATION) * 100}%`;
    }
  }

  /* ------------------------------------------------------------------- clock */

  let raf = 0;
  let running = false;
  let paused = true;
  let startWall = 0;
  let playOffset = 0;
  let completed = false;
  const loop = params.get('loop') === '1' || params.get('loop') === 'true';
  const reduced = window.matchMedia &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  let hiddenAt = 0;

  function tick(now) {
    if (!running) return;

    let t;
    if (loop) {
      t = ((now - startWall) / 1000 + playOffset) % DURATION;
      completed = false;
    } else {
      t = (now - startWall) / 1000 + playOffset;
      if (t >= DURATION) {
        t = DURATION;
        if (!completed) {
          completed = true;
          draw(t);
          window.dispatchEvent(new CustomEvent('palmsplash:complete', {
            detail: { duration: DURATION },
          }));
          running = false;
          paused = true;
          return;
        }
      }
    }

    draw(t);
    raf = requestAnimationFrame(tick);
  }

  function play(from = 0) {
    cancelAnimationFrame(raf);
    completed = false;
    paused = false;
    running = true;
    playOffset = from;
    startWall = performance.now();
    if (from >= DURATION && !loop) {
      draw(DURATION);
      running = false;
      paused = true;
      completed = true;
      return;
    }
    raf = requestAnimationFrame(tick);
  }

  function seek(time) {
    cancelAnimationFrame(raf);
    running = false;
    paused = true;
    completed = false;
    draw(Math.max(0, Math.min(DURATION, time)));
  }

  /* -------------------------------------------------------------------- boot */

  function registerControls() {
    const settle = () => {
      resize();
      if (!running) draw(currentT);
    };

    window.addEventListener('resize', settle, { passive: true });
    if (typeof ResizeObserver !== 'undefined') {
      new ResizeObserver(settle).observe(STAGE);
    }

    // Deliberate, chrome-free controls for previewing the sequence.
    window.addEventListener('keydown', (event) => {
      if (event.key === 'r' || event.key === 'R') {
        play(0);
      } else if (event.key === ' ' && (currentT >= DURATION || paused)) {
        event.preventDefault();
        play(0);
      } else if (event.key === 'f' || event.key === 'F') {
        if (!document.fullscreenElement) {
          STAGE.requestFullscreen?.().catch(() => {});
        } else {
          document.exitFullscreen?.().catch(() => {});
        }
      }
    }, { passive: false });

    STAGE.addEventListener('click', () => {
      if (!running && currentT >= DURATION) play(0);
    });

    // If the tab was hidden during the boot, do not fast-forward past the art;
    // resume from the frame that was on screen.
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        hiddenAt = performance.now();
      } else if (running && hiddenAt) {
        startWall += performance.now() - hiddenAt;
        hiddenAt = 0;
      }
    });
  }

  function boot() {
    resize();
    if (DEBUG) document.body.classList.add('debug');
    registerControls();

    const frozen = Number.parseFloat(params.get('t') || '');
    if (reduced) {
      seek(T.hold + 0.2); // composed still for reduced-motion environments
      return;
    }
    if (Number.isFinite(frozen)) {
      seek(frozen);
      return;
    }

    // The void begins only after the shader is live and the first frame is
    // black; loading time can never eat the 0.4 s of darkness.
    draw(0);
    startWall = performance.now();
    running = true;
    paused = false;
    raf = requestAnimationFrame(tick);
  }

  window.PalmSplash = Object.freeze({
    play,
    replay: () => play(0),
    seek,
    finish: () => seek(DURATION),
    resize: () => {
      resize();
      draw(currentT);
    },
    get time() { return currentT; },
    get duration() { return DURATION; },
    get running() { return running; },
    timeline: T,
  });

  // Wait one frame so type and layout settle before the clock starts.
  requestAnimationFrame(() => requestAnimationFrame(boot));
})();
