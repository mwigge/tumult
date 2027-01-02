// The pages of Krönika with the API answers each one shows, for the style
// snapshot and the smoke tests, and the states of pages that a click opens. The answers of the chart, DORA, DR, run
// evidence and Star Map specs are reused; the other pages get small ones.
// Every time is fixed: the clock of the browser stands at NOW_MS.
import { expect } from '@playwright/test';
import type { Page } from '@playwright/test';

import type {
    AdminUser,
    ApiToken,
    ApprovalRequest,
    CannotApprove,
    CatalogResponse,
    ExperimentRow,
    GameDayDetail,
    GameDayEntry,
    LogRow,
    ReportMetaV2,
    RunEvent,
    RunRow,
    Schedule,
    Span,
    Webhook,
} from '../src/lib/types';
import { runBands, runWindows, SERVICES, withForecast } from './service-data';
import { bodies, HOUR_NS, NOW_MS, NOW_NS } from './chart-theme-data';
import { layerCoverage } from './layer-coverage-data';
import {
    alertList,
    NO_ALERTS,
    NO_CONNECTORS,
    noticed,
    OPEN,
    PUT_AWAY,
    SIGNOZ,
    SUGGESTION,
    suggestionList,
} from './alerts-data';
import { answerOf, fullLake } from './dr-data';
import { article24SloCost, dora, maturity, tree } from './dora-data';
import {
    FEED,
    LEI as INCIDENT_LEI,
    REFERENCE as INCIDENT,
    detail as incidentDetail,
    list as incidentList,
    toolDetail,
    toolIncident,
} from './incidents-data';
import { manualApi } from './manual-data';
import { CAUSES, EXPECTED, NO_CAUSES, NOTHING_EXPECTED, ODD } from './odd-data';
import { experiment as evidenceRun, FULL } from './run-evidence-data';
import { ordersDetail, ordersTests, proposals, sloList } from './slo-data';
import { demoStar } from './starmap-demo';

export { NOW_MS };

/** An answer that is not a 200. */
export class Refusal {
    constructor(
        readonly status: number,
        readonly body: unknown,
    ) {}
}

/** An answer that never comes: the page shows that it is loading. */
export const PENDING = Symbol('pending');

/** The answer to one call: a body, or a function of the URL and the method. */
type Answer = unknown | ((url: URL, method: string) => unknown);

export interface SnapshotPage {
    /** The name of the baseline files of the page. */
    name: string;
    path: string;
    /** The text of the h1 of the page once its data is shown; null for a page with none. */
    heading: string | null;
    /** The answers by path, beside `/api/me`. */
    api: Record<string, Answer>;
    /** For a state of a page: what it shows, and the clicks that open it. */
    shows?: string;
    open?: (page: Page) => Promise<void>;
    /** A state that is read on a phone too. */
    phoneToo?: boolean;
}

const DAY_NS = 24 * HOUR_NS;
const SECOND_NS = 1_000_000_000;

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const experimentRow = (
    id: string,
    name: string,
    status: string,
    journalOnly: boolean,
): ExperimentRow => ({
    id,
    name,
    started_ns: NOW_NS - 2 * HOUR_NS,
    duration_ns: 30 * SECOND_NS,
    trace_id: journalOnly ? null : `trace-${id}`,
    target_system: 'payments-api',
    target_technology: 'postgresql',
    target_environment: 'staging',
    status,
    deviations: null,
    duration_ms: null,
    journal_only: journalOnly,
    faults: null,
    origin: 'automated',
    review_status: null,
});

const experiments = {
    count: 2,
    experiments: [
        experimentRow('exp-1', 'pg-failover', 'completed', false),
        experimentRow('cli-1', 'payments-replica-loss', 'deviated', true),
    ],
};

const run = (id: string, state: RunRow['state'], fields: Partial<RunRow> = {}): RunRow => ({
    id,
    registry_id: 'reg-1',
    state,
    gameday_id: null,
    params_json: { region: 'eu-north' },
    experiment_id: 'exp-1',
    rollback_status: null,
    error: null,
    queued_at_ns: NOW_NS - HOUR_NS,
    started_at_ns: NOW_NS - HOUR_NS + 90 * SECOND_NS,
    ended_at_ns: NOW_NS - HOUR_NS + 102.5 * SECOND_NS,
    definition_name: 'pg-failover',
    ...fields,
});

const runs = [
    run('run-1', 'passed'),
    run('run-2', 'running', { ended_at_ns: null }),
    run('run-3', 'failed', { error: 'the target did not answer' }),
];

const runDetail = (row: RunRow) => ({
    run: row,
    operator_steps: [],
    audit: [],
    approval: { request: null, decisions: [] },
});

// The plan of the definition with the vars of run-1.
const scope = {
    blast_radius: 'one region',
    actions: [
        {
            step: 'pause db',
            provider: 'docker',
            action: 'pause',
            targets: { container: 'pg-eu-north' },
        },
    ],
    guards: [],
    max_concurrent_faults: null,
    only_measures: false,
    target: { system: 'pg-eu-north', environment: 'staging' },
    affects: { targets: [{ name: 'pg-eu-north', namespace: null }], steps_without_target: 0 },
};

/** What the Star Map says of the target of `scope`: two nodes of its name, one with dependants. */
const dependants = {
    as_of_ns: NOW_NS,
    range: '7d',
    env: null,
    truncated: false,
    targets: [
        {
            target: 'pg-eu-north',
            nodes: [
                {
                    id: 'svc:pg-eu-north',
                    kind: 'service',
                    label: 'pg-eu-north',
                    total: 2,
                    direct: 1,
                    depth: 2,
                    map_env: null,
                    dependants: [
                        {
                            id: 'svc:orders',
                            kind: 'service',
                            label: 'orders',
                            hops: 1,
                            through: null,
                        },
                        {
                            id: 'svc:shop',
                            kind: 'service',
                            label: 'shop',
                            hops: 2,
                            through: 'orders',
                        },
                    ],
                },
                {
                    id: 'sys:staging/pg-eu-north',
                    kind: 'system',
                    label: 'pg-eu-north',
                    total: 0,
                    direct: 0,
                    depth: 1,
                    map_env: null,
                    dependants: [],
                },
            ],
        },
    ],
};

/** A draft that an agent asked for, in its second version. */
const draft = {
    id: 'draft-1',
    version: 2,
    newest_version: 2,
    kind: 'experiment',
    name: 'Freeze cache for 20 seconds',
    environment: 'staging',
    target: 'cache',
    registry_id: 'reg-draft-2',
    content_hash: 'b'.repeat(64),
    drafted_at_ns: NOW_NS - 60e9,
    definition_toon: 'title: Freeze cache for 20 seconds\nkind: chaos\n',
    reads: [],
    drafted_by: 'olga',
    client: 'claude-code',
    candidate: 'cand-1',
    reasons: {
        summary: {
            does: 'Freeze cache for 20 seconds',
            passes: 'It must answer again within 30 seconds.',
            steps: [
                'Check that cache is healthy. If it is not, the test ends here and changes nothing.',
                'Freeze cache for 20 seconds.',
                'Look at cache all the time. The test stops when it is not back within 30 seconds of the start of step 2.',
                'The change ends by itself, also when the test stops early.',
            ],
        },
        function: 'tumult-db-redis::simulate-hang',
        why: [
            {
                rule: 'never-tested',
                says: 'No test of this kind ran on cache yet.',
                inputs: { runs: '0' },
            },
        ],
        proves: {
            hypothesis:
                'cache is healthy again within 30 seconds of the start of the change, which takes it down for 20 seconds.',
            probe: 'tumult-db-redis::redis-ping',
        },
        blast_radius:
            'One Redis server, cache, in staging. Freeze cache for 20 seconds. The test acts on it alone, and the change ends by itself.',
        fault: {
            function: 'tumult-db-redis::simulate-hang',
            arguments: [
                { name: 'duration', value: '20', source: 'the one who asked for the draft' },
                { name: 'redis_host', value: 'cache.shop', source: 'the definition cache drill' },
            ],
        },
    },
    tier: 'T3',
    bound: false,
    next: [
        'A person reads the draft and its reasons.',
        'Dry-run it for staging and ask for the run. It waits until an admin approves it: the dry run says whether that may be you.',
    ],
    versions: [
        {
            version: 2,
            registry_id: 'reg-draft-2',
            content_hash: 'b'.repeat(64),
            drafted_at_ns: NOW_NS - 60e9,
        },
        {
            version: 1,
            registry_id: 'reg-draft-1',
            content_hash: 'a'.repeat(64),
            drafted_at_ns: NOW_NS - 3600e9,
        },
    ],
    came_of_it: {
        says: 'Tested: it broke in the run run-1, which ended deviated. No run since shows a fix.',
        runs: [
            {
                run_id: 'run-1',
                version: 1,
                state: 'deviated',
                experiment_id: 'exp-1',
                queued_at_ns: NOW_NS - 1800e9,
                ended_at_ns: NOW_NS - 1700e9,
            },
        ],
        risks: [
            {
                id: 'r_1',
                rule: 'latest_run_failed',
                severity: 'high',
                title: 'The latest run failed: Freeze cache for 20 seconds',
            },
        ],
        retest: { of_run: 'run-1', state: 'due', by_run: null },
    },
};

const definition = {
    id: 'reg-demo',
    name: 'demo',
    content_hash: 'abcd',
    registered_at_ns: NOW_NS - DAY_NS,
    registered_by: 'operator',
    definition_toon: 'title: demo\nmethod[1]:\n  - name: ${host}\n',
};

const catalog: CatalogResponse = {
    action_count: 2,
    domains: [
        {
            domain: 'network',
            label: 'Network',
            actions: [
                {
                    plugin: 'tumult-network',
                    name: 'add-latency',
                    description: 'Add latency to the traffic of an interface',
                    kind: 'action',
                    args: [
                        { name: 'delay_ms', required: true, description: 'Latency to add' },
                        { name: 'jitter_ms', required: false, description: 'Jitter' },
                    ],
                },
                {
                    plugin: 'tumult-network',
                    name: 'ping',
                    description: 'Check that a host answers',
                    kind: 'probe',
                    layer: 'black',
                    args: [],
                },
            ],
        },
    ],
};

const gameday: GameDayDetail = {
    id: 'gd-1',
    title: 'smoke campaign',
    description: null,
    tags: [],
    regulatory: null,
    scoring: { pass_threshold: 0.75, mttr_target_s: 30, recovery_required: true },
    experiments: [
        { path: 'a.toon', compliance_maps: [], registry_id: 'reg-a', name: 'step A' },
        { path: 'b.toon', compliance_maps: [], registry_id: 'reg-b', name: 'step B' },
    ],
    registered_at_ns: NOW_NS - DAY_NS,
    registered_by: null,
};

// The scores of the GameDays and the team leaderboard.
const gamedayBoard = {
    bar: 0.9,
    tiers: [
        { tier: 'gold', from: 0.9 },
        { tier: 'silver', from: 0.75 },
        { tier: 'bronze', from: 0.5 },
    ],
    points: { played: 1, passed: 2, recovered_in_time: 1 },
    gamedays: [
        {
            id: 'gd-1',
            name: 'smoke campaign',
            campaigns: 2,
            active: false,
            latest: {
                run_id: 'camp-1',
                overall: 0.8625,
                tier: 'silver',
                ended_at_ns: NOW_NS - HOUR_NS,
            },
            best: { run_id: 'camp-0', overall: 0.95, tier: 'gold', ended_at_ns: NOW_NS - DAY_NS },
            delta: -0.0875,
            achievements: 5,
            achievements_total: 8,
        },
    ],
    teams: [
        {
            rank: 1,
            team: 'runtime-team',
            gamedays: 1,
            steps: 4,
            passed: 4,
            failed: 0,
            recovered_in_time: 3,
            points: 15,
        },
        {
            rank: 2,
            team: 'data-team',
            gamedays: 1,
            steps: 2,
            passed: 1,
            failed: 1,
            recovered_in_time: 1,
            points: 6,
        },
    ],
};

const gamedays: GameDayEntry[] = [
    {
        id: 'gd-1',
        name: 'smoke campaign',
        content_hash: 'abcd',
        registered_at_ns: NOW_NS - DAY_NS,
        registered_by: 'operator',
    },
];

const campaign = run('camp-1', 'running', {
    registry_id: 'gd-1',
    params_json: { env: 'staging' },
    ended_at_ns: null,
});
const step = run('child-1', 'passed', { registry_id: 'reg-a', gameday_id: 'camp-1' });

const approval: ApprovalRequest = {
    run_id: 'run-9',
    state: 'awaiting_approval',
    queued_at_ns: NOW_NS - HOUR_NS,
    params_json: { region: 'eu-north' },
    definition_name: 'pg-failover',
    tier: 'T2',
    pin_hash: 'a'.repeat(64),
    env: 'production',
    target: 'cluster-a',
    quorum_required: 1,
    approver_role: 'approver',
    binding: 1,
    tools: { 'tumult-process': 'b'.repeat(64) },
    requested_by: 'operator',
    requested_at_ns: NOW_NS - HOUR_NS,
    expires_at_ns: NOW_NS + DAY_NS,
    consumed_at_ns: null,
    break_glass: false,
    break_glass_by: null,
    break_glass_justification: null,
    approved_count: 0,
};

/** A dry run of a plan with a step under an entry of the operator. */
const allowedByTheOperator = {
    valid: true,
    registry_id: 'reg-1',
    allowed: true,
    refusals: [],
    operator_steps: ["step 'check the ledger' runs under an allow_steps entry of the tool policy"],
    warnings: [{ rule: 'agent.guard', reason: 'a fault needs a guard: add one under guards' }],
    plan: { title: 'pg-failover', hypothesis: null, method: [], rollbacks: [], scope },
    execution_context: {
        env: 'staging',
        tier: 'T3',
        binding: {
            allowed_here: false,
            tier: 'T2',
            needs_approval: false,
            approver_role: null,
            needs_another_person: null,
            how_to_start_alone: null,
            stops: [],
            ends: 'the test undoes its fault',
            changed: null,
            kept_by_operator: false,
            you_may_change: true,
        },
    },
};

/** Why no approval can release a request, as the API says it. */
const blocked: CannotApprove = {
    reason: 'approvers',
    hint: 'No one can approve this run. It is tier T3, so it needs one approval from a user with the admin role who did not ask for it and may act in environment "production". There is no such user. An administrator can give one more user that role and access, or use break-glass.',
};

/** The request no approval can release. */
const blockedApproval: ApprovalRequest = {
    ...approval,
    tier: 'T3',
    approver_role: 'admin',
};

const span = (id: string, parent: string | null, name: string, startMs: number, ms: number) =>
    ({
        ts_ns: NOW_NS - HOUR_NS + startMs * 1_000_000,
        trace_id: 't-1',
        span_id: id,
        parent_span_id: parent,
        span_name: name,
        span_kind: 'Internal',
        duration_ns: ms * 1_000_000,
        status_code: name === 'resilience.action' ? 'Error' : 'Unset',
        status_message: '',
        service_name: 'tumult',
        fault_type: null,
        fault_subtype: null,
        span_attrs: {},
        events: null,
    }) satisfies Span;

const spans = [
    span('root', null, 'resilience.experiment', 0, 5300),
    span('before', 'root', 'resilience.hypothesis.before', 0, 1),
    span('action', 'root', 'resilience.action', 2, 3000),
    span('after', 'root', 'resilience.hypothesis.after', 3010, 1),
];

const events: RunEvent[] = [
    {
        run_id: 'run-1',
        at_ns: NOW_NS - HOUR_NS,
        event: 'started',
        detail: null,
        actor: 'operator',
        prev_hash: null,
        new_hash: 'b'.repeat(64),
        definition_name: 'pg-failover',
    },
    {
        run_id: 'run-3',
        at_ns: NOW_NS - 2 * HOUR_NS,
        event: 'failed',
        detail: 'the target did not answer',
        actor: null,
        prev_hash: 'b'.repeat(64),
        new_hash: 'c'.repeat(64),
        definition_name: 'pg-failover',
    },
];

const users: AdminUser[] = [
    {
        id: 'u-1',
        username: 'admin',
        role: 'admin',
        must_change: false,
        disabled: false,
        created_at_ns: NOW_NS - 30 * DAY_NS,
        env_scopes: [],
    },
    {
        id: 'u-2',
        username: 'operator',
        role: 'operator',
        must_change: true,
        disabled: false,
        created_at_ns: NOW_NS - DAY_NS,
        env_scopes: ['staging'],
    },
];

const tokens: ApiToken[] = [
    {
        id: 'tok-1',
        user_id: 'u-1',
        username: 'admin',
        name: 'ci',
        created_at_ns: NOW_NS - 7 * DAY_NS,
        last_used_at_ns: NOW_NS - HOUR_NS,
        revoked: false,
        expires_at_ns: null,
        kind: 'api',
        environment: null,
    },
];

const webhooks: Webhook[] = [
    {
        id: 'wh-1',
        name: 'chat',
        url: 'https://hooks.example.com/tumult',
        events: ['run.failed'],
        enabled: true,
        created_by: 'admin',
        created_at_ns: NOW_NS - DAY_NS,
    },
];

const schedules: Schedule[] = [
    {
        id: 'sch-1',
        name: 'nightly failover',
        registry_id: 'reg-demo',
        definition_name: 'demo',
        interval_s: 86_400,
        vars_json: null,
        env: 'staging',
        target: null,
        enabled: true,
        next_run_at_ns: NOW_NS + 6 * HOUR_NS,
        last_run_at_ns: NOW_NS - 18 * HOUR_NS,
        last_run_id: 'run-1',
        created_by: 'operator',
        created_at_ns: NOW_NS - 7 * DAY_NS,
    },
];

const reports: ReportMetaV2[] = [
    {
        doc_id: 'doc-1',
        type: 'executive-digest',
        title: 'Executive digest',
        created_ns: NOW_NS - HOUR_NS,
        data_as_of_ns: NOW_NS - HOUR_NS,
        bytes: 20_480,
        sha256: 'd'.repeat(64),
        params: { period: '30d', experiment_id: null, framework: null },
    },
];

const conformance = {
    as_of_ns: NOW_NS,
    range: '24h',
    contract: {
        target: ['resilience.target.system'],
        spine: ['ict.schema.version', 'ict.entity.id'],
        recommended: ['service.version'],
    },
    summary: { services: 1, spine: 1, target: 0, none: 0, malformed_entity_ids: 0 },
    entity_id_pattern: '^[a-z][a-z0-9]*(-[a-z0-9]+)+$',
    malformed_entity_ids: [],
    services: [
        {
            service: 'checkout',
            spans: 120,
            last_seen_ns: NOW_NS - HOUR_NS,
            level: 'spine',
            missing: [],
            keys: [],
        },
    ],
};

const star = demoStar(NOW_NS);
const starmap = (url: URL) => ({
    as_of_ns: NOW_NS,
    range: url.searchParams.get('range') ?? '7d',
    env: null,
    focus: null,
    focus_found: null,
    depth: null,
    disclaimer: 'Evidence toward a requirement, not a statement of compliance.',
    truncated: false,
    maturity: null,
    counts: {
        nodes: star.nodes.length,
        edges: star.edges.length,
        pruned: 0,
        clustered: 0,
        risks_open: 0,
        risks_suppressed: 0,
        risks_unplaced: 0,
        gaps: 0,
    },
    clusters: [],
    possibly_same: { pairs: [], truncated: false },
    ...star,
});

const lake = fullLake(NOW_MS);

/** A test that an admin allowed, and a line that the operator wrote. */
const allowedTests = {
    count: 2,
    bindings: [
        {
            id: 'b-1',
            name: 'Pause the cache',
            registry_id: 'reg-demo',
            version: 'abc',
            env: 'dev',
            target: null,
            bound_by: 'root',
            bound_at_ns: NOW_NS - HOUR_NS,
            with_token: false,
        },
        {
            id: null,
            name: null,
            registry_id: null,
            version: null,
            env: 'staging',
            target: 'cache',
            bound_by: null,
            bound_at_ns: null,
            with_token: false,
        },
    ],
    kept_by_operator: false,
    you_may_change: true,
    daemon_environment: 'dev',
    how_to_start_alone: null,
};

const charts = (...paths: string[]) => Object.fromEntries(paths.map((p) => [p, bodies[p]]));

export const PAGES: SnapshotPage[] = [
    {
        name: 'overview',
        path: '/',
        heading: 'Overview',
        api: { ...charts('/api/overview'), '/api/odd-behaviour': ODD },
    },
    {
        name: 'resilience',
        path: '/resilience',
        heading: 'Resilience',
        api: {
            ...charts('/api/posture', '/api/risks', '/api/scores/tree'),
            '/api/alerts/suggestions': suggestionList([SUGGESTION], { put_away: [PUT_AWAY] }),
            '/api/otel/conformance': conformance,
            '/api/coverage/layers': layerCoverage(NOW_NS),
        },
    },
    {
        name: 'performance',
        path: '/performance?target=checkout&env=demo',
        heading: 'Performance',
        api: charts('/api/perf', '/api/perf/checkout'),
    },
    { name: 'scores', path: '/scores', heading: 'Scores', api: charts('/api/scores/tree') },
    {
        name: 'dora',
        path: '/scores?view=dora',
        heading: 'Scores',
        api: {
            '/api/dora': (url: URL) => dora(url.searchParams.get('lei')),
            '/api/maturity': maturity,
            '/api/scores/tree': tree,
        },
    },
    {
        name: 'dr',
        path: '/dr',
        heading: 'Disaster recovery',
        api: { '/api/dr': (url: URL) => answerOf(lake, url, NOW_MS) },
    },
    { name: 'slos', path: '/slos', heading: 'SLOs', api: { '/api/slos': sloList } },
    {
        name: 'slo',
        path: '/slos/orders-availability',
        heading: 'Orders answer',
        api: {
            '/api/slos/orders-availability': ordersDetail,
            '/api/slos/orders-availability/runs': ordersTests,
        },
    },
    {
        name: 'slos-new',
        path: '/slos/new',
        heading: 'New SLO',
        api: {
            '/api/slo/suggest': proposals,
            '/api/slo/check': { yaml: 'id: demo-app-demo-get-orders-availability\n' },
            '/api/slos/demo-app-demo-get-orders-availability': new Refusal(404, {
                error: 'no SLO demo-app-demo-get-orders-availability',
            }),
        },
    },
    {
        name: 'alerts',
        path: '/alerts',
        heading: 'Alerts',
        api: {
            '/api/alerts': alertList([OPEN, noticed('exp-1', 42)]),
            '/api/alerts/expected': EXPECTED,
            '/api/connectors': SIGNOZ,
        },
    },
    {
        name: 'incidents',
        path: '/incidents',
        heading: 'Incidents',
        api: { '/api/incidents': incidentList('full') },
    },
    {
        name: 'tool-incidents',
        path: '/incidents?lei=',
        heading: 'Incidents',
        api: { '/api/incidents': incidentList('full', [], FEED, [toolIncident()]) },
    },
    {
        name: 'tool-incident',
        path: '/incidents/tool%3Apagerduty-team/PT4KHLK',
        heading: 'PT4KHLK',
        api: {
            '/api/incidents/tool%3Apagerduty-team/PT4KHLK': toolDetail('full', {
                post_mortem: '## Cause\n\nA lock on orders.',
            }),
            '/api/incidents/tool%3Apagerduty-team/PT4KHLK/causes': NO_CAUSES,
        },
    },
    {
        name: 'incident',
        path: `/incidents/${INCIDENT_LEI}/${INCIDENT}`,
        heading: INCIDENT,
        api: {
            [`/api/incidents/${INCIDENT_LEI}/${INCIDENT}`]: incidentDetail('full'),
            [`/api/incidents/${INCIDENT_LEI}/${INCIDENT}/causes`]: CAUSES,
        },
    },
    {
        name: 'experiments',
        path: '/experiments',
        heading: 'Experiments',
        api: {
            '/api/experiments': experiments,
            '/api/dimensions': {
                outcomes: ['completed', 'deviated'],
                targets: ['payments-api'],
                faults: [],
                experiments: ['pg-failover', 'payments-replica-loss'],
            },
        },
    },
    {
        name: 'experiment',
        path: '/experiments/run-1',
        heading: 'checkout-saturation',
        api: {
            '/api/experiments/run-1': {
                experiment: evidenceRun,
                spans: [],
                logs: [],
                metrics: [],
                evidence: FULL,
            },
        },
    },
    { name: 'runs', path: '/runs', heading: 'Runs', api: { '/api/runs': { count: 3, runs } } },
    {
        name: 'run',
        path: '/runs/run-1',
        heading: 'pg-failover',
        api: {
            '/api/runs/run-1': runDetail(runs[0]),
            '/api/runs/run-1/impact': new Refusal(404, { error: 'not found' }),
            '/api/experiments/exp-1': { experiment: null, spans: [], logs: [], metrics: [] },
            '/api/runs/dry-run': { valid: true, registry_id: 'reg-1', plan: { scope } },
            '/api/starmap/dependants': dependants,
        },
    },
    {
        name: 'runs-new',
        path: '/runs/new?registry_id=reg-demo',
        heading: 'New run',
        api: {
            '/api/registry': { count: 1, definitions: [definition] },
            '/api/registry/reg-demo': { definition },
        },
    },
    {
        name: 'draft',
        path: '/drafts/draft-1',
        heading: 'Freeze cache for 20 seconds',
        api: {
            '/api/drafts/draft-1': draft,
            '/api/runs/dry-run': { valid: true, registry_id: 'reg-draft-2', plan: { scope } },
            '/api/starmap/dependants': dependants,
        },
    },
    {
        name: 'author',
        path: '/author',
        heading: 'Author an experiment',
        api: { '/api/authoring/catalog': catalog },
    },
    {
        name: 'author-new',
        path: '/author/new?plugin=tumult-network&action=add-latency',
        heading: 'Author an experiment',
        api: { '/api/authoring/catalog': catalog },
    },
    {
        name: 'gamedays',
        path: '/gamedays',
        heading: 'GameDays',
        api: {
            '/api/gamedays': { count: gamedays.length, gamedays },
            '/api/gamedays/board': gamedayBoard,
            '/api/registry': {
                count: 2,
                definitions: [
                    {
                        id: 'reg-a',
                        name: 'api-worker freeze',
                        content_hash: 'a',
                        registered_at_ns: NOW_NS - DAY_NS,
                        registered_by: 'operator',
                    },
                    {
                        id: 'reg-b',
                        name: 'message-queue loss',
                        content_hash: 'b',
                        registered_at_ns: NOW_NS - DAY_NS,
                        registered_by: 'operator',
                    },
                ],
            },
        },
    },
    {
        name: 'gameday',
        path: '/gamedays/gd-1',
        heading: 'smoke campaign',
        api: {
            '/api/gamedays/gd-1': gameday,
            '/api/runs/camp-1': runDetail(campaign),
            '/api/runs': (url: URL) => {
                const found = url.searchParams.get('gameday_id') ? [step] : [campaign];
                return { count: found.length, runs: found };
            },
        },
    },
    {
        name: 'approvals',
        path: '/approvals',
        heading: 'Approvals',
        api: {
            '/api/approvals': { count: 1, queue: [approval] },
            '/api/bindings': allowedTests,
        },
    },
    {
        name: 'manual',
        path: '/manual',
        heading: 'Manual evidence',
        api: { '/api/manual/plans': { plans: [] }, '/api/manual/experiments': { records: [] } },
    },
    {
        name: 'logs',
        path: '/logs',
        heading: 'Logs',
        api: charts('/api/logs', '/api/logs/volume'),
    },
    {
        name: 'traces',
        path: '/traces',
        heading: 'Traces',
        api: charts('/api/traces', '/api/traces/durations'),
    },
    {
        name: 'trace',
        path: '/traces/t-1',
        heading: 't-1',
        api: { '/api/traces/t-1': { trace_id: 't-1', spans, logs: [] } },
    },
    {
        name: 'metrics',
        path: '/metrics?name=requests',
        heading: 'Metrics',
        api: {
            ...charts('/api/metrics/catalog', '/api/metrics/query'),
            '/api/odd-behaviour': ODD,
            '/api/metrics/services': SERVICES,
            '/api/experiments/windows': runWindows(NOW_MS),
            '/api/forecast': withForecast(NOW_MS),
            '/api/forecast/runs': runBands(NOW_MS),
        },
    },
    { name: 'starmap', path: '/starmap', heading: 'Star Map', api: { '/api/starmap': starmap } },
    { name: 'ask', path: '/ask', heading: 'Ask', api: {} },
    {
        name: 'reports',
        path: '/reports',
        heading: 'Reports',
        api: {
            '/api/reports/v2': { reports },
            '/api/reports': { reports: [] },
            '/api/experiments': experiments,
            '/api/metrics': { metrics: [] },
        },
    },
    {
        name: 'events',
        path: '/events',
        heading: 'Events',
        api: { '/api/events': { count: events.length, events } },
    },
    {
        name: 'users',
        path: '/users',
        heading: 'Users',
        api: { '/api/users': { users }, '/api/tokens': { tokens } },
    },
    {
        name: 'webhooks',
        path: '/webhooks',
        heading: 'Webhooks',
        api: {
            '/api/webhooks': {
                count: webhooks.length,
                webhooks,
                known_events: ['enqueued', 'started', 'passed', 'failed'],
            },
        },
    },
    {
        name: 'schedules',
        path: '/schedules',
        heading: 'Schedules',
        api: {
            '/api/schedules': { count: schedules.length, schedules },
            '/api/registry': { count: 1, definitions: [definition] },
        },
    },
    { name: 'login', path: '/login', heading: 'Tumult', api: {} },
];

const pageOf = (name: string) => PAGES.find((target) => target.name === name) as SnapshotPage;

/** Whether the page waits for an answer that never comes. */
export const holds = (target: SnapshotPage) => Object.values(target.api).includes(PENDING);

/** A state of the page `name`: its answers and `api`, at `path`, and its own heading if given. */
const stateOf = (
    name: string,
    state: Omit<SnapshotPage, 'heading' | 'api'> & {
        api?: Record<string, Answer>;
        heading?: string | null;
    },
): SnapshotPage => {
    const target = pageOf(name);
    return { ...target, ...state, api: { ...target.api, ...state.api } };
};

/** Click the first element of `selector`, then wait for `shown`. */
const opens = (selector: string, shown: string) => async (page: Page) => {
    await page.locator(selector).first().click();
    await expect(page.locator(shown).first()).toBeVisible();
};

/** Verify the audit trail of the open row, and wait for the verdict. */
const verify = async (page: Page) => {
    await page.getByRole('button', { name: 'Verify audit trail' }).click();
    await expect(page.locator('.verdict')).toBeVisible();
};

/** Sign in with a one-time password, set a new one, and wait for the note. */
const changePassword = async (page: Page) => {
    await page.getByLabel('Username').fill('bob');
    await page.getByLabel('Password', { exact: true }).fill('a one-time password');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await page.getByLabel('New password', { exact: true }).fill('a new password of bob');
    await page.getByLabel('Confirm new password').fill('a new password of bob');
    await page.getByRole('button', { name: 'Set new password' }).click();
    await expect(page.getByRole('status')).toBeVisible();
};

const logs: LogRow[] = [
    {
        ts_ns: NOW_NS - HOUR_NS,
        severity_text: 'ERROR',
        body: 'connection refused',
        trace_id: 't-1',
        span_id: 'action',
        log_attrs: { svc: 'api', 'experiment.id': 'run-1' },
    },
    {
        ts_ns: NOW_NS - 2 * HOUR_NS,
        severity_text: 'INFO',
        body: 'ready',
        trace_id: null,
        span_id: null,
        log_attrs: {},
    },
];

/** The answer of a read that failed. */
const failed = new Refusal(500, { error: 'lake query failed' });

/**
 * The states of pages that a click or the data opens: the Manual tabs with
 * data, open rows, the span drawer, the approval panel and filter chips,
 * and a page whose data failed or is on its way. Each has baselines of its
 * own.
 */
export const STATES: SnapshotPage[] = [
    stateOf('resilience', {
        name: 'resilience-by-layer',
        path: '/resilience',
        shows: 'the coverage by layer',
        phoneToo: true,
        open: async (page) => {
            await page.getByRole('button', { name: /^By layer/ }).click();
            await expect(page.getByRole('table', { name: 'Coverage by layer' })).toBeVisible();
        },
    }),
    {
        name: 'alerts-connect',
        path: '/alerts',
        shows: 'no alert yet',
        phoneToo: true,
        heading: 'Alerts',
        api: {
            '/api/alerts': NO_ALERTS,
            '/api/alerts/expected': NOTHING_EXPECTED,
            '/api/connectors': NO_CONNECTORS,
        },
    },
    stateOf('manual', {
        name: 'manual-plans-open',
        path: '/manual?tab=plans',
        shows: 'a plan open and its audit trail verified',
        api: manualApi,
        open: async (page) => {
            await page.locator('tr[data-plan="plan-1"]').click();
            await verify(page);
        },
    }),
    stateOf('manual', {
        name: 'manual-plans-cancel',
        path: '/manual?tab=plans',
        shows: 'the cancel form of a plan',
        api: manualApi,
        open: async (page) => {
            await page
                .locator('tr[data-plan="plan-2"]')
                .getByRole('button', { name: /cancel/i })
                .click();
            await expect(page.getByRole('button', { name: 'Keep it' })).toBeVisible();
        },
    }),
    stateOf('manual', {
        name: 'manual-queue-open',
        path: '/manual?tab=queue',
        shows: 'a record open and its audit trail verified',
        api: manualApi,
        open: async (page) => {
            await page.locator('tr[data-record="rec-1"]').click();
            await verify(page);
        },
    }),
    stateOf('manual', {
        name: 'manual-records',
        path: '/manual?tab=records',
        shows: 'three records',
        api: manualApi,
    }),
    stateOf('manual', {
        name: 'manual-import',
        path: '/manual?tab=import',
        shows: 'the import form',
        api: manualApi,
    }),
    stateOf('manual', {
        name: 'manual-entry-rows',
        path: '/manual',
        shows: 'a row in each list editor',
        api: manualApi,
        open: async (page) => {
            for (const name of ['Add participant', 'Add step', 'Add action'])
                await page.getByRole('button', { name }).click();
            await expect(page.locator('.grid-rows').first()).toBeVisible();
        },
    }),
    stateOf('run', {
        name: 'run-approval',
        path: '/runs/run-1',
        shows: 'an approval, an audit trail and a failed rollback',
        api: {
            '/api/runs/run-1': {
                run: { ...runs[0], state: 'pending_approval', rollback_status: 'failed' },
                operator_steps: [],
                audit: [
                    {
                        run_id: 'run-1',
                        at_ns: NOW_NS - HOUR_NS,
                        event: 'queued',
                        detail: null,
                        actor: 'operator',
                    },
                    {
                        run_id: 'run-1',
                        at_ns: NOW_NS - HOUR_NS / 2,
                        event: 'approval',
                        detail: 'one of two',
                        actor: 'bob',
                    },
                ],
                approval: {
                    request: { ...approval, run_id: 'run-1', approved_count: 1 },
                    decisions: [
                        {
                            run_id: 'run-1',
                            approver: 'bob',
                            decision: 'approved',
                            note: 'ok',
                            decided_at_ns: NOW_NS - HOUR_NS / 2,
                        },
                    ],
                },
            },
        },
    }),
    stateOf('run', {
        name: 'run-operator-steps',
        path: '/runs/run-1',
        shows: 'a waiting run with a step the operator allowed',
        phoneToo: true,
        api: {
            '/api/runs/run-1': {
                ...runDetail({
                    ...runs[0],
                    state: 'pending_approval',
                    started_at_ns: null,
                    ended_at_ns: null,
                }),
                operator_steps: null,
            },
            '/api/runs/dry-run': allowedByTheOperator,
        },
    }),
    stateOf('runs-new', {
        name: 'runs-new-notes',
        path: '/runs/new?registry_id=reg-demo',
        shows: 'a dry run with a step the operator allowed and a fault that lacks a guard',
        phoneToo: true,
        api: {
            '/api/runs/dry-run': allowedByTheOperator,
            '/api/starmap/dependants': dependants,
        },
        open: async (page) => {
            await page.getByRole('textbox', { name: 'host' }).fill('ledger');
            await page.getByRole('textbox', { name: 'Environment' }).fill('staging');
            await page.getByRole('button', { name: 'Dry run' }).click();
            await expect(page.getByTestId('plan-warnings')).toBeVisible();
        },
    }),
    stateOf('run', {
        name: 'run-blocked',
        path: '/runs/run-1?awaiting=T3',
        shows: 'a run no approval can release',
        api: {
            '/api/runs/run-1': {
                run: {
                    ...runs[0],
                    state: 'pending_approval',
                    started_at_ns: null,
                    ended_at_ns: null,
                },
                audit: [],
                approval: {
                    request: { ...blockedApproval, run_id: 'run-1' },
                    decisions: [],
                    cannot_approve: blocked,
                },
            },
        },
    }),
    stateOf('trace', {
        name: 'trace-drawer',
        path: '/traces/t-1',
        shows: 'the span drawer open',
        api: {
            '/api/traces/t-1': {
                trace_id: 't-1',
                spans: spans.map((s) => ({ ...s, span_attrs: { 'db.system': 'postgresql' } })),
                logs: [],
            },
            ...charts('/api/experiments/windows'),
        },
        open: opens('button.row', '.drawer'),
    }),
    stateOf('logs', {
        name: 'logs-filtered',
        path: '/logs?attr=svc%3Dapi&attr_not=env%3Ddev',
        shows: 'two filter chips and an open row',
        api: { '/api/logs': { count: logs.length, logs } },
        open: opens('tr.clickable', 'tr.detail-row'),
    }),
    stateOf('traces', {
        name: 'traces-filtered',
        path: '/traces?attr=svc%3Dapi&attr_not=env%3Ddev',
        shows: 'two filter chips',
    }),
    stateOf('approvals', {
        name: 'approvals-open',
        path: '/approvals',
        shows: 'an open row with a step the operator allowed',
        phoneToo: true,
        api: {
            '/api/runs/run-9': runDetail(runs[0]),
            '/api/runs/dry-run': allowedByTheOperator,
        },
        open: opens('tr.clickable', 'tr.detail-row'),
    }),
    stateOf('approvals', {
        name: 'approvals-blocked',
        path: '/approvals',
        shows: 'a request no approval can release',
        api: {
            '/api/approvals': {
                count: 1,
                queue: [{ ...blockedApproval, cannot_approve: blocked }],
            },
        },
    }),
    stateOf('draft', {
        name: 'draft-open',
        path: '/drafts/draft-1',
        shows: 'the part for a reviewer',
        phoneToo: true,
        open: opens('[data-testid=for-a-reviewer] > summary', '[data-testid=draft-text]'),
    }),
    stateOf('users', {
        name: 'users-open',
        path: '/users',
        shows: 'an open row',
        open: opens('tr.clickable', 'tr.detail-row'),
    }),
    stateOf('runs', {
        name: 'runs-error',
        path: '/runs',
        shows: 'a failed read',
        api: { '/api/runs': failed },
    }),
    stateOf('run', {
        name: 'run-error',
        path: '/runs/run-1',
        heading: 'Run',
        shows: 'a failed read',
        api: { '/api/runs/run-1': failed },
    }),
    stateOf('trace', {
        name: 'trace-loading',
        path: '/traces/t-1',
        heading: 'Trace',
        shows: 'its data on the way',
        api: { '/api/traces/t-1': PENDING },
    }),
    stateOf('login', {
        name: 'login-changed',
        path: '/login',
        shows: 'the note after a password change',
        api: {
            '/api/auth/login': { username: 'bob', role: 'viewer', must_change: true },
            '/api/auth/change-password': { changed: true },
        },
        open: changePassword,
    }),
    stateOf('slos-new', {
        name: 'slos-new-checked',
        path: '/slos/new',
        shows: 'a proposal in use and its file checked',
        open: async (page) => {
            await page.getByRole('button', { name: 'Propose SLIs' }).click();
            await page.getByRole('button', { name: /^Use / }).first().click();
            await page.getByRole('button', { name: 'Check the SLO' }).click();
            await expect(page.getByTestId('slo-file')).toBeVisible();
        },
    }),
    stateOf('dora', {
        name: 'dora-evidence-slo',
        path: '/scores?view=dora',
        shows: 'the evidence drawer of a run that named two SLOs',
        api: { '/api/dora/24': article24SloCost },
        open: async (page) => {
            await page
                .getByTestId('dora-expectations')
                .getByRole('button', { name: 'ev-dora.art24.1' })
                .click();
            await expect(page.getByTestId('slo-cost').first()).toBeVisible();
        },
    }),
];

/**
 * Answer every API call of `page` from its table. A call with no answer
 * is answered 404 and named in the list returned, so a test can fail on it.
 */
export async function serve(
    browser: import('@playwright/test').Page,
    page: SnapshotPage,
): Promise<string[]> {
    const missing: string[] = [];
    // The page of a run asks for its alerts: no tool sends any here.
    const table: Record<string, Answer> = {
        '/api/me': me,
        '/api/alerts': NO_ALERTS,
        ...page.api,
    };
    await browser.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const answer = table[url.pathname];
        if (answer === undefined) {
            missing.push(`${route.request().method()} ${url.pathname}`);
            await route.fulfill({ status: 404, json: { error: 'no mock' } });
            return;
        }
        const body = typeof answer === 'function' ? answer(url, route.request().method()) : answer;
        if (body === PENDING) return;
        if (body instanceof Refusal) await route.fulfill({ status: body.status, json: body.body });
        else await route.fulfill({ json: body });
    });
    return missing;
}
