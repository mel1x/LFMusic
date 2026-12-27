<script setup lang="ts">
import { computed } from 'vue'
import { localCoverSrcSet } from '../utils/coverUrl'

const props = defineProps<{ src: string }>()
defineOptions({ inheritAttrs: false })

const srcSet = computed(() => localCoverSrcSet(props.src))
</script>

<template>
    <Transition name="cover-fade" mode="out-in">
        <img :key="src" :src="src" :srcset="srcSet" decoding="async" v-bind="$attrs" draggable="false" />
    </Transition>
</template>

<style>
.cover-fade-enter-active,
.cover-fade-leave-active {
    transition: opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth) !important;
}
.cover-fade-enter-from {
    opacity: 0;
    transform: scale(1.02);
}
.cover-fade-leave-to {
    opacity: 0;
    transform: scale(0.99);
}
</style>
