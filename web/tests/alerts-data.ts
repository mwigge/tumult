// The answers of `GET /api/alerts` for the mocked tests and the style
// snapshots: an open alert, one that a run caused, and texts that try to be
// more than text.
import type { Alert, AlertList, AlertReceiver } from '../src/lib/types';
import { NOW_NS } from './chart-theme-data';

const MINUTE_NS = 60_000_000_000;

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
    first_seen_ns: NOW_NS - 11 * MINUTE_NS,
    last_seen_ns: NOW_NS - 2 * MINUTE_NS,
    notices: 3,
    run: null,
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
    run: { id: run, name: 'pg-failover', detected_after_ns: seconds * 1_000_000_000 },
    ...over,
});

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
