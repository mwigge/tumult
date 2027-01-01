import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { DoraExpectation, Span, StarNode } from '#lib/types.js';
import DoraEvidence from './DoraEvidence.svelte';
import SpanDrawer from './SpanDrawer.svelte';
import StarDrawer from './StarDrawer.svelte';

// Every drawer of Krönika is the Drawer component: a native <dialog> that
// its heading names. No other file draws a drawer of its own.

const SRC = fileURLToPath(new URL('../..', import.meta.url));

const html = (body: string) => body.replace(/<!--[^>]*-->/g, '');

/** The text of the element that names the dialog of `body`, or null. */
function nameOf(body: string): string | null {
    const dialog = body.match(/<dialog[^>]*\saria-labelledby="([^"]+)"/);
    if (!dialog) return null;
    const heading = body.match(new RegExp(`<[a-z0-9]+[^>]*\\sid="${dialog[1]}"[^>]*>([^<]*)<`));
    return heading ? heading[1].trim() : null;
}

const span: Span = {
    ts_ns: 1_700_000_000_000_000_000,
    trace_id: 't-1',
    span_id: 'action',
    parent_span_id: 'root',
    span_name: 'resilience.action',
    span_kind: 'Internal',
    duration_ns: 3_000_000_000,
    status_code: 'Ok',
    status_message: '',
    service_name: 'tumult',
    fault_type: null,
    fault_subtype: null,
    experiment_id: 'run-1',
    span_attrs: {},
    events: [],
};

const row: DoraExpectation = {
    id: 'dora.art24.1',
    article: '24',
    cite: 'Art. 24(1)',
    title: 'General requirements for testing',
    weight: 1,
    expected: 'operating',
    actual: 'designed',
    actual_text: 'designed',
    gap: 2,
    standing: 'gap',
    criticality: 4,
    priority: 1,
    short: [],
    oldest_evidence_ns: null,
    oldest_evidence_date: null,
    days_until_operating: null,
    evidence: { id: 'ev-1', source: 'run' },
    reason: null,
    scope_basis: 'regulation',
    window_days: null,
};

const node: StarNode = {
    id: 'sys:demo/message-queue',
    kind: 'system',
    label: 'message-queue',
    parent: null,
    env: 'demo',
    tier: null,
    org_kind: null,
    criticality_weight: 1,
    conformance: null,
    technology: null,
    last_seen_ns: null,
    posture: null,
    evidence: { runs: 0, failed: 0, manual: 0, last_run_ns: null, by_discipline: {} },
    gap: null,
    risks: {
        open: 0,
        suppressed: 0,
        worst: null,
        suppression_expires_ns: null,
        suppressed_by: null,
        suppression_reason: null,
        recommended: [],
    },
    slo: null,
    slo_count: 0,
    dora: null,
    maturity: null,
    conflict: false,
    flags: [],
    rollup: null,
    declared: false,
    declared_by: [],
    seen_by: [],
    liveness: null,
    details: [],
    children: 0,
    members: null,
};

const close = () => {};

describe('the Star Map drawer', () => {
    it('names the technology of an external peer', () => {
        const peer: StarNode = {
            ...node,
            id: 'ext:payments-db',
            kind: 'ext',
            label: 'payments-db',
            technology: 'postgresql',
        };
        const props = { node: peer, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<dt>technology<\/dt>\s*<dd[^>]*>postgresql<\/dd>/);
    });

    it('says how an SLO stands, and never that telemetry did not see it', () => {
        const slo: StarNode = {
            ...node,
            id: 'slo:orders-availability',
            kind: 'slo',
            label: 'Orders answer',
            declared: true,
            slo: {
                status: 'active',
                target: 0.995,
                window_days: 28,
                attainment: 0.9982,
                budget_left: 0.64,
            },
        };
        const props = { node: slo, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<dt>status<\/dt>\s*<dd[^>]*>.*active.*<\/dd>/s);
        expect(body).toMatch(/<dt>objective<\/dt>\s*<dd[^>]*>99\.50 % over 28 days<\/dd>/);
        expect(body).toMatch(/<dt>attainment<\/dt>\s*<dd[^>]*>99\.82 %<\/dd>/);
        expect(body).toMatch(/<dt>error budget<\/dt>\s*<dd[^>]*>64 % left<\/dd>/);
        expect(body).toContain('Its numbers come from the telemetry of its service.');
        expect(body).not.toContain('not seen in telemetry');
        expect(body).not.toContain('<dt>evidence</dt>');
        expect(body).toMatch(/href="\/slos\/orders-availability"/);
    });

    it('says an SLO with no event in its window has nothing to judge yet', () => {
        const slo: StarNode = {
            ...node,
            id: 'slo:orders-latency',
            kind: 'slo',
            label: 'Orders are fast',
            declared: true,
            slo: {
                status: 'draft',
                target: 0.99,
                window_days: 7,
                attainment: null,
                budget_left: null,
            },
        };
        const props = { node: slo, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<dt>attainment<\/dt>\s*<dd[^>]*>no event to judge yet<\/dd>/);
        expect(body).toMatch(/<dt>error budget<\/dt>\s*<dd[^>]*>no events<\/dd>/);
    });

    it('says a node only a file names was not seen in telemetry', () => {
        const declared = { ...node, declared: true };
        const props = { node: declared, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toContain('Known from a declaration only; not seen in telemetry.');
        expect(body).toContain('<dt>evidence</dt>');
    });

    it('says who declared a node, what each source says of it, and that they differ', () => {
        const declared: StarNode = {
            ...node,
            kind: 'service',
            declared: true,
            flags: ['sources_differ'],
            declared_by: [
                { source: 'file', owner: 'team-shop', tier: 'data', imported_at_ns: null },
                { source: 'catalog', owner: '<b>web</b>', tier: null, imported_at_ns: null },
            ],
        };
        const props = { node: declared, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<h3[^>]*>Declared by<\/h3>/);
        expect(body).toContain('file, imported before 3.1.4: owner team-shop, tier data');
        expect(body).toContain('owner &lt;b>web&lt;/b>');
        expect(body).toContain('Check: two sources name another owner or tier');
        const none = html(render(StarDrawer, { props: { ...props, node } }).body);
        expect(none).not.toContain('Declared by');
    });

    it('says which connected tool saw a service, and that it is no declaration', () => {
        const seen: StarNode = {
            ...node,
            kind: 'service',
            seen_by: [
                {
                    source: 'signoz-<b>',
                    first_seen_ns: 1,
                    last_seen_ns: 2,
                    confirmed_ns: 2,
                    calls_per_s: 1.5,
                    error_share: 0.25,
                    p99_ns: null,
                },
            ],
        };
        const props = { node: seen, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<h3[^>]*>Seen by<\/h3>/);
        expect(body).toContain('signoz-&lt;b>, last seen');
        expect(body).toContain('1.5 calls/s, 25.00 % errors');
        expect(body).not.toContain('Declared by');
        const none = html(render(StarDrawer, { props: { ...props, node } }).body);
        expect(none).not.toContain('Seen by');
    });

    it('has no technology line for a node that has none', () => {
        const props = { node, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).not.toContain('<dt>technology</dt>');
    });

    it('counts the critical or important functions that reach an external peer', () => {
        const functions = Array.from({ length: 10 }, (_, i) => `ent:cif-${i}`);
        const peer: StarNode = {
            ...node,
            id: 'ext:payments-db',
            kind: 'ext',
            label: 'payments-db',
            dora: { critical_functions: 12, functions },
        };
        const props = { node: peer, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<dt>critical functions<\/dt>\s*<dd[^>]*>12<\/dd>/);
        expect(body).toContain('ent:cif-0, ent:cif-1');
        expect(body).toContain('and 2 more');
        expect(body).toContain('not a count of providers');
    });

    it('has no critical functions line for a node that none reach', () => {
        const props = { node, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).not.toContain('<dt>critical functions</dt>');
    });

    it('lists the nodes that may be the same as its node, and says a person decides', () => {
        const service: StarNode = {
            ...node,
            id: 'svc:checkout',
            kind: 'service',
            label: 'checkout',
        };
        const same = [
            {
                other: 'svc:checkout-svc',
                reasons: ['both report the Kubernetes deployment shop/checkout', 'same name'],
            },
        ];
        const props = { node: service, same, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toContain('<h3>Possibly the same</h3>');
        expect(body).toContain('svc:checkout-svc');
        expect(body).toContain('both report the Kubernetes deployment shop/checkout; same name');
        expect(body).toContain('A person decides; nothing is merged.');
    });

    it('has no possibly the same list for a node in no pair', () => {
        for (const same of [undefined, []]) {
            const props = { node, same, range: '7d', onclose: close, onfocus: close };
            const body = html(render(StarDrawer, { props }).body);
            expect(body).not.toContain('Possibly the same');
        }
    });
});

describe('every drawer', () => {
    it('is a dialog that the name of its span names', () => {
        const body = html(render(SpanDrawer, { props: { span, logs: [], onclose: close } }).body);
        expect(nameOf(body)).toBe('resilience.action');
    });

    it('is a dialog that the title of its requirement names', () => {
        const body = html(render(DoraEvidence, { props: { row, lei: '', onclose: close } }).body);
        expect(nameOf(body)).toBe('General requirements for testing');
    });

    it('is a dialog that the label of its node names', () => {
        const props = { node, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(nameOf(body)).toBe('message-queue');
    });
});

describe('the drawer of a node', () => {
    it('says how recently entity events reported a workload', () => {
        const workload: StarNode = { ...node, kind: 'workload', liveness: 'expired' };
        const props = { node: workload, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toContain('<dt>liveness</dt>');
        expect(body).toContain('expired: no entity event in three report intervals');
        const plain = html(render(StarDrawer, { props: { ...props, node } }).body);
        expect(plain).not.toContain('liveness');
    });

    it('names a host and says how recently entity events reported it', () => {
        const host: StarNode = {
            ...node,
            id: 'host:9f2c',
            kind: 'host',
            label: 'node-a',
            liveness: 'gone',
        };
        const props = { node: host, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<dt>kind<\/dt> <dd[^>]*>host<\/dd>/);
        expect(body).toContain('gone: entity events reported it deleted');
    });

    it('lists what telemetry says a host is, and nothing when it says nothing', () => {
        const host: StarNode = {
            ...node,
            id: 'host:9f2c',
            kind: 'host',
            label: 'node-a',
            details: [
                { key: 'host_id', source: 'entity_events', values: ['9f2c'], more: false },
                { key: 'ip', source: 'entity_events', values: ['10.0.0.4', 'fd00::4'], more: true },
                { key: 'os', source: 'entity_events', values: ['Ubuntu 24.04'], more: false },
            ],
        };
        const props = { node: host, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<h3[^>]*>Told by entity events<\/h3>/);
        expect(body).toMatch(/<dt>host id<\/dt> <dd[^>]*>9f2c<\/dd>/);
        expect(body).toMatch(/<dt>IP address<\/dt> <dd[^>]*>10\.0\.0\.4, fd00::4, and more<\/dd>/);
        expect(body).toMatch(/<dt>operating system<\/dt> <dd[^>]*>Ubuntu 24\.04<\/dd>/);
        const plain = html(render(StarDrawer, { props: { ...props, node } }).body);
        expect(plain).not.toContain('IP address');
    });

    it('says where a database was reached and what names it', () => {
        const peer: StarNode = {
            ...node,
            id: 'ext:orders',
            kind: 'ext',
            label: 'orders',
            technology: 'postgresql',
            details: [
                {
                    key: 'endpoint',
                    source: 'caller_spans',
                    values: ['db.internal:6543'],
                    more: false,
                },
                { key: 'database', source: 'caller_spans', values: ['orders'], more: false },
                {
                    key: 'db_instance',
                    source: 'caller_spans',
                    values: ['<b>pg-1</b>'],
                    more: false,
                },
            ],
        };
        const props = { node: peer, range: '7d', onclose: close, onfocus: close };
        const body = html(render(StarDrawer, { props }).body);
        expect(body).toMatch(/<h3[^>]*>Seen by its callers<\/h3>/);
        expect(body).toMatch(/<dt>address<\/dt> <dd[^>]*>db\.internal:6543<\/dd>/);
        expect(body).toMatch(/<dt>database<\/dt> <dd[^>]*>orders<\/dd>/);
        expect(body).toContain('&lt;b>pg-1&lt;/b>');
    });

    it('still opens for a node of a daemon that sends no details', () => {
        const old = { ...node } as Partial<StarNode>;
        delete old.details;
        const props = { node: old as StarNode, range: '7d', onclose: close, onfocus: close };
        expect(html(render(StarDrawer, { props }).body)).toContain('<dt>kind</dt>');
    });
});

/** The Svelte and CSS files under src/, with paths from src/. */
function sources(dir: string): string[] {
    return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
        const path = join(dir, entry.name);
        if (entry.isDirectory()) return sources(path);
        return /\.(svelte|css)$/.test(entry.name) ? [relative(SRC, path)] : [];
    });
}

describe('a drawer of its own', () => {
    it('is in no file but Drawer.svelte: nothing else is fixed to the window or is a dialog', () => {
        const own = sources(SRC).filter((file) => {
            if (file === 'lib/components/Drawer.svelte') return false;
            const text = readFileSync(join(SRC, file), 'utf8');
            return /position:\s*fixed|<dialog\b|role="dialog"/.test(text);
        });
        expect(own, 'use Drawer.svelte for a drawer').toEqual([]);
    });
});
