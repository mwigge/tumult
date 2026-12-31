// The numbers of a service on the page Metrics: how fast it answers, how many
// requests it gets and how many of them fail. What each value, forecast and
// run reads like, in simple words. The names come from telemetry and stay text.

import { BAND } from './chart-theme';
import type { StateLook } from './state-look';
import type { ForecastProvenance, RunBand, RunBands, RunWent, ServiceSeries } from './types';

/** The guide that says how a service sends its requests to Tumult. */
export const SEND_GUIDE_URL = 'https://tumult.rs/guides/send-telemetry.html';

/** The fewest readings a forecast is made from. */
const READINGS_NEEDED = 8;

/** A value below this is shown as 0, in the unit of the chart. */
const SMALLEST_SHOWN = 0.001;

const MINUTE_MS = 60_000;

/** The numbers a reader chooses from, by the word in the address of the page. */
export const NUMBERS = [
    { value: 'time', label: 'Answer time' },
    { value: 'requests', label: 'Requests' },
    { value: 'errors', label: 'Errors' },
] as const;

export type NumberName = (typeof NUMBERS)[number]['value'];

interface NumberOfAService {
    metric: string;
    /** What the number is, under the chart. */
    about: string;
    /** The unit of the chart, and how many of the unit of the API one of it is. */
    unit: string;
    size: number;
    /** The side of the band that hurts the users of the service. */
    hurts: 'above' | 'below';
    above: StateLook;
    below: StateLook;
}

const worse = (word: string): StateLook => ({ word, sign: '×', color: BAND.poor, filled: true });
const other = (word: string): StateLook => ({ word, sign: '!', color: BAND.fair, filled: true });

const OF: Record<NumberName, NumberOfAService> = {
    time: {
        metric: 'service_answer_time_p95',
        about: '95 of 100 requests were answered within this time.',
        unit: 'ms',
        size: 1e6,
        hurts: 'above',
        above: worse('slower than expected'),
        below: other('faster than expected'),
    },
    requests: {
        metric: 'service_requests_per_second',
        about: 'The requests that the service answered each second.',
        unit: 'a second',
        size: 1,
        hurts: 'below',
        above: other('more requests than expected'),
        below: worse('fewer requests than expected'),
    },
    errors: {
        metric: 'service_error_share',
        about: 'How many of 100 requests ended in an error.',
        unit: '%',
        size: 0.01,
        hurts: 'above',
        above: worse('more errors than expected'),
        below: other('fewer errors than expected'),
    },
};

export const numberNamed = (name: string | null): NumberName =>
    NUMBERS.find(({ value }) => value === name)?.value ?? 'time';

export const numberOf = (name: NumberName): NumberOfAService => OF[name];

const DIGITS = new Intl.NumberFormat('en-US', { maximumSignificantDigits: 3 });

/** `value` of the API in the unit of the chart, without the unit. */
function digits(name: NumberName, value: number): string {
    const exact = value / OF[name].size;
    // A band of no width is a hair wide: nobody reads 1e-7 %.
    return DIGITS.format(Math.abs(exact) < SMALLEST_SHOWN ? 0 : exact);
}

/** `value` of the API with the unit of the chart, so that two of them compare. */
export const numberText = (name: NumberName, value: number): string =>
    `${digits(name, value)} ${OF[name].unit}`;

function rangeText(name: NumberName, lower: number, upper: number): string {
    const [from, to] = [digits(name, lower), numberText(name, upper)];
    return to.startsWith(`${from} `) ? to : `${from} to ${to}`;
}

/** A length of time in words: `10 seconds`, `1 hour`, `7.5 days`. */
export function lengthText(ms: number): string {
    const [size, unit] = [
        [24 * 60 * MINUTE_MS, 'day'] as const,
        [60 * MINUTE_MS, 'hour'] as const,
        [MINUTE_MS, 'minute'] as const,
    ].find(([size]) => ms >= size) ?? [1_000, 'second'];
    const count = Math.round((ms / size) * 10) / 10;
    return `${count} ${unit}${count === 1 ? '' : 's'}`;
}

const RANGE_WORDS: Record<string, string> = {
    '1h': 'last hour',
    '6h': 'last 6 hours',
    '24h': 'last 24 hours',
    '7d': 'last 7 days',
    '14d': 'last 14 days',
};

/** The ranges of the numbers of a service, shortest first. */
export const SERVICE_RANGES = Object.keys(RANGE_WORDS);

export const rangeWords = (range: string): string => RANGE_WORDS[range] ?? `last ${range}`;

/**
 * Who made the forecast. A forecast that had to fall back says so without the
 * code of the reason, which only the log of the server needs.
 */
export function madeBy(made: readonly (ForecastProvenance | null | undefined)[]): string | null {
    const known = made.filter((one) => one != null);
    if (known.length === 0) return null;
    if (known.some((one) => one.fallback_reason)) {
        return 'The forecast service did not answer, so the built-in model made this forecast.';
    }
    return known.some((one) => one.model !== 'holt-winters')
        ? 'Forecast by Timestral, the forecast service.'
        : 'Forecast by the built-in model.';
}

/** Why there is no forecast yet, or `null` when there is one. */
export function tooLittleText({ forecast, step_ns }: ServiceSeries): string | null {
    if (!forecast?.insufficient_history) return null;
    const count = forecast.context_points;
    return (
        `Too little history for a forecast: it needs ${READINGS_NEEDED} readings, and there ` +
        `${count === 1 ? 'is' : 'are'} ${count}. One reading covers ${lengthText(step_ns / 1e6)} ` +
        'here. Come back later, or choose another time.'
    );
}

const lastOf = (values: readonly (number | null)[] = []): number | null =>
    values.findLast((value) => value !== null) ?? null;

/** Where the line goes: a move of less than half the first band is none. */
function heading(first: number, last: number, width: number): string {
    if (Math.abs(last - first) <= width / 2) return 'It stays about the same';
    return last > first ? 'It goes up' : 'It goes down';
}

const bandText = (name: NumberName, lower: number, upper: number): string => {
    const range = rangeText(name, lower, upper);
    return `${range.includes(' to ') ? 'from' : 'at'} ${range}`;
};

/** The newest reading and where the number is heading, as the chart shows it. */
export function headingText(name: NumberName, answer: ServiceSeries): string | null {
    const { series, forecast } = answer;
    const newest = lastOf(series.observed);
    if (newest === null) return null;
    const now = `The last reading is ${numberText(name, newest)}.`;
    const band = series.bands?.[0];
    const at = series.median?.findIndex((value) => value !== null) ?? -1;
    const [first, expected] = [series.median?.[at], lastOf(series.median)];
    const [lower, upper] = [lastOf(band?.lower), lastOf(band?.upper)];
    if (!forecast || forecast.insufficient_history || !band) return now;
    if (first == null || expected === null || lower === null || upper === null) return now;
    const width = (band.upper[at] ?? first) - (band.lower[at] ?? first);
    const ahead = lengthText((series.ts.length - at) * (answer.step_ns / 1e6));
    return (
        `${now} ${heading(first, expected, width)}: in ${ahead} about ` +
        `${numberText(name, expected)} is expected, and 8 of 10 readings ` +
        `${bandText(name, lower, upper)}.`
    );
}

const CALM: StateLook = { word: 'as expected', sign: '✓', color: BAND.good, filled: true };
const NOT_JUDGED: Record<'too_short' | 'no_readings' | 'too_little_history', string> = {
    too_short: 'too short to tell',
    no_readings: 'answered no request',
    too_little_history: 'too little history before it',
};

/** What the service did while a run was on. */
export function runLook(name: NumberName, went: RunWent): StateLook {
    if (went === 'above' || went === 'below') return OF[name][went];
    if (went === 'stayed') return CALM;
    return { word: NOT_JUDGED[went], sign: '?', color: 'var(--text-dim)', filled: false };
}

export const runName = (run: RunBand): string => run.name ?? run.id;

/** The readings of a run that were outside, of how many. */
export const outsideText = ({ readings, outside }: RunBand): string =>
    readings === 0 ? '–' : `${outside} of ${readings}`;

export const farthestText = (name: NumberName, { farthest }: RunBand): string =>
    farthest ? numberText(name, farthest.value) : '–';

export const expectedText = (name: NumberName, { farthest }: RunBand): string =>
    farthest ? rangeText(name, farthest.lower, farthest.upper) : '–';

/**
 * The run that the page leads with: the newest one in whose time the number
 * left the band on the side that hurts, or else on the other side. Runs that
 * share the farthest reading are told apart by how many readings they have
 * outside, and then by which began first: a harmless run that starts right
 * after a harmful one touches its last readings.
 */
export function leftRun(name: NumberName, runs: readonly RunBand[]): RunBand | null {
    const { hurts } = OF[name];
    const hurt = runs.filter(({ went }) => went === hurts);
    const left = hurt.length > 0 ? hurt : runs.filter(({ went }) => LEFT.has(went));
    const [newest] = left;
    if (!newest) return null;
    const sharing = left.filter(({ farthest }) => farthest?.ts_ms === newest.farthest?.ts_ms);
    return sharing.reduce((best, run) => {
        const more = run.outside - best.outside || best.start_ms - run.start_ms;
        return more > 0 ? run : best;
    });
}

const LEFT: ReadonlySet<RunWent> = new Set(['above', 'below']);

/** How many tests were on at the farthest reading of a run that left the band,
    besides it: any of them can be the cause. `null` when it was alone. */
export function othersText({ went, farthest }: RunBand): string | null {
    const count = LEFT.has(went) ? (farthest?.other_runs ?? 0) : 0;
    return count === 0 ? null : `${count} other ${count === 1 ? 'test' : 'tests'} ran at that time`;
}

/** What the service did during `run`, as the words around the name of the test. */
export function leftWords(
    name: NumberName,
    service: string,
    run: RunBand,
): { before: string; after: string } {
    const value = farthestText(name, run);
    const did: Record<NumberName, string> = {
        time: `${service} answered in ${value}`,
        requests: `${service} answered ${value.replace(' ', ' requests ')}`,
        errors: `${value} of the requests to ${service} failed`,
    };
    const others = othersText(run);
    const cause = others ? ` ${others} and can be the cause.` : '';
    return {
        before: `${did[name]} during the test `,
        after: `. ${expectedText(name, run)} was expected.${cause}`,
    };
}

export interface ChartSeries {
    ts: number[];
    observed: (number | null)[];
    median?: (number | null)[];
    bands?: { level: number; lower: (number | null)[]; upper: (number | null)[] }[];
}

/**
 * The readings, the forecast and the band of each run as one series in the
 * unit of the chart. Where two runs are on at once the band of the first one
 * stays: it is from the readings before both.
 */
export function chartOf(
    name: NumberName,
    answer: ServiceSeries,
    runs: RunBands | null,
): ChartSeries {
    const { ts, observed, median, bands } = answer.series;
    const { size } = OF[name];
    const scaled = (values: readonly (number | null)[]) =>
        values.map((value) => (value === null ? null : value / size));
    const line = scaled(observed);
    const shown = answer.forecast !== null && !answer.forecast.insufficient_history;
    const drawn = (runs?.runs ?? []).filter(({ band }) => band !== null);
    if (!shown && drawn.length === 0) return { ts, observed: line };
    const nothing = () => ts.map(() => null);
    const middle = shown && median ? scaled(median) : nothing();
    const lower = shown && bands?.[0] ? scaled(bands[0].lower) : nothing();
    const upper = shown && bands?.[0] ? scaled(bands[0].upper) : nothing();
    const stepAt = new Map(ts.map((at, i) => [at, i]));
    for (const { band } of drawn.toReversed()) {
        band?.ts.forEach((at, i) => {
            const step = stepAt.get(at);
            if (step === undefined || middle[step] !== null) return;
            [middle[step], lower[step], upper[step]] = scaled([
                band.median[i] ?? null,
                band.lower[i] ?? null,
                band.upper[i] ?? null,
            ]);
        });
    }
    return { ts, observed: line, median: middle, bands: [{ level: 0.8, lower, upper }] };
}

/** When the last step of `ts` is over. */
export const endOf = (ts: readonly number[], stepMs: number): number => (ts.at(-1) ?? 0) + stepMs;

/** What one level piece of the line is. */
export const stepText = (stepMs: number): string =>
    `Each level piece of the line is one reading: the requests of ${lengthText(stepMs)}. ` +
    'A test that begins within a piece changes the whole piece.';

/** How many steps a closer look has before a run and after it. */
const LOOK = { before: 30, after: 15 };
/** How many times the width of the band a closer look has on each side of it. */
const ROOM = 2;

export interface CloseUp {
    axis: { min: number; max: number };
    /** Where the chart is cut off, in its own unit. */
    limits: { min?: number; max?: number };
}

const known = (values: readonly (number | null)[] = []): number[] =>
    values.filter((value) => value !== null);

/**
 * A closer look at `run` in `chart`, which has a reading each `stepMs`: the
 * time around it, and no reading so far out that the band becomes a line.
 */
export function closeUp(chart: ChartSeries, run: RunBand, stepMs: number): CloseUp {
    const [first, last] = [chart.ts[0] ?? 0, endOf(chart.ts, stepMs)];
    const axis = {
        min: Math.max(first, run.start_ms - LOOK.before * stepMs),
        max: Math.min(last, run.end_ms + LOOK.after * stepMs),
    };
    const seen = (values: readonly (number | null)[] = []) =>
        known(
            values.filter(
                (_, i) => (chart.ts[i] ?? 0) + stepMs > axis.min && (chart.ts[i] ?? 0) <= axis.max,
            ),
        );
    const band = chart.bands?.[0];
    const [lower, upper] = [Math.min(...seen(band?.lower)), Math.max(...seen(band?.upper))];
    const width = upper - lower;
    if (!(width > SMALLEST_SHOWN)) return { axis, limits: {} };
    const readings = seen(chart.observed);
    const [bottom, top] = [Math.max(0, lower - ROOM * width), upper + ROOM * width];
    // A round number, so that the axis reads well.
    const round = 10 ** Math.floor(Math.log10(width));
    const neat = (value: number) => Number((value * round).toPrecision(6));
    return {
        axis,
        limits: {
            ...(Math.min(...readings) < bottom ? { min: neat(Math.floor(bottom / round)) } : {}),
            ...(Math.max(...readings) > top ? { max: neat(Math.ceil(top / round)) } : {}),
        },
    };
}

/** What a closer look leaves out, or `null` when it is nothing. */
export function cutText(name: NumberName, { min, max }: CloseUp['limits']): string | null {
    const { size } = OF[name];
    const cut = [
        ...(max === undefined ? [] : [`above ${numberText(name, max * size)}`]),
        ...(min === undefined ? [] : [`below ${numberText(name, min * size)}`]),
    ];
    if (cut.length === 0) return null;
    return `Readings ${cut.join(' and ')} are cut off here, so that the band is seen.`;
}
