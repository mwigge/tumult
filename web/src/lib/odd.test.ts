import { describe, expect, test } from 'vitest';

import {
    aheadNumbers,
    aheadTitle,
    attentionModel,
    attentionText,
    comparedText,
    hasMadeUp,
    missingText,
    oddNumbers,
    oddTitle,
    seriesValue,
    urgent,
} from './odd';
import type { OddBehaviour, OddHours, SeriesAhead } from './types';

const HOUR = 3_600 * 1e9;
const DAY = 24 * HOUR;
/** 2026-12-05, 12:00 UTC: the same day in every zone from -11 to +11. */
const NOON = Date.UTC(2026, 11, 5, 12) * 1e6;

const of = (service: string, series = 'p99_ns') => ({
    environment: 'staging',
    service,
    source: 'signoz-team',
    series,
    made_up: false,
});

const odd = (over: Partial<OddHours> = {}): OddHours => ({
    ...of('checkout'),
    from_ns: NOON,
    to_ns: NOON + 2 * HOUR,
    direction: 'above',
    value: 340e6,
    usual: 120e6,
    spread: 0.083,
    runs: [],
    more_runs: 0,
    ...over,
});

const ahead = (over: Partial<SeriesAhead> = {}): SeriesAhead => ({
    ...of('checkout'),
    last: 450e6,
    days: [
        { day_ns: NOON, low: 440e6, expected: 460e6, high: 470e6 },
        { day_ns: NOON + DAY, low: 450e6, expected: 480e6, high: 510e6 },
    ],
    model: 'holt-winters',
    limit: { value: 475e6, slo: 'checkout-fast' },
    reach: { state: 'expected', day_ns: NOON + DAY },
    ...over,
});

describe('a value', () => {
    test('reads in the unit a person uses', () => {
        expect(seriesValue('p99_ns', 340e6)).toBe('340 ms');
        expect(seriesValue('p99_ns', 4.25e6)).toBe('4.3 ms');
        expect(seriesValue('p99_ns', 2_500e6)).toBe('2.5 s');
        expect(seriesValue('spans_per_s', 0.25)).toBe('0.25 a second');
        expect(seriesValue('spans_per_s', 1234)).toBe('1230 a second');
        expect(seriesValue('spans_per_s', 0)).toBe('0 a second');
        expect(seriesValue('error_share', 0.031)).toBe('3.1 %');
        expect(seriesValue('queue', 7)).toBe('7');
    });
});

describe('something odd', () => {
    test('says in plain words what the service did', () => {
        expect(oddTitle(odd())).toBe('checkout answered slower than usual');
        const traffic = of('shop', 'spans_per_s');
        expect(oddTitle(odd({ ...traffic, direction: 'below' }))).toBe(
            'shop got less traffic than usual',
        );
        expect(oddTitle(odd(traffic))).toBe('shop got more traffic than usual');
        // Dynatrace gives requests, and SigNoz and Grafana spans.
        const requests = of('shop', 'requests_per_s');
        expect(oddTitle(odd(requests))).toBe('shop got more traffic than usual');
        expect(oddTitle(odd(of('mail', 'queue')))).toBe('queue of mail was higher than usual');
        const lower = odd({ ...of('mail', 'queue'), direction: 'below' });
        expect(oddTitle(lower)).toBe('queue of mail was lower than usual');
    });

    test('has the numbers it was judged by', () => {
        expect(oddNumbers(odd())).toBe(
            '340 ms, where 120 ms was usual at this hour in the weeks before. A typical hour is about 8 % off.',
        );
    });
});

describe('the days ahead', () => {
    test('say when the limit is reached, and with what range', () => {
        expect(aheadTitle(ahead())).toMatch(
            /^checkout is expected to reach its limit of 475 ms around .*6/,
        );
        const past = ahead({ reach: { state: 'past', day_ns: null } });
        expect(aheadTitle(past)).toBe('checkout is past its limit of 475 ms');
        const possible = ahead({ reach: { state: 'possible', day_ns: NOON } });
        expect(aheadTitle(possible)).toMatch(/^checkout can reach its limit of 475 ms from .*5/);
        const no = ahead({ reach: { state: 'no', day_ns: null } });
        expect(aheadTitle(no)).toBe('checkout stays under its limit of 475 ms');
        expect(aheadTitle(ahead({ limit: null, reach: null }))).toBe('checkout');
        expect(aheadNumbers(ahead())).toBe('480 ms expected, from 450 ms to 510 ms');
    });

    test('ask a person to look only when the limit is reached or expected to be', () => {
        const states = ['past', 'expected', 'possible', 'no'] as const;
        const rows = states.map((state) => ahead({ reach: { state, day_ns: null } }));
        const shown = urgent([...rows, ahead({ limit: null, reach: null })]);
        expect(shown.map((row) => row.reach?.state)).toEqual(['past', 'expected']);
    });
});

describe('what was compared', () => {
    const answer = (over: Partial<OddBehaviour>): OddBehaviour => ({
        as_of_ns: NOON,
        compared: { series: 0, hours: 0, hours_not_judged: 0, silent: 0 },
        odd_total: 0,
        odd: [],
        ahead: [],
        too_little: [],
        ...over,
    });

    test('says that nothing was odd only when something was compared', () => {
        expect(comparedText(answer({}))).toBeNull();
        const calm = { series: 1, hours: 168, hours_not_judged: 0, silent: 0 };
        expect(comparedText(answer({ compared: calm }))).toBe(
            'Nothing odd in the last 7 days. Tumult compared 168 hours of 1 series.',
        );
        const gaps = { series: 4, hours: 600, hours_not_judged: 72, silent: 1 };
        expect(comparedText(answer({ compared: gaps, odd_total: 2 }))).toBe(
            'Tumult compared 600 hours of 4 series. 72 hours have too few weeks before them. 1 series sent nothing new for more than 3 hours.',
        );
    });

    test('says whether one of the series is made up', () => {
        const real = answer({ odd: [odd()], ahead: [ahead()] });
        expect(hasMadeUp(real)).toBe(false);
        expect(hasMadeUp({ ...real, ahead: [ahead(), ahead({ made_up: true })] })).toBe(true);
        expect(hasMadeUp({ ...real, odd: [odd({ made_up: true })] })).toBe(true);
    });

    test('names a model only for what was predicted', () => {
        const past = ahead({ reach: { state: 'past', day_ns: null } });
        expect(attentionModel(answer({ ahead: [ahead()], odd: [odd()] }))).toBe('holt-winters');
        expect(attentionModel(answer({ ahead: [past, ahead()] }))).toBeNull();
        expect(attentionModel(answer({ odd: [odd()], odd_total: 1 }))).toBeNull();
    });

    test('has one line for the Overview, and none when all is as usual', () => {
        const possible = ahead({ reach: { state: 'possible', day_ns: NOON } });
        expect(attentionText(answer({ ahead: [possible] }))).toBeNull();
        expect(attentionText(answer({ odd: [odd()], odd_total: 1 }))).toBe(
            'checkout answered slower than usual.',
        );
        const past = ahead({ reach: { state: 'past', day_ns: null } });
        expect(attentionText(answer({ ahead: [past], odd: [odd()], odd_total: 60 }))).toBe(
            'checkout is past its limit of 475 ms, and 60 more.',
        );
        const madeUp = answer({ odd: [odd({ made_up: true })], odd_total: 1 });
        expect(attentionText(madeUp)).toBe(
            'checkout answered slower than usual. These numbers are made up for this demo.',
        );
    });

    test('says how much is missing in days', () => {
        const row = { ...of('new'), hours: 100, hours_missing: 404 };
        expect(missingText(row)).toBe('new, slowest answers: 17 more days');
        const traffic = { ...of('new', 'spans_per_s'), hours: 503, hours_missing: 1 };
        expect(missingText(traffic)).toBe('new, traffic: 1 more day');
    });
});
