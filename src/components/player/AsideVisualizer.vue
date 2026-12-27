<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from 'vue';
import trackCover from '../../assets/trackCover.webp';

import TrackArtists from '../TrackArtists.vue';
import NextIcon from '../Icons/NextIcon.vue';
import { useSettings } from '../../composables/useSettings';
import { usePlayer } from '../../composables/usePlayer';
import { usePlayerUi } from '../../composables/usePlayerUi';
import { useI18n } from '../../composables/useI18n';
import { useSpectrum, SPECTRUM_BARS } from '../../composables/useSpectrum';
import { currentUiScale } from '../../composables/useUiScale';
import { localCoverSrcSet } from '../../utils/coverUrl';
import { frameLoop } from '../../utils/frameLoop';

const { settings } = useSettings();
const { t } = useI18n();
const { playNext, loadCoversForTracks, isPlaying } = usePlayer();
const { nextTrack, nextTrackTitle } = usePlayerUi();

const SEGMENTS = 7;
const CELLS = SPECTRUM_BARS * SEGMENTS;
const COL_GAP = 4;
const ROW_GAP = 3;
const RADIUS = 2;
const ACTIVE_FADE_MS = 80;
const IDLE_FADE_MS = 240;

const litCounts = new Int8Array(SPECTRUM_BARS);
litCounts.fill(-1);

// Flat RGBA arrays (0..255 for RGB, 0..1 for A) avoid per-frame allocations and DOM style churn.
const curColor = new Float32Array(CELLS * 4);
const startColor = new Float32Array(CELLS * 4);
const targetColor = new Float32Array(CELLS * 4);
const fadeStart = new Float64Array(CELLS);
const fadeDur = new Float32Array(CELLS);
const fading = new Uint8Array(CELLS);
const targetBucket = new Uint8Array(CELLS);
const cellX = new Float32Array(CELLS);
const cellY = new Float32Array(CELLS);
let cellW = 0;
let cellH = 0;
let cellR = 0;
let fadingCount = 0;

let accentR = 190;
let accentG = 190;
let accentB = 220;
let idlePeakStyle = 'rgba(190,190,220,0.7)';
const BUCKET_STYLES = [
    'rgba(255,255,255,0.06)',
    'rgba(255,255,255,0.16)',
    'rgba(255,255,255,0.42)',
    'rgba(255,255,255,0.75)',
    idlePeakStyle,
];
let lastAccentKey = '';
let accentObserver: MutationObserver | null = null;

function hslToRgb255(h: number, sPct: number, lPct: number): [number, number, number] {
    const s = Math.max(0, Math.min(100, sPct)) / 100;
    const l = Math.max(0, Math.min(100, lPct)) / 100;
    const k = (n: number) => (n + h / 30) % 12;
    const a = s * Math.min(l, 1 - l);
    const f = (n: number) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
    return [f(0) * 255, f(8) * 255, f(4) * 255];
}

function readPlayerAccent(): boolean {
    const style = document.documentElement.style;
    const h = parseFloat(style.getPropertyValue('--player-accent-h')) || 0;
    const s = Math.min(parseFloat(style.getPropertyValue('--player-accent-s')) || 0, 70);
    const key = `${h.toFixed(1)}:${s.toFixed(1)}`;
    if (key === lastAccentKey) return false;
    lastAccentKey = key;
    [accentR, accentG, accentB] = hslToRgb255(h, s, 74);
    idlePeakStyle = `rgba(${accentR | 0},${accentG | 0},${accentB | 0},0.7)`;
    BUCKET_STYLES[4] = idlePeakStyle;
    if (idle.value) {
        // Refresh idle peak target color for already-lit crests.
        for (let i = 0; i < SPECTRUM_BARS; i++) {
            const lit = litCounts[i];
            if (lit > 1) {
                const idx = (i * SEGMENTS + (lit - 1)) * 4;
                targetColor[idx] = accentR;
                targetColor[idx + 1] = accentG;
                targetColor[idx + 2] = accentB;
                targetColor[idx + 3] = 0.7;
                if (!fading[i * SEGMENTS + (lit - 1)]) {
                    curColor[idx] = accentR;
                    curColor[idx + 1] = accentG;
                    curColor[idx + 2] = accentB;
                    curColor[idx + 3] = 0.7;
                }
            }
        }
        paintCanvas();
    }
    return true;
}

const canvasRef = ref<HTMLCanvasElement | null>(null);
const meterBoxRef = ref<HTMLElement | null>(null);
let ctx: CanvasRenderingContext2D | null = null;
let meterW = 0;
let meterH = 0;
let meterDpr = 1;
let resizeObserver: ResizeObserver | null = null;

function setCellTarget(cell: number, r: number, g: number, b: number, a: number, bucket: number, now: number, dur: number) {
    const o = cell * 4;
    if (
        targetBucket[cell] === bucket &&
        Math.abs(targetColor[o] - r) < 0.5 &&
        Math.abs(targetColor[o + 1] - g) < 0.5 &&
        Math.abs(targetColor[o + 2] - b) < 0.5 &&
        Math.abs(targetColor[o + 3] - a) < 0.004
    ) {
        return;
    }
    targetBucket[cell] = bucket;
    targetColor[o] = r;
    targetColor[o + 1] = g;
    targetColor[o + 2] = b;
    targetColor[o + 3] = a;
    if (now > 0 && dur > 0 && !reducedMotion.matches) {
        startColor[o] = curColor[o];
        startColor[o + 1] = curColor[o + 1];
        startColor[o + 2] = curColor[o + 2];
        startColor[o + 3] = curColor[o + 3];
        fadeStart[cell] = now;
        fadeDur[cell] = dur;
        if (!fading[cell]) {
            fading[cell] = 1;
            fadingCount++;
        }
    } else {
        curColor[o] = r;
        curColor[o + 1] = g;
        curColor[o + 2] = b;
        curColor[o + 3] = a;
        if (fading[cell]) {
            fading[cell] = 0;
            fadingCount--;
        }
    }
}

function colorFor(isIdle: boolean, count: number, row: number): [number, number, number, number, number] {
    if (row >= count) return [255, 255, 255, 0.06, 0];
    if (isIdle) {
        // Only the crest gets the accent; a one-segment floor stays dim.
        if (row > 0 && row === count - 1) return [accentR, accentG, accentB, 0.7, 4];
        return [255, 255, 255, 0.16, 1];
    }
    if (row === count - 1) return [255, 255, 255, 0.75, 3];
    return [255, 255, 255, 0.42, 2];
}

function advanceFades(now: number): boolean {
    if (fadingCount === 0) return false;
    let changed = false;
    for (let cell = 0; cell < CELLS; cell++) {
        if (!fading[cell]) continue;
        const o = cell * 4;
        const dur = fadeDur[cell];
        const t = now === Infinity ? 1 : (now - fadeStart[cell]) / dur;
        changed = true;
        if (t >= 1) {
            curColor[o] = targetColor[o];
            curColor[o + 1] = targetColor[o + 1];
            curColor[o + 2] = targetColor[o + 2];
            curColor[o + 3] = targetColor[o + 3];
            fading[cell] = 0;
            fadingCount--;
        } else {
            const p = t < 0 ? 0 : t;
            curColor[o] = startColor[o] + (targetColor[o] - startColor[o]) * p;
            curColor[o + 1] = startColor[o + 1] + (targetColor[o + 1] - startColor[o + 1]) * p;
            curColor[o + 2] = startColor[o + 2] + (targetColor[o + 2] - startColor[o + 2]) * p;
            curColor[o + 3] = startColor[o + 3] + (targetColor[o + 3] - startColor[o + 3]) * p;
        }
    }
    return changed;
}

function paintCanvas() {
    const c = ctx;
    if (!c || meterW <= 0 || meterH <= 0 || cellW <= 0 || cellH <= 0) return;
    c.setTransform(1, 0, 0, 1, 0, 0);
    c.clearRect(0, 0, c.canvas.width, c.canvas.height);
    c.setTransform(meterDpr, 0, 0, meterDpr, 0, 0);

    // Batch steady cells into one path/fill per color bucket (5 max).
    for (let b = 0; b < 5; b++) {
        let hasAny = false;
        for (let cell = 0; cell < CELLS; cell++) {
            if (fading[cell] || targetBucket[cell] !== b) continue;
            if (!hasAny) {
                c.beginPath();
                hasAny = true;
            }
            c.roundRect(cellX[cell], cellY[cell], cellW, cellH, cellR);
        }
        if (hasAny) {
            c.fillStyle = BUCKET_STYLES[b];
            c.fill();
        }
    }

    if (fadingCount > 0) {
        for (let cell = 0; cell < CELLS; cell++) {
            if (!fading[cell]) continue;
            const o = cell * 4;
            const cr = curColor[o] | 0;
            const cg = curColor[o + 1] | 0;
            const cb = curColor[o + 2] | 0;
            const ca = curColor[o + 3];
            c.fillStyle = `rgba(${cr},${cg},${cb},${ca.toFixed(3)})`;
            c.beginPath();
            c.roundRect(cellX[cell], cellY[cell], cellW, cellH, cellR);
            c.fill();
        }
    }
}

function initColors() {
    for (let cell = 0; cell < CELLS; cell++) {
        const o = cell * 4;
        curColor[o] = startColor[o] = targetColor[o] = 255;
        curColor[o + 1] = startColor[o + 1] = targetColor[o + 1] = 255;
        curColor[o + 2] = startColor[o + 2] = targetColor[o + 2] = 255;
        curColor[o + 3] = startColor[o + 3] = targetColor[o + 3] = 0.06;
        fading[cell] = 0;
    }
    targetBucket.fill(0);
    fadingCount = 0;
    litCounts.fill(0);
}
initColors();

function resizeCanvas() {
    const box = meterBoxRef.value;
    const canvas = canvasRef.value;
    if (!box || !canvas) return;
    const cs = getComputedStyle(box);
    const padX = (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0);
    const padY = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
    meterW = Math.max(0, box.clientWidth - padX);
    meterH = Math.max(0, box.clientHeight - padY);
    meterDpr = Math.min(2, (window.devicePixelRatio || 1) * currentUiScale());
    cellW = (meterW - COL_GAP * (SPECTRUM_BARS - 1)) / SPECTRUM_BARS;
    cellH = (meterH - ROW_GAP * (SEGMENTS - 1)) / SEGMENTS;
    cellR = Math.min(RADIUS, cellW / 2, cellH / 2);
    for (let i = 0; i < SPECTRUM_BARS; i++) {
        const x = i * (cellW + COL_GAP);
        for (let j = 0; j < SEGMENTS; j++) {
            const cell = i * SEGMENTS + j;
            cellX[cell] = x;
            cellY[cell] = meterH - (j + 1) * cellH - j * ROW_GAP;
        }
    }
    const pw = Math.max(1, Math.round(meterW * meterDpr));
    const ph = Math.max(1, Math.round(meterH * meterDpr));
    if (canvas.width !== pw) canvas.width = pw;
    if (canvas.height !== ph) canvas.height = ph;
    ctx = canvas.getContext('2d');
    paintCanvas();
}

const activeFadeLoop = frameLoop((now) => {
    const changed = advanceFades(now);
    if (changed) paintCanvas();
    return fadingCount > 0;
}, 33);

const spectrum = useSpectrum();

function drawBars(levels: Float32Array, now = 0, paint = true): boolean {
    const isIdle = idle.value;
    const dur = isIdle ? IDLE_FADE_MS : ACTIVE_FADE_MS;
    const ts = now || performance.now();
    let dirty = false;
    for (let i = 0; i < SPECTRUM_BARS; i++) {
        const v = Math.min(1, levels[i] ?? 0);
        const lit = v < 0.04 ? 0 : Math.max(1, Math.round(v * SEGMENTS));
        const previous = litCounts[i];
        if (lit === previous) continue;
        litCounts[i] = lit;
        dirty = true;
        const end = previous < 0 ? SEGMENTS : Math.max(previous, lit);
        const start = previous < 0 ? 0 : Math.max(0, Math.min(previous, lit) - 1);
        for (let j = start; j < end; j++) {
            const [r, g, b, a, bucket] = colorFor(isIdle, lit, j);
            setCellTarget(i * SEGMENTS + j, r, g, b, a, bucket, now > 0 ? ts : 0, dur);
        }
    }
    if (dirty && paint) {
        paintCanvas();
        if (!isIdle && fadingCount > 0) activeFadeLoop.start();
    }
    return dirty;
}

// Match the CSS breakpoint so the hidden meter never subscribes to the audio stream.
const compact = window.matchMedia('(max-width: 768px), (pointer: coarse) and (max-width: 900px), (hover: none) and (max-width: 900px)');
const visible = ref(!compact.matches && !document.hidden);
function updateVisibility() {
    visible.value = !compact.matches && !document.hidden;
}
compact.addEventListener('change', updateVisibility);
document.addEventListener('visibilitychange', updateVisibility);
const mode = computed(() => settings.value.show_player_extra_block ? settings.value.player_extra_block_mode : null);
const showMeter = computed(() => mode.value === 'visualizer' && visible.value);

watch(meterBoxRef, (el) => {
    resizeObserver?.disconnect();
    resizeObserver = null;
    if (el) {
        resizeObserver = new ResizeObserver(resizeCanvas);
        resizeObserver.observe(el);
        resizeCanvas();
    }
}, { flush: 'post' });

watch(
    showMeter,
    (active) => {
        if (active) {
            if (!accentObserver) {
                accentObserver = new MutationObserver(readPlayerAccent);
                accentObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['style'] });
            }
            readPlayerAccent();
            spectrum.start((levels) => drawBars(levels, performance.now()));
        } else {
            spectrum.stop();
            activeFadeLoop.stop();
        }
    },
    { immediate: true },
);

// Idle state: a slow low wave runs across the columns while nothing plays.
const IDLE_FRAME_MS = 80;
const IDLE_DELAY_MS = 700;
const idleLevels = new Float32Array(SPECTRUM_BARS);
const idle = ref(false);
let idleStart = 0;
let lastWave = 0;
let idleTimer: ReturnType<typeof setTimeout> | null = null;

function idleWave(t: number, now = 0, paint = true): boolean {
    const fade = Math.min(1, t / 1.2);
    for (let i = 0; i < SPECTRUM_BARS; i++) {
        const w = 0.5 + 0.5 * Math.sin(t * 2.2 - i * 0.45);
        const ripple = 0.5 + 0.5 * Math.sin(t * 1.3 + i * 0.9);
        // The 1 / SEGMENTS lift keeps the whole wave one cell above the bottom row.
        idleLevels[i] = fade * (1 / SEGMENTS + 0.08 + 0.3 * w * w + 0.06 * ripple);
    }
    return drawBars(idleLevels, now, paint);
}

const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
const idleLoop = frameLoop((now) => {
    if (!idleStart) idleStart = now;
    if (reducedMotion.matches) {
        idleWave(2);
        advanceFades(Infinity);
        paintCanvas();
        return false;
    }
    let dirty = false;
    if (now - lastWave >= IDLE_FRAME_MS) {
        dirty = idleWave((now - idleStart) / 1000, now, false);
        lastWave = now;
    }
    if (advanceFades(now) || dirty) paintCanvas();
}, () => (fadingCount > 0 ? 33 : IDLE_FRAME_MS));

function stopIdle() {
    if (idleTimer) clearTimeout(idleTimer);
    idleTimer = null;
    if (!idle.value) return;
    idleLoop.stop();
    advanceFades(Infinity);
    idle.value = false;
    drawBars(new Float32Array(SPECTRUM_BARS));
}

watch(
    () => showMeter.value && !isPlaying.value,
    (shouldIdle) => {
        stopIdle();
        if (!shouldIdle) return;
        idleTimer = setTimeout(() => {
            idleTimer = null;
            idle.value = true;
            idleStart = 0;
            lastWave = 0;
            readPlayerAccent();
            idleLoop.start();
        }, IDLE_DELAY_MS);
    },
    { immediate: true },
);

onBeforeUnmount(() => {
    compact.removeEventListener('change', updateVisibility);
    document.removeEventListener('visibilitychange', updateVisibility);
    resizeObserver?.disconnect();
    accentObserver?.disconnect();
    activeFadeLoop.stop();
    stopIdle();
    spectrum.stop();
});

watch([() => mode.value === 'next_track', nextTrack], ([show, track]) => {
    if (show && track && !track.cover_art) {
        loadCoversForTracks([track]);
    }
}, { immediate: true });

const nextKey = computed(() => nextTrack.value?.file_path ?? '');
const nextCoverSet = computed(() => localCoverSrcSet(nextTrack.value?.cover_art));
</script>

<template>
    <div class="asideWrapper">
        <div v-if="mode" class="aside">
            <div
                v-if="mode === 'visualizer'"
                ref="meterBoxRef"
                class="asideMeter"
                :class="{ idle }"
                aria-hidden="true"
            >
                <canvas ref="canvasRef" class="asideCanvas"></canvas>
            </div>

            <button
                v-else
                type="button"
                class="asideNext"
                :disabled="!nextTrack"
                :aria-label="`${t('player.nextTrack')}: ${nextTrackTitle}`"
                @click="playNext()"
            >
                <Transition name="asideSwap" mode="out-in">
                    <div :key="nextKey" class="asideNextBody">
                        <span class="asideNextCover">
                            <img
                                v-if="nextTrack"
                                sizes="96px"
                                :srcset="nextCoverSet"
                                :src="nextTrack.cover_art || trackCover"
                                alt=""
                                decoding="async"
                                draggable="false"
                            />
                            <span v-if="nextTrack" class="asideNextHover"><NextIcon width="20" height="20" /></span>
                        </span>
                        <span class="asideNextInfo">
                            <span class="asideNextLabel">{{ t('player.nextTrack') }}</span>
                            <span v-truncate:top class="asideNextTitle">{{ nextTrackTitle }}</span>
                            <span v-if="nextTrack" class="asideNextArtist">
                                <TrackArtists :artist="nextTrack.artist" tooltipPlacement="top" />
                            </span>
                        </span>
                    </div>
                </Transition>
            </button>
        </div>
    </div>
</template>

<style scoped>
.asideWrapper {
    width: 240px;
    height: 100%;
    padding: 12px;
}
.aside {
    width: 100%;
    height: 100%;
    border-radius: 14px;
    background-color: var(--player-light-bg);
    overflow: hidden;
}

.asideMeter {
    contain: paint;
    height: 100%;
    padding: 12px;
}
.asideCanvas {
    display: block;
    width: 100%;
    height: 100%;
}

.asideNext {
    width: 100%;
    height: 100%;
    padding: 10px;
    border-radius: inherit;
    background-color: transparent;
    text-align: left;
    color: inherit;
    cursor: pointer;
    transition: background-color var(--duration-hover) var(--ease-smooth);
}
.asideNext:hover:not(:disabled) {
    background-color: hsla(0, 0%, 100%, 0.04);
}
.asideNext:disabled {
    cursor: default;
}
.asideNextBody {
    height: 100%;
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr);
    align-items: center;
    gap: 12px;
    min-width: 0;
}
.asideNextCover {
    position: relative;
    width: 56px;
    height: 56px;
    border-radius: 8px;
    overflow: hidden;
    background-color: hsla(0, 0%, 100%, 0.06);
}
.asideNextCover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
}
.asideNextHover {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    color: #fff;
    background-color: hsla(0, 0%, 0%, 0.45);
    opacity: 0;
    transition: opacity var(--duration-hover) var(--ease-smooth);
}
.asideNext:hover:not(:disabled) .asideNextHover {
    opacity: 1;
}
.asideNextInfo {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    user-select: none;
}
.asideNextLabel {
    font-size: 11px;
    font-weight: 600;
    line-height: 1.1;
    color: hsla(var(--player-accent-h), min(var(--player-accent-s), 60%), 78%, 0.7);
}
.asideNextTitle {
    min-width: 0;
    color: hsla(0, 0%, 100%, 0.9);
    font-size: 13px;
    font-weight: 600;
    line-height: 1.2;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.asideNext:disabled .asideNextTitle {
    color: hsla(0, 0%, 100%, 0.4);
}
.asideNextArtist {
    min-width: 0;
    color: hsla(0, 0%, 100%, 0.5);
    font-size: 12px;
    font-weight: 500;
    line-height: 1.2;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.asideSwap-enter-active,
.asideSwap-leave-active {
    transition: opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth);
}
.asideSwap-enter-from {
    opacity: 0;
    transform: translateY(6px);
}
.asideSwap-leave-to {
    opacity: 0;
    transform: translateY(-6px);
}

@media (prefers-reduced-motion: reduce) {
    .asideSwap-enter-active,
    .asideSwap-leave-active {
        transition: none;
    }
}

@media (max-width: 768px), (pointer: coarse) and (max-width: 900px), (hover: none) and (max-width: 900px) {
    .asideWrapper {
        display: none;
    }
}
</style>
