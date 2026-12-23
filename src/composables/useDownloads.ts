import { ref, computed, watch, toRaw } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { usePlayer } from './usePlayer'
import { useFolders } from './useFolders'
import { useI18n } from './useI18n'
import { isAndroidRuntime } from './usePlatform'

/** Catalog search hit (Deezer/iTunes) or a pasted-link entry. */
export interface ExternalSearchTrack {
  title: string
  artist: string
  album: string | null
  duration_secs: number | null
  cover_url: string | null
  source: string
  in_library: boolean
  /** Deezer ids (null for iTunes / links). */
  artist_id: number | null
  album_id: number | null
  genre: string | null
  /** Set for pasted links: download exactly this URL instead of searching. */
  source_url: string | null
  /** Video thumbnail for link entries (used as cover fallback). */
  thumbnail_url?: string | null
}

export interface ExternalSearchAlbum {
  id: number
  title: string
  artist: string
  artist_id: number | null
  cover_url: string | null
  nb_tracks: number | null
  source: string
}

export interface ExternalSearchArtist {
  id: number
  name: string
  picture_url: string | null
  source: string
}

export function downloadArtistRoute(artist: ExternalSearchArtist) {
  return {
    path: '/downloads/artist/' + artist.id,
    state: { artistName: artist.name, artistPicture: artist.picture_url },
  }
}

export interface ExternalAlbumDetail {
  id: number
  title: string
  artist: string
  artist_id: number | null
  cover_url: string | null
  tracks: ExternalSearchTrack[]
}

export interface ExternalArtistDetail {
  id: number
  name: string
  picture_url: string | null
  albums: ExternalSearchAlbum[]
  album_count: number
  top_tracks: ExternalSearchTrack[]
}

export interface ExternalSearchPage {
  tracks: ExternalSearchTrack[]
  /** Only on the first page. */
  albums: ExternalSearchAlbum[]
  artists: ExternalSearchArtist[]
  next_index: number
  has_more: boolean
}

interface LinkTrack {
  title: string
  artist: string
  album: string | null
  duration_secs: number | null
  source_url: string
  thumbnail_url: string | null
  in_library: boolean
}

export interface LinkResult {
  /** Playlist/album title when the link had several entries. */
  collection: string | null
  tracks: ExternalSearchTrack[]
}

export type DownloadStage = 'queued' | 'searching' | 'downloading' | 'processing' | 'done' | 'error'

/** Mirrors `downloader::ErrorKind`. */
export type DownloadErrorKind =
  | 'tool_missing'
  | 'not_found'
  | 'bot_check'
  | 'cookies'
  | 'auth_required'
  | 'unavailable'
  | 'rate_limited'
  | 'network'
  | 'format'
  | 'outdated'
  | 'disk'
  | 'import'
  | 'cancelled'
  | 'unknown'

export interface DownloadItem {
  id: number
  title: string
  artist: string
  album: string | null
  duration_secs: number | null
  cover_url: string | null
  album_id: number | null
  genre: string | null
  source_url: string | null
  thumbnail_url: string | null
  stage: DownloadStage
  /** 0..1 across search and download. */
  progress: number
  speed_bps: number | null
  eta_secs: number | null
  /** "YouTube" / "SoundCloud" / link host. */
  source: string | null
  media_url: string | null
  error: { kind: DownloadErrorKind; message: string } | null
  file_path: string | null
}

export type ToolKey = 'ytdlp' | 'deno' | 'ffmpeg'

export interface ToolInfo {
  installed: boolean
  /** App-managed copy (can be updated/removed). */
  managed: boolean
  version: string | null
  latest: string | null
  update_available: boolean
}

export interface ToolsState {
  info: { ytdlp: ToolInfo; deno: ToolInfo; ffmpeg: ToolInfo; unsupported: boolean }
  busy: boolean
  progress: { tool: ToolKey; message: string; fraction: number | null } | null
  error: string | null
}

/** Mirrors `settings::DownloaderSettings`. */
export type ProxyMode = 'system' | 'none' | 'custom'
export type CookiesMode = 'none' | 'browser' | 'file'
export interface DownloaderSettings {
  proxy_mode: ProxyMode
  proxy_url: string
  cookies_mode: CookiesMode
  cookies_browser: string
  cookies_file: string
  auto_update: boolean
}

const emptyTool = (): ToolInfo => ({ installed: false, managed: false, version: null, latest: null, update_available: false })

interface QueueSnapshot {
  items: DownloadItem[]
  batch_success: number
}

const queue = ref<DownloadItem[]>([])
const batchSuccess = ref(0)

function applySnapshot(snapshot: QueueSnapshot) {
  batchSuccess.value = snapshot.batch_success
  queue.value = snapshot.items
}
const tools = ref<ToolsState>({
  info: { ytdlp: emptyTool(), deno: emptyTool(), ffmpeg: emptyTool(), unsupported: false },
  busy: false,
  progress: null,
  error: null,
})
const toolsLoaded = ref(false)
const dlSettings = ref<DownloaderSettings>({
  proxy_mode: 'system',
  proxy_url: '',
  cookies_mode: 'none',
  cookies_browser: 'firefox',
  cookies_file: '',
  auto_update: true,
})

const DOWNLOADS_DIR_CACHE_KEY = 'lfmusic:downloads-dir'
const downloadsDir = ref<string>(localStorage.getItem(DOWNLOADS_DIR_CACHE_KEY) ?? '')
watch(downloadsDir, (dir) => { if (dir) localStorage.setItem(DOWNLOADS_DIR_CACHE_KEY, dir) })

// No yt-dlp on Android.
const ytdlpMissing = computed(() => isAndroidRuntime() || (toolsLoaded.value && !tools.value.info.ytdlp.installed))
/** Without Deno, YouTube's signature challenge can't be solved. */
const denoMissing = computed(() => toolsLoaded.value && tools.value.info.ytdlp.installed && !tools.value.info.deno.installed)
const ffmpegMissing = computed(() => toolsLoaded.value && !tools.value.info.ffmpeg.installed)
const toolsUpdateAvailable = computed(() =>
  tools.value.info.ytdlp.update_available || tools.value.info.deno.update_available,
)
// Completed history stays visible, but only the current batch contributes to progress.
const batch = computed(() => {
  let pending = 0, finished = 0, progress = 0, speed = 0
  for (const item of queue.value) {
    if (item.stage === 'error') continue
    if (item.stage === 'done') {
      finished++
      continue
    }
    pending++
    progress += item.progress
    if (item.stage === 'downloading') speed += item.speed_bps ?? 0
  }
  const done = pending ? batchSuccess.value : finished
  const total = pending + done
  const fraction = total ? (done + progress) / total : 0
  const pct = Math.min(pending ? 99 : 100, Math.round(fraction * 100))
  return { done, total, pending, pct, speed: speed > 0 ? formatBytes(speed) : '' }
})
const activeCount = computed(() => batch.value.pending)

/** Port of Rust external::normalize / track_identity_key: must stay identical. */
// Rust char::is_alphanumeric = Alphabetic or Numeric, not just \p{L}.
const ALNUM_RE = /[\p{Alphabetic}\p{N}]/u
function normalizeKey(s: string): string {
  let out = ''
  let prevSpace = true
  // Per-char lowercase like Rust: whole-string toLowerCase is context-sensitive (Greek final
  // sigma).
  for (const orig of s) {
    for (const ch of orig.toLowerCase()) {
      if (ALNUM_RE.test(ch)) {
        out += ch
        prevSpace = false
      } else if (!prevSpace) {
        out += ' '
        prevSpace = true
      }
    }
  }
  return out.replace(/ +$/, '')
}

export function trackKey(artist: string, title: string, album?: string | null): string {
  return normalizeKey(`${artist || ''} ${title || ''} ${album || ''}`)
}

function keyOf(t: { artist: string; title: string; album: string | null; source_url?: string | null }): string {
  return t.source_url ? `url:${t.source_url.trim()}` : trackKey(t.artist, t.title, t.album)
}

/** Queue item per track key (latest wins), for row status lookups. */
const queueIndex = computed(() => {
  const map = new Map<string, DownloadItem>()
  for (const item of queue.value) map.set(keyOf(item), item)
  return map
})

let initialized = false
let libraryRefreshTimer: ReturnType<typeof setTimeout> | null = null

function scheduleLibraryRefresh(): void {
  if (libraryRefreshTimer) clearTimeout(libraryRefreshTimer)
  libraryRefreshTimer = setTimeout(() => {
    libraryRefreshTimer = null
    void usePlayer().refreshLibrary()
  }, 400)
}

// IPC promises cannot be aborted. Ignore late results after the UI deadline.
export async function withDownloadTimeout<T>(request: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  try {
    return await Promise.race([request, new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new DOMException('Request timed out', 'TimeoutError')), ms)
    })])
  } finally {
    clearTimeout(timer)
  }
}

async function refreshTools(): Promise<ToolsState> {
  const state = await invoke<ToolsState>('tools_status')
  tools.value = state
  toolsLoaded.value = true
  return state
}

const UPDATE_CHECK_TTL_MS = 30 * 60 * 1000
let lastUpdateCheck = 0
async function checkUpdates(force = false): Promise<void> {
  if (!force && Date.now() - lastUpdateCheck < UPDATE_CHECK_TTL_MS) return
  if (!tools.value.info.ytdlp.installed && !force) return
  lastUpdateCheck = Date.now()
  try {
    tools.value = await invoke<ToolsState>('tools_check_updates')
  } catch {
    lastUpdateCheck = 0
  }
}

async function init(): Promise<void> {
  if (initialized || isAndroidRuntime()) return
  initialized = true
  let receivedSnapshot = false
  try {
    await listen<QueueSnapshot>('downloads_queue', e => {
      receivedSnapshot = true
      applySnapshot(e.payload)
    })
    await listen<ToolsState>('downloads_tools', (e) => {
      tools.value = e.payload
      toolsLoaded.value = true
    })
    await listen('downloads_library_updated', () => scheduleLibraryRefresh())
  } catch (e) {
    console.error('Ошибка подписки на события загрузок:', e)
  }
  try {
    const snapshot = await invoke<QueueSnapshot>('downloads_snapshot')
    // Restoring queued jobs can trigger a newer worker event before invoke resolves.
    if (!receivedSnapshot) applySnapshot(snapshot)
  } catch (e) {
    console.error('Ошибка загрузки очереди:', e)
  }
  try { await refreshTools() } catch (e) { console.error('Ошибка проверки компонентов:', e) }
  try { downloadsDir.value = await invoke<string>('downloads_dir_path') } catch {}
  try { dlSettings.value = await invoke<DownloaderSettings>('downloads_get_settings') } catch {}
}

function toRequest(t: ExternalSearchTrack, force: boolean) {
  return {
    title: t.title,
    artist: t.artist,
    album: t.album,
    duration_secs: t.duration_secs,
    cover_url: t.cover_url,
    album_id: t.album_id,
    genre: t.genre,
    source_url: t.source_url,
    thumbnail_url: t.thumbnail_url ?? null,
    force,
  }
}

async function enqueue(tracks: ExternalSearchTrack | ExternalSearchTrack[], force = false): Promise<number[]> {
  const list = Array.isArray(tracks) ? tracks : [tracks]
  if (list.length === 0) return []
  return await invoke<number[]>('downloads_enqueue', { requests: list.map(t => toRequest(t, force)) })
}

async function search(
  query: string,
  index = 0,
  limit = 30,
  exact?: { artist: string; title: string },
): Promise<ExternalSearchPage> {
  const q = query.trim()
  if (!q) return { tracks: [], albums: [], artists: [], next_index: index, has_more: false }
  return await invoke<ExternalSearchPage>('downloads_search', {
    query: q,
    index,
    limit,
    artist: exact?.artist || undefined,
    title: exact?.title || undefined,
  })
}

async function resolveLink(url: string): Promise<LinkResult> {
  const r = await invoke<{ collection: string | null; tracks: LinkTrack[] }>('downloads_resolve_link', { url })
  return {
    collection: r.collection,
    tracks: r.tracks.map(t => ({
      title: t.title,
      artist: t.artist,
      album: t.album,
      duration_secs: t.duration_secs,
      cover_url: t.thumbnail_url,
      source: 'link',
      in_library: t.in_library,
      artist_id: null,
      album_id: null,
      genre: null,
      source_url: t.source_url,
      thumbnail_url: t.thumbnail_url,
    })),
  }
}

async function installTools(which?: ToolKey[]): Promise<void> {
  tools.value = await invoke<ToolsState>('tools_install', { tools: which })
  lastUpdateCheck = Date.now()
}

async function removeTools(): Promise<void> {
  tools.value = await invoke<ToolsState>('tools_remove')
}

async function saveSettings(patch: Partial<DownloaderSettings>): Promise<void> {
  const next = { ...dlSettings.value, ...patch }
  await invoke('downloads_set_settings', { settings: next })
  dlSettings.value = next
}

function isDownloadedTrack(filePath: string): boolean {
  const dir = downloadsDir.value
  if (!dir || !filePath) return false
  const norm = (s: string) => s.replace(/\\/g, '/').toLowerCase()
  let d = norm(dir)
  if (!d.endsWith('/')) d += '/'
  return norm(filePath).startsWith(d)
}

async function deleteDownloadedTrack(filePath: string): Promise<void> {
  // Stop through the player first: otherwise the status poll reads it as a natural end and counts
  // a full listen.
  const player = usePlayer()
  if (player.currentTrack.value?.file_path === filePath) await player.stop()
  await invoke('downloads_delete_track', { filePath })
}

/** `folderPath` null resets to the default "LFMusic Downloads" folder. */
async function setDownloadsDir(folderPath?: string | null): Promise<string> {
  const resolved = await invoke<string>('downloads_set_dir', { folderPath: folderPath ?? null })
  downloadsDir.value = resolved
  try { await useFolders().refreshFolders() } catch {}
  try { await usePlayer().refreshLibrary() } catch {}
  return resolved
}

/** Queue entry for a catalog/link track, if any. */
function itemFor(t: ExternalSearchTrack): DownloadItem | undefined {
  return queueIndex.value.get(keyOf(t))
}

type KeyedTrack = { artist: string; title: string; album: string | null }

function trackKeyOf(t: KeyedTrack): string {
  return trackKey(t.artist, t.title, t.album)
}

/** Tracks that are neither in the library nor queued (failed items don't count as queued). */
function notQueued(tracks: ExternalSearchTrack[]): ExternalSearchTrack[] {
  const queued = new Set(queue.value.filter(i => i.stage !== 'error').map(trackKeyOf))
  return tracks.filter(tr => !tr.in_library && !queued.has(trackKeyOf(tr)))
}

export function useKeepDownloadedInLibrary(lists: () => ExternalSearchTrack[][]) {
  watch(queue, (items) => {
    const done = new Set(items.filter(i => i.stage === 'done').map(trackKeyOf))
    if (!done.size) return
    for (const list of lists()) {
      for (const tr of list) if (!tr.in_library && done.has(trackKeyOf(tr))) tr.in_library = true
    }
  })
}

/** "Already in library, download again?" confirmation for a single track. */
export function useRedownloadConfirm(beforeEnqueue?: () => void) {
  const { t } = useI18n()
  const confirmTrack = ref<ExternalSearchTrack | null>(null)
  const confirmMessage = computed(() =>
    confirmTrack.value ? t('downloads.redownloadText', { title: confirmTrack.value.title }) : '',
  )
  async function confirmRedownload() {
    const track = confirmTrack.value
    confirmTrack.value = null
    if (!track) return
    beforeEnqueue?.()
    try { await enqueue(track, true) } catch (e) { console.error('Ошибка повторного скачивания:', e) }
  }
  return { confirmTrack, confirmMessage, confirmRedownload }
}

function formatBytes(bps: number): string {
  if (bps >= 1024 * 1024) return `${(bps / 1024 / 1024).toFixed(1)} МБ/с`
  return `${Math.max(1, Math.round(bps / 1024))} КБ/с`
}

// Keep resolved values for the first render and share requests across route changes.
function artistCache<T>(fetch: (id: number) => Promise<T>, limit: number) {
  const entries = new Map<number, { request: Promise<T>; value?: T; expires: number }>()

  function get(id: number) {
    const entry = entries.get(id)
    if (!entry || entry.expires <= Date.now()) return
    entries.delete(id)
    entries.set(id, entry)
    return entry
  }

  function load(id: number): Promise<T> {
    const cached = get(id)
    if (cached) return cached.request
    const entry = { request: fetch(id), value: undefined as T | undefined, expires: Infinity }
    entries.set(id, entry)
    if (entries.size > limit) entries.delete(entries.keys().next().value!)
    function discard() {
      if (entries.get(id) === entry) entries.delete(id)
    }
    void entry.request.then(value => {
      if (value == null) return discard()
      entry.value = value
      entry.expires = Date.now() + 5 * 60_000
    }, discard)
    return entry.request
  }

  return { load, peek: (id: number) => get(id)?.value }
}

const profiles = artistCache(id => withDownloadTimeout(
  invoke<ExternalArtistDetail | null>('downloads_artist', { artistId: id }), 12000,
), 10)
interface ArtistRecording extends ExternalSearchTrack {
  recording_id: number
  isrc: string | null
  rank: number
}

// A profile and its catalog expire together. Only advance after a successful batch.
function createArtistCatalog(profile: ExternalArtistDetail) {
  const tracks: ArtistRecording[] = []
  const ids = new Set<number>()
  const codes = new Map<string, number>()
  let cursor = 0
  let pending: Promise<void> | undefined

  function next() {
    if (pending) return pending
    const releases = profile.albums.slice(cursor, cursor + 4)
    if (!releases.length) return Promise.resolve()
    pending = invoke<ArtistRecording[]>('downloads_artist_tracks', { artistId: profile.id, releases })
      .then(batch => {
        for (const track of batch) {
          if (ids.has(track.recording_id)) continue
          ids.add(track.recording_id)
          const code = track.isrc?.trim().toUpperCase()
          const previous = code ? codes.get(code) : undefined
          if (previous !== undefined) {
            if (track.rank > tracks[previous].rank) tracks[previous] = track
            continue
          }
          if (code) codes.set(code, tracks.length)
          tracks.push(track)
        }
        cursor += releases.length
      })
      .finally(() => { pending = undefined })
    return pending
  }

  return { tracks, next, get complete() { return cursor >= profile.albums.length } }
}

type ArtistCatalog = ReturnType<typeof createArtistCatalog>
const catalogs = new WeakMap<ExternalArtistDetail, ArtistCatalog>()

function artistCatalog(profile: ExternalArtistDetail): ArtistCatalog {
  const key = toRaw(profile)
  let catalog = catalogs.get(key)
  if (!catalog) {
    catalog = createArtistCatalog(key)
    catalogs.set(key, catalog)
  }
  return catalog
}

export function useDownloads() {
  void init()
  const { t } = useI18n()

  function errorText(item: Pick<DownloadItem, 'error'>): string {
    const kind = item.error?.kind ?? 'unknown'
    const key = `downloads.errors.${kind}`
    const text = t(key)
    return text && text !== key ? text : (item.error?.message || t('downloads.errors.unknown'))
  }

  /** One-line status for an active/finished queue item. */
  function stageText(item: DownloadItem): string {
    switch (item.stage) {
      case 'queued': return t('downloads.stage.queued')
      case 'searching': return item.source
        ? t('downloads.stage.searchingOn', { source: item.source })
        : t('downloads.stage.searching')
      case 'downloading': {
        const pct = `${Math.round(item.progress * 100)}%`
        return item.speed_bps ? `${pct} · ${formatBytes(item.speed_bps)}` : pct
      }
      case 'processing': return t('downloads.stage.processing')
      case 'done': return item.source ? t('downloads.stage.doneFrom', { source: item.source }) : t('downloads.stage.done')
      case 'error': return errorText(item)
    }
  }

  return {
    queue,
    tools,
    toolsLoaded,
    dlSettings,
    downloadsDir,
    ytdlpMissing,
    denoMissing,
    ffmpegMissing,
    toolsUpdateAvailable,
    activeCount,
    batch,
    search,
    resolveLink,
    albumDetail: (id: number) => invoke<ExternalAlbumDetail | null>('downloads_album', { albumId: id }),
    artistDetail: profiles.load,
    cachedArtist: profiles.peek,
    artistCatalog,
    enqueue,
    notQueued,
    cancel: (id: number) => invoke('downloads_cancel', { id }),
    cancelAll: () => invoke('downloads_cancel_all'),
    retry: (ids?: number[]) => invoke('downloads_retry', { ids }),
    clearFinished: () => invoke('downloads_clear_finished'),
    refreshTools,
    checkUpdates,
    installTools,
    removeTools,
    saveSettings,
    isDownloadedTrack,
    deleteDownloadedTrack,
    setDownloadsDir,
    itemFor,
    trackKey,
    errorText,
    stageText,
    formatSpeed: formatBytes,
  }
}
