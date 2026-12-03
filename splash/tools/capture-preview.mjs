#!/usr/bin/env node
/*
 * Frame-accurate preview capture for the palm cold-boot splash.
 *
 * The splash is time-driven, so we drive `PalmSplash.seek(t)` for every frame
 * and ask Chromium for a screenshot. This produces exactly the same pixels as
 * playback, without relying on real-time screen recording.
 *
 * Usage:
 *   node tools/capture-preview.mjs
 *   WIDTH=3840 HEIGHT=2160 FPS=60 OUT=preview/4k node tools/capture-preview.mjs
 *
 * Requires Microsoft Edge (macOS), Node 22+ (global WebSocket + fetch), ffmpeg.
 */

import { spawn } from 'node:child_process';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const OUT_DIR = path.resolve(ROOT, process.env.OUT || 'preview');
const FRAME_DIR = path.join(OUT_DIR, 'frames');
const WIDTH = Number(process.env.WIDTH || 1920);
const HEIGHT = Number(process.env.HEIGHT || 1080);
const FPS = Number(process.env.FPS || 60);
const DPR = Number(process.env.DPR || 2);
const HOLD = Number(process.env.HOLD || 0.5);
const PORT = Number(process.env.PORT || 9333);
const URL = process.env.URL || 'http://127.0.0.1:8731/index.html';
const EDGE = process.env.EDGE ||
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge';

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForJson(port, timeoutMs = 15000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/list`);
      if (res.ok) return await res.json();
    } catch {}
    await sleep(120);
  }
  throw new Error('CDP did not come up');
}

class CDP {
  constructor(ws) {
    this.ws = ws;
    this.id = 0;
    this.pending = new Map();
    ws.addEventListener('message', (event) => {
      const msg = JSON.parse(event.data);
      if (!msg.id) return;
      const waiter = this.pending.get(msg.id);
      if (!waiter) return;
      this.pending.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message));
      else waiter.resolve(msg.result);
    });
  }

  send(method, params = {}) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
}

async function main() {
  if (!existsSync(EDGE)) throw new Error(`Edge not found at ${EDGE}`);
  await mkdir(FRAME_DIR, { recursive: true });
  await rm(FRAME_DIR, { recursive: true, force: true });
  await mkdir(FRAME_DIR, { recursive: true });

  const profile = path.join('/tmp', `palm-splash-capture-${process.pid}`);
  const browser = spawn(EDGE, [
    '--headless=new',
    `--remote-debugging-port=${PORT}`,
    `--user-data-dir=${profile}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-gpu-sandbox',
    '--hide-scrollbars',
    '--force-device-scale-factor=1',
    `--window-size=${WIDTH},${HEIGHT}`,
    'about:blank',
  ], { stdio: 'ignore' });

  let ws;
  try {
    const targets = await waitForJson(PORT);
    const page = targets.find((target) => target.type === 'page');
    if (!page) throw new Error('No page target');

    ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      ws.addEventListener('open', resolve, { once: true });
      ws.addEventListener('error', reject, { once: true });
    });
    const cdp = new CDP(ws);
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    await cdp.send('Emulation.setDeviceMetricsOverride', {
      width: WIDTH,
      height: HEIGHT,
      deviceScaleFactor: 1,
      mobile: false,
    });

    const query = new URLSearchParams({ t: '0', dpr: String(DPR) });
    await cdp.send('Page.navigate', { url: `${URL}?${query.toString()}` });
    await sleep(800);

    const ready = await cdp.send('Runtime.evaluate', {
      expression: `new Promise((resolve, reject) => {
        const started = performance.now();
        const check = () => {
          if (window.PalmSplash) return resolve(true);
          if (performance.now() - started > 10000) return reject(new Error('splash not ready'));
          requestAnimationFrame(check);
        };
        check();
      })`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (!ready.result?.value) throw new Error('splash did not initialise');

    await cdp.send('Runtime.evaluate', {
      expression: `Promise.all(Array.from(document.images).map((img) =>
        img.complete ? Promise.resolve() : new Promise((r) => { img.onload = img.onerror = r; })
      ))`,
      awaitPromise: true,
    });

    const duration = await cdp.send('Runtime.evaluate', {
      expression: 'PalmSplash.duration',
      returnByValue: true,
    });
    const total = duration.result.value;
    const frames = Math.ceil(total * FPS) + Math.ceil(HOLD * FPS);

    for (let i = 0; i < frames; i++) {
      const t = Math.min(total, i / FPS);
      await cdp.send('Runtime.evaluate', {
        expression: `PalmSplash.seek(${t})`,
        returnByValue: true,
      });
      await cdp.send('Runtime.evaluate', {
        expression: `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`,
        awaitPromise: true,
      });
      const shot = await cdp.send('Page.captureScreenshot', {
        format: 'png',
        fromSurface: true,
        captureBeyondViewport: false,
        clip: { x: 0, y: 0, width: WIDTH, height: HEIGHT, scale: 1 },
      });
      const file = path.join(FRAME_DIR, `frame_${String(i).padStart(5, '0')}.png`);
      await writeFile(file, Buffer.from(shot.data, 'base64'));
      if (i % 30 === 0 || i === frames - 1) {
        process.stdout.write(`\rframe ${i + 1}/${frames}  t=${t.toFixed(3)}s`);
      }
    }
    process.stdout.write('\n');

    const name = path.basename(OUT_DIR) === 'preview'
      ? `palm-cold-boot-${HEIGHT}p${FPS}.mp4`
      : `palm-cold-boot-${HEIGHT}p${FPS}.mp4`;
    const video = path.join(OUT_DIR, name);
    const ffmpeg = spawn('ffmpeg', [
      '-y', '-loglevel', 'error',
      '-framerate', String(FPS),
      '-i', path.join(FRAME_DIR, 'frame_%05d.png'),
      '-c:v', 'libx264',
      '-preset', 'slow',
      '-crf', '16',
      '-pix_fmt', 'yuv420p',
      '-movflags', '+faststart',
      '-an',
      video,
    ], { stdio: 'inherit' });

    const code = await new Promise((resolve) => ffmpeg.on('exit', resolve));
    if (code !== 0) throw new Error(`ffmpeg exited ${code}`);

    // Keep one composed still alongside the film, then drop the frame cache.
    const lastFrame = path.join(FRAME_DIR, `frame_${String(frames - 1).padStart(5, '0')}.png`);
    await writeFile(
      path.join(OUT_DIR, 'palm-cold-boot-poster.png'),
      await readFile(lastFrame),
    );
    if (process.env.KEEP_FRAMES !== '1') {
      await rm(FRAME_DIR, { recursive: true, force: true });
    }
    console.log(`\nwrote ${video}`);
  } finally {
    try { ws?.close(); } catch {}
    browser.kill('SIGTERM');
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
