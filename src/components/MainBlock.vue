<script setup lang="ts">
import { computed, ref, watch, onMounted } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import ViewFrame from './ViewFrame.vue';
import PageTransition from './PageTransition.vue';
import { useNavSelection } from '../composables/useNavSelection';
import SearchIcon from './Icons/SearchIcon.vue';
import CatalogIcon from './Icons/CatalogIcon.vue';
import DownloadIcon from './Icons/DownloadIcon.vue';
import CollectionIcon from './Icons/CollectionIcon.vue';
import SettingsIcon from './Icons/SettingsIcon.vue';
import HomeIcon from './Icons/HomeIcon.vue';
import MoreIcon from './Icons/MoreIcon.vue';
import PlaylistContextMenu from './PlaylistContextMenu.vue';
import AnimatedCover from './AnimatedCover.vue';
import FavoritesCover from './FavoritesCover.vue';
import defaultPlaylistCover from '../assets/playlistCover.webp';
import defaultTrackCover from '../assets/trackCover.webp';
import catalogCover from '../assets/cover.webp';
import { useI18n } from '../composables/useI18n';
import { usePins, type ResolvedPin } from '../composables/usePins';
import { usePlaylists } from '../composables/usePlaylists';
import { usePlayer } from '../composables/usePlayer';
import { useSettings } from '../composables/useSettings';
import { useCustomCovers } from '../composables/useCustomCovers';
import { useExternalSources } from '../composables/useExternalSources';
import { tracksCountText } from '../utils/format';

const { t } = useI18n();
const route = useRoute();
const router = useRouter();
useNavSelection('navList');
const pageKey = (path: string) => path.startsWith('/settings') ? '/settings' : path;
const isCollectionsActive = computed(() => route.path.startsWith('/playlist') || route.path.startsWith('/album') || route.path.startsWith('/collections'));
const isSettingsActive = computed(() => route.path.startsWith('/settings'));

const { resolvedPins, unpin, movePinToTop, loadPins } = usePins();
const { favoritesPlaylist } = usePlaylists();
const { loadCoversForTracks, getTrackByPath } = usePlayer();

function isFavoritesPin(p: ResolvedPin): boolean {
    return p.kind === 'playlist' && favoritesPlaylist.value?.id === Number(p.key);
}
const { settings } = useSettings();
const { getCustomCover } = useCustomCovers();
const { avatarFor } = useExternalSources();

const asideBottom = computed(() => settings.value.show_player_extra_block ? '84px' : '0px');

function pinCover(p: ResolvedPin): string {
    const custom = getCustomCover(p.kind, p.key);
    if (custom) return custom;
    if (p.kind === 'artist') {
        const external = avatarFor(p.name);
        if (external) return external;
    }
    if (p.kind === 'catalog') return catalogCover;
    if (p.cover) return p.cover;
    if (p.kind === 'playlist') return defaultPlaylistCover;
    return defaultTrackCover;
}

function isPinActive(p: ResolvedPin): boolean {
    if (p.kind === 'catalog') return route.path === '/catalog';
    if (p.kind === 'playlist') return route.path === `/playlist/${p.key}`;
    if (p.kind === 'album') return route.path === `/album/${encodeURIComponent(p.key)}`;
    if (p.kind === 'artist') return route.path === `/artist/${encodeURIComponent(p.key)}`;
    return false;
}

function openPin(p: ResolvedPin) {
    router.push(p.route);
}

const pinMenu = ref<{ x: number; y: number; pin: ResolvedPin } | null>(null);

function openPinMenu(e: MouseEvent, p: ResolvedPin) {
    e.stopPropagation();
    if (pinMenu.value?.pin.key === p.key && pinMenu.value.pin.kind === p.kind) {
        pinMenu.value = null;
        return;
    }
    const btn = e.currentTarget as HTMLElement;
    const rect = btn.getBoundingClientRect();
    pinMenu.value = { x: rect.right, y: rect.bottom + 6, pin: p };
}

function onUnpinFromMenu() {
    const p = pinMenu.value?.pin;
    if (!p) return;
    unpin(p.kind, p.key);
}

function onMovePinToTopFromMenu() {
    const p = pinMenu.value?.pin;
    if (!p) return;
    movePinToTop(p.kind, p.key);
}

function requestPinCovers() {
    const pending = [];
    for (const p of resolvedPins.value) {
        if (p.cover || !p.firstPath) continue;
        const t = getTrackByPath(p.firstPath);
        if (t && !t.cover_art) pending.push(t);
    }
    if (pending.length) loadCoversForTracks(pending);
}

onMounted(async () => {
    await loadPins();
    requestPinCovers();
});
watch(resolvedPins, () => requestPinCovers());
</script>

<template>
  <div class="mainWrapper">
    <div class="asideSpacer"></div>
    <aside class="navAside" :style="{ '--mainblock-aside-bottom': asideBottom }">
      <nav ref="navList" class="navList movingSelection">
        <RouterLink to="/downloads" class="navLink downloadsLink" :class="{ downloadsHidden: !settings.show_downloads_page, 'router-link-active': route.path.startsWith('/downloads/') }"><DownloadIcon width="24" height="24" stroke-width="2" /><span>{{ t('downloads.title') }}</span></RouterLink>
        <RouterLink to="/search" class="navLink searchLink"><SearchIcon width="24" height="24" stroke-width="2" /><span>Поиск</span></RouterLink>
        <RouterLink to="/" class="navLink"><HomeIcon width="24" height="24" stroke-width="2" /><span>Рекомендации</span></RouterLink>
        <RouterLink to="/collections" class="navLink" :class="{ 'router-link-active': isCollectionsActive }"><CollectionIcon width="24" height="24" stroke-width="2" /><span>Коллекция</span></RouterLink>
        <RouterLink to="/catalog" class="navLink"><CatalogIcon width="24" height="24" stroke-width="2" /><span>Каталог</span></RouterLink>
        <RouterLink to="/settings" class="navLink" :class="{ 'router-link-active': isSettingsActive }"><SettingsIcon width="24" height="24" stroke-width="2" /><span>Настройки</span></RouterLink>
      </nav>

      <div class="pinsBlock" v-if="resolvedPins.length > 0">
        <h2 class="pinsHeading">{{ t('navigation.pinned') }}</h2>
        <div class="pinsList">
          <div
            v-for="p in resolvedPins"
            :key="p.kind + ':' + p.key"
            class="pinItem"
            tabindex="0"
            role="link"
            @keydown.enter.self="openPin(p)"
            :class="{ active: isPinActive(p), menuOpen: pinMenu?.pin.kind === p.kind && pinMenu?.pin.key === p.key }"
            @click="openPin(p)"
          >
            <FavoritesCover v-if="isFavoritesPin(p)" class="pinCover" />
            <AnimatedCover
              v-else
              class="pinCover"
              :class="{ artist: p.kind === 'artist' }"
              sizes="64px"
              :src="pinCover(p)"
              alt=""
            />
            <div class="pinInfo">
              <div v-truncate class="pinName">{{ p.name }}</div>
              <div class="pinMeta">{{ p.exists ? tracksCountText(p.trackCount) : 'Недоступно' }}</div>
            </div>
            <button
              class="pinMoreBtn"
              :class="{ menuOpen: pinMenu?.pin.kind === p.kind && pinMenu?.pin.key === p.key }"
              @mousedown.stop="openPinMenu($event, p)"
              @click.stop="!$event.detail && openPinMenu($event, p)"
              aria-label="Меню"
              v-tooltip="'Меню'"
            >
              <MoreIcon width="18" height="18" />
            </button>
          </div>
        </div>
      </div>
    </aside>
    <div class="frameWrapper">
      <RouterView v-slot="{ Component, route }">
        <PageTransition>
          <ViewFrame :key="pageKey(route.fullPath)">
            <component :is="Component" />
          </ViewFrame>
        </PageTransition>
      </RouterView>
    </div>
    <PlaylistContextMenu
      v-if="pinMenu"
      :x="pinMenu.x"
      :y="pinMenu.y"
      alignRight
      :isPinned="true"
      :showDelete="false"
      showMoveToTop
      moveToTopUp
      :customCoverKind="pinMenu.pin.kind"
      :customCoverKey="pinMenu.pin.key"
      @close="pinMenu = null"
      @togglePin="onUnpinFromMenu"
      @moveToTop="onMovePinToTopFromMenu"
    />
  </div>
</template>

<style scoped>
.mainWrapper {
  display: flex;
  flex-direction: row;
  width: 100%;
  height: 100%;
  position: relative;
}
.asideSpacer {
  width: 240px;
  flex-shrink: 0;
}
.navAside {
  position: fixed;
  top: var(--hat-height, 52px);
  left: 0;
  bottom: var(--mainblock-aside-bottom, 84px);
  width: 240px;
  display: flex;
  flex-direction: column;
  padding: 20px 12px 20px;
  gap: 8px;
  box-sizing: border-box;
  z-index: 5;
  transition: bottom var(--duration-hover) var(--ease-smooth);
}
.navList {
  position: relative;
  --selection-radius: 12px;
  --selection-color: hsla(var(--accent-h), min(var(--accent-s), 58%), 74%, .13);
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex-shrink: 0;
}
.navLink {
  user-select: none;
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 14px;
  color: hsla(0, 0%, 100%, 0.65);
  width: 100%;
  font-weight: 600;
  padding: 10px 12px;
  border-radius: 12px;
  font-size: 15px;
  box-sizing: border-box;

  transition: color var(--duration-hover) var(--ease-smooth), background-color var(--duration-hover) var(--ease-smooth);

  &:hover, &:focus-visible {
    color: hsla(0, 0%, 100%, 0.95);
    background-color: hsla(0, 0%, 100%, 0.04);
  }
}
.navLink svg {
  width: 23px;
  height: 23px;
  flex-shrink: 0;
  color: hsla(0, 0%, 100%, 0.55);
  transition: color var(--duration-hover) var(--ease-smooth);
}
.navLink:hover svg {
  color: #fff;
}
.navLink.router-link-active {
  color: hsla(0, 0%, 100%, 0.98);
  background-color: transparent;
}
.navLink.router-link-active svg {
  color: hsl(var(--accent-h), min(var(--accent-s), 80%), 78%);
}
/* display, not v-if: keeps the nth-child order stable. */
.navLink.downloadsHidden {
  display: none;
}
.navLink.searchLink {
  display: none;
}

.pinsBlock {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 4px;
  min-height: 0;
  flex: 1;
}
.pinsHeading {
  margin: 18px 12px 4px;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: .12em;
  text-transform: uppercase;
  color: hsla(0, 0%, 100%, 0.46);
  user-select: none;
}
.pinsList {
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow-y: overlay;
  overflow-x: hidden;
  padding: 0 4px 8px;
  scrollbar-gutter: stable;
}
.pinsList::-webkit-scrollbar {
  width: 4px;
}
.pinsList::-webkit-scrollbar-track {
  background: transparent;
  margin: 3px 0;
}
.pinsList::-webkit-scrollbar-thumb {
  background-color: hsla(var(--accent-h), calc(var(--accent-s) * 0.6), 70%, 0.1);
  border-radius: 9999px;
  transition: background-color var(--duration-hover) var(--ease-smooth);
}
.pinsList:hover::-webkit-scrollbar-thumb {
  background-color: hsla(var(--accent-h), calc(var(--accent-s) * 0.6), 75%, 0.15);
}
.pinsList::-webkit-scrollbar-thumb:hover {
  background-color: hsla(var(--accent-h), calc(var(--accent-s) * 0.6), 80%, 0.2);
}
.pinItem {
  position: relative;
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 10px;
  padding: 6px 8px;
  border-radius: 8px;
  cursor: pointer;
  user-select: none;
  background-color: transparent;
  transition: background-color var(--duration-hover) var(--ease-smooth);
  min-width: 0;
}
.pinItem:focus-within,
.pinItem:hover,
.pinItem.menuOpen {
  background-color: hsla(0, 0%, 100%, 0.05);
}
.pinItem.active {
  background-color: hsla(0, 0%, 100%, 0.04);
}
.pinCover {
  width: 42px;
  height: 42px;
  border-radius: 9px;
  object-fit: cover;
  background-color: #202020;
  flex-shrink: 0;
}
.pinCover.artist {
  border-radius: 9999px;
}
.pinInfo {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1;
  min-width: 0;
}
.pinName {
  font-size: 14px;
  font-weight: 500;
  color: hsla(0, 0%, 100%, 0.85);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.pinItem.active .pinName {
  color: hsla(0, 0%, 100%, 1);
}
.pinMeta {
  font-size: 12px;
  font-weight: 500;
  color: hsla(0, 0%, 100%, 0.54);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.pinMoreBtn {
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 4px;
  border-radius: 9999px;
  cursor: pointer;
  color: hsla(0, 0%, 100%, 0.5);
  background-color: transparent;
  border: none;
  opacity: 0;
  transition: opacity var(--duration-hover) var(--ease-smooth), color var(--duration-hover) var(--ease-smooth), background-color var(--duration-hover) var(--ease-smooth);
  flex-shrink: 0;
}
.pinMoreBtn:hover {
  color: hsla(0, 0%, 100%, 0.9);
  background-color: hsla(0, 0%, 100%, 0.08);
}
.pinItem:focus-within .pinMoreBtn,
.pinItem:hover .pinMoreBtn,
.pinMoreBtn.menuOpen {
  opacity: 1;
}

.frameWrapper {
  position: relative;
  overflow: clip;
  isolation: isolate;
  border-radius: 16px;
  background-color: var(--light-bg);
  background-image: linear-gradient(to bottom, hsla(var(--accent-h), calc(42% * var(--accent-k, 1)), 70%, 0.08) 0px, hsla(var(--accent-h), calc(42% * var(--accent-k, 1)), 80%, 0.04) 95px, hsla(var(--accent-h), calc(42% * var(--accent-k, 1)), 70%, 0) 375px);
  background-repeat: no-repeat;
  background-attachment: local;
  width: calc(100% - 240px - 12px);
  height: 100%;
  transition: var(--duration-hover) var(--ease-smooth);
}

@media (max-width: 768px), (pointer: coarse) and (max-width: 900px), (hover: none) and (max-width: 900px) {
  .mainWrapper {
    display: block;
    height: 100%;
  }

  .asideSpacer {
    display: none;
  }

  .navAside {
    top: auto;
    left: 0;
    right: 0;
    bottom: 0;
    width: 100%;
    height: var(--mobile-nav-height);
    padding: 7px 8px calc(7px + var(--safe-bottom));
    gap: 0;
    justify-content: center;
    background-color: transparent !important;
    border-top: none;
    backdrop-filter: none;
    z-index: 50;
  }

  .navList {
    --selection-radius: 14px;
    width: 100%;
    height: 100%;
    flex-direction: row;
    align-items: center;
    justify-content: space-around;
    gap: 4px;
  }

  .navLink {
    flex: 1 1 0;
    min-width: 0;
    height: 52px;
    padding: 5px 3px 4px;
    border-radius: 14px;
    flex-direction: column;
    justify-content: center;
    gap: 3px;
    font-size: 10px;
    line-height: 1.1;
    text-align: center;
    transition: transform 0.14s var(--ease-smooth), background-color var(--duration-hover) var(--ease-smooth), color var(--duration-hover) var(--ease-smooth);
  }

  .navLink span {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .navLink.searchLink {
    display: flex;
  }

  .downloadsLink {
    display: none;
  }

  /* nth-child indices are +1: the hidden Downloads link still counts. */
  .navLink:nth-child(3) {
    order: 1;
  }
  .navLink:nth-child(4) {
    order: 2;
  }
  .navLink:nth-child(2) {
    order: 3;
  }
  .navLink:nth-child(5) {
    order: 4;
  }
  .navLink:nth-child(6) {
    order: 5;
  }

  .navLink:active {
    transform: scale(0.96);
    transition-duration: 80ms;
  }

  .navLink:hover {
    background-color: transparent;
  }

  .navLink svg {
    width: 24px;
    height: 24px;
    transition: color var(--duration-hover) var(--ease-smooth);
  }

  .navLink.router-link-active {
    background-color: transparent;
    color: #fff;
  }

  .navLink.router-link-active svg {
    color: hsl(var(--accent-h), min(var(--accent-s), 90%), 75%) !important;
  }

  .pinsBlock {
    display: none;
  }

  .frameWrapper {
    width: 100%;
    height: 100%;
    border-radius: 0;
    padding-bottom: 0;
    background-attachment: local;
  }
}
</style>
