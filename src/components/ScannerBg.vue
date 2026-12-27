<script setup lang="ts">
/*
 * Retro CRT scanner backdrop, adapted from the "Scanner" background of Vue Bits
 * (https://vue-bits.dev/backgrounds/scanner).
 * Copyright (c) 2025 David Haz. MIT + Commons Clause License Condition v1.0:
 * free to use as part of an application; the component itself may not be
 * sold or redistributed on its own.
 *
 * Changes: plain WebGL2 instead of ogl, no mouse interaction, colors follow
 * the app accent, mood and music energy shape two flowing bands,
 * ~30fps at CSS pixel resolution.
 */
import { onMounted, onUnmounted, ref, watch } from 'vue'
import { usePlayer } from '../composables/usePlayer'
import { useSpectrum } from '../composables/useSpectrum'
import { frameLoop } from '../utils/frameLoop'

const VERT = `#version 300 es
in vec2 position;
void main() {
  gl_Position = vec4(position, 0.0, 1.0);
}
`

const FRAG = `#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform float uEnergy;
uniform float uPace;
uniform vec3 uColor1;
uniform vec3 uColor2;
uniform vec3 uColor3;
out vec4 fragColor;

// A moving scan passes through each group of fine, anti-aliased lines.
vec3 ribbon(vec2 p, float phase, vec3 tint) {
    float x = p.x;
    float t = iTime + phase;
    float sweep = sin(4.6*x + 0.65*sin(t) + phase);
    float twist = cos(7.5*x - 0.85*t + phase);
    float axis = (0.21 + 0.22*uPace + 0.06*uEnergy) * sweep
               + 0.13*sin(8.0*x - t + phase) + 0.08*cos(4.0*x + 1.1*t);
    float spread = 0.31 + 0.17*twist + 0.06*sin(6.0*x + t);
    float d = (p.y - axis) / spread;
    float strand = d * (11.0 + 5.0*uPace) + 1.1*sin(4.0*d + t + x*3.0);
    float aa = max(fwidth(strand), 0.001);
    float line = 1.0 - smoothstep(0.0, min(0.5, 1.15*aa), abs(fract(strand + 0.5) - 0.5));
    line = mix(line, 0.32, smoothstep(0.25, 0.75, aa));
    float light = 0.5 + 0.5*cos(3.2*d + 2.4*x - t);
    float envelope = 1.0 - smoothstep(0.1, 1.25, abs(d));
    vec3 color = mix(tint, uColor3, 0.42*light*light);
    return color * envelope * (0.09 + 0.18*light + line*(0.39 + 0.64*light));
}

void main() {
    vec2 p = gl_FragCoord.xy / iResolution * 2.0 - 1.0;
    float portrait = 1.0 - smoothstep(0.93, 1.32, iResolution.x / iResolution.y);
    float side = smoothstep(0.27, 0.78, abs(p.x));
    p.y -= 0.08;
    vec2 a = p;
    vec2 b = p;
    a.y = mix(p.y, (p.y - 0.57)*2.1, portrait);
    b.y = mix(p.y, (p.y + 0.58)*2.15, portrait);
    vec3 col = ribbon(a, 0.0, uColor1) + (0.72 + 0.28*portrait)*ribbon(b, 1.7, uColor2);
    // Keep the title clear even where the two bands cross on narrow screens.
    float topBottom = smoothstep(0.32, 0.61, abs(p.y)) * (0.62 + 0.38*side);
    float mask = mix(0.025 + 0.975*side, topBottom, portrait);
    mask *= 1.0 - smoothstep(0.64, 0.94, abs(p.y));
    col *= mask * (0.84 + 0.35*uEnergy);
    fragColor = vec4(col, min(1.0, max(col.r, max(col.g, col.b))));
}
`

const props = defineProps<{ mood: string }>()
const paceByMood: Record<string, number> = { mix: 0.45, energetic: 1, dance: 0.8, relax: 0, melancholic: 0.2 }
const spectrum = useSpectrum()
const { isPlaying } = usePlayer()
const canvasEl = ref<HTMLCanvasElement | null>(null)

let gl: WebGL2RenderingContext | null = null
let prog: WebGLProgram | null = null
let uRes: WebGLUniformLocation | null = null
let uTime: WebGLUniformLocation | null = null
let uEnergy: WebGLUniformLocation | null = null
let uPace: WebGLUniformLocation | null = null
let pace = paceByMood[props.mood] ?? 0.45
let uColors: (WebGLUniformLocation | null)[] = []
let time = 0
let energy = 0
let targetEnergy = 0
let idleAt = 0
let accentObserver: MutationObserver | null = null
let accentKey = ''
let visible = true
let resizeObserver: ResizeObserver | null = null
let intersectionObserver: IntersectionObserver | null = null
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)')

/** ~30fps: the sweep is slow, and every frame shades the whole panel. */
const FRAME_MS = 33
const SPEED = 0.42
const IDLE_MS = 18000

function onSpectrum(levels: Float32Array) {
    let energy = 0
    for (let i = 0; i < levels.length; i++) energy += levels[i] * (i < 5 ? 0.14 : 0.027)
    targetEnergy = Math.min(1, energy)
}

function hslToRgb(h: number, s: number, l: number): [number, number, number] {
    s /= 100
    l /= 100
    const k = (n: number) => (n + h / 30) % 12
    const a = s * Math.min(l, 1 - l)
    const f = (n: number) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)))
    return [f(0), f(8), f(4)]
}

/** Neighboring hues from the cover, with a pale highlight for the peaks. */
function applyAccentColors() {
    if (!gl) return
    const style = document.documentElement.style
    const rawH = parseFloat(style.getPropertyValue('--accent-h'))
    const rawS = parseFloat(style.getPropertyValue('--accent-s'))
    const h = Number.isFinite(rawH) ? rawH : 265
    const s = Number.isFinite(rawS) ? rawS : 60
    const key = `${h.toFixed(1)}:${s.toFixed(1)}`
    if (key === accentKey) return
    accentKey = key
    const sat = Math.min(96, Math.max(s, 8) * 1.6)
    const stops = [
        hslToRgb((h + 344) % 360, sat, 58),
        hslToRgb((h + 32) % 360, sat, 64),
        hslToRgb(h, Math.min(sat, 30), 96),
    ]
    stops.forEach((c, i) => gl!.uniform3f(uColors[i], c[0], c[1], c[2]))
    if (!loop.running) draw()
}

function resize() {
    const canvas = canvasEl.value
    if (!canvas || !gl) return
    const rect = canvas.getBoundingClientRect()
    const dpr = Math.min(window.devicePixelRatio || 1, 1)
    const w = Math.max(1, Math.round(rect.width * dpr))
    const h = Math.max(1, Math.round(rect.height * dpr))
    if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w
        canvas.height = h
    }
    gl.viewport(0, 0, w, h)
    gl.uniform2f(uRes, w, h)
    draw()
}

function draw() {
    if (!gl) return
    gl.uniform1f(uPace, pace)
    gl.uniform1f(uTime, time)
    gl.uniform1f(uEnergy, energy)
    gl.clear(gl.COLOR_BUFFER_BIT)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
}

const loop = frameLoop((now, frameDt) => {
    const dt = Math.min(frameDt || FRAME_MS, 100)
    const steps = dt / (1000 / 60)
    energy += (targetEnergy - energy) * (1 - Math.pow(0.88, steps))
    pace += ((paceByMood[props.mood] ?? 0.45) - pace) * (1 - Math.exp(-dt / 380))
    time += dt / 1000 * SPEED * (0.65 + pace + energy * 1.4)
    draw()
    if (!isPlaying.value && now > idleAt) return false
}, () => energy > 0.01 ? FRAME_MS : 60)

function start() {
    if (reducedMotion.matches || !prog || !visible || document.hidden) return
    idleAt = performance.now() + IDLE_MS
    if (isPlaying.value) spectrum.start(onSpectrum)
    else spectrum.stop()
    loop.start()
}

watch([isPlaying, () => props.mood], start)

function onActivity() {
    if (isPlaying.value) return
    if (!loop.running) start()
    else idleAt = performance.now() + IDLE_MS
}

function stop() {
    loop.stop()
    spectrum.stop()
}

function onVisibility() {
    if (document.hidden || reducedMotion.matches) stop()
    else start()
}

function compile(type: number, src: string): WebGLShader | null {
    const sh = gl!.createShader(type)
    if (!sh) return null
    gl!.shaderSource(sh, src)
    gl!.compileShader(sh)
    if (!gl!.getShaderParameter(sh, gl!.COMPILE_STATUS)) {
        console.error('Scanner shader:', gl!.getShaderInfoLog(sh))
        return null
    }
    return sh
}

onMounted(() => {
    const canvas = canvasEl.value
    if (!canvas) return
    gl = canvas.getContext('webgl2', {
        alpha: true,
        premultipliedAlpha: true,
        antialias: false,
        depth: false,
        stencil: false,
        preserveDrawingBuffer: false,
        powerPreference: 'low-power',
    })
    if (!gl) return

    const vs = compile(gl.VERTEX_SHADER, VERT)
    const fs = compile(gl.FRAGMENT_SHADER, FRAG)
    if (!vs || !fs) return
    prog = gl.createProgram()
    gl.attachShader(prog, vs)
    gl.attachShader(prog, fs)
    gl.linkProgram(prog)
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
        console.error('Scanner program:', gl.getProgramInfoLog(prog))
        return
    }
    gl.useProgram(prog)

    const buf = gl.createBuffer()
    gl.bindBuffer(gl.ARRAY_BUFFER, buf)
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW)
    const loc = gl.getAttribLocation(prog, 'position')
    gl.enableVertexAttribArray(loc)
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0)

    uRes = gl.getUniformLocation(prog, 'iResolution')
    uPace = gl.getUniformLocation(prog, 'uPace')
    uTime = gl.getUniformLocation(prog, 'iTime')
    uEnergy = gl.getUniformLocation(prog, 'uEnergy')
    uColors = ['uColor1', 'uColor2', 'uColor3'].map(n => gl!.getUniformLocation(prog!, n))
    gl.clearColor(0, 0, 0, 0)

    time = 1.2
    applyAccentColors()
    accentObserver = new MutationObserver(applyAccentColors)
    accentObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['style'] })
    window.addEventListener('pointermove', onActivity)

    resizeObserver = new ResizeObserver(resize)
    resizeObserver.observe(canvas)
    resize()

    intersectionObserver = new IntersectionObserver(([entry]) => {
        visible = entry.isIntersecting
        if (visible) start()
        else stop()
    })
    intersectionObserver.observe(canvas)
    reducedMotion.addEventListener('change', onVisibility)
    document.addEventListener('visibilitychange', onVisibility)
    start()
})

onUnmounted(() => {
    stop()
    window.removeEventListener('pointermove', onActivity)
    accentObserver?.disconnect()
    resizeObserver?.disconnect()
    intersectionObserver?.disconnect()
    reducedMotion.removeEventListener('change', onVisibility)
    document.removeEventListener('visibilitychange', onVisibility)
    gl?.getExtension('WEBGL_lose_context')?.loseContext()
    gl = null
})
</script>

<template>
    <canvas ref="canvasEl" class="scannerBg" aria-hidden="true"></canvas>
</template>

<style scoped>
.scannerBg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    display: block;
    pointer-events: none;
}
</style>
