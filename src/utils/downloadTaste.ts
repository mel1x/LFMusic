import { usePlayer } from '../composables/usePlayer'
import { usePlaylists } from '../composables/usePlaylists'
import { useSettings } from '../composables/useSettings'
import { getTopArtists, type TopArtist } from '../composables/useStatistics'
import { splitArtistsList } from './format'

const placeholder = /^(?:unknown(?: artist)?|various artists|неизвестный(?: исполнитель| артист)?|разные исполнители|n\/a)$/i

function listeningScore(artist: TopArtist): number {
    const plays = artist.listen_count
    if (!plays) return 0
    // Both counters include early skips. A late skip weighs less than a quick rejection.
    const early = artist.early_skip_count ?? 0
    const late = Math.max(0, (artist.skip_count ?? 0) - early)
    const completion = Math.min(1, (artist.full_listen_count ?? 0) / plays)
    const minutes = (artist.total_listened_secs ?? 0) / 60
    const interest = Math.log2(1 + plays + Math.min(minutes / 3, plays))
    return interest * (1 + 0.5 * completion) * (plays + 1) / (plays + 1 + early + 0.25 * late)
}

/** Only artist names leave this local profile. No history or paths are needed by the catalog. */
export async function loadDownloadTaste(): Promise<{ artists: string[] }> {
    const { ensureFavoritesLoaded, favoritePaths, artists } = usePlaylists()
    const { fetchTracksByPaths } = usePlayer()
    const { settings } = useSettings()
    const [top] = await Promise.all([getTopArtists(40).catch(() => []), ensureFavoritesLoaded()])
    const scores = new Map<string, { name: string, score: number, likes: number }>()

    function entry(raw: string) {
        const name = raw.trim().replace(/\s+/g, ' ')
        if (!name || placeholder.test(name) || /[\\]|:\/\/|^\//.test(name)) return
        const key = name.toLowerCase()
        let value = scores.get(key)
        if (!value) {
            value = { name, score: 0, likes: 0 }
            scores.set(key, value)
        }
        return value
    }

    for (const artist of top) {
        if (!artist.listen_count && !artist.skip_count) continue
        const item = entry(artist.name)
        if (item) item.score += listeningScore(artist)
    }

    // One bounded batch even for a very large favorites playlist.
    // Loaded favorites start at the front. Newly added favorites are appended to the set.
    const paths: string[] = []
    let index = 0
    for (const path of favoritePaths.value) {
        if (index < 32 || index >= favoritePaths.value.size - 32) paths.push(path)
        index++
    }
    for (const track of await fetchTracksByPaths(paths)) {
        const names = splitArtistsList(track.artist ?? '', settings.value.artist_separators)
        for (const item of new Set(names.map(entry))) {
            if (item) item.likes++
        }
    }
    for (const item of scores.values()) item.score += 2 * Math.log2(1 + item.likes)

    // For a new library use artist playlist sizes, excluding artists only encountered via skips.
    if (!Array.from(scores.values()).some(item => item.score > 0)) {
        for (const artist of artists.value) {
            if (scores.has(artist.name.trim().toLowerCase())) continue
            const item = entry(artist.name)
            if (item) item.score = artist.track_count
        }
    }
    return {
        artists: [...scores.values()]
            .filter(item => item.score > 0)
            .sort((a, b) => b.score - a.score || a.name.localeCompare(b.name))
            .slice(0, 12)
            .map(item => item.name),
    }
}
