<script setup lang="ts">
import { onBeforeUnmount, watch } from 'vue'
import { useRoute } from 'vue-router'
import { isPhoneViewport } from '../composables/usePlatform'
import { settingsCategories } from '../utils/settingsCategories'

const props = defineProps<{ settings?: boolean }>()
const route = useRoute()
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
const desktop = ['/downloads', '/', '/collections', '/catalog', '/settings']
const phone = ['/', '/collections', '/search', '/catalog', '/settings']
const categories = settingsCategories.map(category => '/settings/' + category.id)

let historyIndex = window.history.state?.position
let horizontal = false
let direction = 1
let entering: Animation | undefined

watch(() => route.path, (to, from) => {
    const mobile = isPhoneViewport()
    const sections = props.settings ? categories : mobile ? phone : desktop
    const section = (path: string) => !props.settings && path.startsWith('/settings/') ? '/settings' : path
    const a = sections.indexOf(section(from))
    const b = sections.indexOf(section(to))
    const tabs = a >= 0 && b >= 0 && a !== b
    const position = window.history.state?.position
    // A parent link can push a new entry even though it closes a detail view.
    const back = from.startsWith(to + '/') || position < historyIndex
    horizontal = mobile || !tabs
    direction = tabs ? Math.sign(b - a) : back ? -1 : 1
    historyIndex = position
}, { flush: 'sync' })

function offset(distance: number) {
    return horizontal ? 'translateX(' + distance * direction + 'px)' : 'translateY(' + distance * direction + 'px)'
}

function skipMotion(el: Element) {
    return reducedMotion.matches || document.hidden || !el.animate
}

function enter(el: Element, done: () => void) {
    if (skipMotion(el)) return done()
    const distance = props.settings ? 6 : horizontal ? 14 : 9
    el.setAttribute('data-page-moving', '')
    const motion = el.animate([
        { opacity: 0.55, transform: offset(distance) },
        { opacity: 1, transform: offset(0) },
    ], { duration: props.settings ? 145 : 180, easing: 'cubic-bezier(.2,.8,.2,1)' })
    entering = motion
    motion.onfinish = () => {
        if (entering === motion) entering = undefined
        el.removeAttribute('data-page-moving')
        done()
    }
}

function cancelEnter(el: Element) {
    entering?.cancel()
    entering = undefined
    el.removeAttribute('data-page-moving')
}

onBeforeUnmount(() => entering?.cancel())
</script>

<template>
    <Transition :css="false" @enter="enter" @enter-cancelled="cancelEnter">
        <slot />
    </Transition>
</template>
