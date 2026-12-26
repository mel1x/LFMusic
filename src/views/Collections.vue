<script lang="ts">
let collectionsLoadedOnce = false;
</script>

<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import PlusIcon from '../components/Icons/PlusIcon.vue';
import PlayIcon from '../components/Icons/PlayIcon.vue';
import PauseIcon from '../components/Icons/PauseIcon.vue';
import PinIcon from '../components/Icons/PinIcon.vue';
import MoreIcon from '../components/Icons/MoreIcon.vue';
import PlaylistContextMenu from '../components/PlaylistContextMenu.vue';
import ConfirmModal from '../components/ConfirmModal.vue';
import { annualCoverHue } from '../utils/annualCover';
import defaultCover from '../assets/playlistCover.webp';
import defaultTrackCover from '../assets/trackCover.webp';
import { isEditablePlaylist, usePlaylists, type PlaylistInfo } from '../composables/usePlaylists';
import { usePlayer, type TrackMetadata } from '../composables/usePlayer';
import { sortByTopOrder, usePlaySource } from '../composables/usePlaySource';
import { usePins } from '../composables/usePins';
import AnimatedCover from '../components/AnimatedCover.vue';
import FavoritesCover from '../components/FavoritesCover.vue';
import MobileScrollHeader from '../components/MobileScrollHeader.vue';
import LoadingSpinner from '../components/LoadingSpinner.vue';
import { useCustomCovers } from '../composables/useCustomCovers';
import { useExternalSources } from '../composables/useExternalSources';
import { useCoverGate } from '../composables/useCoverGate';
import { useScrollLine } from '../composables/useScrollLine';
import { menuAnchorBelow } from '../utils/menu';

const router = useRouter();
const {
    userPlaylists,
    favoritesPlaylist,
    albums: albumPlaylists,
    artists: artistPlaylists,
    albumTopOrder,
    artistTopOrder,
    loadPlaylists,
    createPlaylist,
    nextPlaylistName,
    deletePlaylist,
    movePlaylistToTop,
    moveAlbumToTop,
    moveArtistToTop,
} = usePlaylists();

function visibleRecapYear(now: Date) {
    if (now.getMonth() === 11 && now.getDate() >= 15) return now.getFullYear();
    if (now.getMonth() === 0 && now.getDate() < 25) return now.getFullYear() - 1;
    return null;
}

const recapYear = ref(visibleRecapYear(new Date()));
let midnightTimer: ReturnType<typeof setTimeout>;
function updateRecapYear() {
    clearTimeout(midnightTimer);
    const now = new Date();
    recapYear.value = visibleRecapYear(now);
    midnightTimer = setTimeout(updateRecapYear,
        new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime() - now.getTime());
}

const collectionPlaylists = computed(() => {
    const regular = userPlaylists.value.filter(p => p.recap_year == null);
    const annual = recapYear.value == null ? null : userPlaylists.value.find(p => p.recap_year === recapYear.value);
    return annual ? [annual, ...regular] : regular;
});

const linePlaylists = computed<PlaylistInfo[]>(() => {
    const fav = favoritesPlaylist.value;
    return fav ? [fav, ...collectionPlaylists.value] : collectionPlaylists.value;
});

function isFavoritesPl(pl: PlaylistInfo): boolean {
    return pl.kind === 'Favorites';
}
const {
    catalogCount,
    getTrackByPath,
    loadCoversForTracks,
    isPlaying,
    activePlaylistSource,
} = usePlayer();
const { playSource } = usePlaySource();

const playlistCovers = ref<Record<number, string>>({});

const { getCustomCover } = useCustomCovers();
const { avatarFor } = useExternalSources();

function playlistCoverFor(pl: PlaylistInfo): string {
    const custom = getCustomCover('playlist', pl.id);
    if (custom) return custom;
    const first = pl.first_file_path ? getTrackByPath(pl.first_file_path) : undefined;
    if (first?.cover_art) return first.cover_art;
    return playlistCovers.value[pl.id] || defaultCover;
}
function albumCoverFor(album: AlbumEntry): string {
    const custom = getCustomCover('album', album.name);
    if (custom) return custom;
    return album.cover || defaultTrackCover;
}
function artistCoverFor(artist: ArtistEntry): string {
    const custom = getCustomCover('artist', artist.name);
    if (custom) return custom;
    const external = avatarFor(artist.name);
    if (external) return external;
    return artist.cover || defaultTrackCover;
}

const playlistsLine = useScrollLine(210, 16);
const albumsLine = useScrollLine(210, 16);
const artistsLine = useScrollLine(190, 16);

function refreshCoverFor(pl: PlaylistInfo) {
    if (pl.track_count === 0 || !pl.first_file_path) {
        delete playlistCovers.value[pl.id];
        return;
    }
    const inList = getTrackByPath(pl.first_file_path);
    if (inList) {
        if (inList.cover_art) {
            playlistCovers.value[pl.id] = inList.cover_art;
        } else {
            loadCoversForTracks([inList]);
        }
    }
}

function refreshAllCovers() {
    for (const pl of collectionPlaylists.value) {
        refreshCoverFor(pl);
    }
}

interface AlbumEntry {
    id: number;
    name: string;
    cover: string | null;
    artist: string;
    trackCount: number;
    firstPath: string | null;
}

interface ArtistEntry {
    id: number;
    name: string;
    cover: string | null;
    firstPath: string | null;
    trackCount: number;
}

const albums = computed<AlbumEntry[]>(() => {
    return albumPlaylists.value
        .map(pl => {
            const t = pl.first_file_path ? getTrackByPath(pl.first_file_path) : undefined;
            return {
                id: pl.id,
                name: pl.name,
                cover: t?.cover_art ?? null,
                artist: t?.artist || 'Неизвестный исполнитель',
                trackCount: pl.track_count,
                firstPath: pl.first_file_path,
            };
        })
        .sort((a, b) => a.name.localeCompare(b.name));
});

const artists = computed<ArtistEntry[]>(() => {
    return artistPlaylists.value
        .map(pl => {
            const t = pl.first_file_path ? getTrackByPath(pl.first_file_path) : undefined;
            return {
                id: pl.id,
                name: pl.name,
                cover: t?.cover_art ?? null,
                firstPath: pl.first_file_path,
                trackCount: pl.track_count,
            };
        })
        .sort((a, b) => b.trackCount - a.trackCount || a.name.localeCompare(b.name));
});

const VISIBLE_INITIAL = 18;
const VISIBLE_STEP = 12;
const visibleAlbumsCount = ref(VISIBLE_INITIAL);
const visibleArtistsCount = ref(VISIBLE_INITIAL);

function onAlbumsScroll() {
    albumsLine.onScroll();
    const node = albumsLine.el.value;
    if (!node) return;
    if (node.scrollLeft >= node.scrollWidth - node.clientWidth - 600) {
        if (visibleAlbumsCount.value < albums.value.length) {
            visibleAlbumsCount.value = Math.min(albums.value.length, visibleAlbumsCount.value + VISIBLE_STEP);
        }
    }
}
function onArtistsScroll() {
    artistsLine.onScroll();
    const node = artistsLine.el.value;
    if (!node) return;
    if (node.scrollLeft >= node.scrollWidth - node.clientWidth - 600) {
        if (visibleArtistsCount.value < artists.value.length) {
            visibleArtistsCount.value = Math.min(artists.value.length, visibleArtistsCount.value + VISIBLE_STEP);
        }
    }
}

function requestCoversForCards() {
    const pending: TrackMetadata[] = [];
    for (const a of visibleSortedAlbums.value) {
        if (!a.firstPath) continue;
        const t = getTrackByPath(a.firstPath);
        if (t && !t.cover_art) pending.push(t);
    }
    for (const a of visibleArtists.value) {
        if (!a.firstPath) continue;
        const t = getTrackByPath(a.firstPath);
        if (t && !t.cover_art) pending.push(t);
    }
    if (pending.length) loadCoversForTracks(pending);
}

const dataReady = ref(collectionsLoadedOnce);

onMounted(async () => {
    updateRecapYear();
    document.addEventListener('visibilitychange', updateRecapYear);
    playlistsLine.observe();
    albumsLine.observe();
    artistsLine.observe();
    await loadPlaylists();
    collectionsLoadedOnce = true;
    dataReady.value = true;
    refreshAllCovers();
    requestCoversForCards();
});

onUnmounted(() => {
    clearTimeout(midnightTimer);
    document.removeEventListener('visibilitychange', updateRecapYear);
    playlistsLine.unobserve();
    albumsLine.unobserve();
    artistsLine.unobserve();
});

watch(
    () => collectionPlaylists.value.map(p => `${p.id}:${p.track_count}`).join(','),
    () => {
        refreshAllCovers();
        playlistsLine.update();
    },
);

watch(
    catalogCount,
    () => {
        for (const pl of collectionPlaylists.value) {
            if (pl.track_count === 0) continue;
            const current = playlistCovers.value[pl.id];
            if (current) continue;
            refreshCoverFor(pl);
        }
        requestCoversForCards();
    },
);

watch(
    () => albums.value.length + artists.value.length,
    async () => {
        await nextTick();
        albumsLine.observe();
        artistsLine.observe();
        requestCoversForCards();
    },
);

const createModalOpen = ref(false);

function onCreatePlaylist() {
    createModalOpen.value = true;
}

async function onConfirmCreate() {
    createModalOpen.value = false;
    const name = nextPlaylistName();
    const pl = await createPlaylist(name);
    if (pl) {
        router.push(`/playlist/${pl.id}`);
    }
}

function openPlaylist(pl: PlaylistInfo) {
    router.push(`/playlist/${pl.id}`);
}

function openAlbum(album: AlbumEntry) {
    router.push(`/album/${encodeURIComponent(album.name)}`);
}

const { isPinned: isPinnedFn, togglePin, unpin } = usePins();

function isPinned(id: number) {
    return isPinnedFn('playlist', id);
}

function togglePinId(id: number) {
    const pl = collectionPlaylists.value.find(p => p.id === id)
        ?? (favoritesPlaylist.value?.id === id ? favoritesPlaylist.value : null);
    if (!pl) return;
    togglePin({ kind: 'playlist', key: id, name: pl.name });
}

function isPlaylistActive(pl: PlaylistInfo) {
    return activePlaylistSource.value === `playlist:${pl.id}`;
}

async function onPlayPlaylist(e: MouseEvent, pl: PlaylistInfo) {
    e.stopPropagation();
    await playSource(`playlist:${pl.id}`, pl.id);
}

function onTogglePinClick(e: MouseEvent, pl: PlaylistInfo) {
    e.stopPropagation();
    togglePinId(pl.id);
}

const playlistMenu = ref<{ x: number; y: number; pl: PlaylistInfo; centerX: boolean } | null>(null);

function openPlaylistMenu(e: MouseEvent, pl: PlaylistInfo) {
    e.stopPropagation();
    if (playlistMenu.value?.pl.id === pl.id) {
        playlistMenu.value = null;
        return;
    }
    playlistMenu.value = { ...menuAnchorBelow(e), pl, centerX: true };
}

function openPlaylistMenuFromCover(e: MouseEvent, pl: PlaylistInfo) {
    e.preventDefault();
    e.stopPropagation();
    playlistMenu.value = { x: e.clientX, y: e.clientY, pl, centerX: false };
}

const deleteModalTarget = ref<PlaylistInfo | null>(null);

function onDeleteFromMenu(pl: PlaylistInfo) {
    deleteModalTarget.value = pl;
}

async function onConfirmDelete() {
    const pl = deleteModalTarget.value;
    deleteModalTarget.value = null;
    if (!pl) return;
    unpin('playlist', pl.id);
    await deletePlaylist(pl.id);
}

function onMoveToTopFromMenu(pl: PlaylistInfo) {
    movePlaylistToTop(pl.id);
}

function isAlbumPinned(name: string) {
    return isPinnedFn('album', name);
}

function toggleAlbumPin(name: string) {
    togglePin({ kind: 'album', key: name, name });
}

function onToggleAlbumPinClick(e: MouseEvent, album: AlbumEntry) {
    e.stopPropagation();
    toggleAlbumPin(album.name);
}

function isAlbumActive(album: AlbumEntry) {
    return activePlaylistSource.value === `album:${album.name}`;
}

async function onPlayAlbum(e: MouseEvent, album: AlbumEntry) {
    e.stopPropagation();
    await playSource(`album:${album.name}`, album.id);
}

const sortedAlbums = computed(() => sortByTopOrder(albums.value, albumTopOrder.value));

const sortedArtists = computed(() => sortByTopOrder(artists.value, artistTopOrder.value));

const visibleSortedAlbums = computed(() => sortedAlbums.value.slice(0, visibleAlbumsCount.value));
const visibleArtists = computed(() => sortedArtists.value.slice(0, visibleArtistsCount.value));

watch([visibleSortedAlbums, visibleArtists], () => requestCoversForCards());

// Arm only once the track cache returns objects: on first launch playlists can load before the
// catalog.
const gateArmed = computed(() => {
    if (!dataReady.value) return false;
    const firstPath =
        sortedAlbums.value[0]?.firstPath ||
        sortedArtists.value[0]?.firstPath ||
        collectionPlaylists.value[0]?.first_file_path ||
        null;
    if (!firstPath) return true;
    return !!getTrackByPath(firstPath);
});

const { ready: coversReady } = useCoverGate(() => {
    const out: TrackMetadata[] = [];
    const pushFirst = (path: string | null) => {
        if (!path) return;
        const t = getTrackByPath(path);
        if (t) out.push(t);
    };
    for (const a of sortedAlbums.value.slice(0, 16)) pushFirst(a.firstPath);
    for (const a of sortedArtists.value.slice(0, 16)) pushFirst(a.firstPath);
    for (const pl of collectionPlaylists.value.slice(0, 16)) pushFirst(pl.first_file_path);
    return out;
}, { timeout: 10000, armed: () => gateArmed.value });

const albumMenu = ref<{ x: number; y: number; album: AlbumEntry; centerX: boolean } | null>(null);

function openAlbumMenu(e: MouseEvent, album: AlbumEntry) {
    e.stopPropagation();
    if (albumMenu.value?.album.name === album.name) {
        albumMenu.value = null;
        return;
    }
    albumMenu.value = { ...menuAnchorBelow(e), album, centerX: true };
}

function openAlbumMenuFromCover(e: MouseEvent, album: AlbumEntry) {
    e.preventDefault();
    e.stopPropagation();
    albumMenu.value = { x: e.clientX, y: e.clientY, album, centerX: false };
}

function onMoveAlbumToTopFromMenu(album: AlbumEntry) {
    moveAlbumToTop(album.name);
}

function isArtistPinned(name: string) {
    return isPinnedFn('artist', name);
}

function toggleArtistPin(name: string) {
    togglePin({ kind: 'artist', key: name, name });
}

function onToggleArtistPinClick(e: MouseEvent, artist: ArtistEntry) {
    e.stopPropagation();
    toggleArtistPin(artist.name);
}

function isArtistActive(artist: ArtistEntry) {
    return activePlaylistSource.value === `artist:${artist.name}`;
}

async function onPlayArtist(e: MouseEvent, artist: ArtistEntry) {
    e.stopPropagation();
    await playSource(`artist:${artist.name}`, artist.id);
}

const artistMenu = ref<{ x: number; y: number; artist: ArtistEntry; centerX: boolean } | null>(null);

function openArtistMenu(e: MouseEvent, artist: ArtistEntry) {
    e.stopPropagation();
    if (artistMenu.value?.artist.name === artist.name) {
        artistMenu.value = null;
        return;
    }
    artistMenu.value = { ...menuAnchorBelow(e), artist, centerX: true };
}

function openArtistMenuFromCover(e: MouseEvent, artist: ArtistEntry) {
    e.preventDefault();
    e.stopPropagation();
    artistMenu.value = { x: e.clientX, y: e.clientY, artist, centerX: false };
}

function onMoveArtistToTopFromMenu(artist: ArtistEntry) {
    moveArtistToTop(artist.name);
}

function openArtistPage(artist: ArtistEntry) {
    router.push(`/artist/${encodeURIComponent(artist.name)}`);
}

const pageRootEl = ref<HTMLElement | null>(null);
const scrollY = ref(0);
const showStickyHeader = computed(() => scrollY.value > 200);

function handleScroll(e: Event) {
    scrollY.value = (e.target as HTMLElement).scrollTop;
}

function scrollToTop() {
    pageRootEl.value?.scrollTo({ top: 0, behavior: 'smooth' });
}
</script>

<template>
    <div class="pageRoot mobilePage" ref="pageRootEl" @scroll="handleScroll">
        <div class="stickyHeaderAnchor hasMobileScrollHeader">
            <MobileScrollHeader title="Коллекция" :scrolled="scrollY > 16" @top="scrollToTop" />
            <Transition name="sticky-header">
                <div v-if="showStickyHeader" class="stickyHeader">
                    <div>Коллекция</div>
                    <button class="toTopBtn" @click="scrollToTop">Вверх</button>
                </div>
            </Transition>
        </div>
        <Transition name="gate-fade">
            <LoadingSpinner v-if="!coversReady" class="pageGateOverlay" />
        </Transition>
        <h1 class="pageTitle">Коллекция</h1>
        <div class="linesGate">
        <div class="linesContent" :class="{ gateHidden: !coversReady }">
        <div class="pageLine">
            <div class="lineHat">
                <div class="lineTitle" @click="router.push('/collections/playlists')">
                    Мои плейлисты
                    <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>
                </div>
                <div class="lineControls">
                    <button class="prevBtn" :disabled="!playlistsLine.canPrev.value" @click="playlistsLine.scrollByPage(-1)"><svg style="margin-right:2px;" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6" transform="rotate(180 12 12)"/></svg></button>
                    <button class="nextBtn" :disabled="!playlistsLine.canNext.value" @click="playlistsLine.scrollByPage(1)"><svg style="margin-left:2px;" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg></button>
                </div>
            </div>
            <div class="lineList" :ref="(el: any) => { playlistsLine.el.value = el as HTMLElement | null }" :style="{ '--card-w': playlistsLine.itemWidth.value + 'px', visibility: playlistsLine.measured.value ? 'visible' : 'hidden' }" @scroll="playlistsLine.onScroll">
                <div class="createPlaylistItem" @click="onCreatePlaylist">
                    <div class="cover"><PlusIcon width="64px" height="64px" stroke-width="1.1" /></div>
                    <div class="title">Новый плейлист</div>
                </div>
                <TransitionGroup name="playlist">
                    <div
                        v-for="pl in linePlaylists"
                        :key="pl.id"
                        class="playlistItem"
                        :class="{ annualPlaylist: pl.recap_year != null }"
                        @click="openPlaylist(pl)"
                    >
                        <div
                            class="coverWrap"
                            :class="{ menuOpen: playlistMenu?.pl.id === pl.id }"
                            @contextmenu="openPlaylistMenuFromCover($event, pl)"
                        >
                            <FavoritesCover v-if="isFavoritesPl(pl)" class="cover" />
                            <AnimatedCover v-else class="cover" :src="playlistCoverFor(pl)" />
                            <button
                                class="overlayBtn pinBtn"
                                :class="{ active: isPinned(pl.id) }"
                                @click="onTogglePinClick($event, pl)"
                                @contextmenu.stop
                                v-tooltip="isPinned(pl.id) ? 'Открепить' : 'Закрепить'"
                            >
                                <PinIcon width="16" height="16" />
                            </button>
                            <button
                                class="overlayBtn playBtn"
                                :disabled="pl.track_count === 0"
                                @click="onPlayPlaylist($event, pl)"
                                @contextmenu.stop
                                v-tooltip="pl.track_count === 0 ? 'Плейлист пуст' : (isPlaylistActive(pl) && isPlaying ? 'Пауза' : 'Слушать')"
                            >
                                <PauseIcon v-if="isPlaylistActive(pl) && isPlaying" width="14" height="14" />
                                <PlayIcon v-else width="14" height="14" style="margin-left:1px;" />
                            </button>
                            <button
                                class="overlayBtn moreBtn"
                                :class="{ active: playlistMenu?.pl.id === pl.id }"
                                @mousedown.stop="openPlaylistMenu($event, pl)"
                                @click.stop
                                @contextmenu.stop
                                v-tooltip="'Меню'"
                            >
                                <MoreIcon width="20" height="20" />
                            </button>
                        </div>
                        <div v-if="pl.recap_year != null" class="annualTitle" :style="{ '--year-h': annualCoverHue(pl.recap_year) }">
                            <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="currentColor">
                                <path d="M9 3C10.5 10 12 11.5 18 13C12 14.5 10.5 16 9 23C7.5 16 6 14.5 0 13C6 11.5 7.5 10 9 3ZM19 0C19.8 3.5 20.5 4.2 24 5C20.5 5.8 19.8 6.5 19 10C18.2 6.5 17.5 5.8 14 5C17.5 4.2 18.2 3.5 19 0Z"/>
                            </svg>
                            <span v-truncate>{{ pl.name }}</span>
                        </div>
                        <div v-else v-truncate class="title">{{ pl.name }}</div>
                    </div>
                </TransitionGroup>
            </div>
        </div>
        <div class="pageLine">
            <div class="lineHat">
                <div class="lineTitle" @click="router.push('/collections/albums')">
                    Альбомы
                    <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>
                </div>
                <div class="lineControls">
                    <button class="prevBtn" :disabled="!albumsLine.canPrev.value" @click="albumsLine.scrollByPage(-1)"><svg style="margin-right:2px;" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6" transform="rotate(180 12 12)"/></svg></button>
                    <button class="nextBtn" :disabled="!albumsLine.canNext.value" @click="albumsLine.scrollByPage(1)"><svg style="margin-left:2px;" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg></button>
                </div>
            </div>
            <div v-if="sortedAlbums.length === 0" class="emptyRow">Пока нет альбомов</div>
            <div v-else class="lineList" :ref="(el: any) => { albumsLine.el.value = el as HTMLElement | null }" :style="{ '--card-w': albumsLine.itemWidth.value + 'px', visibility: albumsLine.measured.value ? 'visible' : 'hidden' }" @scroll="onAlbumsScroll">
                <div
                    v-for="album in visibleSortedAlbums"
                    :key="album.id"
                    class="playlistItem albumItem"
                    @click="openAlbum(album)"
                >
                    <div
                        class="coverWrap"
                        :class="{ menuOpen: albumMenu?.album.name === album.name }"
                        @contextmenu="openAlbumMenuFromCover($event, album)"
                    >
                        <AnimatedCover class="cover" :src="albumCoverFor(album)" />
                        <button
                            class="overlayBtn pinBtn"
                            :class="{ active: isAlbumPinned(album.name) }"
                            @click="onToggleAlbumPinClick($event, album)"
                            @contextmenu.stop
                            v-tooltip="isAlbumPinned(album.name) ? 'Открепить' : 'Закрепить'"
                        >
                            <PinIcon width="16" height="16" />
                        </button>
                        <button
                            class="overlayBtn playBtn"
                            :disabled="album.trackCount === 0"
                            @click="onPlayAlbum($event, album)"
                            @contextmenu.stop
                            v-tooltip="isAlbumActive(album) && isPlaying ? 'Пауза' : 'Слушать'"
                        >
                            <PauseIcon v-if="isAlbumActive(album) && isPlaying" width="14" height="14" />
                            <PlayIcon v-else width="14" height="14" style="margin-left:1px;" />
                        </button>
                        <button
                            class="overlayBtn moreBtn"
                            :class="{ active: albumMenu?.album.name === album.name }"
                            @mousedown.stop="openAlbumMenu($event, album)"
                            @click.stop
                            @contextmenu.stop
                            v-tooltip="'Меню'"
                        >
                            <MoreIcon width="20" height="20" />
                        </button>
                    </div>
                    <div v-truncate class="title">{{ album.name }}</div>
                    <div v-truncate class="subtitle">{{ album.artist }}</div>
                </div>
            </div>
        </div>
        <div class="pageLine">
            <div class="lineHat">
                <div class="lineTitle" @click="router.push('/collections/artists')">
                    Исполнители
                    <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>
                </div>
                <div class="lineControls">
                    <button class="prevBtn" :disabled="!artistsLine.canPrev.value" @click="artistsLine.scrollByPage(-1)"><svg style="margin-right:2px;" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6" transform="rotate(180 12 12)"/></svg></button>
                    <button class="nextBtn" :disabled="!artistsLine.canNext.value" @click="artistsLine.scrollByPage(1)"><svg style="margin-left:2px;" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg></button>
                </div>
            </div>
            <div v-if="artists.length === 0" class="emptyRow">Пока нет исполнителей</div>
            <div v-else class="lineList artistLineList" :ref="(el: any) => { artistsLine.el.value = el as HTMLElement | null }" :style="{ '--card-w': artistsLine.itemWidth.value + 'px', visibility: artistsLine.measured.value ? 'visible' : 'hidden' }" @scroll="onArtistsScroll">
                <div
                    v-for="artist in visibleArtists"
                    :key="artist.id"
                    class="artistItem"
                    @click="openArtistPage(artist)"
                >
                    <div
                        class="artistCoverWrap"
                        :class="{ menuOpen: artistMenu?.artist.name === artist.name }"
                        @contextmenu="openArtistMenuFromCover($event, artist)"
                    >
                        <AnimatedCover class="artistCover" :src="artistCoverFor(artist)" />
                        <button
                            class="overlayBtn pinBtn"
                            :class="{ active: isArtistPinned(artist.name) }"
                            @click="onToggleArtistPinClick($event, artist)"
                            @contextmenu.stop
                            v-tooltip="isArtistPinned(artist.name) ? 'Открепить' : 'Закрепить'"
                        >
                            <PinIcon width="16" height="16" />
                        </button>
                        <button
                            class="overlayBtn playBtn"
                            :disabled="artist.trackCount === 0"
                            @click="onPlayArtist($event, artist)"
                            @contextmenu.stop
                            v-tooltip="isArtistActive(artist) && isPlaying ? 'Пауза' : 'Слушать'"
                        >
                            <PauseIcon v-if="isArtistActive(artist) && isPlaying" width="14" height="14" />
                            <PlayIcon v-else width="14" height="14" style="margin-left:1px;" />
                        </button>
                        <button
                            class="overlayBtn moreBtn"
                            :class="{ active: artistMenu?.artist.name === artist.name }"
                            @mousedown.stop="openArtistMenu($event, artist)"
                            @click.stop
                            @contextmenu.stop
                            v-tooltip="'Меню'"
                        >
                            <MoreIcon width="20" height="20" />
                        </button>
                    </div>
                    <div v-truncate class="artistTitle">{{ artist.name }}</div>
                </div>
            </div>
        </div>
        </div>
        </div>
        <PlaylistContextMenu
            v-if="playlistMenu"
            :x="playlistMenu.x"
            :y="playlistMenu.y"
            :isPinned="isPinned(playlistMenu.pl.id)"
            :showMoveToTop="!isFavoritesPl(playlistMenu.pl)"
            :showDelete="isEditablePlaylist(playlistMenu.pl)"
            :centerX="playlistMenu.centerX"
            @close="playlistMenu = null"
            @togglePin="togglePinId(playlistMenu!.pl.id)"
            @delete="onDeleteFromMenu(playlistMenu!.pl)"
            @moveToTop="onMoveToTopFromMenu(playlistMenu!.pl)"
        />
        <PlaylistContextMenu
            v-if="albumMenu"
            :x="albumMenu.x"
            :y="albumMenu.y"
            :isPinned="isAlbumPinned(albumMenu.album.name)"
            showMoveToTop
            :showDelete="false"
            :centerX="albumMenu.centerX"
            @close="albumMenu = null"
            @togglePin="toggleAlbumPin(albumMenu!.album.name)"
            @moveToTop="onMoveAlbumToTopFromMenu(albumMenu!.album)"
        />
        <PlaylistContextMenu
            v-if="artistMenu"
            :x="artistMenu.x"
            :y="artistMenu.y"
            :isPinned="isArtistPinned(artistMenu.artist.name)"
            showMoveToTop
            :showDelete="false"
            :centerX="artistMenu.centerX"
            @close="artistMenu = null"
            @togglePin="toggleArtistPin(artistMenu!.artist.name)"
            @moveToTop="onMoveArtistToTopFromMenu(artistMenu!.artist)"
        />
        <ConfirmModal
            :open="createModalOpen"
            title="Вы уверены?"
            message="Новый плейлист будет добавлен в вашу коллекцию"
            confirmText="Создать"
            cancelText="Отмена"
            @confirm="onConfirmCreate"
            @cancel="createModalOpen = false"
        />
        <ConfirmModal
            :open="deleteModalTarget !== null"
            title="Вы уверены?"
            :message="deleteModalTarget ? `Плейлист ${deleteModalTarget.name} будет удалён без возможности восстановления` : ''"
            confirmText="Удалить"
            cancelText="Отмена"
            @confirm="onConfirmDelete"
            @cancel="deleteModalTarget = null"
        />
    </div>
</template>

<style scoped>
.pageRoot {
    position: relative;
    padding: 20px 28px;
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    background-color: var(--light-bg);

    background-image: linear-gradient(to bottom, hsla(var(--accent-h), calc(42% * var(--accent-k, 1)), 70%, 0.08) 0px, hsla(var(--accent-h), calc(42% * var(--accent-k, 1)), 80%, 0.04) 95px, hsla(var(--accent-h), calc(42% * var(--accent-k, 1)), 70%, 0) 375px);
    background-repeat: no-repeat;
    background-attachment: local;

    overflow-y: scroll;
}
.pageGateOverlay {
    position: absolute;
    inset: 0;
    z-index: 5;
}
.pageRoot::-webkit-scrollbar { width: 6px; }
.pageRoot::-webkit-scrollbar-track { background: transparent; }
.pageRoot::-webkit-scrollbar-thumb {
    background: rgba(255, 255, 255, 0.12);
    border-radius: 3px;
}
.stickyHeaderAnchor {
    position: sticky;
    top: -20px;
    height: 0;
    z-index: 10;
    margin: 0 -28px;
}
.stickyHeader {
    user-select: none;
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    padding: 18px 28px;
    background-color: hsla(var(--accent-h), var(--accent-s), 14%, 0.3);
    backdrop-filter: blur(12px);
    font-family: "Montserrat", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    font-size: 22px;
    font-weight: 700;
    color: hsla(0, 0%, 100%, 0.9);
}
.sticky-header-enter-active,
.sticky-header-leave-active {
    transition: opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth);
}
.sticky-header-enter-from,
.sticky-header-leave-to {
    opacity: 0;
    transform: translateY(-8px);
}
.toTopBtn {
    cursor: pointer;
    padding: 6px 16px;
    border-radius: 999px;
    background-color: hsla(0, 0%, 100%, 0.07);
    color: hsla(0, 0%, 100%, 1);
    font-size: 14px;
    font-weight: 500;
    transition: var(--duration-hover) var(--ease-smooth);

    &:hover {
        background-color: hsla(0, 0%, 100%, 0.12);
    }
}
.pageTitle {
    font-family: "Montserrat", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    font-weight: 900;
    font-size: 36px;
    color: #ffffff;
    margin-bottom: 48px;
}
.linesGate {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
}
.linesContent {
    display: flex;
    flex-direction: column;
    transition: opacity var(--duration-hover) var(--ease-smooth);
}
.linesContent.gateHidden {
    opacity: 0;
    pointer-events: none;
    position: absolute;
    inset: 0;
}
.pageLine {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 13px;
    margin-bottom: 36px;
}
.pageLine:last-child {
    margin-bottom: 0px;
}
.lineHat {
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
}
.lineTitle {
    display: flex;
    flex-direction: row;
    align-items: center;
    user-select: none;
    cursor: pointer;
    color: hsla(0, 0%, 100%, 0.85);
    font-family: "Montserrat", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    font-weight: 800;
    font-size: 24px;

    transition: var(--duration-hover) var(--ease-smooth);

    &:hover {
        color: hsla(0, 0%, 100%, 1);
    }
}
.lineTitle svg {
    margin-top: 4px;
    display: block;
    color: hsla(0, 0%, 100%, 0.4);

    transition: var(--duration-hover) var(--ease-smooth);
}
.lineTitle:hover svg {
    margin-left: 12px;
    color: hsla(0, 0%, 100%, 1);
}
.lineControls {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 4px;
}
.lineControls button {
    cursor: pointer;
    border-radius: 9999px;
    padding: 6px;
    border: 2px solid hsla(0, 0%, 100%, 0.2);
    background-color: var(--light-bg);
    color: hsla(0, 0%, 100%, 0.6);
    opacity: 0;

    transition: var(--duration-hover) var(--ease-smooth);

    &:hover {
        border: 2px solid hsla(0, 0%, 100%, 0.4);
        color: hsla(0, 0%, 100%, 0.95);
    }
}
.lineControls button:disabled {
    &:hover {
        border: 2px solid hsla(0, 0%, 100%, 0.2);
        color: hsla(0, 0%, 100%, 0.6);
    }
}
.pageLine:hover .lineControls button {
    opacity: 1;
}
.pageLine:hover .lineControls button:disabled {
    opacity: 0.65;
}
.lineList {
    position: relative;
    display: flex;
    flex-direction: row;
    gap: 16px;
    flex-wrap: nowrap;
    overflow-x: auto;
    overflow-y: hidden;
    scroll-behavior: smooth;
    scrollbar-width: none;
    -ms-overflow-style: none;
}
.lineList::-webkit-scrollbar {
    display: none;
}
.emptyRow {
    user-select: none;
    padding: 40px 4px;
    color: hsla(0, 0%, 100%, 0.35);
    font-size: 14px;
    font-weight: 500;
}
.createPlaylistItem {
    flex-shrink: 0;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 8px;
}
.createPlaylistItem .cover {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    background-color: hsl(var(--accent-h), min(var(--accent-s), 50%), 8%);
    width: var(--card-w, 240px);
    height: var(--card-w, 240px);
    border-radius: 18px;
    transition: var(--duration-hover) var(--ease-smooth);
}
.createPlaylistItem .cover svg {
    transition: var(--duration-hover) var(--ease-smooth);
    color: hsla(0, 0%, 100%, 0.4);
}
.createPlaylistItem:hover .cover {
    background-color: hsl(var(--accent-h), min(var(--accent-s), 50%), 11%);
}
.createPlaylistItem:hover .cover svg {
    color: hsla(0, 0%, 100%, 0.6);
}
.createPlaylistItem .title {
    color: hsla(0, 0%, 100%, 0.8);
    font-weight: 500;
    font-size: 14px;
    margin-left: 4px;
}
.playlistItem {
    flex-shrink: 0;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 8px;
}
.annualPlaylist {
    order: -1;
}
.annualTitle {
    display: flex;
    align-items: center;
    gap: 6px;
    width: var(--card-w, 240px);
    padding-left: 2px;
    box-sizing: border-box;
    color: hsl(var(--year-h), 72%, 78%);
    font: 800 14px/18px "Montserrat", sans-serif;
}
.annualTitle svg {
    flex-shrink: 0;
}
.annualTitle span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.playlist-enter-active {
    transition: opacity .28s var(--ease-smooth), transform .28s var(--ease-smooth);
}
.playlist-enter-from {
    opacity: 0;
    transform: scale(0.85);
}
.playlist-leave-active {
    transition: opacity var(--duration-hover) var(--ease-smooth);
    pointer-events: none;
}
.playlist-leave-to {
    opacity: 0;
}
.playlist-move {
    transition: transform .28s var(--ease-smooth);
}
.playlistItem .coverWrap {
    position: relative;
    width: var(--card-w, 240px);
    height: var(--card-w, 240px);
    border-radius: 18px;
    overflow: hidden;
}
.playlistItem .cover {
    display: block;
    width: var(--card-w, 240px);
    height: var(--card-w, 240px);
    border-radius: 18px;
    object-fit: cover;
    transition: filter var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth);
    user-select: none;
}
.playlistItem:hover .cover,
.playlistItem .coverWrap.menuOpen .cover {
    filter: brightness(0.6);
}
.playlistItem .overlayBtn {
    position: absolute;
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    border-radius: 9999px;
    color: hsla(0, 0%, 100%, 0.95);
    background-color: hsla(0, 0%, 0%, 0.45);
    backdrop-filter: blur(8px);
    opacity: 0;
    transform: translateY(4px);
    transition: opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth), background-color var(--duration-hover) var(--ease-smooth), color var(--duration-hover) var(--ease-smooth);
    z-index: 2;
}
.playlistItem .overlayBtn:hover {
    background-color: hsla(0, 0%, 0%, 0.65);
    color: hsla(0, 0%, 100%, 1);
}
.playlistItem:hover .overlayBtn,
.playlistItem .coverWrap.menuOpen .overlayBtn,
.playlistItem .overlayBtn.active {
    opacity: 1;
    transform: translateY(0);
}
.playlistItem .playBtn {
    left: 12px;
    bottom: 12px;
    padding: 12px;
    color: hsla(var(--accent-h), var(--accent-s), 20%, 1);
    background-color: hsla(0, 0%, 100%, 0.95);
}
.playlistItem .playBtn:hover {
    color: hsla(var(--accent-h), var(--accent-s), 18%, 1);
    background-color: hsla(0, 0%, 100%, 1);
}
.playlistItem .playBtn:disabled {
    cursor: default;
    color: hsla(0, 0%, 100%, 0.5);
    background-color: hsla(0, 0%, 100%, 0.18);
}
.playlistItem .playBtn:disabled:hover {
    color: hsla(0, 0%, 100%, 0.5);
    background-color: hsla(0, 0%, 100%, 0.18);
}
.playlistItem .pinBtn {
    top: 12px;
    right: 12px;
    padding: 8px;
}
.playlistItem .pinBtn.active {
    color: hsla(0, 0%, 100%, 1);
}
.playlistItem .pinBtn.active :deep(svg path) {
    fill: currentColor;
}
.playlistItem .moreBtn {
    right: 12px;
    bottom: 12px;
    padding: 8px;
}
.playlistItem .moreBtn.active {
    color: hsla(0, 0%, 100%, 1);
    background-color: hsla(0, 0%, 0%, 0.65);
}
.playlistItem .title {
    color: hsla(0, 0%, 100%, 0.8);
    font-weight: 500;
    font-size: 14px;
    margin-left: 4px;
    max-width: var(--card-w, 240px);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.playlistItem .subtitle {
    color: hsla(0, 0%, 100%, 0.4);
    font-weight: 500;
    font-size: 12px;
    margin-left: 4px;
    margin-top: -4px;
    max-width: var(--card-w, 240px);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.artistLineList {
    padding-bottom: 16px;
}
.artistItem {
    flex-shrink: 0;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 8px;
    user-select: none;
}
.artistCoverWrap {
    position: relative;
    width: var(--card-w, 200px);
    height: var(--card-w, 200px);
}
.artistCover {
    display: block;
    width: 100%;
    height: 100%;
    border-radius: 9999px;
    object-fit: cover;
    user-select: none;
    background-color: #202020;
    transition: filter var(--duration-hover) var(--ease-smooth);
}
.artistItem:hover .artistCover,
.artistCoverWrap.menuOpen .artistCover {
    filter: brightness(0.6);
}
.artistItem .overlayBtn {
    position: absolute;
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    border-radius: 9999px;
    color: hsla(0, 0%, 100%, 0.95);
    background-color: hsla(0, 0%, 0%, 0.45);
    backdrop-filter: blur(8px);
    opacity: 0;
    transform: translateY(4px);
    transition: opacity var(--duration-hover) var(--ease-smooth), transform var(--duration-hover) var(--ease-smooth), background-color var(--duration-hover) var(--ease-smooth), color var(--duration-hover) var(--ease-smooth);
    z-index: 2;
}
.artistItem .overlayBtn:hover {
    background-color: hsla(0, 0%, 0%, 0.65);
    color: hsla(0, 0%, 100%, 1);
}
.artistItem:hover .overlayBtn,
.artistItem .artistCoverWrap.menuOpen .overlayBtn,
.artistItem .overlayBtn.active {
    opacity: 1;
    transform: translateY(0);
}
.artistItem .playBtn {
    left: 12px;
    bottom: 12px;
    padding: 12px;
    color: hsla(var(--accent-h), var(--accent-s), 20%, 1);
    background-color: hsla(0, 0%, 100%, 0.95);
}
.artistItem .playBtn:hover {
    color: hsla(var(--accent-h), var(--accent-s), 18%, 1);
    background-color: hsla(0, 0%, 100%, 1);
}
.artistItem .playBtn:disabled {
    cursor: default;
    color: hsla(0, 0%, 100%, 0.5);
    background-color: hsla(0, 0%, 100%, 0.18);
}
.artistItem .pinBtn {
    top: 12px;
    right: 12px;
    padding: 8px;
}
.artistItem .pinBtn.active {
    color: hsla(0, 0%, 100%, 1);
}
.artistItem .pinBtn.active :deep(svg path) {
    fill: currentColor;
}
.artistItem .moreBtn {
    right: 12px;
    bottom: 12px;
    padding: 8px;
}
.artistItem .moreBtn.active {
    color: hsla(0, 0%, 100%, 1);
    background-color: hsla(0, 0%, 0%, 0.65);
}
.artistTitle {
    text-align: center;
    color: hsla(0, 0%, 100%, 0.8);
    font-weight: 500;
    font-size: 14px;
    max-width: var(--card-w, 200px);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
</style>
