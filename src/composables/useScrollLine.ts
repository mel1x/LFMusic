import { ref, computed, nextTick } from 'vue'

/**
 * Horizontal card row with arrow navigation: adaptive `--card-w`, `canPrev`/`canNext`. Call
 * `observe()` after the list mounts.
 */
export function useScrollLine(baseItemWidth = 190, gap = 16, maxVisible?: number) {
  const el = ref<HTMLElement | null>(null)
  const scrollLeft = ref(0)
  const scrollMax = ref(0)
  const itemWidth = ref(baseItemWidth)
  const measured = ref(false)
  let ro: ResizeObserver | null = null

  async function update() {
    const node = el.value
    if (!node) return
    const cw = node.clientWidth
    if (cw > 0) {
      const count = (cw + gap) / (baseItemWidth + gap)
      const n = maxVisible
        ? Math.min(maxVisible, Math.max(cw >= 280 ? 2 : 1, Math.round(count)))
        : Math.max(1, Math.floor(count))
      itemWidth.value = (cw - (n - 1) * gap) / n
      measured.value = true
    }
    await nextTick()
    scrollLeft.value = node.scrollLeft
    scrollMax.value = Math.max(0, node.scrollWidth - node.clientWidth)
  }
  function onScroll() {
    const node = el.value
    if (!node) return
    scrollLeft.value = node.scrollLeft
    scrollMax.value = Math.max(0, node.scrollWidth - node.clientWidth)
  }
  function scrollByPage(dir: 1 | -1) {
    const node = el.value
    if (!node) return
    const step = itemWidth.value + gap
    const visible = Math.round((node.clientWidth + gap) / step)
    const first = Math.round(node.scrollLeft / step)
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches
    // Change snapped pages as a unit so neither edge shows a partial tile.
    const snap = getComputedStyle(node).scrollSnapType !== 'none'
    node.scrollTo({
      left: (first + dir * visible) * step,
      behavior: reduced || snap ? 'instant' : 'smooth',
    })
    if (snap && !reduced) {
      node.animate([{ opacity: 0.65 }, { opacity: 1 }], { duration: 155, easing: 'ease-out' })
    }
  }
  function observe() {
    const node = el.value
    if (!node) return
    update()
    if (!ro) {
      ro = new ResizeObserver(() => update())
      ro.observe(node)
    }
  }
  function unobserve() { ro?.disconnect(); ro = null }

  const canPrev = computed(() => scrollLeft.value > 1)
  const canNext = computed(() => scrollLeft.value < scrollMax.value - 1)

  return { el, canPrev, canNext, itemWidth, measured, onScroll, scrollByPage, observe, unobserve, update }
}
