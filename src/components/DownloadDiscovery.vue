<script lang="ts">
interface Position { left: number; top: number; offset: number }
let savedPosition: Position | null = null
function takePosition(): Position | null {
    const saved = savedPosition
    savedPosition = null
    return saved
}
</script>

<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { onBeforeRouteLeave } from 'vue-router'
import { useDownloadDiscovery } from '../composables/useDownloadDiscovery'
import { downloadArtistRoute, trackKey, type ExternalSearchTrack } from '../composables/useDownloads'
import { useScrollLine } from '../composables/useScrollLine'
import { useI18n } from '../composables/useI18n'
import CoverImage from './CoverImage.vue'
import DownloadAlbumCard from './DownloadAlbumCard.vue'
import DownloadTrackRow from './DownloadTrackRow.vue'
import RefreshIcon from './Icons/RefreshIcon.vue'
import defaultCover from '../assets/cover.webp'

defineEmits<{ redownload: [track: ExternalSearchTrack] }>()
const { t, language } = useI18n()
const { enabled, loading, failed, cold, hasContent, releases, artists, tracks, more, offset, nextTracks, refresh } = useDownloadDiscovery()
const line = useScrollLine(214, 20, 6)
const { el, canPrev, canNext, itemWidth } = line
watch(el, () => {
    line.unobserve()
    line.observe()
}, { flush: 'post' })
watch(releases, () => {
    // Newer releases can be inserted before the first batch. Keep the initial page at the start.
    if (el.value && !canPrev.value) el.value.scrollLeft = 0
    void line.update()
}, { flush: 'post' })
onUnmounted(line.unobserve)

const root = ref<HTMLElement | null>(null)
const position = takePosition()
onBeforeRouteLeave(to => {
    if (!to.path.startsWith('/downloads/') && !to.path.startsWith('/settings')) return
    savedPosition = {
        left: el.value?.scrollLeft ?? 0,
        top: root.value?.parentElement?.scrollTop ?? 0,
        offset: offset.value,
    }
})
if (position) {
    watch(loading, busy => {
        if (busy) return
        offset.value = position.offset
        if (el.value && !el.value.scrollLeft) el.value.scrollLeft = position.left
        const page = root.value?.parentElement
        if (page && !page.scrollTop) page.scrollTop = position.top
    }, { flush: 'post', once: true })
}

const formatters = computed(() => ({
    recent: new Intl.DateTimeFormat(language.value, { day: 'numeric', month: 'short' }),
    older: new Intl.DateTimeFormat(language.value, { month: 'short', year: 'numeric' }),
}))
function releaseDate(date: string) {
    const d = new Date(date + 'T00:00:00')
    if (!Number.isFinite(d.getTime())) return date
    const formatter = d.getFullYear() === new Date().getFullYear() ? formatters.value.recent : formatters.value.older
    return formatter.format(d).replace(/ г\.$/, '')
}
</script>

<template>
    <div ref="root" class="discovery" :aria-busy="loading">
        <div v-if="!enabled" class="empty">
            <h2>{{ t('downloads.discovery.off') }}</h2>
            <RouterLink class="textAction" to="/settings/external">{{ t('downloads.discovery.settings') }}</RouterLink>
        </div>
        <div v-else-if="!hasContent && !loading" class="empty" role="status">
            <h2>{{ t(failed ? 'downloads.discovery.unavailable' : cold ? 'downloads.discovery.cold' : 'downloads.discovery.empty') }}</h2>
            <span v-if="cold">{{ t('downloads.discovery.coldHint') }}</span>
            <button type="button" class="textAction" @click="refresh">
                <RefreshIcon />{{ t(failed ? 'downloads.action.retry' : 'downloads.discovery.refresh') }}
            </button>
        </div>
        <template v-else>
            <section v-if="releases.length || loading" class="releaseSection">
                <header>
                    <h2>{{ t('downloads.discovery.releases') }}</h2>
                    <div class="controls">
                        <button class="provider" type="button" v-tooltip="t('downloads.discovery.privacy')"
                            :aria-label="t('downloads.discovery.privacy')" @click="$router.push('/settings/external')">
                            Deezer
                        </button>
                        <template v-if="releases.length && (canPrev || canNext)">
                            <button v-for="dir in ([-1, 1] as const)" :key="dir" type="button" class="arrow"
                                :disabled="dir === 1 ? !canNext : !canPrev"
                                :aria-label="t(dir === 1 ? 'downloads.discovery.next' : 'downloads.discovery.prev')"
                                @click="line.scrollByPage(dir)">
                                <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                                    stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round">
                                    <path :d="dir === 1 ? 'M9 6l6 6-6 6' : 'M15 6l-6 6 6 6'" />
                                </svg>
                            </button>
                        </template>
                    </div>
                </header>
                <div ref="el" class="releases" :style="{ '--card-w': itemWidth + 'px' }" @scroll="line.onScroll">
                    <DownloadAlbumCard v-for="album in releases" :key="album.id" :album="album"
                        :release-date="releaseDate(album.release_date)" />
                    <template v-if="loading && !releases.length">
                        <div v-for="n in 6" :key="'placeholder-' + n" class="placeholder" aria-hidden="true"><i></i><b></b><b></b></div>
                    </template>
                </div>
            </section>
            <section v-if="tracks.length || loading" class="suggestions">
                <header>
                    <h2>{{ t('downloads.discovery.tracks') }}</h2>
                    <button v-if="more" class="textAction" type="button" :aria-label="t('downloads.discovery.another')"
                        v-tooltip="t('downloads.discovery.another')" @click="nextTracks">
                        <RefreshIcon width="14" height="14" />{{ t('downloads.discovery.another') }}
                    </button>
                    <span v-else-if="loading" class="busy" role="status">{{ t('downloads.discovery.loading') }}</span>
                </header>
                <div class="trackGrid">
                    <DownloadTrackRow v-for="tr in tracks" :key="trackKey(tr.artist, tr.title)" :track="tr"
                        :show-album="false" @redownload="$emit('redownload', $event)" />
                    <template v-if="loading && !tracks.length">
                        <div v-for="n in 8" :key="n" class="placeholder row" aria-hidden="true"><i></i><b></b><b></b></div>
                    </template>
                </div>
            </section>
            <section v-if="artists.length">
                <header><h2>{{ t('downloads.discovery.related') }}</h2></header>
                <div class="artistGrid">
                    <RouterLink v-for="a in artists" :key="a.id" class="similar"
                        :to="downloadArtistRoute(a)">
                        <div class="portrait"><CoverImage :src="a.picture_url" :fallback="defaultCover" /></div>
                        <div class="artistText">
                            <strong v-truncate>{{ a.name }}</strong>
                            <span v-truncate>{{ t('downloads.discovery.because', { artist: a.seed }) }}</span>
                        </div>
                    </RouterLink>
                </div>
            </section>
            <div v-if="failed && !loading" class="partial" role="status">
                {{ t('downloads.discovery.partial') }}
                <button class="textAction" type="button" @click="refresh">{{ t('downloads.action.retry') }}</button>
            </div>
        </template>
    </div>
</template>

<style scoped>
.discovery {
    --muted: hsla(0, 0%, 100%, 0.72);
    --accent: hsl(var(--accent-h), min(var(--accent-s), 68%), 77%);
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    gap: 38px;
    margin-top: 18px;
}
header, .controls, .arrow, .textAction, .partial, .similar {
    display: flex;
    align-items: center;
}
header { justify-content: space-between; gap: 12px; margin-bottom: 16px; min-height: 34px; }
h2 { font: 800 21px/1.2 "Montserrat", "Inter", sans-serif; letter-spacing: -0.025em; color: #fff; }
.releaseSection h2 { font-size: clamp(22px, 2.4cqi, 28px); }
.controls { flex-shrink: 0; gap: 6px; }
button, .similar, .textAction {
    background: transparent;
    color: inherit;
    text-decoration: none;
    cursor: pointer;
    transition: color var(--duration-hover), background-color var(--duration-hover);
}
.provider, .busy, .partial { color: var(--muted); font-size: 12px; font-weight: 500; }
.provider { margin-right: 6px; padding: 6px; }
.provider:hover, .textAction:hover { color: #fff; }
.arrow {
    justify-content: center;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    color: white;
    background: hsla(0, 0%, 100%, 0.08);
}
.arrow:disabled { opacity: 0.35; cursor: default; }
.arrow:hover:enabled { background: hsla(0, 0%, 100%, 0.16); }
.textAction { color: var(--accent); font-size: 13px; font-weight: 600; gap: 7px; padding: 6px 0; }
.releases {
    display: flex;
    gap: 20px;
    overflow-x: auto;
    scrollbar-width: none;
    scroll-snap-type: x mandatory;
    overflow-anchor: none;
}
.releases::-webkit-scrollbar { display: none; }
.releases > * { scroll-snap-align: start; }
.releases :deep(.coverWrap) { border-radius: 16px; margin-bottom: 9px; }
.releases :deep(.cardTitle) { font-size: 16px; line-height: 1.3; font-weight: 600; }
.releases :deep(.subArtist) { white-space: normal; overflow-wrap: anywhere; }
.releases :deep(.cardSub) { align-items: baseline; color: var(--muted); font-size: 14px; line-height: 1.4; }
.releases :deep(.subCount) { margin-left: auto; padding-left: 8px; font-size: 13px; color: hsla(0, 0%, 100%, 0.61); }
.releases :deep(.subCount::before) { display: none; }
.suggestions header { margin-bottom: 10px; }
.trackGrid, .artistGrid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); column-gap: 32px; margin: 0 -12px; }
.trackGrid :deep(.dlRow) { padding: 0 12px; gap: 13px; height: 72px; }
.trackGrid :deep(.rowCoverWrap) { width: 52px; height: 52px; }
.trackGrid :deep(.rowCover) { border-radius: 9px; }
.trackGrid :deep(.rowInfo) { gap: 4px; }
.trackGrid :deep(.rowTitle), .artistText strong { font-size: 15px; font-weight: 600; }
.trackGrid :deep(.rowMeta) { font-size: 14px; height: auto; }
.trackGrid :deep(.rowMetaText), .trackGrid :deep(.rowTime), .trackGrid :deep(.actionBtn.idle) { color: var(--muted); }
.trackGrid :deep(.rowTime) { font-size: 13px; }
.trackGrid :deep(.actionBtn) { width: 40px; height: 40px; }
.trackGrid :deep(.rowProgress) { width: min(25%, 124px); }
.trackGrid :deep(.running .rowTime) { display: none; }
.artistGrid { grid-template-columns: repeat(3, minmax(0, 1fr)); row-gap: 4px; }
.similar { min-width: 0; gap: 14px; padding: 10px 12px; border-radius: 12px; }
.similar:hover, .similar:focus-visible { background: hsla(0, 0%, 100%, 0.055); }
.portrait { width: 56px; height: 56px; flex-shrink: 0; border-radius: 50%; overflow: hidden; }
.artistText { min-width: 0; display: grid; gap: 5px; }
.artistText > * { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.artistText strong { color: white; }
.artistText span { font-size: 14px; color: var(--muted); }
.partial { gap: 12px; }
.empty { display: flex; flex-direction: column; align-items: center; padding: 60px 0; gap: 12px; text-align: center; font-size: 14px; color: var(--muted); }
.placeholder { flex: 0 0 var(--card-w); }
.placeholder i, .placeholder b { display: block; background-color: hsla(0, 0%, 100%, 0.06); border-radius: 10px; }
.placeholder i { aspect-ratio: 1; }
.placeholder b { height: 12px; width: 80%; margin-top: 10px; }
.placeholder b + b { width: 52%; margin-top: 7px; }
.placeholder.row { padding: 7px 12px; }
.placeholder.row i { width: 48px; float: left; margin-right: 12px; }
.placeholder.row b { margin-left: 60px; width: 35%; }
.placeholder.row b + b { width: 24%; }
@media (prefers-reduced-motion: no-preference) {
    .placeholder { animation: pulse 1.6s ease-in-out infinite alternate; }
    @keyframes pulse { from { opacity: 0.55; } to { opacity: 1; } }
}
@container downloads (max-width: 840px) {
    .artistGrid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
@container downloads (max-width: 710px) {
    .trackGrid { grid-template-columns: minmax(0, 1fr); }
    .trackGrid :deep(.running .rowProgress) { width: auto; }
}
@container downloads (max-width: 510px) {
    .discovery { gap: 26px; margin-top: 8px; }
    .releaseSection h2 { font-size: 19px; text-wrap: balance; }
    .releases :deep(.cardTitle) { font-size: 15px; }
    .releases :deep(.cardSub) { flex-direction: column; align-items: stretch; }
    .releases :deep(.subCount) { margin: 0; padding: 0; }
    .trackGrid :deep(.dlRow) { gap: 8px; height: 66px; }
    .trackGrid :deep(.rowCoverWrap) { width: 46px; height: 46px; }
    h2 { font-size: 18px; }
    .provider { display: none; }
    .suggestions .textAction { font-size: 0; padding: 8px; gap: 0; }
    .textAction { font-size: 12px; flex-shrink: 0; }
    .artistGrid { grid-template-columns: minmax(0, 1fr); }
    .releases :deep(.fab) { opacity: 1; transform: none; width: 34px; height: 34px; }
}
</style>
