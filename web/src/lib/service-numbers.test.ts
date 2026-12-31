import { describe, expect, it } from 'vitest';

import {
    chartOf,
    closeUp,
    cutText,
    expectedText,
    headingText,
    leftRun,
    leftWords,
    lengthText,
    madeBy,
    numberNamed,
    numberText,
    othersText,
    outsideText,
    runLook,
    tooLittleText,
} from './service-numbers';
import type { ForecastProvenance, RunBand, ServiceSeries } from './types';

const MS = 1e6;

const provenance = (model: string, fallback_reason: string | null = null): ForecastProvenance => ({
    model,
    version: '1',
    weights_hash: 'none',
    fallback_reason,
});

/** Three readings and two steps ahead, ten seconds each. */
const answer = (over: Partial<ServiceSeries> = {}): ServiceSeries => ({
    unit: 'nanoseconds',
    step_ns: 10 * 1e9,
    from_ms: 0,
    to_ms: 30_000,
    series: {
        ts: [0, 10_000, 20_000, 30_000, 40_000],
        observed: [40 * MS, 41 * MS, 42 * MS, null, null],
        median: [null, null, null, 42 * MS, 43 * MS],
        bands: [
            {
                level: 0.8,
                lower: [null, null, null, 38 * MS, 36 * MS],
                upper: [null, null, null, 46 * MS, 50 * MS],
            },
        ],
    },
    forecast: { context_points: 60, insufficient_history: false },
    provenance: provenance('holt-winters'),
    ...over,
});

const run = (over: Partial<RunBand> = {}): RunBand => ({
    id: 'run-1',
    name: 'Stop the database',
    start_ms: 10_000,
    end_ms: 19_000,
    went: 'above',
    readings: 6,
    outside: 5,
    farthest: { ts_ms: 10_000, value: 900 * MS, lower: 30 * MS, upper: 60 * MS, other_runs: 0 },
    band: {
        ts: [10_000, 20_000],
        median: [45 * MS, 45 * MS],
        lower: [30 * MS, 30 * MS],
        upper: [60 * MS, 60 * MS],
    },
    provenance: provenance('holt-winters'),
    ...over,
});

const bands = (...runs: RunBand[]) => ({ step_ns: 10 * 1e9, runs, more_runs: 0 });

describe('the values', () => {
    it('are in the unit of a person', () => {
        expect(numberText('time', 42.34 * MS)).toBe('42.3 ms');
        // Always in the unit of the chart: 2 s beside 101 ms is hard to compare.
        expect(numberText('time', 1_250 * MS)).toBe('1,250 ms');
        expect(numberText('time', 2_004 * MS)).toBe('2,000 ms');
        expect(numberText('requests', 3.456)).toBe('3.46 a second');
        expect(numberText('errors', 0.125)).toBe('12.5 %');
        expect(numberText('errors', 0)).toBe('0 %');
        // The narrowest band there is, around a service without errors.
        expect(numberText('errors', 1e-9)).toBe('0 %');
    });

    it('and the lengths of time are words', () => {
        expect(lengthText(10_000)).toBe('10 seconds');
        expect(lengthText(60_000)).toBe('1 minute');
        expect(lengthText(15 * 60_000)).toBe('15 minutes');
        expect(lengthText(6 * 3_600_000)).toBe('6 hours');
    });

    it('fall back to the answer time for a number nobody knows', () => {
        expect(numberNamed('errors')).toBe('errors');
        expect(numberNamed('x')).toBe('time');
        expect(numberNamed(null)).toBe('time');
    });
});

describe('who made the forecast', () => {
    it('is the built-in model or the forecast service', () => {
        expect(madeBy([provenance('holt-winters')])).toBe('Forecast by the built-in model.');
        expect(madeBy([null, provenance('timestral')])).toBe(
            'Forecast by Timestral, the forecast service.',
        );
        expect(madeBy([null, undefined])).toBeNull();
    });

    it('never shows the code of why the service did not answer', () => {
        const codes = [
            'unreachable',
            'timeout',
            'bad_response',
            'rejected',
            'busy',
            'circuit_open',
        ];
        for (const code of codes) {
            expect(madeBy([provenance('timestral'), provenance('holt-winters', code)])).toBe(
                'The forecast service did not answer, so the built-in model made this forecast.',
            );
        }
    });
});

describe('where the number is heading', () => {
    it('says the last reading, the expected one and the band', () => {
        expect(headingText('time', answer())).toBe(
            'The last reading is 42 ms. It stays about the same: in 20 seconds about 43 ms is ' +
                'expected, and 8 of 10 readings from 36 to 50 ms.',
        );
    });

    it('goes up or down when it leaves half the first band', () => {
        const to = (last: number) => {
            const { series } = answer();
            const median = [null, null, null, 42 * MS, last * MS];
            return headingText('time', answer({ series: { ...series, median } }));
        };
        expect(to(47)).toContain('It goes up:');
        expect(to(37)).toContain('It goes down:');
        expect(to(46)).toContain('It stays about the same:');
    });

    it('says the last reading alone without a forecast', () => {
        const { ts, observed } = answer().series;
        const readings = answer({ series: { ts, observed }, forecast: null, provenance: null });
        expect(headingText('time', readings)).toBe('The last reading is 42 ms.');
        expect(tooLittleText(readings)).toBeNull();
    });

    it('says what is missing and what to do with too little history', () => {
        const early = answer({ forecast: { context_points: 3, insufficient_history: true } });
        expect(tooLittleText(early)).toBe(
            'Too little history for a forecast: it needs 8 readings, and there are 3. One ' +
                'reading covers 10 seconds here. Come back later, or choose another time.',
        );
        expect(headingText('time', early)).toBe('The last reading is 42 ms.');
        expect(chartOf('time', early, null).bands).toBeUndefined();
    });
});

describe('the runs', () => {
    it('say what the service did, by the number that is shown', () => {
        expect(runLook('time', 'above').word).toBe('slower than expected');
        expect(runLook('requests', 'below').word).toBe('fewer requests than expected');
        expect(runLook('errors', 'above').word).toBe('more errors than expected');
        expect(runLook('time', 'stayed').word).toBe('as expected');
        expect(runLook('time', 'too_short').word).toBe('too short to tell');
        expect(runLook('time', 'no_readings').word).toBe('answered no request');
        expect(runLook('time', 'too_little_history').word).toBe('too little history before it');
    });

    /** The whole sentence, with the name of the test as the page quotes it. */
    const sentence = (name: Parameters<typeof leftWords>[0], left: RunBand) => {
        const { before, after } = leftWords(name, 'demo-app', left);
        return `${before}“${left.name}”${after}`;
    };
    const far = (over: Partial<NonNullable<RunBand['farthest']>>) => ({
        ts_ms: 10_000,
        value: 900 * MS,
        lower: 30 * MS,
        upper: 60 * MS,
        other_runs: 0,
        ...over,
    });

    it('say in short sentences what the service did in the time of a test', () => {
        const slow = run({
            farthest: far({ value: 2_004 * MS, lower: 101 * MS, upper: 131 * MS }),
        });
        expect(sentence('time', slow)).toBe(
            'demo-app answered in 2,000 ms during the test “Stop the database”. 101 to 131 ms was expected.',
        );
        const quiet = run({ farthest: far({ value: 2.1, lower: 9, upper: 12 }) });
        expect(sentence('requests', quiet)).toBe(
            'demo-app answered 2.1 requests a second during the test “Stop the database”. 9 to 12 a second was expected.',
        );
        const failing = run({ farthest: far({ value: 0.12, lower: 0, upper: 0 }) });
        expect(sentence('errors', failing)).toBe(
            '12 % of the requests to demo-app failed during the test “Stop the database”. 0 % was expected.',
        );
    });

    it('say when another test ran at that time', () => {
        expect(sentence('time', run({ farthest: far({ other_runs: 1 }) }))).toMatch(
            /was expected\. 1 other test ran at that time and can be the cause\.$/,
        );
        expect(sentence('time', run({ farthest: far({ other_runs: 2 }) }))).toMatch(
            /2 other tests ran at that time and can be the cause\.$/,
        );
    });

    it('say so in the table too, but only of a run that left the band', () => {
        const farthest = far({ other_runs: 1 });
        expect(othersText(run({ farthest }))).toBe('1 other test ran at that time');
        expect(othersText(run({ farthest, went: 'stayed' }))).toBeNull();
        expect(othersText(run())).toBeNull();
    });

    it('lead with the newest one that left the band, and with none when all is calm', () => {
        const stayed = run({ id: 'run-2', went: 'stayed' });
        const short = run({ id: 'run-3', went: 'too_short' });
        expect(leftRun('time', [stayed, short, run()])?.id).toBe('run-1');
        expect(leftRun('time', [stayed, short])).toBeNull();
    });

    it('lead with the one that hurt the service before a newer one that did not', () => {
        const faster = run({ id: 'run-2', went: 'below' });
        expect(leftRun('time', [faster, run()])?.id).toBe('run-1');
        expect(leftRun('time', [faster])?.id).toBe('run-2');
        // Fewer requests hurt, more do not.
        expect(leftRun('requests', [run(), faster])?.id).toBe('run-2');
    });

    it('lead with the one that was on longest outside when two share the reading', () => {
        // The harmless one began in the last ten seconds of the lock.
        const next = run({ id: 'run-2', start_ms: 18_000, readings: 1, outside: 1 });
        expect(leftRun('time', [next, run()])?.id).toBe('run-1');
        const same = run({ id: 'run-3', start_ms: 12_000 });
        expect(leftRun('time', [same, run()])?.id).toBe('run-1');
    });

    it('say one value where the band has no width', () => {
        const farthest = { ts_ms: 0, value: 0, lower: 0, upper: 1e-9, other_runs: 0 };
        expect(expectedText('errors', run({ farthest }))).toBe('0 %');
    });

    it('have a dash where there is nothing to say', () => {
        const silent = run({ went: 'no_readings', readings: 0, outside: 0, farthest: null });
        expect(outsideText(silent)).toBe('–');
        expect(expectedText('time', silent)).toBe('–');
        expect(outsideText(run())).toBe('5 of 6');
    });
});

describe('the chart', () => {
    it('has the band of a run over its readings, then the forecast, in its own unit', () => {
        const chart = chartOf('time', answer(), bands(run()));
        expect(chart.observed).toEqual([40, 41, 42, null, null]);
        expect(chart.median).toEqual([null, 45, 45, 42, 43]);
        expect(chart.bands).toEqual([
            { level: 0.8, lower: [null, 30, 30, 38, 36], upper: [null, 60, 60, 46, 50] },
        ]);
    });

    it('keeps the band of the first of two runs that are on at once', () => {
        const later = run({
            id: 'run-2',
            band: { ts: [20_000], median: [500 * MS], lower: [1 * MS], upper: [900 * MS] },
        });
        // The API has the newest run first.
        const chart = chartOf('time', answer(), bands(later, run()));
        expect(chart.median?.[2]).toBe(45);
    });

    it('is the readings alone without a forecast and without a run', () => {
        const { ts, observed } = answer().series;
        const readings = answer({ series: { ts, observed }, forecast: null, provenance: null });
        expect(chartOf('time', readings, null)).toEqual({
            ts,
            observed: [40, 41, 42, null, null],
        });
    });
});

describe('a closer look at a test', () => {
    /** An hour of 100 to 119 ms, with one reading of 2,000 ms at the test. */
    const ts = Array.from({ length: 360 }, (_, i) => i * 10_000);
    const at = 200;
    const spiked = (peak: number | null, width = 30) => {
        const near = (value: number) => ts.map((_, i) => (i >= at && i < at + 6 ? value : null));
        return {
            ts,
            observed: ts.map((_, i) => (i === at ? peak : 100 + (i % 20))),
            median: near(115),
            bands: [{ level: 0.8, lower: near(101), upper: near(101 + width) }],
        };
    };
    const test = run({ start_ms: at * 10_000 + 2_000, end_ms: at * 10_000 + 9_000 });

    it('shows the time around it, and cuts off what would flatten the band', () => {
        const near = closeUp(spiked(2_000), test, 10_000);
        expect(near.axis).toEqual({ min: 170 * 10_000 + 2_000, max: 215 * 10_000 + 9_000 });
        expect(near.limits).toEqual({ max: 200 });
        expect(cutText('time', near.limits)).toBe(
            'Readings above 200 ms are cut off here, so that the band is seen.',
        );
    });

    it('counts the reading whose step began before that time and is still in it', () => {
        const chart = spiked(150);
        // The look begins two seconds into the step of the reading 170.
        chart.observed[170] = 5_000;
        expect(closeUp(chart, test, 10_000).limits).toEqual({ max: 200 });
    });

    it('cuts off below too', () => {
        const near = closeUp(spiked(1), test, 10_000);
        expect(near.limits).toEqual({ min: 40 });
        expect(cutText('time', near.limits)).toContain('Readings below 40 ms');
    });

    it('cuts nothing off when the band is seen, or when it has no width', () => {
        expect(closeUp(spiked(150), test, 10_000).limits).toEqual({});
        expect(closeUp(spiked(2_000, 0), test, 10_000).limits).toEqual({});
        expect(cutText('time', {})).toBeNull();
    });

    it('ends where the chart ends', () => {
        const last = run({ start_ms: 3_580_000, end_ms: 3_590_000 });
        // The last reading begins ten seconds before that.
        expect(closeUp(spiked(2_000), last, 10_000).axis.max).toBe(3_600_000);
    });
});
