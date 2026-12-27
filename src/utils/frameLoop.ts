/**
 * Animation loop capped at one frame per `frameMs`: shares a single timer and rAF across all
 * loops so equal-cadence animations wake together on the same vsync. `tick` returning false stops it.
 */
interface LoopEntry {
    tick: (now: number, dt: number) => boolean | void
    interval: () => number
    last: number
    nextDue: number
    iv: number
    running: boolean
}

const active = new Set<LoopEntry>()
let timer: number | null = null
let raf: number | null = null
let scheduledAt = Infinity

function clearScheduler() {
    if (timer !== null) {
        clearTimeout(timer)
        timer = null
    }
    if (raf !== null) {
        cancelAnimationFrame(raf)
        raf = null
    }
    scheduledAt = Infinity
}

function reschedule() {
    if (active.size === 0) {
        clearScheduler()
        return
    }
    let earliest = Infinity
    for (const entry of active) {
        if (entry.nextDue < earliest) earliest = entry.nextDue
    }
    if (raf !== null) return
    const wait = Math.max(0, earliest - performance.now() - 8)
    if (timer !== null) {
        if (wait === 0 || earliest < scheduledAt - 2) {
            clearTimeout(timer)
            timer = null
        } else {
            return
        }
    }
    if (wait === 0) {
        scheduledAt = 0
        raf = requestAnimationFrame(flush)
    } else {
        scheduledAt = earliest
        timer = window.setTimeout(() => {
            timer = null
            scheduledAt = Infinity
            if (active.size > 0 && raf === null) {
                raf = requestAnimationFrame(flush)
            }
        }, wait)
    }
}

function flush(now: number) {
    raf = null
    scheduledAt = Infinity
    for (const entry of Array.from(active)) {
        if (!entry.running) continue
        if (entry.nextDue > now + Math.min(9, entry.iv * 0.3)) continue
        const dt = entry.last ? now - entry.last : 0
        entry.last = now
        if (entry.tick(now, dt) === false) {
            entry.running = false
            entry.last = 0
            active.delete(entry)
            continue
        }
        if (!entry.running) continue
        const iv = Math.max(1, entry.interval())
        entry.iv = iv
        entry.nextDue = Math.ceil((now + iv * 0.65) / iv) * iv
    }
    reschedule()
}

export function frameLoop(
    tick: (now: number, dt: number) => boolean | void,
    frameMs: number | (() => number),
) {
    const interval = () => (typeof frameMs === 'number' ? frameMs : frameMs())
    const entry: LoopEntry = {
        tick,
        interval,
        last: 0,
        nextDue: 0,
        iv: 33,
        running: false,
    }

    return {
        start() {
            if (entry.running) return
            entry.running = true
            entry.last = 0
            entry.nextDue = 0
            entry.iv = Math.max(1, interval())
            active.add(entry)
            reschedule()
        },
        stop() {
            if (!entry.running) return
            entry.running = false
            entry.last = 0
            active.delete(entry)
            if (active.size === 0) clearScheduler()
        },
        get running() {
            return entry.running
        },
    }
}
