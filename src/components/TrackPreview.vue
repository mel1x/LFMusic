<script lang="ts">
import { ref, watch, effectScope, onBeforeUnmount } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { ExternalSearchTrack } from '../composables/useDownloads'
import { toast } from 'vue-sonner'
import { usePlayer } from '../composables/usePlayer'
import { useI18n } from '../composables/useI18n'
import PlayIcon from './Icons/PlayIcon.vue'

const owner = ref<symbol | null>(null)
let listeners: ReturnType<typeof effectScope> | null = null
let request: string | null = null
let objectUrl: string | null = null
let audio: HTMLAudioElement | null = null
let resumePath: string | null = null
let transition = Promise.resolve()
let watchingPlayer = false

function notifyPlaying(track: { artist: string | null, album: string | null, title: string | null, album_id?: number | null }) {
    void invoke('preview_playing', {
        artist: track.artist ?? '', album: track.album, albumId: track.album_id ?? null, title: track.title ?? '',
    }).catch(console.error)
}

function releaseFile() {
    if (request) void invoke('release_preview', { token: request }).catch(() => {})
    request = null
    if (objectUrl) URL.revokeObjectURL(objectUrl)
    objectUrl = null
}

function releaseAudio() {
    releaseFile()
    listeners?.stop()
    listeners = null
    if (!audio) return
    audio.onended = audio.onerror = audio.onplaying = null
    audio.pause()
    audio.removeAttribute('src')
    audio.load()
    audio = null
}
</script>

<script setup lang="ts">
const props = defineProps<{ track: ExternalSearchTrack }>()
const { t } = useI18n()
const { currentTrack, playbackState, volume, togglePlayPause } = usePlayer()
const id = Symbol()
const loading = ref(false)
const isPaused = () => playbackState.value === 'Paused'

function stop(resume = true) {
    if (owner.value !== id) return
    owner.value = null
    releaseAudio()
    transition = transition.then(async () => {
        if (owner.value) return
        const path = resumePath
        resumePath = null
        if (resume && path && currentTrack.value?.file_path === path && playbackState.value === 'Paused') {
            await togglePlayPause()
        }
    })
}

function failed() {
    if (owner.value !== id) return
    stop()
    toast.error(t('downloads.action.previewError'))
}

async function prepare(token: string) {
    const { title, artist, album, duration_secs, album_id } = props.track
    try {
        const data = await invoke<ArrayBuffer>('prepare_preview', {
            token, title, artist, album, albumId: album_id, duration: duration_secs,
        })
        if (request !== token) return
        if (!data?.byteLength) return failed()
        objectUrl = URL.createObjectURL(new Blob([data]))
        start(listeners, objectUrl)
    } catch {
        if (request === token) failed()
    }
}

function toggle() {
    if (owner.value === id) return stop()
    releaseAudio()
    owner.value = id
    loading.value = true
    // Follow library playback even after leaving the downloads page.
    if (!watchingPlayer) {
        watchingPlayer = true
        effectScope(true).run(() => {
            watch([playbackState, () => currentTrack.value?.file_path], ([state]) => {
                if (state === 'Playing' && currentTrack.value) notifyPlaying(currentTrack.value)
            })
        })
    }
    listeners = effectScope()
    listeners.run(() => {
        watch(volume, value => {
            if (owner.value === id && audio) audio.volume = Math.min(1, Math.max(0, value))
        })
        watch([playbackState, () => currentTrack.value?.file_path], ([state, path], [, previous]) => {
            if (state === 'Playing' || path !== previous) stop(false)
        })
        watch(() => props.track, () => stop())
    })
    request = crypto.randomUUID()
    void prepare(request)
}

function start(session: typeof listeners, url: string) {
    // Serialize player commands, but allow a slow preview to be cancelled immediately.
    transition = transition.then(async () => {
        if (owner.value !== id || listeners !== session) return
        if (playbackState.value === 'Playing') {
            const path = currentTrack.value?.file_path
            await togglePlayPause()
            if (!isPaused()) return listeners === session ? failed() : undefined
            resumePath = path ?? null
        }
        if (owner.value !== id || listeners !== session) return
        const clip = new Audio()
        audio = clip
        clip.volume = Math.min(1, Math.max(0, volume.value))
        clip.onplaying = () => {
            loading.value = false
            notifyPlaying(props.track)
        }
        clip.onended = () => stop()
        const onError = () => { if (audio === clip) failed() }
        clip.onerror = onError
        clip.src = url
        void clip.play().catch(onError)
    }).catch(() => { if (listeners === session) failed() })
}

defineExpose({ toggle })
onBeforeUnmount(() => stop())
</script>

<template>
    <button type="button" class="previewButton" :class="{ active: owner === id }"
        :aria-label="t(owner === id ? 'downloads.action.stopPreview' : 'downloads.action.preview') + ' - ' + track.title"
        v-tooltip="t(owner === id ? 'downloads.action.stopPreview' : 'downloads.action.preview')"
        @click.stop="toggle">
        <span class="previewIcon">
            <span v-if="owner === id && loading" class="previewSpinner"></span>
            <span v-else-if="owner === id" class="previewStop"></span>
            <PlayIcon v-else width="11" height="11" />
        </span>
    </button>
</template>

<style scoped>
.previewButton {
    position: absolute;
    inset: 0;
    opacity: var(--preview-opacity, 0);
    display: grid;
    place-items: center;
    background: transparent;
    cursor: pointer;
    border-radius: 6px;
    transition: opacity var(--duration-hover), background-color var(--duration-hover);
}
.previewIcon {
    display: grid;
    place-items: center;
    width: 25px;
    height: 25px;
    border-radius: 50%;
    background: rgba(0, 0, 0, 0.62);
    color: white;
    transition: background-color var(--duration-hover), color var(--duration-hover);
}
.previewButton:hover, .previewButton:focus-visible, .previewButton.active {
    opacity: 1;
    background: rgba(0, 0, 0, 0.36);
}
.previewButton:hover .previewIcon, .previewButton:focus-visible .previewIcon, .active .previewIcon {
    background: white;
    color: #202020;
}
.previewIcon svg { margin-left: 1px; }
.previewStop { width: 9px; height: 9px; border-radius: 2px; background: currentColor; }
.previewSpinner {
    width: 13px;
    height: 13px;
    border: 2px solid currentColor;
    border-right-color: transparent;
    border-radius: 50%;
    animation: spin 0.75s linear infinite;
}
@keyframes spin { to { transform: rotate(360deg); } }
</style>
