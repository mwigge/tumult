// The time ranges every ranged endpoint accepts, in one place. The API
// keeps the same table in tumult-api/src/sql_util.rs, with the bucket of
// each range: a bucketed answer says its own width in `bucket_s`.

const MINUTE_S = 60;
const HOUR_S = 3_600;
const DAY_S = 86_400;

/** Seconds per range the API accepts, shortest first. */
export const RANGE_SECONDS: Record<string, number> = {
    '15m': 15 * MINUTE_S,
    '1h': HOUR_S,
    '6h': 6 * HOUR_S,
    '24h': DAY_S,
    '7d': 7 * DAY_S,
    '14d': 14 * DAY_S,
    '30d': 30 * DAY_S,
};

/**
 * The ranges of a day or more, which the Star Map offers. A page of runs,
 * scores or evidence offers no shorter one: a few minutes hold hardly a
 * run.
 */
export const RANGES = Object.keys(RANGE_SECONDS).filter((range) => RANGE_SECONDS[range] >= DAY_S);

/** What a page offers unless it asks for the long window too. */
export const SHORT_RANGES = RANGES.filter((range) => range !== '30d');

/** What a page that drills into traces, spans or logs offers: the last minutes and hours first. */
export const DRILL_RANGES = Object.keys(RANGE_SECONDS).filter((range) => range !== '30d');

/** `href` with the `range` of the page it leaves, when that page names one. */
export function keepRange(href: string, range: string | null): string {
    if (!range) return href;
    return `${href}${href.includes('?') ? '&' : '?'}range=${encodeURIComponent(range)}`;
}

/**
 * Bounds of a time axis that shows the whole of `range` up to now. A
 * point in `xsMs` outside that window widens the axis, so none is lost.
 */
export function rangeAxis(
    range: string,
    nowMs: number,
    xsMs: number[] = [],
): { min: number; max: number } {
    const rangeMs = (RANGE_SECONDS[range] ?? DAY_S) * 1000;
    return {
        min: xsMs.reduce((a, b) => Math.min(a, b), nowMs - rangeMs),
        max: xsMs.reduce((a, b) => Math.max(a, b), nowMs),
    };
}

/**
 * Bounds of a time axis for bars bucketed over `range`. A bar is centred
 * on the start of its bucket: the axis starts half a bucket before the
 * first one, so that bar is whole, and ends at now. A bucket in
 * `bucketsMs` that lies outside that window (the clock of the browser
 * and of the server differ) widens the axis, so no bar is lost.
 */
export function bucketAxis(
    range: string,
    bucketS: number,
    nowMs: number,
    bucketsMs: number[] = [],
): { min: number; max: number } {
    const rangeMs = (RANGE_SECONDS[range] ?? DAY_S) * 1000;
    const bucketMs = bucketS * 1000;
    const firstBucket = Math.floor((nowMs - rangeMs) / bucketMs) * bucketMs;
    const first = Math.min(firstBucket, ...bucketsMs);
    const last = Math.max(nowMs, ...bucketsMs);
    return { min: first - bucketMs / 2, max: last > nowMs ? last + bucketMs / 2 : nowMs };
}
