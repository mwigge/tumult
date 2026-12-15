// The answers of the SLO pages for the browser tests and the style
// snapshot: two SLOs of the orders service, the detail of the active one,
// the runs that named it, and what the telemetry proposes. The times stand
// at NOW_MS.
import type { ProposedSli, SloDetail, SloSpec, SloSummary, SloTestRun } from '../src/lib/types';
import { HOUR_NS, NOW_NS } from './chart-theme-data';

const DAY_NS = 24 * HOUR_NS;

/** The file of the availability SLO. */
export const ordersSpec: SloSpec = {
    id: 'orders-availability',
    name: 'Orders answer',
    service: 'demo-app',
    environment: 'demo',
    function: 'cif-0042',
    sli: {
        kind: 'availability',
        source: 'spans',
        operations: ['GET /orders'],
        good: { http_status_below: 500 },
    },
    objective: { target: 0.995, window_days: 28 },
    criticality: 'major',
    alerting: [
        { name: 'page', long: '1h', short: '5m', burn_rate: 14.4 },
        { name: 'ticket', long: '3d', short: '6h', burn_rate: 1 },
    ],
};

const window = { from_day: '2026-10-17', to_day: '2026-11-13' };

/** The active SLO: met, with most of its budget left. */
export const orders: SloSummary = {
    id: 'orders-availability',
    name: 'Orders answer',
    service: 'demo-app',
    environment: 'demo',
    function: 'cif-0042',
    journey: null,
    kind: 'availability',
    target: 0.995,
    window_days: 28,
    criticality: 'major',
    status: 'active',
    version: 2,
    saved_by: 'bo',
    saved_at_ns: NOW_NS - 3 * DAY_NS,
    evaluation: {
        ...window,
        covered_days: 28,
        good: 99_820,
        valid: 100_000,
        attainment: 0.9982,
        budget_left: 0.64,
        met: true,
        burn_rate: 0.36,
        burn_rate_last_day: 1.2,
    },
    test_advice: {
        band: 'room',
        reason: '64 % of the error budget is left and the burn rate is 0.36: chaos and load tests on this SLI are affordable.',
        budget_left: 0.64,
        burn_rate: 0.36,
    },
};

/** A draft with no event in its window yet. */
export const latency: SloSummary = {
    ...orders,
    id: 'orders-latency',
    name: 'Orders are fast',
    function: null,
    kind: 'latency',
    target: 0.99,
    status: 'draft',
    version: 1,
    saved_by: 'ada',
    evaluation: {
        ...window,
        covered_days: 0,
        good: 0,
        valid: 0,
        attainment: null,
        budget_left: null,
        met: null,
        burn_rate: null,
        burn_rate_last_day: null,
    },
    test_advice: {
        band: null,
        reason: 'The window holds no event yet, so its error budget cannot be read.',
        budget_left: null,
        burn_rate: null,
    },
};

export const sloList = { slos: [orders, latency] };

/** The two runs that named the active SLO, newest first. */
export const ordersTests: { runs: SloTestRun[] } = {
    runs: [
        {
            run_id: 'run-orders-2',
            experiment: 'Orders go down',
            started_at_ns: NOW_NS - 2 * HOUR_NS,
            status: 'deviated',
            verdict: 'fail',
            band_at_start: 'room',
            budget_burned: 0.0425,
            bad_events: 17,
        },
        {
            run_id: 'run-orders-1',
            experiment: 'Orders survive a restart',
            started_at_ns: NOW_NS - 6 * DAY_NS,
            status: 'completed',
            verdict: 'pass',
            band_at_start: 'care',
            budget_burned: 0.0031,
            bad_events: 2,
        },
    ],
};

/** The page of the active SLO. */
export const ordersDetail: SloDetail = {
    slo: orders,
    spec: ordersSpec,
    yaml: [
        'id: orders-availability',
        'name: Orders answer',
        'service: demo-app',
        'environment: demo',
        'function: cif-0042',
        'sli:',
        '  kind: availability',
        '  source: spans',
        '  operations:',
        '  - GET /orders',
        '  good:',
        '    http_status_below: 500',
        'objective:',
        '  target: 0.995',
        '  window_days: 28',
        'criticality: major',
        '',
    ].join('\n'),
    days: [
        { day: '2026-11-11', good: 3_560, valid: 3_570 },
        { day: '2026-11-12', good: 3_571, valid: 3_571 },
        { day: '2026-11-13', good: 3_540, valid: 3_561 },
    ],
    alerts: [
        {
            name: 'page',
            long: '1h',
            short: '5m',
            burn_rate: 14.4,
            firing: null,
            long_burn_rate: null,
        },
        // The last three days: 31 bad of 10702 at 0.005 allowed.
        {
            name: 'ticket',
            long: '3d',
            short: '6h',
            burn_rate: 1,
            firing: false,
            long_burn_rate: 0.58,
        },
    ],
    versions: [
        { version: 2, status: 'active', saved_by: 'bo', saved_at_ns: NOW_NS - 3 * DAY_NS },
        { version: 1, status: 'draft', saved_by: 'ada', saved_at_ns: NOW_NS - 4 * DAY_NS },
    ],
    unmatched_operations: null,
};

/** The page of the draft, before an approver activates it. */
export const latencyDetail: SloDetail = {
    ...ordersDetail,
    slo: latency,
    spec: {
        ...ordersSpec,
        id: 'orders-latency',
        name: 'Orders are fast',
        sli: { ...ordersSpec.sli, kind: 'latency', good: { threshold_ms: 300 } },
    },
    days: [],
    versions: [{ version: 1, status: 'draft', saved_by: 'ada', saved_at_ns: NOW_NS - DAY_NS }],
};

/** What the telemetry of the demo app proposes. */
export const proposals: { range: string; slis: ProposedSli[] } = {
    range: '7d',
    slis: [
        {
            service: 'demo-app',
            environment: 'demo',
            operation: 'GET /orders',
            kind: 'availability',
            threshold_ms: null,
            query: {
                good: 'entry spans that did not fail and answered below 500',
                valid: 'entry spans of GET /orders',
            },
            good_events: 25_100,
            valid_events: 25_130,
            days: 7,
            target: 0.995,
            notes: [],
            slo: {
                id: 'demo-app-demo-get-orders-availability',
                name: 'demo-app GET /orders availability',
                service: 'demo-app',
                environment: 'demo',
                sli: {
                    kind: 'availability',
                    source: 'spans',
                    operations: ['GET /orders'],
                    good: { http_status_below: 500 },
                },
                objective: { target: 0.995, window_days: 28 },
                criticality: 'major',
            },
        },
        {
            service: 'demo-app',
            environment: 'demo',
            operation: 'GET /orders',
            kind: 'latency',
            threshold_ms: 300,
            query: {
                good: 'entry spans that took at most 300 ms',
                valid: 'entry spans of GET /orders',
            },
            good_events: 24_000,
            valid_events: 25_130,
            days: 3,
            target: 0.95,
            notes: ['few_days'],
            slo: {
                id: 'demo-app-demo-get-orders-latency',
                name: 'demo-app GET /orders latency',
                service: 'demo-app',
                environment: 'demo',
                sli: {
                    kind: 'latency',
                    source: 'spans',
                    operations: ['GET /orders'],
                    good: { threshold_ms: 300 },
                },
                objective: { target: 0.95, window_days: 28 },
                criticality: 'major',
            },
        },
    ],
};
