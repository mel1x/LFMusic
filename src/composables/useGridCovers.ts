import { computed, ref, shallowReactive, watch, type ObjectDirective, type Ref } from 'vue';
import { usePlayer, type TrackMetadata } from './usePlayer';

// Only cards near the viewport should fetch tracks. Reading every path on render
// would keep evicting and reloading the same tracks in large collections.
export function useGridCovers(gridEl: Ref<HTMLElement | null> = ref(null)) {
    const { catalogCount, getTrackByPath, loadCoversForTracks } = usePlayer();
    const cards = new Map<HTMLElement, string>();
    const near = shallowReactive(new Map<HTMLElement, string>());
    const nearPaths = computed(() => new Set(near.values()));
    let observer: IntersectionObserver | undefined;

    watch([catalogCount, () => Array.from(nearPaths.value, getTrackByPath)], ([, tracks]) => {
        loadCoversForTracks(tracks.filter((t): t is TrackMetadata => !!t && !t.cover_art));
    });

    watch(gridEl, (grid, _, cleanup) => {
        let root = grid?.parentElement ?? null;
        while (root && !['auto', 'scroll'].includes(getComputedStyle(root).overflowY)) {
            root = root.parentElement;
        }
        let margin = -1;
        function refresh() {
            const card = grid?.querySelector('.playlistItem, .artistItem');
            const height = card?.getBoundingClientRect().height ?? 0;
            const gap = grid ? parseFloat(getComputedStyle(grid).rowGap) || 0 : 0;
            const bottom = height ? Math.round((height + gap) * 2) : 600;
            if (bottom === margin) return;
            margin = bottom;
            observer?.disconnect();
            observer = new IntersectionObserver((entries, source) => {
                if (source !== observer) return;
                for (const entry of entries) {
                    const el = entry.target as HTMLElement;
                    const path = cards.get(el);
                    if (entry.isIntersecting && path) near.set(el, path);
                    else near.delete(el);
                }
            }, { root, rootMargin: '0px 0px ' + bottom + 'px 0px' });
            for (const el of cards.keys()) observer.observe(el);
        }
        refresh();
        const resize = new ResizeObserver(refresh);
        if (grid) resize.observe(grid);
        cleanup(() => {
            resize.disconnect();
            observer?.disconnect();
            observer = undefined;
            near.clear();
        });
    }, { immediate: true, flush: 'post' });

    function detach(el: HTMLElement) {
        observer?.unobserve(el);
        cards.delete(el);
        near.delete(el);
    }

    function attach(el: HTMLElement, path: string | null) {
        if (!path) return;
        cards.set(el, path);
        observer?.observe(el);
    }

    const vGridCover: ObjectDirective<HTMLElement, string | null> = {
        mounted(el, { value }) { attach(el, value); },
        updated(el, { value, oldValue }) {
            if (value === oldValue) return;
            detach(el);
            attach(el, value);
        },
        beforeUnmount: detach,
    };
    return { vGridCover, nearPaths };
}
