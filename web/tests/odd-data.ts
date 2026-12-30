// What `GET /api/odd-behaviour` and the causes of an incident answer, for the
// mocked browser tests.

import type { CausesRead, IncidentCauses, OddBehaviour } from '../src/lib/types';

const HOUR = 3_600 * 1e9;
const DAY = 24 * HOUR;

/** 2026-12-01, 12:00 UTC. */
const NOON = Date.UTC(2026, 11, 1, 12) * 1e6;

/** No connected tool sends hourly numbers. */
export const NOTHING_ODD: OddBehaviour = {
    as_of_ns: NOON,
    compared: { series: 0, hours: 0, hours_not_judged: 0, silent: 0 },
    odd_total: 0,
    odd: [],
    ahead: [],
    too_little: [],
};

const of = (service: string, series: string) => ({
    environment: 'staging',
    service,
    source: 'signoz-team',
    series,
    made_up: false,
});

/** A slow service with a run beside it, one on its way to its limit, and one
    with too little history. The name of a service is text of others. */
export const ODD: OddBehaviour = {
    as_of_ns: NOON,
    compared: { series: 4, hours: 660, hours_not_judged: 12, silent: 0 },
    odd_total: 1,
    odd: [
        {
            ...of('checkout<b>', 'p99_ns'),
            from_ns: NOON - 6 * HOUR,
            to_ns: NOON - 4 * HOUR,
            direction: 'above',
            value: 340e6,
            usual: 120e6,
            spread: 0.08,
            runs: [
                {
                    id: 'run-1',
                    name: 'Stop the cache',
                    target: 'cache',
                    started_ns: NOON - 5 * HOUR,
                    ended_ns: NOON - 5 * HOUR + 60e9,
                },
            ],
            more_runs: 2,
        },
    ],
    ahead: [
        {
            ...of('orders', 'p99_ns'),
            last: 450e6,
            days: [
                { day_ns: NOON, low: 440e6, expected: 460e6, high: 470e6 },
                { day_ns: NOON + DAY, low: 450e6, expected: 480e6, high: 510e6 },
            ],
            model: 'holt-winters',
            limit: { value: 475e6, slo: 'orders-fast' },
            reach: { state: 'expected', day_ns: NOON + DAY },
        },
        {
            ...of('mail', 'spans_per_s'),
            last: 12,
            days: [{ day_ns: NOON, low: 9, expected: 12, high: 15 }],
            model: 'holt-winters',
            limit: null,
            reach: null,
        },
    ],
    too_little: [{ ...of('new', 'p99_ns'), hours: 100, hours_missing: 404 }],
};

/** An incident with no confirmed cause. */
export const NO_CAUSES: IncidentCauses = {
    causes: [],
    services: [],
    tests: [],
    no_test: null,
    symptoms: [
        { symptom: 'connections-full', says: 'it has too many connections' },
        { symptom: 'disk', says: 'its disk is full or slow' },
    ],
};

/** One with two, a test that is missing and one that Tumult has not. */
export const CAUSES: IncidentCauses = {
    ...NO_CAUSES,
    causes: [
        {
            symptom: 'connections-full',
            says: 'it has too many connections',
            words: ['too many connections'],
            from_a_text: true,
            confirmed_by: 'olga',
            confirmed_at: '2026-12-01T12:00:00Z',
        },
        {
            symptom: 'disk',
            says: 'its disk is full or slow',
            words: [],
            from_a_text: false,
            confirmed_by: 'olga',
            confirmed_at: '2026-12-01T12:01:00Z',
        },
    ],
    services: ['orders-db'],
    tests: [
        {
            service: 'orders-db',
            symptom: 'connections-full',
            says: 'it has too many connections',
            state: 'missing',
            tests: [
                {
                    candidate: 'cand-0123456789abcdef',
                    environment: 'staging',
                    summary: {
                        does: 'Use up the connections of orders-db for 4 seconds',
                        passes: 'It must stay healthy.',
                        steps: ['Use up the connections of orders-db for 4 seconds.'],
                    },
                },
            ],
        },
        {
            service: 'orders-db',
            symptom: 'disk',
            says: 'its disk is full or slow',
            state: 'no_test',
            why_not:
                'Tumult fills a disk in the folder of a rehearsal only, never the one of a service.',
            what_to_do: 'Practise the runbook with a rehearsal experiment.',
        },
    ],
};

/** What the read of a post-mortem with that cause finds. */
export const READ: CausesRead = {
    text_sha256: 'abc',
    proposals: [
        {
            symptom: 'connections-full',
            says: 'it has too many connections',
            words: ['too many connections'],
            sentence: 'The <img src=x> database had too many connections.',
            under_a_cause: true,
            sentences: 1,
        },
    ],
};
