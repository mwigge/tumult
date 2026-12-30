import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import {
    alertOpenText,
    alertmanagerConfig,
    alertsHref,
    cameText,
    connectorLines,
    connectorText,
    detectedText,
    firstAlert,
    notReadText,
    openText,
    receiverText,
    sourceLabel,
    suggestionHref,
} from './alerts';
import type { Alert, AlertSuggestion, Connector, ConnectorFeed } from './types';

const S = 1_000_000_000;
const NOW_MS = 1_795_000_000_000;

const alert = (over: Partial<Alert> = {}): Alert => ({
    id: 'alert-1',
    source: 'alertmanager',
    environment: 'staging',
    fingerprint: 'c5c1bd8d2f1f2a11',
    name: 'CheckoutSlow',
    service: 'checkout',
    severity: 'critical',
    summary: null,
    started_at_ns: 100 * S,
    resolved_at_ns: null,
    state: 'open',
    first_seen_ns: 101 * S,
    last_seen_ns: 101 * S,
    notices: 1,
    connector: null,
    confirmed_ns: null,
    run: null,
    test: null,
    sent: null,
    ...over,
});

const inRun = (id: string, seconds: number) =>
    alert({ id, run: { id: 'exp-1', name: 'a run', detected_after_ns: seconds * S } });

describe('the receiver', () => {
    beforeEach(() => void vi.useFakeTimers({ now: NOW_MS }));
    afterEach(() => void vi.useRealTimers());

    const last_notice_ns = (NOW_MS - 120_000) * 1_000_000;

    test('says what its state means and when the last alert came', () => {
        const text = (state: 'off' | 'unknown' | 'degraded' | 'up', last: number | null) =>
            receiverText({ state, last_notice_ns: last });
        expect(text('up', last_notice_ns)).toBe('The last alert came 2m ago.');
        expect(text('off', null)).toBe('No token for alerts yet, so no tool can send any.');
        expect(text('off', last_notice_ns)).toContain('The last alert came 2m ago.');
        expect(text('unknown', null)).toContain('no alert came yet');
        expect(text('degraded', last_notice_ns)).toContain('could not be stored');
    });
});

describe('how long an alert was open', () => {
    beforeEach(() => void vi.useFakeTimers({ now: NOW_MS }));
    afterEach(() => void vi.useRealTimers());

    const unread = alert({
        state: 'unknown',
        source: 'dynatrace',
        connector: 'dyna',
        confirmed_ns: (NOW_MS - 180_000) * 1_000_000,
    });

    test('is said while it is open, when it ended, and when nobody can tell', () => {
        expect(alertOpenText(alert())).toBe('still open');
        const ended = alert({ state: 'past', resolved_at_ns: 190 * S });
        expect(alertOpenText(ended)).toBe('lasted 1m 30s');
        expect(alertOpenText(unread)).toBe('open when last read, 3m ago');
    });

    test('has a reason only when no connector reads the alert any more', () => {
        expect(notReadText(alert())).toBeNull();
        const said = notReadText(unread);
        expect(said?.why).toContain(
            'The connector dyna does not read the alerts of staging any more',
        );
        expect(said?.toDo).toContain('Look for it in Dynatrace.');
    });
});

test('the alert that fired first after the fault gives the time to detect', () => {
    expect(firstAlert([])).toBeNull();
    const first = firstAlert([inRun('b', 60), inRun('a', 42), inRun('c', 90)]);
    expect(first?.id).toBe('a');
    expect(detectedText(42 * S)).toBe('fired 42.0s after the fault');
});

test('the lines for Alertmanager name the address of this Tumult', () => {
    const lines = alertmanagerConfig('https://tumult.example.com');
    expect(lines).toContain('url: https://tumult.example.com/api/alerts/alertmanager\n');
    expect(lines).toContain('type: Bearer\n');
    expect(lines).not.toContain('\t');
});

test('a source has the name of its tool', () => {
    expect(sourceLabel('grafana')).toBe('Grafana');
    expect(sourceLabel('alertmanager')).toBe('Alertmanager');
    expect(sourceLabel('signoz')).toBe('SigNoz');
    expect(sourceLabel('dynatrace')).toBe('Dynatrace');
});

describe('a connector', () => {
    beforeEach(() => void vi.useFakeTimers({ now: NOW_MS }));
    afterEach(() => void vi.useRealTimers());

    const ago = (seconds: number) => (NOW_MS - seconds * 1000) * 1_000_000;
    const feed = (name: string, over: Partial<ConnectorFeed> = {}): ConnectorFeed => ({
        feed: name,
        state: 'up',
        read_to_ns: ago(120),
        last_good_ns: ago(120),
        last_try_ns: ago(120),
        next_try_ns: ago(-180),
        facts: 2,
        note: null,
        problem: null,
        ...over,
    });
    const connector = (feeds: ConnectorFeed[]): Connector => ({
        name: 'signoz-demo',
        kind: 'SigNoz',
        environment: 'demo',
        state: 'up',
        feeds,
    });

    test('says what it does and when it last worked', () => {
        const older = feed('runs', { last_good_ns: ago(7200) });
        expect(connectorText(connector([feed('services'), older]))).toBe(
            'SigNoz, demo: services, runs sent back; last good read 2m ago.',
        );
        const never = feed('alerts', { state: 'unknown', last_good_ns: null });
        expect(connectorText(connector([never]))).toContain('alerts; nothing read yet.');
    });

    test('has a line for each feed that fails or has a note, and none for the others', () => {
        const failed = { state: 'degraded', last_good_ns: ago(3600) } as const;
        const lines = connectorLines(
            connector([
                feed('services'),
                feed('calls', { ...failed, problem: 'the server could not be reached' }),
                feed('alerts', { ...failed, last_good_ns: null }),
                feed('metrics', { note: 'Tumult knows no service yet' }),
            ]),
        );
        expect(lines).toEqual([
            'calls: the server could not be reached. It last worked 1h ago.',
            'alerts: the last try failed. An Operator reads why.',
            'metrics: Tumult knows no service yet.',
        ]);
    });
});

describe('a suggestion from alerts', () => {
    const came = (over: Partial<AlertSuggestion['alerts']> = {}): AlertSuggestion['alerts'] => ({
        alerts: 3,
        open: 0,
        incidents: 0,
        open_incidents: 0,
        incidents_named: [],
        first_started_at_ns: (NOW_MS - 600_000) * 1_000_000,
        last_started_at_ns: (NOW_MS - 120_000) * 1_000_000,
        names: ['PaymentsDown'],
        more_names: 0,
        ...over,
    });

    beforeEach(() => void vi.useFakeTimers({ now: NOW_MS }));
    afterEach(() => void vi.useRealTimers());

    test('says how many alerts came, when, and by which names', () => {
        expect(cameText(came(), 'staging')).toBe('3 alerts in staging, the last 2m ago');
        expect(cameText(came({ alerts: 1 }), 'demo')).toBe('1 alert in demo, 2m ago');
        const both = came({ alerts: 1, incidents: 2 });
        expect(cameText(both, 'demo')).toBe('1 alert and 2 incidents in demo, the last 2m ago');
        const incident = came({ alerts: 0, incidents: 1 });
        expect(cameText(incident, 'demo')).toBe('1 incident in demo, 2m ago');
        expect(openText(came({ open: 2, open_incidents: 1 }))).toBe(
            '2 open alerts and 1 open incident',
        );
        expect(openText(came({ open: 0, open_incidents: 0 }))).toBe('');
    });

    test('is linked from its alerts and back, whatever the names hold', () => {
        expect(suggestionHref('sug-1')).toBe('/resilience#sug-1');
        const href = new URL(alertsHref('a&b=c', 'the lab'), 'http://x');
        expect(Object.fromEntries(href.searchParams)).toEqual({
            range: '30d',
            service: 'a&b=c',
            environment: 'the lab',
        });
    });
});
