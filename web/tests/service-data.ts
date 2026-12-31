// What the API answers for the numbers of a service, for the mocked browser
// tests: an hour of readings, ten seconds each, with a run that slowed the
// service down and one that did not.

import type {
    ExperimentWindow,
    ForecastProvenance,
    RunBand,
    RunBands,
    ServiceList,
    ServiceSeries,
} from '../src/lib/types';

const MS = 1e6;
const STEP_MS = 10_000;
const READ = 360;
const AHEAD = 90;

export const SERVICES: ServiceList = {
    range: '1h',
    notice: null,
    services: [
        {
            name: 'demo-app',
            environments: ['demo'],
            routes: ['GET /orders', 'POST /orders'],
            more_routes: 0,
        },
        { name: 'mail', environments: ['demo', 'staging'], routes: ['GET /'], more_routes: 0 },
    ],
};

export const made = (
    model = 'holt-winters',
    fallback_reason: string | null = null,
): ForecastProvenance => ({ model, version: '1', weights_hash: 'none', fallback_reason });

/** The two runs, by the step they begin at and how many steps they took. */
const SLOWED = { at: 270, steps: 6 };
const CALM = { at: 150, steps: 6 };

const wobble = (step: number) => 40 + ((step * 7) % 13) / 2;
const isSlow = (step: number) => step >= SLOWED.at && step < SLOWED.at + SLOWED.steps;

/** The readings alone, up to `nowMs`. */
export function readings(nowMs: number): ServiceSeries {
    const to_ms = Math.floor(nowMs / 60_000) * 60_000;
    const from_ms = to_ms - READ * STEP_MS;
    const steps = Array.from({ length: READ }, (_, step) => step);
    return {
        unit: 'nanoseconds',
        step_ns: STEP_MS * 1e6,
        from_ms,
        to_ms,
        series: {
            ts: steps.map((step) => from_ms + step * STEP_MS),
            observed: steps.map((step) => (isSlow(step) ? 180 : wobble(step)) * MS),
        },
        forecast: null,
        provenance: null,
    };
}

/** The readings and what is expected after them. */
export function withForecast(nowMs: number, provenance = made()): ServiceSeries {
    const known = readings(nowMs);
    const { ts, observed } = known.series;
    const ahead = Array.from({ length: AHEAD }, (_, step) => step);
    const before = ts.map(() => null);
    const wide = (step: number) => 4 + Math.sqrt(step);
    return {
        ...known,
        series: {
            ts: [...ts, ...ahead.map((step) => known.to_ms + step * STEP_MS)],
            observed: [...observed, ...ahead.map(() => null)],
            median: [...before, ...ahead.map(() => 43 * MS)],
            bands: [
                {
                    level: 0.8,
                    lower: [...before, ...ahead.map((step) => (43 - wide(step)) * MS)],
                    upper: [...before, ...ahead.map((step) => (43 + wide(step)) * MS)],
                },
            ],
        },
        forecast: { context_points: READ, insufficient_history: false },
        provenance,
    };
}

function bandOf(nowMs: number, run: typeof SLOWED, provenance: ForecastProvenance) {
    const { from_ms } = readings(nowMs);
    const steps = Array.from({ length: run.steps + 5 }, (_, i) => run.at + i);
    return {
        start_ms: from_ms + run.at * STEP_MS,
        end_ms: from_ms + (run.at + run.steps) * STEP_MS - 1_000,
        readings: run.steps,
        band: {
            ts: steps.map((step) => from_ms + step * STEP_MS),
            median: steps.map(() => 43 * MS),
            lower: steps.map(() => 37 * MS),
            upper: steps.map(() => 49 * MS),
        },
        provenance,
    };
}

/** The runs, the newest first. The name of a run is text of others. */
export function runBands(nowMs: number, provenance = made()): RunBands {
    const slowed: RunBand = {
        id: 'run-slow',
        name: 'Slow the database<b>',
        went: 'above',
        outside: 6,
        ...bandOf(nowMs, SLOWED, provenance),
        farthest: { ts_ms: 0, value: 180 * MS, lower: 37 * MS, upper: 49 * MS, other_runs: 0 },
    };
    const calm: RunBand = {
        id: 'run-calm',
        name: 'Stop the cache',
        went: 'stayed',
        outside: 0,
        ...bandOf(nowMs, CALM, provenance),
        farthest: { ts_ms: 0, value: 46 * MS, lower: 37 * MS, upper: 49 * MS, other_runs: 0 },
    };
    return { step_ns: STEP_MS * 1e6, runs: [slowed, calm], more_runs: 0 };
}

/** The same runs and one of another environment, for the marks in the chart. */
export function runWindows(nowMs: number): { count: number; runs: ExperimentWindow[] } {
    const runs: ExperimentWindow[] = runBands(nowMs).runs.map((run) => ({
        id: run.id,
        name: run.name,
        start_ns: run.start_ms * 1e6,
        end_ns: run.end_ms * 1e6,
        outcome: run.went === 'above' ? 'deviated' : 'completed',
        environment: 'demo',
    }));
    const [first] = runs;
    if (first) runs.push({ ...first, id: 'run-other', environment: 'staging' });
    return { count: runs.length, runs };
}
