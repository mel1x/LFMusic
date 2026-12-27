import { watchEffect, type Directive, type WatchStopHandle } from 'vue'

// Per-frame values written straight to the DOM: the binding is a getter, so the owner's template
// never re-renders per frame.
type Getter = () => number

function liveDirective(apply: (el: HTMLElement, v: number) => void): Directive<HTMLElement, Getter> {
    const stops = new WeakMap<HTMLElement, WatchStopHandle>()
    const getters = new WeakMap<HTMLElement, Getter>()
    return {
        mounted(el, binding) {
            getters.set(el, binding.value)
            // 'post': runs after the patch, so a new `max` is applied before the value.
            stops.set(el, watchEffect(() => {
                const get = getters.get(el)
                if (get) apply(el, get())
            }, { flush: 'post' }))
        },
        updated(el, binding) {
            getters.set(el, binding.value)
        },
        unmounted(el) {
            stops.get(el)?.()
            stops.delete(el)
            getters.delete(el)
        },
    }
}

/** `v-live-width="() => percent"` -> `style.width = percent%`. */
export const vLiveWidth = liveDirective((el, v) => {
    el.style.width = `${Number.isFinite(v) ? v : 0}%`
})

const lastScale = new WeakMap<HTMLElement, number>()
/** `v-live-scale-x="() => percent"` -> compositor-only `transform: scaleX(0..1)`. */
export const vLiveScaleX = liveDirective((el, v) => {
    const ratio = Number.isFinite(v) ? Math.max(0, Math.min(1, v / 100)) : 0
    const prev = lastScale.get(el)
    if (prev !== undefined && Math.abs(ratio - prev) < 0.0002) return
    lastScale.set(el, ratio)
    el.style.transform = `scaleX(${ratio})`
})

const lastShift = new WeakMap<HTMLElement, number>()
/** `v-live-shift-x="() => percent"` -> compositor-only `translate3d(p-100%, 0, 0)` (preserves border-radius inside overflow:hidden). */
export const vLiveShiftX = liveDirective((el, v) => {
    const pct = Number.isFinite(v) ? Math.max(0, Math.min(100, v)) : 0
    const prev = lastShift.get(el)
    if (prev !== undefined && Math.abs(pct - prev) < 0.02) return
    lastShift.set(el, pct)
    el.style.transform = `translate3d(${pct - 100}%, 0, 0)`
})

/** `v-live-value="() => value"` -> input `value`. */
export const vLiveValue = liveDirective((el, v) => {
    const rounded = Number.isFinite(v) ? Math.round(v * 10) / 10 : 0
    const s = String(rounded)
    const input = el as HTMLInputElement
    if (input.value !== s) input.value = s
})
