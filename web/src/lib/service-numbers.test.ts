import { describe, expect, it } from 'vitest';

import {
    chartOf,
    expectedText,
    headingText,
    leftText,
    lengthText,
    madeBy,
    numberNamed,
    numberText,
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
    farthest: { ts_ms: 10_000, value: 900 * MS, lower: 30 * MS, upper: 60 * MS },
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
        expect(numberText('time', 1_250 * MS)).toBe('1.25 s');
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
                'expected, and 8 of 10 readings from 36 ms to 50 ms.',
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
        expect(runLook('time', 'no_readings').word).toBe('answered no request');
        expect(runLook('time', 'too_little_history').word).toBe('too little history before it');
    });

    it('name the newest one that left the band', () => {
        const stayed = run({ id: 'run-2', name: 'Calm', went: 'stayed' });
        expect(leftText('time', 'demo-app', [stayed, run()])).toBe(
            'demo-app left the expected band while the test Stop the database ran: 900 ms, ' +
                'where 30 ms to 60 ms was expected.',
        );
        expect(leftText('time', 'demo-app', [stayed])).toBeNull();
    });

    it('name the one that hurt the service before a newer one that did not', () => {
        const faster = run({ id: 'run-2', name: 'Stop it', went: 'below' });
        expect(leftText('time', 'demo-app', [faster, run()])).toContain('Stop the database ran');
        expect(leftText('time', 'demo-app', [faster])).toContain('the test Stop it ran');
        // Fewer requests hurt, more do not.
        expect(leftText('requests', 'demo-app', [run(), faster])).toContain('Stop it ran');
    });

    it('say one value where the band has no width', () => {
        const farthest = { ts_ms: 0, value: 0, lower: 0, upper: 1e-9 };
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
