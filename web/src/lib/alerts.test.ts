import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import {
    alertLasted,
    alertState,
    alertmanagerConfig,
    connectorLines,
    connectorText,
    detectedText,
    firstAlert,
    receiverText,
    sourceLabel,
} from './alerts';
import type { Alert, Connector, ConnectorFeed } from './types';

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
    first_seen_ns: 101 * S,
    last_seen_ns: 101 * S,
    notices: 1,
    connector: null,
    confirmed_ns: null,
    run: null,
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

test('an alert is open until it has an end, and then says how long it was open', () => {
    expect(alertState(alert())).toBe('open');
    expect(alertLasted(alert())).toBeNull();
    const ended = alert({ resolved_at_ns: 190 * S });
    expect(alertState(ended)).toBe('past');
    expect(alertLasted(ended)).toBe('1m 30s');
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
