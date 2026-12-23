import { onMounted, onUnmounted, useTemplateRef, watch } from 'vue'
import { useRoute } from 'vue-router'

/** One shared highlight follows the selected link, including after layout or UI scale changes. */
export function useNavSelection(name: string) {
    const route = useRoute()
    const nav = useTemplateRef<HTMLElement>(name)
    let observer: ResizeObserver | undefined

    function update() {
        const container = nav.value
        if (!container) return
        const link = container.querySelector<HTMLElement>('.router-link-active')
        if (!link?.offsetWidth) {
            container.removeAttribute('data-selected')
            return
        }
        container.style.setProperty('--selection-x', link.offsetLeft + 'px')
        container.style.setProperty('--selection-y', link.offsetTop + 'px')
        container.style.setProperty('--selection-w', link.offsetWidth + 'px')
        container.style.setProperty('--selection-h', link.offsetHeight + 'px')
        container.setAttribute('data-selected', '')
    }

    onMounted(() => {
        if (!nav.value) return
        update()
        observer = new ResizeObserver(update)
        observer.observe(nav.value)
        for (const link of nav.value.querySelectorAll('a')) observer.observe(link)
    })
    watch(() => route.path, update, { flush: 'post' })
    onUnmounted(() => observer?.disconnect())
}
