import { computed, onUnmounted, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { usePlayer } from './usePlayer'
import { useSettings } from './useSettings'
import { isAndroidRuntime } from './usePlatform'
import { loadDownloadTaste } from '../utils/downloadTaste'
import {
    trackKey, useDownloads, type ExternalSearchAlbum, type ExternalSearchArtist, type ExternalSearchTrack,
} from './useDownloads'

interface Release extends ExternalSearchAlbum {
    release_date: string
}

interface ArtistDiscovery {
    artist: ExternalSearchArtist | null
    releases: Release[]
    tracks: ExternalSearchTrack[]
    related: ExternalSearchArtist[]
    partial: boolean
}

interface SimilarArtist extends ExternalSearchArtist {
    seed: string
    score: number
}

const seedRequests = new Map<string, Promise<ArtistDiscovery>>()
function discover(name: string) {
    const current = seedRequests.get(name)
    if (current) return current
    const request = invoke<ArtistDiscovery>('downloads_discover_artist', { name })
        .finally(() => seedRequests.delete(name))
    seedRequests.set(name, request)
    return request
}

function latestReleases(seeds: ArtistDiscovery[]): Release[] {
    const today = new Date()
    const cutoff = [today.getFullYear(), String(today.getMonth() + 1).padStart(2, '0'),
        String(today.getDate()).padStart(2, '0')].join('-')
    const seen = new Set<number>()
    const titles = new Set<string>()
    return seeds.flatMap(seed => seed.releases.filter(album => {
        const key = trackKey(album.artist, album.title)
        if (album.release_date > cutoff || seen.has(album.id) || titles.has(key)) return false
        seen.add(album.id)
        titles.add(key)
        return true
    }).slice(0, 3)).sort((a, b) => b.release_date.localeCompare(a.release_date))
}

function similarArtists(seeds: ArtistDiscovery[], favorites: string[]) {
    const known = new Set(favorites.map(name => trackKey(name, '')))
    const similar = new Map<number, SimilarArtist>()
    // Shared neighbors of multiple favorite artists get priority over a single weak match.
    seeds.forEach((seed, index) => {
        if (!seed.artist) return
        const name = seed.artist.name
        seed.related.forEach((artist, position) => {
            if (known.has(trackKey(artist.name, ''))) return
            const match = similar.get(artist.id) ?? { ...artist, seed: name, score: 0 }
            match.score += 1 / (1 + index * 0.15 + position * 0.4)
            similar.set(artist.id, match)
        })
    })
    return [...similar.values()].sort((a, b) => b.score - a.score).slice(0, 6)
}

function dailyRotation<T>(list: T[], day: number): T[] {
    const start = day % (list.length || 1)
    return list.slice(start).concat(list.slice(0, start))
}

function mixTracks(familiar: ExternalSearchTrack[][], related: ExternalSearchTrack[][], day: number) {
    const groups = familiar.flatMap((list, i) => [list, related[i] ?? []])
    groups.push(...related.slice(familiar.length))
    const rotated = groups.map(group => dailyRotation(group, day))
    const seen = new Set<string>()
    const tracks: ExternalSearchTrack[] = []
    // Alternate artists and ignore duplicate singles on different albums.
    for (let rank = 0; rank < Math.max(0, ...groups.map(g => g.length)); rank++) {
        for (const list of rotated) {
            const track = list[rank]
            if (!track || track.in_library) continue
            const key = trackKey(track.artist, track.title)
            if (seen.has(key)) continue
            tracks.push(track)
            seen.add(key)
        }
    }
    return tracks
}

export function useDownloadDiscovery() {
    const { settings } = useSettings()
    const { catalogCount } = usePlayer()
    const { queue } = useDownloads()
    const enabled = computed(() => !isAndroidRuntime() && settings.value.show_downloads_page && settings.value.download_discovery)
    const loading = ref(false)
    const failed = ref(false)
    const cold = ref(false)
    const releases = shallowRef<Release[]>([])
    const artists = shallowRef<SimilarArtist[]>([])
    const pool = shallowRef<ExternalSearchTrack[]>([])
    const offset = ref(0)
    const pageSize = 8
    let generation = 0

    // Keep completed items hidden even if the user clears the queue.
    const completed = shallowRef(new Set<string>())
    watch(() => queue.value.filter(item => item.stage === 'done').length, () => {
        const keys = queue.value.filter(item => item.stage === 'done').map(item => trackKey(item.artist, item.title))
        completed.value = new Set([...completed.value, ...keys])
    }, { immediate: true })
    const available = computed(() => pool.value.filter(track => !completed.value.has(trackKey(track.artist, track.title))))
    const tracks = computed(() => {
        const list = available.value
        const start = offset.value % (list.length || 1)
        return list.slice(start).concat(list.slice(0, start)).slice(0, pageSize)
    })
    const more = computed(() => available.value.length > pageSize)
    const hasContent = computed(() => !!(releases.value.length || tracks.value.length || artists.value.length))
    function nextTracks() {
        offset.value = (offset.value + pageSize) % available.value.length
    }

    async function refresh() {
        const id = ++generation
        if (!enabled.value) {
            loading.value = false
            return
        }
        loading.value = true
        failed.value = false
        cold.value = false
        try {
            const { artists: favorites } = await loadDownloadTaste()
            if (id !== generation) return
            cold.value = !favorites.length
            const seeds: ArtistDiscovery[] = []
            const today = new Date()
            const day = Date.UTC(today.getFullYear(), today.getMonth(), today.getDate()) / 86400000
            // Keep the strongest matches and rotate the remaining slots daily.
            const names = [...favorites.slice(0, 3), ...dailyRotation(favorites.slice(3), day).slice(0, 2)]
            // Bound concurrency and stop starting new requests once the page is left.
            for (let i = 0; i < names.length; i += 2) {
                const results = await Promise.allSettled(names.slice(i, i + 2).map(discover))
                if (id !== generation) return
                for (const result of results) {
                    if (result.status === 'rejected') failed.value = true
                    else if (result.value.artist) {
                        seeds.push(result.value)
                        if (result.value.partial) failed.value = true
                    }
                }
                if (!seeds.length && results.every(result => result.status === 'rejected')) break
                if (!releases.value.length) releases.value = latestReleases(seeds)
            }
            const related = similarArtists(seeds, favorites)
            releases.value = latestReleases(seeds)
            artists.value = related
            const extras: ExternalSearchTrack[][] = []
            for (const artist of related.slice(0, 3)) {
                try {
                    const result = await invoke<ExternalSearchTrack[]>('downloads_discover_tracks', { artistId: artist.id })
                    if (id !== generation) return
                    extras.push(result)
                } catch {
                    if (id !== generation) return
                    failed.value = true
                }
            }
            pool.value = mixTracks(seeds.map(seed => seed.tracks), extras, day)
            offset.value = 0
        } catch {
            if (id === generation) failed.value = true
        } finally {
            if (id === generation) loading.value = false
        }
    }

    watch([enabled, () => catalogCount.value > 0], () => { void refresh() }, { immediate: true })
    onUnmounted(() => { generation++ })
    return { enabled, loading, failed, cold, hasContent, releases, artists, tracks, more, offset, nextTracks, refresh }
}
