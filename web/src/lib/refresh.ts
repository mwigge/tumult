// A reload on a timer, for a page that shows data that keeps changing,
// such as the Star Map. It runs only while the page is visible: a hidden
// tab asks nothing of the daemon. On return it reloads at once when a
// whole period went by, and else waits out the rest of it.

/** How often a page reloads its data while it is visible. */
export const REFRESH_MS = 30_000;

/** What the timer reads of the page: `document` in the browser. */
export interface Visibility {
    readonly hidden: boolean;
    addEventListener(type: 'visibilitychange', listener: () => void): void;
    removeEventListener(type: 'visibilitychange', listener: () => void): void;
}

export interface Ticker {
    /** Count the period from now, as after a reload by hand. */
    restart(): void;
    /** Stop for good. */
    stop(): void;
}

/**
 * Call `tick` every `every` milliseconds while `page` is visible. The
 * next period is set before `tick` runs, so a tick that throws keeps the
 * timer going.
 */
export function everyWhileVisible(
    tick: () => void,
    every: number,
    page: Visibility = document,
): Ticker {
    let timer: ReturnType<typeof setTimeout> | null = null;
    let due = Date.now() + every;
    let stopped = false;

    const clear = () => {
        if (timer !== null) clearTimeout(timer);
        timer = null;
    };
    const arm = () => {
        clear();
        if (stopped || page.hidden) return;
        timer = setTimeout(fire, Math.max(0, due - Date.now()));
    };
    const fire = () => {
        timer = null;
        due = Date.now() + every;
        arm();
        tick();
    };
    const onVisibility = () => arm();

    page.addEventListener('visibilitychange', onVisibility);
    arm();
    return {
        restart() {
            due = Date.now() + every;
            arm();
        },
        stop() {
            stopped = true;
            clear();
            page.removeEventListener('visibilitychange', onVisibility);
        },
    };
}

const two = (n: number) => String(n).padStart(2, '0');

/** The local time of day of `at`, as `12:04:31`. */
export function clockTime(at: Date): string {
    return `${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
}
