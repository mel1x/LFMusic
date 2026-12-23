<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'

import CoverImage from './CoverImage.vue'
import DownloadIcon from './Icons/DownloadIcon.vue'
import defaultCover from '../assets/cover.webp'

import { useDownloads, type ExternalSearchAlbum } from '../composables/useDownloads'
import { useI18n } from '../composables/useI18n'
import { tracksCountText } from '../utils/format'

const props = defineProps<{ album: ExternalSearchAlbum; releaseDate?: string }>()
const emit = defineEmits<{ (e: 'open'): void; (e: 'download'): void }>()

const { t } = useI18n()
const router = useRouter()
const { albumDetail, enqueue, notQueued, ytdlpMissing } = useDownloads()

const busy = ref(false)
const queued = ref(false)

function openAlbum() {
    emit('open')
    router.push(`/downloads/album/${props.album.id}`)
}
async function downloadAlbum() {
    if (busy.value || queued.value || ytdlpMissing.value) return
    emit('download')
    busy.value = true
    try {
        const detail = await albumDetail(props.album.id)
        if (!detail?.tracks.length) return
        const pending = notQueued(detail.tracks)
        if (pending.length > 0) await enqueue(pending)
        queued.value = true
    } catch (err) {
        console.error('Ошибка скачивания альбома:', err)
    } finally {
        busy.value = false
    }
}
</script>

<template>
    <div class="albumCard" @click="openAlbum">
        <div class="coverWrap">
            <button type="button" class="coverLink" :aria-label="album.title" @click.stop="openAlbum">
                <CoverImage class="cover" :src="album.cover_url" :fallback="defaultCover" />
            </button>
            <button
                type="button"
                class="fab"
                :aria-label="(queued ? t('downloads.albumQueued') : t('downloads.downloadAll')) + ' ' + album.title"
                :class="{ busy, queued }"
                :disabled="busy || queued || ytdlpMissing"
                v-tooltip="queued ? t('downloads.albumQueued') : t('downloads.downloadAll')"
                @click.stop="downloadAlbum"
            >
                <span v-if="busy" class="fabSpinner"></span>
                <svg v-else-if="queued" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>
                <DownloadIcon v-else width="18" height="18" />
            </button>
        </div>
        <div v-truncate class="cardTitle">{{ album.title }}</div>
        <div class="cardSub">
            <RouterLink v-if="album.artist_id != null" v-truncate class="subArtist clickable"
                :to="{ path: '/downloads/artist/' + album.artist_id, state: { artistName: album.artist } }"
                @click.stop>{{ album.artist }}</RouterLink>
            <span v-else v-truncate class="subArtist">{{ album.artist }}</span>
            <span v-if="releaseDate" class="subCount">{{ releaseDate }}</span>
            <span v-else-if="album.nb_tracks" class="subCount">{{ tracksCountText(album.nb_tracks) }}</span>
        </div>
    </div>
</template>

<style scoped>
.albumCard {
    width: var(--card-w, 100%);
    flex-shrink: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    cursor: pointer;
    user-select: none;
}
.coverWrap {
    position: relative;
    width: 100%;
    aspect-ratio: 1;
    border-radius: 12px;
    overflow: hidden;
    background-color: #202020;
    margin-bottom: 6px;
}
.coverLink { display: block; width: 100%; height: 100%; padding: 0; background: transparent; cursor: pointer; }
.coverLink:focus-visible .cover { filter: brightness(0.7); }
.cover {
    width: 100%;
    height: 100%;
    transition: filter var(--duration-hover) var(--ease-smooth);
}
.albumCard:hover .cover { filter: brightness(0.6); }
.fab {
    position: absolute;
    right: 10px;
    bottom: 10px;
    width: 42px;
    height: 42px;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    color: var(--light-bg);
    background-color: hsla(0, 0%, 100%, 0.96);
    opacity: 0;
    transform: translateY(6px) scale(0.92);
    transition: opacity var(--duration-hover) var(--ease-smooth), transform .2s cubic-bezier(0.34, 1.56, 0.64, 1), background-color var(--duration-hover) var(--ease-smooth);
}
.albumCard:hover .fab,
.albumCard:focus-within .fab,
.fab.busy,
.fab.queued {
    opacity: 1;
    transform: translateY(0) scale(1);
}
.fab:hover:not(:disabled) {
    background-color: hsl(var(--accent-h), min(var(--accent-s), 70%), 68%);
    transform: scale(1.06);
}
.fab:active:not(:disabled) {
    transform: scale(0.94);
    transition-duration: 80ms;
}
.fab:disabled { cursor: default; }
.fab.queued {
    color: hsl(var(--accent-h), min(var(--accent-s), 60%), 30%);
}
.fabSpinner {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid hsla(var(--accent-h), var(--accent-s), 20%, 0.25);
    border-top-color: hsla(var(--accent-h), var(--accent-s), 20%, 0.9);
    animation: spin .8s linear infinite;
}
@keyframes spin { to { transform: rotate(360deg); } }
.cardTitle {
    font-size: 14px;
    font-weight: 500;
    color: hsla(0, 0%, 100%, 0.94);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.cardSub {
    display: flex;
    align-items: center;
    min-width: 0;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    color: hsla(0, 0%, 100%, 0.45);
    white-space: nowrap;
}
.subArtist { color: inherit; text-decoration: none; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
.subArtist:focus-visible { text-decoration: underline; color: white; }
.subArtist.clickable:hover { color: hsla(0, 0%, 100%, 0.9); }
.subCount { flex-shrink: 0; }
.subCount::before {
    content: "\00B7";
    margin: 0 5px;
    opacity: 0.6;
}
</style>
