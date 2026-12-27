<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import { currentUiScale } from '../composables/useUiScale';
import { isPhoneViewport } from '../composables/usePlatform';
import { PATHS } from '../utils/holidayArt';
import { frameLoop } from '../utils/frameLoop';

interface Flake {
  x: number;
  y: number;
  vy: number;
  size: number;
  rot: number;
  vr: number;
  alpha: number;
  bucket: number;
  swayAmp: number;
  swayFreq: number;
  phase: number;
  /** Drawn as a snowflake glyph instead of a dot. */
  glyph: boolean;
}

/** Flakes per 100k px^2 of window. */
const DENSITY = 3.2;
/** ~30 fps: plenty for slow snow, and a full-window canvas redraw isn't free on 120/144Hz screens. */
const FRAME_MS = 33;
// Bound the backing store for this transparent overlay independently of monitor DPI.
const MAX_PIXELS = 900_000;
const ALPHA_LEVELS = [0.28, 0.42, 0.56, 0.70] as const;

const rand = (a: number, b: number) => a + Math.random() * (b - a);

const canvasRef = ref<HTMLCanvasElement | null>(null);
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

let flakes: Flake[] = [];
let ctx: CanvasRenderingContext2D | null = null;
let glyphSprite: HTMLCanvasElement | null = null;
let glyphSpriteRatio = 0;
let w = 0;
let h = 0;
let pxRatio = 1;
let time = 0;
let resizeObserver: ResizeObserver | null = null;

function ensureGlyphSprite() {
  if (glyphSprite && Math.abs(glyphSpriteRatio - pxRatio) < 0.05) return;
  const side = Math.max(16, Math.round(32 * pxRatio));
  if (!glyphSprite) glyphSprite = document.createElement('canvas');
  glyphSprite.width = side;
  glyphSprite.height = side;
  const gc = glyphSprite.getContext('2d');
  if (!gc) return;
  const k = side / 24;
  gc.clearRect(0, 0, side, side);
  gc.save();
  gc.scale(k, k);
  gc.strokeStyle = '#eaf6ff';
  gc.lineCap = 'round';
  gc.lineWidth = 1.8;
  gc.stroke(new Path2D(PATHS.flake));
  gc.restore();
  glyphSpriteRatio = pxRatio;
}

function spawn(initial: boolean): Flake {
  const glyph = Math.random() < 0.14;
  const size = glyph ? rand(8, 13) : rand(2, 5.5);
  const bucket = Math.floor(Math.random() * ALPHA_LEVELS.length);
  return {
    x: rand(0, w),
    y: initial ? rand(-20, h) : rand(-40, -10),
    vy: glyph ? rand(22, 36) : 12 + size * rand(4, 7),
    size,
    rot: rand(0, Math.PI),
    vr: glyph ? rand(-0.6, 0.6) : 0,
    alpha: ALPHA_LEVELS[bucket],
    bucket,
    swayAmp: rand(8, 26),
    swayFreq: rand(0.4, 1.1),
    phase: rand(0, Math.PI * 2),
    glyph,
  };
}

function resize() {
  const canvas = canvasRef.value;
  if (!canvas) return;
  const prevW = w, prevH = h;
  w = canvas.clientWidth;
  h = canvas.clientHeight;
  if (!w || !h) return;
  pxRatio = Math.min(1.5, (window.devicePixelRatio || 1) * currentUiScale(), Math.sqrt(MAX_PIXELS / (w * h)));
  const width = Math.round(w * pxRatio);
  const height = Math.round(h * pxRatio);
  if (width !== canvas.width) canvas.width = width;
  if (height !== canvas.height) canvas.height = height;
  ensureGlyphSprite();
  if (prevW > 0 && prevH > 0) {
    for (const f of flakes) {
      f.x *= w / prevW;
      f.y *= h / prevH;
    }
  }
  const target = Math.max(6, Math.min(70, Math.round((w * h) / 100000 * DENSITY * (isPhoneViewport() ? 0.6 : 1))));
  if (flakes.length > target) flakes.length = target;
  while (flakes.length < target) flakes.push(spawn(true));
}

const bucketedDots: Flake[][] = ALPHA_LEVELS.map(() => []);
const glyphs: Flake[] = [];

const loop = frameLoop((_now, dtMs) => {
  const dt = Math.min(dtMs / 1000, 0.05);
  time += dt;
  const c = ctx;
  if (!c) return;

  c.setTransform(1, 0, 0, 1, 0, 0);
  c.clearRect(0, 0, c.canvas.width, c.canvas.height);
  c.fillStyle = '#eaf6ff';

  for (let b = 0; b < bucketedDots.length; b++) bucketedDots[b].length = 0;
  glyphs.length = 0;

  for (let i = 0; i < flakes.length; i++) {
    let f = flakes[i];
    f.y += f.vy * dt;
    f.rot += f.vr * dt;
    if (f.y > h + 30) f = flakes[i] = spawn(false);
    if (f.glyph) glyphs.push(f);
    else bucketedDots[f.bucket].push(f);
  }

  // Batch dot flakes into one fill per alpha bucket.
  c.setTransform(pxRatio, 0, 0, pxRatio, 0, 0);
  for (let b = 0; b < ALPHA_LEVELS.length; b++) {
    const list = bucketedDots[b];
    if (!list.length) continue;
    c.globalAlpha = ALPHA_LEVELS[b];
    c.beginPath();
    for (let i = 0; i < list.length; i++) {
      const f = list[i];
      const x = f.x + f.swayAmp * Math.sin(f.phase + time * f.swayFreq);
      const r = f.size / 2;
      c.moveTo(x + r, f.y);
      c.arc(x, f.y, r, 0, Math.PI * 2);
    }
    c.fill();
  }

  if (glyphSprite && glyphs.length) {
    for (let i = 0; i < glyphs.length; i++) {
      const f = glyphs[i];
      const x = f.x + f.swayAmp * Math.sin(f.phase + time * f.swayFreq);
      const half = f.size / 2;
      c.setTransform(pxRatio, 0, 0, pxRatio, 0, 0);
      c.globalAlpha = f.alpha;
      c.translate(x, f.y);
      c.rotate(f.rot);
      c.drawImage(glyphSprite, -half, -half, f.size, f.size);
    }
  }
}, FRAME_MS);

function start() {
  loop.start();
}

function stop() {
  loop.stop();
}

function onVisibility() {
  if (document.hidden) stop();
  else start();
}

onMounted(() => {
  const canvas = canvasRef.value;
  if (!canvas) return;
  ctx = canvas.getContext('2d');
  if (!ctx) return;
  resize();
  resizeObserver = new ResizeObserver(resize);
  resizeObserver.observe(canvas);
  document.addEventListener('visibilitychange', onVisibility);
  if (!document.hidden) start();
});

onBeforeUnmount(() => {
  stop();
  resizeObserver?.disconnect();
  document.removeEventListener('visibilitychange', onVisibility);
  flakes = [];
  glyphSprite = null;
});
</script>

<template>
  <canvas v-if="!reducedMotion" ref="canvasRef" class="holidaySnow" aria-hidden="true"></canvas>
</template>

<style scoped>
.holidaySnow {
  position: fixed;
  top: 0;
  left: 0;
  width: calc(100vw / var(--overlay-scale, 1));
  height: calc(100dvh / var(--overlay-scale, 1));
  z-index: 100005;
  pointer-events: none;
}
</style>
