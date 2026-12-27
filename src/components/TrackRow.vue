<script lang="ts">
export const TRACK_ROW_HEIGHT = 58
const rowStyle = { height: TRACK_ROW_HEIGHT + 'px' }
</script>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '../composables/useI18n'
import type { TrackMetadata } from '../composables/usePlayer'
import { usePlayer } from '../composables/usePlayer'
import { usePlaylists } from '../composables/usePlaylists'
import { localCoverSrcSet } from '../utils/coverUrl'
import TrackArtists from './TrackArtists.vue'
import PlayIcon from './Icons/PlayIcon.vue'
import PauseIcon from './Icons/PauseIcon.vue'
import MoreIcon from './Icons/MoreIcon.vue'
import HeartIcon from './Icons/HeartIcon.vue'
import defaultTrackCover from '../assets/trackCover.webp'

const props = withDefaults(
    defineProps<{
        track: TrackMetadata
        /** This row's file_path is the one currently loaded in the player. */
        active?: boolean
        /** Active and paused (vs. active and playing). */
        activePaused?: boolean
        /** This row's context menu is open (hides the time, pins the "..." button visible). */
        menuOpen?: boolean
        /** Position shown before the cover (collection pages). */
        rank?: number | null
        /** Collection layout with room for a rank and duration. */
        large?: boolean
    }>(),
    { active: false, activePaused: false, menuOpen: false, rank: null, large: false },
)

const emit = defineEmits<{
    (e: 'rowClick', event: MouseEvent): void
    (e: 'coverClick'): void
    (e: 'openMenu', event: MouseEvent): void
}>()

const { t } = useI18n()
const { formatTime } = usePlayer()

const { isFavorite, toggleFavorite, ensureFavoritesLoaded } = usePlaylists()
void ensureFavoritesLoaded()

// Local cover URLs support cached thumbnails. Keep the original for full-size views.
const rowCoverSet = computed(() => localCoverSrcSet(props.track.cover_art))

const isFav = computed(() => isFavorite(props.track.file_path))

function onToggleFav() {
    void toggleFavorite(props.track.file_path)
}

function displayName(track: TrackMetadata): string {
    return track.title || track.file_path.split(/[\\/]/).pop()?.replace(/\.[^/.]+$/, '') || ''
}
</script>

<template>
    <div
        class="trackElem"
        :style="rowStyle"
        :class="{ active, activePaused, large }"
        @click="emit('rowClick', $event)"
    >
        <span v-if="rank != null" class="trackRank">{{ rank }}</span>
        <button type="button" class="trackCover"
            :aria-label="t(active && !activePaused ? 'player.pause' : 'player.play') + ' ' + displayName(track)"
            @click.stop="emit('coverClick')">
            <img
                sizes="(max-width: 900px) 56px, 96px"
                :srcset="rowCoverSet"
                :src="track.cover_art || defaultTrackCover"
                alt=""
                decoding="async"
                draggable="false"
                class="trackCoverImg"
            />
            <span v-if="active && !activePaused" class="playingAnim" aria-hidden="true"><i></i><i></i><i></i></span>
            <span class="hoverIcon">
                <PauseIcon v-if="active && !activePaused" width="12" height="12" />
                <PlayIcon v-else width="12" height="12" style="margin: 0; padding: 0;" />
            </span>
        </button>
        <div class="trackInfo">
            <div v-truncate class="trackName">{{ displayName(track) }}</div>
            <div class="trackArtist"><TrackArtists :artist="track.artist" /></div>
        </div>
        <button
            type="button" class="trackFavBtn"
            :aria-pressed="isFav"
            :aria-label="t('trackMenu.like') + ' ' + displayName(track)"
            :class="{ liked: isFav }"
            @click.stop="onToggleFav"
            @mousedown.stop
        >
            <HeartIcon width="17" height="17" />
        </button>
        <div class="trackTime" :class="{ hidden: menuOpen }">{{ track.duration_secs ? formatTime(track.duration_secs) : '' }}</div>
        <button type="button" class="hoverOptionsBtn" :class="{ menuOpen }"
            :aria-expanded="menuOpen" :aria-label="t('player.menu') + ' ' + displayName(track)"
            @mousedown.stop="emit('openMenu', $event)" @click.stop="!$event.detail && emit('openMenu', $event)">
            <MoreIcon width="22" height="22" />
        </button>
    </div>
</template>

<style scoped>
.trackElem {
    position: relative;
    cursor: pointer;
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 12px;
    padding: 0 16px 0 10px;
    border-radius: 12px;
    background-color: hsla(0, 0%, 100%, 0);
    transition: background-color var(--duration-hover) var(--ease-smooth);
    box-sizing: border-box;
    overflow: hidden;

    &:hover {
        background-color: hsla(0, 0%, 100%, 0.055);
    }
}
.trackElem:focus-within { background-color: hsla(0, 0%, 100%, 0.055); }
.trackElem button:focus-visible {
    background-color: hsl(var(--accent-h), min(var(--accent-s), 45%), 34%);
    color: white;
}
.trackElem :deep(.ripple) {
    position: absolute;
    border-radius: 50%;
    background: hsla(0, 0%, 100%, 0.08);
    transform: scale(0);
    animation: ripple-expand 0.5s var(--ease-smooth) forwards;
    pointer-events: none;
}
@keyframes ripple-expand {
    to {
        transform: scale(1);
        opacity: 0;
    }
}
.trackCover {
    position: relative;
    width: 42px;
    height: 42px;
    padding: 0;
    cursor: pointer;
    background-color: #202020;
    border-radius: 9px;
    overflow: hidden;
    flex-shrink: 0;
}
.trackCoverImg {
    user-select: none;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    transition: opacity var(--duration-hover) var(--ease-smooth);
}
.trackElem:hover .trackCoverImg,
.trackElem.activePaused .trackCoverImg {
    opacity: 0.5;
}
.trackElem.active .trackCoverImg {
    opacity: 0.45;
}
.hoverIcon {
    position: absolute;
    inset: 0;
    margin: auto;
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    opacity: 0;
    border-radius: 50%;
    color: #242424;
    background-color: hsla(0, 0%, 100%, 1.0);
    transition: opacity var(--duration-hover) var(--ease-smooth);
    z-index: 3;
}
.trackCover:focus-visible .hoverIcon,
.trackElem:hover .hoverIcon,
.trackElem.activePaused .hoverIcon {
    opacity: 1;
}
.hoverOptionsBtn {
    position: absolute;
    top: 50%;
    right: 14px;
    width: 36px;
    height: 36px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: transparent;
    transform: translateY(-50%);
    cursor: pointer;
    color: hsla(0, 0%, 100%, 0.45);
    transition: opacity var(--duration-hover), color var(--duration-hover);

    opacity: 0;

    &:hover {
        color: hsla(0, 0%, 100%, 0.7);
    }
}
.trackElem:hover .hoverOptionsBtn,
.hoverOptionsBtn:focus-visible,
.hoverOptionsBtn.menuOpen {
    opacity: 1;
}
.trackFavBtn {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    background: none;
    border: none;
    cursor: pointer;
    color: hsla(0, 0%, 100%, 0.54);
    transition: color var(--duration-hover) var(--ease-smooth);
    z-index: 3;
}
.trackFavBtn:hover {
    background: hsla(0, 0%, 100%, 0.075);
    color: white;
}
.trackFavBtn.liked {
    color: hsla(0, 0%, 100%, 0.95);
}
.trackFavBtn.liked :deep(svg path) {
    fill: currentColor;
}
.trackTime.hidden {
    opacity: 0 !important;
}
.trackInfo {
    display: flex;
    flex-direction: column;
    gap: 3px;
    flex: 1;
    min-width: 0;
}
.trackName {
    user-select: none;
    font-size: 14px;
    font-weight: 600;
    color: hsla(0, 0%, 100%, 0.95);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.trackElem.active .trackName {
    color: hsl(var(--accent-h), min(var(--accent-s), 65%), 78%);
}
.trackArtist {
    user-select: none;
    font-size: 13px;
    font-weight: 400;
    color: hsla(0, 0%, 100%, 0.64);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    transition: var(--duration-hover) var(--ease-smooth);

    &:hover {
        color: hsla(0, 0%, 100%, 0.8);
    }
}
.trackTime {
    width: 44px;
    text-align: right;
    margin-left: auto;
    user-select: none;
    font-size: 13px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    color: hsla(0, 0%, 100%, 0.64);
    transition: var(--duration-hover) var(--ease-smooth);
    flex-shrink: 0;

    opacity: 1;
}
.trackElem:has(.hoverOptionsBtn:focus-visible) .trackTime,
.trackElem:hover .trackTime {
    opacity: 0;
}
.trackRank {
    flex-shrink: 0;
    width: 22px;
    text-align: center;
    user-select: none;
    font-size: 14px;
    font-variant-numeric: tabular-nums;
    color: hsla(0, 0%, 100%, 0.6);
}
.trackElem.active .trackRank {
    color: hsl(var(--accent-h), min(var(--accent-s), 70%), 68%);
}
.trackElem.large { padding: 0 16px; }
:global(body.lfmusic-phone .trackRank) {
    display: none;
}
.playingAnim {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 3px;
}
.playingAnim i {
    width: 3px;
    height: 16px;
    border-radius: 2px;
    background: white;
    animation: meter 620ms ease-in-out infinite alternate;
}
.playingAnim i:nth-child(2) { height: 21px; animation-delay: -480ms; }
.playingAnim i:last-child { height: 13px; animation-delay: -230ms; }
@keyframes meter { from { transform: scaleY(0.36); } to { transform: scaleY(1); } }
@media (prefers-reduced-motion: reduce) {
    .playingAnim i { animation: none; }
    .trackElem :deep(.ripple) { display: none; }
    .trackElem, .trackElem * { transition: none; }
}
</style>
