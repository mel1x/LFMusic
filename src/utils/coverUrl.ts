// Local cover URLs support cached thumbnails at 128, 256 and 512px.
export function localCoverSrcSet(url: string | null | undefined): string | undefined {
    if (!url || !/^(?:https?:\/\/lfmusic-cover\.localhost|lfmusic-cover:\/\/localhost)\//.test(url) || !url.endsWith('&size=512')) {
        return undefined
    }
    const base = url.slice(0, -3)
    return base + '128 128w, ' + base + '256 256w, ' + url + ' 512w'
}
