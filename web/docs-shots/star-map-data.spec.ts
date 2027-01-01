// The pictures of docs/guides/star-map-data.md and docs/guides/star-map.md:
// the Star Map on a mocked map whose edges come from each kind of source,
// light theme, 1440 px wide. The pictures of an external peer and of a
// pair that is possibly the same add a peer and a second checkout service
// to that map. The pictures of the landing page add a critical function
// with no telemetry, and deployments that entity events report live,
// expired or gone. Run with `npm run shots:star-map` in web/.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { installChartHooks, showTip } from '../tests/charts';
import { NOW_MS } from '../tests/style-snapshot-pages';

const OUT =
    process.env.SHOTS_OUT ??
    fileURLToPath(new URL('../../docs/images/3.0/screenshots/', import.meta.url));
/** Pictures that changed since. The pages of old releases keep the old ones. */
const OUT_3_2 =
    process.env.SHOTS_OUT ??
    fileURLToPath(new URL('../../docs/images/3.2.0/screenshots/', import.meta.url));
const NOW_NS = NOW_MS * 1_000_000;
const MINUTE_NS = 60_000_000_000;
const DAY_NS = 1440 * MINUTE_NS;

test.use({ viewport: { width: 1440, height: 1000 }, deviceScaleFactor: 2 });

const noRisks = {
    open: 0,
    suppressed: 0,
    worst: null as string | null,
    suppression_expires_ns: null,
    suppressed_by: null,
    suppression_reason: null,
    recommended: [] as string[],
};

const noEvidence = {
    runs: 0,
    failed: 0,
    manual: 0,
    last_run_ns: null as number | null,
    by_discipline: {} as Record<string, string>,
};

function node(id: string, kind: string, label: string, parent: string | null, over = {}) {
    return {
        id,
        kind,
        label,
        parent,
        env: ['org', 'entity', 'def'].includes(kind) ? null : 'prod',
        tier: null as string | null,
        org_kind: kind === 'org' ? 'team' : null,
        criticality_weight: 1,
        conformance: null,
        technology: null as string | null,
        last_seen_ns: null,
        posture: null,
        evidence: noEvidence,
        gap: null as string | null,
        risks: noRisks,
        slo: null,
        slo_count: 0,
        dora: null as { critical_functions: number; functions: string[] } | null,
        maturity: null,
        conflict: false,
        flags: [],
        rollup: null,
        declared: false,
        declared_by: [],
        seen_by: [],
        liveness: null as string | null,
        details: [] as { key: string; source: string; values: string[]; more: boolean }[],
        children: 0,
        members: null,
        ...over,
    };
}

const edge = (from: string, rel: string, to: string, source: string, over = {}) => ({
    id: `${from}|${rel}|${to}`,
    from,
    to,
    rel,
    source,
    ...over,
});

const QUEUE = 'sys:prod/message-queue';
const CACHE = 'sys:prod/session-cache';
const QUEUE_SVC = 'svc:message-queue';
const CHECKOUT_SVC = 'svc:checkout';
const CACHE_WL = 'wl:shop/deployment/session-cache';
const RESTART = 'def:name/message-queue broker restart';
const LOSS = 'def:name/message-queue dependency loss';
const seen = { last_seen_ns: NOW_NS - 2 * MINUTE_NS };

const nodes = [
    node('org:', 'org', '(company)', null, { org_kind: 'company' }),
    node('org:platform', 'org', 'platform', 'org:', { org_kind: 'domain' }),
    node('org:platform/data-team', 'org', 'data-team', 'org:platform'),
    node('org:platform/shop-team', 'org', 'shop-team', 'org:platform'),
    node('ent:cif-0002', 'entity', 'cif-0002', 'org:platform/data-team', { tier: 'critical' }),
    node('ent:cif-0003', 'entity', 'cif-0003', 'org:platform/shop-team'),
    node('ent:cif-0005', 'entity', 'cif-0005', 'org:platform/shop-team', { declared: true }),
    node(QUEUE, 'system', 'message-queue', 'ent:cif-0002', {
        ...seen,
        tier: 'critical',
        posture: { score: 73.8, band: 'good' },
        evidence: {
            runs: 3,
            failed: 1,
            manual: 1,
            last_run_ns: NOW_NS - 40 * MINUTE_NS,
            by_discipline: { chaos: 'covered', dr: 'covered', load: 'missing' },
        },
        risks: { ...noRisks, open: 1, worst: 'high', recommended: ['load'] },
    }),
    node('cmp:prod/message-queue/broker', 'component', 'broker', QUEUE, seen),
    node(QUEUE_SVC, 'service', 'message-queue', 'cmp:prod/message-queue/broker', seen),
    node('wl:shop/statefulset/message-queue', 'workload', 'message-queue', QUEUE_SVC),
    node('sys:prod/checkout', 'system', 'checkout', 'ent:cif-0003', {
        ...seen,
        gap: 'missing',
        evidence: { ...noEvidence, by_discipline: { chaos: 'missing' } },
    }),
    node(CHECKOUT_SVC, 'service', 'checkout', 'sys:prod/checkout', seen),
    node(CACHE, 'system', 'session-cache', 'ent:cif-0005', {
        declared: true,
        gap: 'missing',
        evidence: { ...noEvidence, by_discipline: { chaos: 'missing', dr: 'missing' } },
    }),
    node(CACHE_WL, 'workload', 'session-cache', CACHE),
    node(RESTART, 'def', 'message-queue broker restart', null, {
        evidence: { ...noEvidence, runs: 2, last_run_ns: NOW_NS - 40 * MINUTE_NS },
    }),
    node(LOSS, 'def', 'message-queue dependency loss', null, {
        evidence: { ...noEvidence, runs: 1, failed: 1, last_run_ns: NOW_NS - DAY_NS },
    }),
];

const edges = [
    edge('org:platform/data-team', 'owns', 'ent:cif-0002', 'declared'),
    edge('org:platform/shop-team', 'owns', 'ent:cif-0003', 'telemetry'),
    edge('org:platform/shop-team', 'owns', 'ent:cif-0005', 'declared'),
    edge('ent:cif-0002', 'implements', QUEUE, 'telemetry'),
    edge('cmp:prod/message-queue/broker', 'implements', 'ent:cif-0002', 'telemetry'),
    edge(QUEUE_SVC, 'implements', 'ent:cif-0002', 'telemetry'),
    edge('ent:cif-0003', 'implements', 'sys:prod/checkout', 'telemetry'),
    edge(CHECKOUT_SVC, 'implements', 'ent:cif-0003', 'telemetry'),
    edge(CHECKOUT_SVC, 'calls', QUEUE_SVC, 'observed', {
        weight: 1204,
        errors: 3,
        avg_duration_ns: 4_200_000,
    }),
    edge(QUEUE_SVC, 'runs_on', 'wl:shop/statefulset/message-queue', 'telemetry'),
    edge('ent:cif-0005', 'implements', CACHE, 'declared'),
    edge(CACHE, 'runs_on', CACHE_WL, 'declared'),
    edge(QUEUE, 'tested_by', RESTART, 'evidence'),
    edge(QUEUE, 'tested_by', LOSS, 'evidence'),
    edge(LOSS, 'broke', QUEUE, 'evidence'),
];

type Pair = {
    a: string;
    b: string;
    reasons: { signal: string; value: string | null; shared: number | null; of: number | null }[];
};

/** What one mocked `GET /api/starmap` holds. */
interface Fixture {
    nodes: ReturnType<typeof node>[];
    edges: ReturnType<typeof edge>[];
    pairs: Pair[];
}

const BASE: Fixture = { nodes, edges, pairs: [] };

// A database that two services call and no run tests, reached by two
// functions of the register, and a second name for checkout.
const PAYMENTS_DB = 'ext:payments-db';
const CHECKOUT_SVC_2 = 'svc:checkout-svc';
const important = (n: ReturnType<typeof node>) =>
    n.id === 'ent:cif-0003' ? { ...n, tier: 'important' } : n;

const PEERS: Fixture = {
    nodes: [
        ...nodes.map(important),
        node(PAYMENTS_DB, 'ext', 'payments-db', CHECKOUT_SVC, {
            technology: 'postgresql',
            gap: 'missing',
            dora: { critical_functions: 2, functions: ['ent:cif-0002', 'ent:cif-0003'] },
            risks: { ...noRisks, open: 1, worst: 'medium' },
        }),
        node(CHECKOUT_SVC_2, 'service', 'checkout-svc', 'sys:prod/checkout', seen),
    ],
    edges: [
        ...edges,
        edge(CHECKOUT_SVC, 'calls', PAYMENTS_DB, 'observed', {
            weight: 860,
            errors: 2,
            avg_duration_ns: 1_800_000,
        }),
        edge(QUEUE_SVC, 'calls', PAYMENTS_DB, 'observed', {
            weight: 312,
            errors: 0,
            avg_duration_ns: 900_000,
        }),
        edge(CHECKOUT_SVC_2, 'implements', 'ent:cif-0003', 'telemetry'),
    ],
    pairs: [
        {
            a: CHECKOUT_SVC,
            b: CHECKOUT_SVC_2,
            reasons: [
                { signal: 'k8s_deployment', value: 'shop/checkout', shared: 1, of: 1 },
                { signal: 'name', value: 'checkout', shared: null, of: null },
            ],
        },
    ],
};

// A critical function of the register that sends no telemetry: declared,
// a gap, with the system its manifest names below it and a service that
// only the register names.
const SILENT = 'ent:cif-0005';
const SESSION_SVC = 'svc:session-store';
const silent = node(SILENT, 'entity', 'cif-0005', 'org:platform/shop-team', {
    tier: 'critical',
    declared: true,
    gap: 'missing',
    rollup: {
        systems: 1,
        untested_systems: 1,
        stale_systems: 0,
        failed: 0,
        risks_open: 0,
        risks_suppressed: 0,
        gaps: 1,
    },
});

const REGISTER: Fixture = {
    nodes: [
        ...nodes.map((n) => (n.id === SILENT ? silent : n)),
        node(SESSION_SVC, 'service', 'session-store', SILENT, { declared: true }),
    ],
    edges: [...edges, edge(SESSION_SVC, 'implements', SILENT, 'declared')],
    pairs: [],
};

// Deployments that entity events report: checkout is live, the manifest
// workload of session-cache has expired, and an old checkout-v1 that spans
// still name is gone.
const CHECKOUT_DEP = 'wl:shop/deployment/checkout';
const OLD_DEP = 'wl:shop/deployment/checkout-v1';
const expired = node(CACHE_WL, 'workload', 'session-cache', CACHE, { liveness: 'expired' });

const DEPLOYMENTS: Fixture = {
    nodes: [
        ...nodes.map((n) => (n.id === CACHE_WL ? expired : n)),
        node(CHECKOUT_DEP, 'workload', 'checkout', CHECKOUT_SVC, { liveness: 'live' }),
        node(OLD_DEP, 'workload', 'checkout-v1', CHECKOUT_SVC, { liveness: 'gone' }),
    ],
    edges: [
        ...edges,
        edge(CHECKOUT_SVC, 'runs_on', CHECKOUT_DEP, 'telemetry'),
        edge(CHECKOUT_SVC, 'runs_on', OLD_DEP, 'telemetry'),
    ],
    pairs: [],
};

function starmap(query: URLSearchParams, map: Fixture) {
    const { nodes, edges, pairs } = map;
    const own = nodes.filter((n) => n.kind !== 'entity');
    return {
        as_of_ns: NOW_NS,
        range: query.get('range') ?? '7d',
        env: query.get('env'),
        focus: null,
        focus_found: null,
        depth: null,
        disclaimer: 'Evidence toward a requirement, not a statement of compliance.',
        truncated: false,
        maturity: null,
        counts: {
            nodes: nodes.length,
            edges: edges.length,
            pruned: 0,
            clustered: 0,
            risks_open: own.reduce((sum, n) => sum + n.risks.open, 0),
            risks_suppressed: 0,
            risks_unplaced: 0,
            gaps: nodes.filter((n) => n.gap !== null).length,
        },
        nodes,
        edges,
        clusters: [],
        possibly_same: { pairs, truncated: false },
    };
}

const run = (id: string, name: string, status: string, agoNs: number) => ({
    id,
    name,
    started_ns: NOW_NS - agoNs,
    duration_ns: 31_000_000_000,
    trace_id: null,
    target_system: 'message-queue',
    target_technology: 'queue',
    target_environment: 'prod',
    status,
    deviations: null,
    duration_ms: '31000',
    journal_only: false,
    faults: null,
    origin: 'automated',
    review_status: null,
});

const runs = [
    run('run-3', 'message-queue broker restart', 'completed', 40 * MINUTE_NS),
    run('run-2', 'message-queue broker restart', 'completed', 3 * DAY_NS),
    run('run-1', 'message-queue dependency loss', 'deviated', DAY_NS),
];

const record = {
    id: 'man-1',
    experiment_name: 'message-queue restore from backup',
    exercise_type: 'restore',
    executed_at_ns: NOW_NS - 2 * DAY_NS,
    outcome_status: 'passed',
    target_system: 'message-queue',
    target_environment: 'prod',
    status: 'verified',
};

const risk = {
    id: 'r_1',
    rule: 'latest_run_failed',
    severity: 'high',
    rank: 80,
    title: 'Latest chaos run failed',
    detail: 'message-queue dependency loss deviated',
    target: 'message-queue',
    environment: 'prod',
    subject: 'message-queue',
    recommended_kind: 'load',
    evidence: ['run-1'],
    suppression: null,
};

const summary = { total: 1, critical: 0, high: 1, medium: 0, low: 0, suppressed: 0 };
const coverage = { kinds: [], targets: [], portfolio: [] };

/** A 404 with the error the daemon gives. */
class Missing {
    constructor(readonly error: string) {}
}

function answer(url: URL, map: Fixture): unknown {
    const path = url.pathname;
    if (path === '/api/me') {
        return { auth_required: false, authenticated: true, username: null, role: null };
    }
    if (path === '/api/starmap') return starmap(url.searchParams, map);
    if (path === '/api/experiments') {
        const target = url.searchParams.get('target');
        const rows = target === 'message-queue' ? runs : [];
        return { count: rows.length, experiments: rows };
    }
    if (path === '/api/manual/experiments') return { records: [record] };
    if (path === '/api/risks') {
        return { as_of_ns: NOW_NS, risks: [risk], suppressed: [], summary, coverage };
    }
    if (path === '/api/posture') {
        const nfr = {
            target: 'message-queue',
            environment: 'prod',
            experiment: 'message-queue broker restart',
            nfr_id: 'queue-recovers',
            kind: 'rto',
            state: 'met',
            criticality: 'high',
            threshold: 60,
            observed: 22,
            margin: 38,
        };
        const posture = { score: 73.8, band: 'good', targets: [] };
        return { as_of_ns: NOW_NS, posture, summary, coverage, top_risks: [], nfrs: [nfr] };
    }
    if (path.startsWith('/api/gate/')) {
        const target = decodeURIComponent(path.slice('/api/gate/'.length));
        if (target !== 'message-queue') return new Missing(`no evidence for target ${target}`);
        return {
            target,
            score: 73.8,
            band: 'good',
            verdict: 'pass',
            reasons: [],
            thresholds: { min_score: 70, max_age_days: 30 },
            as_of_ns: NOW_NS,
            evidence: {
                runs: 3,
                last_run_id: 'run-3',
                last_run_at_ns: NOW_NS - 40 * MINUTE_NS,
                last_outcome: 'completed',
                experiments: [],
            },
        };
    }
    return undefined;
}

/** Open the Star Map on the mocked map, drawn and settled. */
async function open(page: Page, query = '', map = BASE) {
    await page.addInitScript(() => localStorage.setItem('tumult.theme', 'light'));
    await installChartHooks(page);
    await page.clock.setFixedTime(NOW_MS);
    const missing: string[] = [];
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const body = answer(url, map);
        if (body === undefined) {
            missing.push(url.pathname);
            await route.fulfill({ status: 404, json: { error: 'no mock' } });
            return;
        }
        if (body instanceof Missing) {
            await route.fulfill({ status: 404, json: { error: body.error } });
            return;
        }
        await route.fulfill({ json: body });
    });
    await page.goto(`/starmap${query}`);
    await expect(page.locator('h1').first()).toContainText('Star Map');
    await expect
        .poll(() =>
            page.evaluate(() => {
                const w = window as Window & { __tumultCharts?: Record<string, unknown> };
                const option = w.__tumultCharts?.starmap as { series?: { data?: unknown[] }[] };
                return option?.series?.[0]?.data?.length ?? 0;
            }),
        )
        .toBe(map.nodes.length);
    // The layout settles and the drawer loads its rows.
    await page.waitForTimeout(800);
    expect(missing).toEqual([]);
    // An opened drawer takes the focus; its ring is not part of the picture.
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}

/** Show the tooltip of the edge between two nodes, on its line nearer `from`. */
async function edgeTip(page: Page, from: string, to: string) {
    const [a, b] = await page.evaluate(
        ([from, to]) => {
            const w = window as Window & { __tumultCharts?: Record<string, unknown> };
            const option = w.__tumultCharts?.starmap as {
                series: { data: { id: string; x: number; y: number }[] }[];
            };
            const at = (id: string) => {
                const d = option.series[0].data.find((n) => n.id === id);
                if (!d) throw new Error(`no node ${id}`);
                return [d.x, d.y];
            };
            return [at(from), at(to)];
        },
        [from, to] as const,
    );
    const along = (i: number) => a[i] * 0.6 + b[i] * 0.4;
    return showTip(page, 'starmap', { seriesIndex: 0, cell: [along(0), along(1)] });
}

test('the drawer lists the evidence behind a system', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(QUEUE)}`);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByRole('link', { name: record.experiment_name })).toBeVisible();
    await expect(drawer.getByText(risk.title)).toBeVisible();
    // The picture is the drawer alone, scrolled to the rows it loads.
    await drawer.evaluate((el) => (el.scrollTop = el.scrollHeight));
    const box = await drawer.boundingBox();
    if (!box) throw new Error('the drawer has no box');
    const clip = { x: box.x - 12, y: box.y - 12, width: box.width + 24, height: box.height + 24 };
    await page.screenshot({
        path: join(OUT, 'starmap-data-drawer.png'),
        clip,
        animations: 'disabled',
    });
});

test('a call between two services is observed in spans', async ({ page }) => {
    await open(page);
    const tip = await edgeTip(page, CHECKOUT_SVC, QUEUE_SVC);
    await expect(tip).toContainText('source: observed');
    await page.screenshot({ path: join(OUT, 'starmap-data-edge.png'), animations: 'disabled' });
});

test('a system known from a manifest only says so', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(CACHE)}`);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('Known from a declaration only')).toBeVisible();
    await expect(drawer.getByText('No manual records for this system.')).toBeVisible();
    await page.screenshot({
        path: join(OUT, 'starmap-data-declared.png'),
        animations: 'disabled',
    });
});

test('an external peer shows its technology and the functions that reach it', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(PAYMENTS_DB)}`, PEERS);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('postgresql')).toBeVisible();
    await expect(drawer.getByText('critical functions')).toBeVisible();
    await expect(drawer.getByText('it is not a count of providers')).toBeVisible();
    await page.screenshot({ path: join(OUT, 'starmap-ext-peer.png'), animations: 'disabled' });
});

test('two names of one service are listed as possibly the same', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(CHECKOUT_SVC)}`, PEERS);
    const drawer = page.getByTestId('starmap-drawer');
    const same = drawer.locator('section', {
        has: page.getByRole('heading', { name: 'Possibly the same' }),
    });
    await expect(same.getByText(CHECKOUT_SVC_2)).toBeVisible();
    await expect(same.getByText('A person decides; nothing is merged.')).toBeVisible();
    // The picture is the drawer from its top down to the end of the list.
    const top = await drawer.boundingBox();
    const end = await same.boundingBox();
    if (!top || !end) throw new Error('the drawer has no box');
    const clip = {
        x: top.x - 12,
        y: top.y - 12,
        width: top.width + 24,
        height: end.y + end.height - top.y + 24,
    };
    await page.screenshot({
        path: join(OUT, 'starmap-possibly-same.png'),
        clip,
        animations: 'disabled',
    });
});

test('a critical function with no telemetry still shows', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(SILENT)}`, REGISTER);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('critical', { exact: true })).toBeVisible();
    await expect(drawer.getByText('1 of 1 system untested')).toBeVisible();
    await expect(drawer.getByText('Known from a declaration only')).toBeVisible();
    await page.screenshot({ path: join(OUT, 'starmap-register.png'), animations: 'disabled' });
});

test('a deployment that entity events report deleted says gone', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(OLD_DEP)}`, DEPLOYMENTS);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('gone: entity events reported it deleted')).toBeVisible();
    await page.screenshot({ path: join(OUT, 'starmap-deployments.png'), animations: 'disabled' });
});

// What a host, a service and a database say about themselves: the details
// that telemetry reported, on the map of the peers.
const HOST = 'host:9f2c4a1e';
const told = (source: string) => (key: string, values: string[]) => ({
    key,
    source,
    values,
    more: false,
});
const detail = told('entity_events');
const ownDetail = told('own_spans');
const callerDetail = told('caller_spans');
const hostDetails = [
    detail('host_id', ['9f2c4a1e']),
    detail('host_name', ['node-a']),
    detail('ip', ['10.0.0.4', 'fd00::4']),
    detail('mac', ['02-42-AC-11-00-04']),
    detail('arch', ['amd64']),
    detail('host_type', ['m6i.large']),
    detail('os', ['Ubuntu 24.04.1 LTS']),
    detail('os_version', ['24.04']),
    detail('cloud', ['aws']),
    detail('region', ['eu-north-1']),
    detail('zone', ['eu-north-1a']),
];
const serviceDetails = [
    ownDetail('host_name', ['node-a', 'node-b']),
    ownDetail('ip', ['10.1.2.3', '10.1.2.7']),
    ownDetail('version', ['2.4.0', '2.4.1']),
    ownDetail('endpoint', ['checkout.shop.svc:8080']),
];
const databaseDetails = [
    callerDetail('endpoint', ['payments-db.internal:5432']),
    callerDetail('network_peer', ['10.0.3.17:5432']),
    callerDetail('transport', ['tcp']),
    callerDetail('protocol', ['postgresql/3.0']),
    callerDetail('database', ['payments']),
    callerDetail('db_instance', ['pg-payments-eu-1']),
];
const withDetails = (n: ReturnType<typeof node>) => {
    if (n.id === CHECKOUT_SVC) return { ...n, details: serviceDetails };
    if (n.id === PAYMENTS_DB) return { ...n, details: databaseDetails };
    return n;
};

const THINGS: Fixture = {
    nodes: [
        ...PEERS.nodes.map(withDetails),
        node(HOST, 'host', 'node-a', CHECKOUT_SVC, { liveness: 'live', details: hostDetails }),
    ],
    edges: [...PEERS.edges, edge(CHECKOUT_SVC, 'runs_on', HOST, 'telemetry')],
    pairs: [],
};

// Every entity that entity events report: the stateful set of the queue,
// its pod on a node of the cluster, and the container of the pod.
const QUEUE_SET = 'wl:shop/statefulset/message-queue';
const QUEUE_POD = 'obj:k8s.pod%7Ck8s.pod.uid=7c1d';
const QUEUE_CONTAINER = 'obj:container%7Ccontainer.id=a41f';
const CLUSTER_NODE = 'host:k8s.node%7Ck8s.node.uid=n-1';

const ENTITIES: Fixture = {
    nodes: [
        ...nodes.map((n) => (n.id === QUEUE_SET ? { ...n, liveness: 'live' } : n)),
        node(QUEUE_POD, 'workload', 'message-queue-0', QUEUE_SET, {
            liveness: 'live',
            details: [
                detail('entity_type', ['k8s.pod']),
                detail('namespace', ['shop']),
                detail('node', ['worker-1']),
                detail('phase', ['Running']),
            ],
        }),
        node(QUEUE_CONTAINER, 'workload', 'broker', QUEUE_POD, {
            liveness: 'live',
            details: [
                detail('entity_type', ['container']),
                detail('namespace', ['shop']),
                detail('image', ['rabbitmq:4.0']),
            ],
        }),
        node(CLUSTER_NODE, 'host', 'worker-1', 'org:(unassigned)', {
            liveness: 'live',
            details: [detail('os', ['linux']), detail('entity_type', ['k8s.node'])],
        }),
        node('org:(unassigned)', 'org', '(unassigned)', 'org:', { org_kind: 'unassigned' }),
    ],
    edges: [
        ...edges,
        edge(QUEUE_SET, 'runs_on', QUEUE_POD, 'telemetry'),
        edge(QUEUE_POD, 'runs_on', QUEUE_CONTAINER, 'telemetry'),
        edge(QUEUE_POD, 'runs_on', CLUSTER_NODE, 'telemetry'),
    ],
    pairs: [],
};

/** A picture of the drawer alone, from its top to the end of its details. */
async function drawerShot(page: Page, name: string) {
    const drawer = page.getByTestId('starmap-drawer');
    const box = await drawer.boundingBox();
    const facts = await drawer.locator('dl').last().boundingBox();
    if (!box || !facts) throw new Error('the drawer has no box');
    const clip = {
        x: box.x - 12,
        y: box.y - 12,
        width: box.width + 24,
        height: facts.y + facts.height - box.y + 24,
    };
    await page.screenshot({ path: join(OUT, name), clip, animations: 'disabled' });
}

test('a host says what it is', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(HOST)}`, THINGS);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('10.0.0.4, fd00::4')).toBeVisible();
    await expect(drawer.getByText('operating system')).toBeVisible();
    await page.screenshot({
        path: join(OUT_3_2, 'starmap-host-sources.png'),
        animations: 'disabled',
    });
    await drawerShot(page, 'starmap-details-host.png');
});

test('a service says its versions and where it runs', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(CHECKOUT_SVC)}`, THINGS);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('2.4.0, 2.4.1')).toBeVisible();
    await expect(drawer.getByText('reached at')).toBeVisible();
    await drawerShot(page, 'starmap-details-service.png');
});

test('a database says where its callers reached it', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(PAYMENTS_DB)}`, THINGS);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('payments-db.internal:5432')).toBeVisible();
    await expect(drawer.getByText('pg-payments-eu-1')).toBeVisible();
    await drawerShot(page, 'starmap-details-database.png');
});

test('every entity that entity events report is on the map', async ({ page }) => {
    await open(page, `?sel=${encodeURIComponent(QUEUE_POD)}`, ENTITIES);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('k8s.pod', { exact: true })).toBeVisible();
    await expect(drawer.getByText('worker-1', { exact: true })).toBeVisible();
    await page.screenshot({
        path: join(OUT_3_2, 'starmap-entities-sources.png'),
        animations: 'disabled',
    });
});
