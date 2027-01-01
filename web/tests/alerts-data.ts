// The answers of `GET /api/alerts` for the mocked tests and the style
// snapshots: an open alert, one that a run caused, and texts that try to be
// more than text.
import type {
    Alert,
    AlertList,
    AlertReceiver,
    AlertSuggestion,
    AlertSuggestions,
    ConnectorList,
    TestSummary,
} from '../src/lib/types';
import { NOW_NS } from './chart-theme-data';

const MINUTE_NS = 60_000_000_000;

/** The words of a suggested test, as the daemon gives them. */
export const FREEZE: TestSummary = {
    does: 'Freeze checkout for 4 seconds',
    passes: 'It must be back within 10 seconds.',
    steps: [
        'Check that checkout is healthy. If it is not, the test ends here and changes nothing.',
        'Freeze checkout for 4 seconds.',
        'Look at checkout all the time. The test stops when it is not back within 10 seconds of the start of step 2.',
        'When the test stops early, Tumult undoes the change too.',
    ],
};

export const EVIL = '<img src=x onerror="window.owned = true">';

export const RECEIVES: AlertReceiver = { state: 'up', last_notice_ns: NOW_NS - 2 * MINUTE_NS };

export const OPEN: Alert = {
    id: 'alert-open',
    source: 'alertmanager',
    environment: 'staging',
    fingerprint: 'c5c1bd8d2f1f2a11',
    name: 'CheckoutSlow',
    service: 'checkout',
    severity: 'critical',
    summary: 'Checkout answers slowly',
    started_at_ns: NOW_NS - 12 * MINUTE_NS,
    resolved_at_ns: null,
    state: 'open',
    first_seen_ns: NOW_NS - 11 * MINUTE_NS,
    last_seen_ns: NOW_NS - 2 * MINUTE_NS,
    notices: 3,
    connector: null,
    confirmed_ns: null,
    run: null,
    test: {
        can_make: true,
        suggestion: 'sug-1',
        candidate: 'cand-1',
        summary: FREEZE,
    },
    sent: {
        labels: { alertname: 'CheckoutSlow', service: 'checkout', severity: 'critical' },
        description: 'The 95th percentile is over 2 s for 5 minutes.',
        runbook_url: 'https://runbooks.example.com/checkout-slow',
        source_url: 'http://prometheus.example.com:9090/graph?g0.expr=up',
    },
};

/** An alert that saw the fault of the run `run`, `seconds` after it. */
export const noticed = (run: string, seconds: number, over: Partial<Alert> = {}): Alert => ({
    ...OPEN,
    id: `alert-${seconds}`,
    name: 'PaymentsDown',
    service: 'payments-api',
    source: 'grafana',
    severity: 'warning',
    started_at_ns: NOW_NS - 90 * MINUTE_NS,
    resolved_at_ns: NOW_NS - 85 * MINUTE_NS,
    state: 'past',
    run: { id: run, name: 'pg-failover', detected_after_ns: seconds * 1_000_000_000 },
    test: null,
    ...over,
});

/** An alert that was open when its connector was taken out of the file. */
export const NOT_READ: Alert = {
    ...OPEN,
    id: 'alert-not-read',
    name: 'CartSlow',
    source: 'dynatrace',
    state: 'unknown',
    notices: 0,
    connector: 'dynatrace-stand-in',
    confirmed_ns: NOW_NS - 180 * MINUTE_NS,
    test: {
        can_make: false,
        why_not: 'Tumult cannot tell if this alert ended.',
        what_to_do: 'Look for it in its tool.',
    },
};

export const alertList = (alerts: Alert[], over: Partial<AlertList> = {}): AlertList => ({
    count: alerts.length,
    alerts,
    truncated: false,
    view: 'full',
    receiver: RECEIVES,
    ...over,
});

/** The answer of a Tumult that no tool sends alerts to. */
export const NO_ALERTS: AlertList = alertList([], {
    receiver: { state: 'off', last_notice_ns: null },
});

/** A Tumult with no connectors file. */
export const NO_CONNECTORS: ConnectorList = { file: 'none', view: 'full', connectors: [] };

/** A SigNoz that Tumult reads: the services come in, and the calls fail. */
export const SIGNOZ: ConnectorList = {
    file: 'taken',
    view: 'full',
    connectors: [
        {
            name: 'signoz-demo',
            kind: 'SigNoz',
            environment: 'demo',
            state: 'degraded',
            feeds: [
                {
                    feed: 'services',
                    state: 'up',
                    read_to_ns: NOW_NS - 2 * MINUTE_NS,
                    last_good_ns: NOW_NS - 2 * MINUTE_NS,
                    last_try_ns: NOW_NS - 2 * MINUTE_NS,
                    next_try_ns: NOW_NS + 3 * MINUTE_NS,
                    facts: 2,
                    note: null,
                    problem: null,
                },
                {
                    feed: 'calls',
                    state: 'degraded',
                    read_to_ns: NOW_NS - 60 * MINUTE_NS,
                    last_good_ns: NOW_NS - 60 * MINUTE_NS,
                    last_try_ns: NOW_NS - 2 * MINUTE_NS,
                    next_try_ns: NOW_NS + 13 * MINUTE_NS,
                    facts: 2,
                    note: null,
                    problem: `the server could not be reached ${EVIL}`,
                },
            ],
        },
    ],
};

/** The suggestion that the alert [`OPEN`] leads to. */
export const SUGGESTION: AlertSuggestion = {
    id: 'sug-1',
    service: 'checkout',
    environment: 'staging',
    symptom: 'hangs',
    says: 'it does not answer, or is not healthy',
    alerts: {
        alerts: 3,
        open: 1,
        incidents: 0,
        open_incidents: 0,
        incidents_named: [],
        first_started_at_ns: NOW_NS - 300 * MINUTE_NS,
        last_started_at_ns: NOW_NS - 12 * MINUTE_NS,
        names: ['CheckoutNotReady', 'CheckoutTimeout'],
        more_names: 0,
    },
    came_back: false,
    put_away: null,
    test: {
        candidate: 'cand-1',
        function: 'tumult-containers::pause-container',
        summary: FREEZE,
        blast_radius: 'One container, checkout, in staging.',
        on_a_service: null,
        reads: [],
    },
};

/** One that a person put away. */
export const PUT_AWAY: AlertSuggestion = {
    ...SUGGESTION,
    id: 'sug-2',
    symptom: 'down',
    says: 'it went down, or restarts again and again',
    put_away: { reason: 'planned work', actor: 'olga', at_ns: NOW_NS - 60 * MINUTE_NS },
    test: undefined,
};

export const suggestionList = (
    suggestions: AlertSuggestion[],
    over: Partial<AlertSuggestions> = {},
): AlertSuggestions => ({
    suggestions,
    total: suggestions.length,
    put_away: [],
    without_a_test: 0,
    ...over,
});
