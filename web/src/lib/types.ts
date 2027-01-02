// Shared types mirroring the query API JSON shapes.

export interface SparkPoint {
    ts: number;
    v: number;
}

export interface Kpi {
    name: string;
    label: string;
    unit: 'count' | 'ratio' | 'seconds';
    value: number | null;
    delta: number | null;
    spark: SparkPoint[];
}

/** The runs that started on one day (`v`), and how many of them passed or failed. */
export interface DayRuns extends SparkPoint {
    pass: number;
    fail: number;
    /** Aborted, interrupted or not ended: no evidence either way. */
    no_evidence: number;
}

export interface Overview {
    range: string;
    from_ns: number;
    to_ns: number;
    kpis: Kpi[];
    experiments_per_day: DayRuns[];
    targets: { target: string; experiments: number; pass_rate: number | null }[];
    faults: { fault_type: string; fault_subtype: string | null; count: number }[];
}

export interface ExperimentRow {
    id: string;
    name: string | null;
    started_ns: number;
    duration_ns: number | null;
    trace_id: string | null;
    target_system: string | null;
    target_technology: string | null;
    target_environment: string | null;
    status: string | null;
    deviations: string | null;
    duration_ms: string | null;
    /** The run sent no trace: the lake holds its journal only. */
    journal_only: boolean;
    faults: string | null;
    origin: 'automated' | 'manual' | null;
    review_status: string | null;
}

/** One experiment run's time window, from `GET /api/experiments/windows`. */
export interface ExperimentWindow {
    id: string | null;
    name: string | null;
    start_ns: number;
    end_ns: number;
    outcome: string | null;
    /** The environment it was in, when it names one. */
    environment?: string | null;
}

export interface Span {
    ts_ns: number;
    trace_id: string;
    span_id: string;
    parent_span_id: string | null;
    span_name: string;
    span_kind: string;
    duration_ns: number;
    status_code: string;
    status_message: string;
    service_name: string;
    fault_type: string | null;
    fault_subtype: string | null;
    // Present on trace-detail rows (experiment roots carry these in tumult).
    experiment_id?: string | null;
    experiment_name?: string | null;
    span_attrs: Record<string, string>;
    events: unknown;
}

export interface LogRow {
    ts_ns: number;
    severity_text: string | null;
    body: string;
    trace_id: string | null;
    span_id: string | null;
    log_attrs: Record<string, string>;
}

export interface MetricPoint {
    kind: 'sum' | 'gauge';
    ts_ns: number;
    metric_name: string;
    value: number;
    outcome_status: string | null;
    plugin_name: string | null;
}

/** A step of a run: a probe of its steady state, a step of its method or a rollback. */
export interface EvidenceStep {
    /** `hypothesis_before`, `method`, `hypothesis_after` or `rollback`. */
    phase: string;
    name: string;
    activity_type: string;
    status: string;
    started_at_ns: number;
    duration_ms: number;
    output: string | null;
    error: string | null;
}

/** The verdict of a run on one objective. */
export interface EvidenceObjective {
    nfr_id: string;
    kind: string;
    metric: string;
    /** `lte`, `gte` or `eq`. */
    operator: string;
    threshold: number;
    observed: number | null;
    /** `met`, `breached` or `inconclusive`. */
    state: string;
    margin: number | null;
    criticality: string;
    /** The RTO only: whether the run recovered. `false`: `observed` is the time it watched. */
    recovered: boolean | null;
    /** Why the verdict is what it is when its numbers do not say, such as `no outage observed`. */
    reason: string | null;
    /** The SLO the objective names. `null` or absent: it names none. */
    slo_id?: string | null;
}

/**
 * How the outage of a run reads against one limb of RTS 2024/1772
 * Art. 9(3): `LimbReading` in `tumult-core/src/slo/rts.rs`.
 */
export interface RtsLimbReading {
    /** The paragraph, such as `rts1772.art9.3.b`. */
    limb: string;
    /** The limit of the limb, in seconds. */
    over_s: number;
    /** Whether the limb holds for the service. `null`: the run does not say. */
    applies: boolean | null;
    /** The limit less the time to detect and the time to recover. Absent: no alert would detect the outage. */
    time_left_to_act_s?: number;
    /** Whether the outage, handled as fast as in the run, passes the limit. `null`: not known. */
    met: boolean | null;
}

/** The outage of a run read against the RTS 2024/1772 preset: `RtsReading` in `tumult-core`. */
export interface RtsReading {
    /** Whether the service supports critical or important functions. `null`: the run does not say. */
    critical_service: boolean | null;
    /** When the first alert of the SLO would fire. Absent: no alert would fire. */
    time_to_detect_s?: number;
    detected_by?: string;
    time_to_act_s: number;
    time_to_recover_s: number;
    projected_downtime_s?: number;
    limbs: RtsLimbReading[];
    /** Whether the criterion of Art. 9(3) is met. `null`: not known. */
    criterion_met: boolean | null;
}

/** What a run cost one SLO its objectives name. */
export interface EvidenceSlo {
    slo_id: string;
    bad_events: number | null;
    /** The share of the error budget of one window the run spent. `null`: no event. */
    budget_burned: number | null;
    /** The downtime the run saw: `0` for none, `null` for no event. */
    downtime_seen_s: number | null;
    projected_downtime_s: number | null;
    /** `null`: the run saw no outage. */
    rts: RtsReading | null;
    /**
     * The band of the test advice of the SLO when the run started. `null`:
     * the run kept none. Absent from a daemon before 3.1.1.
     */
    band_at_start?: TestBand | null;
}

/** One window of a load. The load tool tells the counts of some windows only. */
export interface LoadWindow {
    /** The start of the window. */
    ts_ns: number;
    window_s?: number;
    throughput_rps?: number;
    latency_p50_ms?: number;
    latency_p95_ms?: number;
    latency_p99_ms?: number;
    /** A share, 0 to 1. */
    error_rate?: number;
    requests_sent?: number;
    requests_ok?: number;
    requests_timed_out?: number;
    request_timeout_ms?: number;
}

/** The load of a run: its totals and its windows. */
export interface EvidenceLoad {
    tool: string;
    started_at_ns: number;
    ended_at_ns: number;
    duration_s: number;
    vus: number;
    throughput_rps: number;
    latency_p50_ms: number;
    latency_p95_ms: number;
    latency_p99_ms: number;
    /** A share, 0 to 1. */
    error_rate: number;
    total_requests: number;
    thresholds_met: boolean;
    windows: LoadWindow[];
}

/** One sample of a probe: how long it took and whether it was within its tolerance. */
export interface EvidenceProbeSample {
    probe: string;
    /** `baseline`, `during` or `post`. */
    phase: string;
    ts_ns: number;
    duration_ms: number;
    ok: boolean;
}

/** What the journal of a run says, as the lake holds it. */
export interface RunEvidence {
    kind: string;
    started_at_ns: number;
    ended_at_ns: number;
    /** `null`: the steady state was not checked then. */
    hypothesis: { before_met: boolean | null; after_met: boolean | null };
    recovery: {
        rto_target_s: number | null;
        rto_measured_s: number | null;
        rpo_target_s: number | null;
        rpo_measured_s: number | null;
        /** Whether the probes saw an outage. `null` for a run stored before 3.0.4. */
        impact_observed: boolean | null;
        /** When the probes saw the outage start, and when they saw the target back. */
        outage_started_at_ns: number | null;
        recovered_at_ns: number | null;
        /** What each guard measured; `null` when no guard waited for an outage. */
        planned_outages?: PlannedOutage[] | null;
    };
    steps: EvidenceStep[];
    objectives: EvidenceObjective[];
    /** What the run cost each SLO its objectives name. Absent from a daemon before 3.0.10. */
    slos?: EvidenceSlo[];
    load: EvidenceLoad | null;
    /** The earliest first; `probe_samples_total` says how many the run has. */
    probe_samples: EvidenceProbeSample[];
    probe_samples_total: number;
}

/** Where one probe of a run looked from. Without `layer` it is not said. */
export interface RunLook {
    step: string;
    layer?: Layer;
    /** `step`: the author of the test said it, not the plugin. */
    by?: 'step';
}

/** What the lake has of the target of a run, from the time of the run. */
export interface RunSignals {
    /** The name that was looked for. */
    target: string;
    /** The environment of the run; `null` when it names none. */
    environment: string | null;
    spans: number;
    logs: number;
    metrics: number;
}

/** An action of the method that ran. */
export interface RunFault {
    step: string;
    /** `null` for a run without a trace, and for a program of the user. */
    function: string | null;
    /** Such as `container`; `null` when Tumult does not know it. */
    place: string | null;
}

/** What is known of one place of a service. */
export type PlaceState =
    'checked' | 'recorded' | 'stale' | 'gap' | 'not_said' | 'not_recorded' | 'none';

/** A missing layer that asks for something to do. The daemon writes the texts. */
export interface LayerGap {
    rule: 'never_from_outside' | 'nothing_says_why';
    text: string;
    what_to_do: string;
    /** The page that shows how. */
    guide: string;
}

export interface LayerPlace {
    layer: Layer;
    state: PlaceState;
    /** When the last run started whose check read it. */
    checked_ns: number | null;
    /** When the last signal came. */
    recorded_ns: number | null;
}

/** How one service was seen: outside, told and inside, in this order. */
export interface ServiceLayers {
    target: string;
    environment: string | null;
    places: LayerPlace[];
    gaps: LayerGap[];
}

/** `GET /api/coverage/layers`: the services with most gaps first. */
export interface LayerCoverage {
    as_of_ns: number;
    days: number;
    targets: ServiceLayers[];
}

/** What a run looked at, and what it acted on. */
export interface RunLooks {
    /** `null`: the run is older than 3.2.0, or the lake has no journal of it. */
    checks: RunLook[] | null;
    /** Whether a load test used the target, which looks from outside. */
    load: boolean;
    /** `null`: the run names no target. */
    signals: RunSignals | null;
    /** The gaps of its target today. */
    gaps: LayerGap[];
    acts_on: RunFault[];
}

export interface ExperimentDetail {
    experiment: ExperimentRow;
    spans: Span[];
    logs: LogRow[];
    metrics: MetricPoint[];
    /** `null`: the lake has no journal of this run. */
    evidence: RunEvidence | null;
    /** Absent from a daemon before 3.2.0. */
    looks?: RunLooks;
}

export interface Dimensions {
    outcomes: string[];
    targets: string[];
    faults: string[];
    experiments: string[];
}

export interface MetricDefInfo {
    name: string;
    description: string | null;
}

/** `GET /api/metrics`: the metric definitions of the daemon. */
export interface MetricList {
    metrics: MetricDefInfo[];
    /** Why there is none and what to do about it: the metrics folder is missing or empty. */
    notice?: string;
}

export interface AskResponse {
    configured: boolean;
    source?: 'golden' | 'llm';
    sql?: string;
    rows?: Record<string, unknown>[];
    error?: string;
}

export interface ReportFile {
    name: string;
    bytes: number;
    modified_s: number;
}

export interface LogEntry {
    ts_ns: number;
    severity_text: string | null;
    body: string;
    trace_id: string | null;
    span_id: string | null;
    service_name: string | null;
    experiment_id: string | null;
    log_attrs: Record<string, string>;
    resource_attrs: Record<string, string>;
}

export interface LogVolume {
    interval: string;
    bucket_s: number;
    rows: { ts: number; severity: string; count: number }[];
}

export interface TraceRow {
    trace_id: string;
    started_ns: number;
    duration_ns: number;
    span_count: number;
    error_count: number;
    root_name: string | null;
    service_name: string | null;
    experiment_id: string | null;
    experiment_name: string | null;
    status: string | null;
}

export interface TraceDurations {
    points: { trace_id: string; ts_ns: number; duration_ms: number }[];
    p50_ms: number | null;
    p95_ms: number | null;
    p99_ms: number | null;
}

export interface TraceDetail {
    trace_id: string;
    spans: Span[];
    logs: LogRow[];
}

export interface MetricCatalogEntry {
    name: string;
    types: ('sum' | 'gauge' | 'histogram')[];
    dimensions: string[];
}

export interface MetricSeries {
    group: string | null;
    points: { ts: number; v?: number | null; avg?: number | null; p95?: number | null }[];
}

export interface MetricQueryResult {
    name: string;
    type: 'sum' | 'gauge' | 'histogram';
    interval: string;
    range: string;
    group_by: string | null;
    series: MetricSeries[];
}

export type StarKind =
    | 'org'
    | 'entity'
    | 'system'
    | 'component'
    | 'service'
    | 'workload'
    | 'host'
    | 'ext'
    | 'def'
    | 'run'
    | 'slo'
    | 'article'
    | 'gap'
    | 'cluster';

export type StarRel =
    | 'owns'
    | 'implements'
    | 'calls'
    | 'runs_on'
    | 'depends_on'
    | 'tested_by'
    | 'broke'
    | 'covers'
    | 'measures';

export type StarGap = 'stale' | 'missing';

export interface StarEvidence {
    runs: number;
    failed: number;
    manual: number;
    last_run_ns: number | null;
    /** Discipline to `covered`, `stale` or `missing`. */
    by_discipline: Record<string, string>;
}

export interface StarRisks {
    open: number;
    suppressed: number;
    worst: string | null;
    suppression_expires_ns: number | null;
    suppressed_by: string | null;
    suppression_reason: string | null;
    recommended: string[];
}

/** How recently entity events reported a node, as the store says. */
export type StarLiveness = 'live' | 'expired' | 'gone';

/** What a detail of a Star Map node says about it. */
export type StarDetailKey =
    | 'host_id'
    | 'host_name'
    | 'ip'
    | 'mac'
    | 'arch'
    | 'host_type'
    | 'os'
    | 'os_version'
    | 'cloud'
    | 'region'
    | 'zone'
    | 'version'
    | 'endpoint'
    | 'network_peer'
    | 'transport'
    | 'protocol'
    | 'database'
    | 'db_instance'
    | 'entity_type'
    | 'namespace'
    | 'node'
    | 'phase'
    | 'image';

/** A source of the declared topology, and what it says of a service. */
export interface StarDeclaredBy {
    source: string;
    /** Only on a node; null when the source names none. */
    owner?: string | null;
    tier?: string | null;
    /** Null for an import before 3.1.4, which kept no time. */
    imported_at_ns: number | null;
}

/**
 * A connected tool, such as SigNoz, that saw a service or a call. The numbers
 * are of its last window; those of two tools are never added up.
 */
export interface StarSeenBy {
    /** The name of the connector. */
    source: string;
    first_seen_ns: number;
    last_seen_ns: number;
    /** When Tumult last asked the tool, and it was there. */
    confirmed_ns: number;
    calls_per_s: number | null;
    /** The share of the calls that failed, from 0 to 1. */
    error_share: number | null;
    p99_ns: number | null;
}

/** Who told a detail: the node's own spans, those of its callers, or entity events. */
export type StarDetailSource = 'own_spans' | 'caller_spans' | 'entity_events';

/** One fact telemetry reported about a node, as the senders said it. */
export interface StarDetail {
    key: StarDetailKey;
    source: StarDetailSource;
    /** Sorted, at most ten. */
    values: string[];
    /** More values were reported than `values` lists. */
    more: boolean;
}

export interface StarNode {
    id: string;
    kind: StarKind;
    label: string;
    /** Spine parent used by the layout. */
    parent: string | null;
    env: string | null;
    tier: string | null;
    org_kind: string | null;
    criticality_weight: number;
    conformance: string | null;
    /** What an external peer is, such as `postgresql`, when its callers say so. */
    technology: string | null;
    last_seen_ns: number | null;
    posture: { score: number; band: string } | null;
    evidence: StarEvidence;
    gap: StarGap | null;
    risks: StarRisks;
    /** How the SLO of an `slo` node stands over its window; null on every other node. */
    slo: StarSlo | null;
    slo_count: number;
    /** Set on an external peer that a critical or important function reaches; else null. */
    dora: StarDora | null;
    /** Reserved for the maturity source; null until it exists. */
    maturity: unknown;
    conflict: boolean;
    /** `malformed_id`, `multiple_owners`, `owner_conflict`, `sources_differ`; sorted. */
    flags: string[];
    /** Counted below an entity or an org unit; null on every other kind. */
    rollup: StarRollup | null;
    declared: boolean;
    /** The sources of the declared topology that declare a service, the one that counts first. */
    declared_by: StarDeclaredBy[];
    /** The connected tools that saw a service, by name. */
    seen_by: StarSeenBy[];
    /** How recently entity events reported a workload or a host; null when none did. */
    liveness: StarLiveness | null;
    /** Addresses, versions and identifiers of a host, a service or an external peer. */
    details: StarDetail[];
    children: number;
    members: number | null;
}

/** How the SLO of an `slo` node stands over its window, as its page says. */
export interface StarSlo {
    /** A map shows the SLOs in use only: a draft or an active one. */
    status: SloStatus;
    target: number;
    window_days: number;
    /** Share of the valid events of the window that were good; null with no event. */
    attainment: number | null;
    /** Share of the error budget not spent, from 0 to 1; null with no event. */
    budget_left: number | null;
}

/**
 * The critical or important functions of the register that reach an
 * external peer through calls. It supports a concentration review; it is
 * not a count of ICT third-party service providers.
 */
export interface StarDora {
    /** How many functions reach the peer, listed or not. */
    critical_functions: number;
    /** Node ids of the functions, sorted, at most ten. */
    functions: string[];
}

export interface StarRollup {
    systems: number;
    untested_systems: number;
    stale_systems: number;
    failed: number;
    risks_open: number;
    risks_suppressed: number;
    gaps: number;
}

export interface StarEdge {
    id: string;
    from: string;
    to: string;
    rel: StarRel;
    source: 'telemetry' | 'observed' | 'evidence' | 'reported' | 'declared';
    /** The sources that declare a `depends_on` edge; left out on every other edge. */
    declared_by?: StarDeclaredBy[];
    /** The connected tools that saw a `calls` edge; left out when none did. */
    seen_by?: StarSeenBy[];
    weight?: number;
    errors?: number;
    avg_duration_ns?: number;
}

export interface StarCluster {
    id: string;
    label: string;
    members: number;
    worst: { gap: StarGap | null; risk: string | null };
}

/** Why two nodes of the Star Map may be one thing under two names. */
export type StarSameSignal = 'k8s_deployment' | 'name' | 'peer_name' | 'call_neighbours';

export interface StarSameReason {
    signal: StarSameSignal;
    /** A `namespace/deployment` or the normalised name; null for call neighbours. */
    value: string | null;
    /** Deployments or call neighbours the two share; null for a name. */
    shared: number | null;
    /** Deployments or call neighbours either has; null for a name. */
    of: number | null;
}

/**
 * Two nodes that may be one thing under two names. A suggestion for a
 * person to review, never evidence: nothing is merged.
 */
export interface StarSamePair {
    /** The smaller of the two node ids. */
    a: string;
    b: string;
    /** Sorted by signal. */
    reasons: StarSameReason[];
}

/** `GET /api/starmap` */
/** The view of a blast radius: how the nodes of the map depend on its focus. */
export interface StarBlast {
    total: number;
    direct: number;
    /** Each node that depends on the focus, with its steps from it: 1 when directly. */
    steps: Record<string, number>;
    /** The other nodes with the name of the focus: possibly the same. */
    same: string[];
    /** The services of a system in focus that one of the others depends on. */
    parts: string[];
    /** The depth and the environment of a map that shows everything around the focus. */
    depth: number;
    map_env: string | null;
}

/** How the services of a map were seen in the last `days` days, by node id. */
export interface StarLayers {
    /** The days of the coverage by layer, whatever range the map shows. */
    days: number;
    nodes: Record<string, ServiceLayers>;
}

export interface StarMap {
    as_of_ns: number;
    range: string;
    env: string | null;
    focus: string | null;
    /** Whether `focus` named a node the caller may see; null without a focus. */
    focus_found: boolean | null;
    /** Only in the view of a blast radius. */
    blast?: StarBlast;
    depth: number | null;
    disclaimer: string;
    /** A source table was longer than its row limit; the map is incomplete. */
    truncated: boolean;
    maturity: unknown;
    counts: {
        nodes: number;
        edges: number;
        pruned: number;
        clustered: number;
        risks_open: number;
        risks_suppressed: number;
        /** Risks that belong to no node on the map. */
        risks_unplaced: number;
        gaps: number;
    };
    nodes: StarNode[];
    /** Absent from a daemon before 3.2.0. */
    layers?: StarLayers;
    edges: StarEdge[];
    clusters: StarCluster[];
    /**
     * Nodes that may be one thing under two names, found before focus,
     * kinds and the budget. At most 100 pairs, the most reasons first.
     */
    possibly_same: { pairs: StarSamePair[]; truncated: boolean };
}

// ---------------------------------------------------------------------------
// v2: resilience scoring + compliance reports

export type RunState = 'passed' | 'stale' | 'partial' | 'failed' | 'never_run';

export interface ExperimentScore {
    name: string;
    target: string | null;
    score: number;
    state: RunState;
    band: string;
    last_run_ns: number | null;
    last_outcome: string | null;
    runs: number;
    /** The latest run sent no trace: the lake holds its journal only. */
    journal_only: boolean;
}

/** `GET /api/gate/{target}`: the CI gate verdict for one target. */
export interface GateVerdict {
    target: string;
    score: number;
    band: string;
    verdict: 'pass' | 'warn' | 'fail';
    reasons: string[];
    thresholds: { min_score: number; max_age_days: number };
    as_of_ns: number;
    evidence: {
        runs: number;
        last_run_id: string | null;
        last_run_at_ns: number | null;
        last_outcome: string | null;
        experiments: ExperimentScore[];
    };
}

/** One side of `GET /api/perf/{target}`: a `service.version` and its samples. */
export interface PerfSide {
    version: string;
    runs: string[];
    samples: number;
    dropped: number;
    p50: number | null;
    p95: number | null;
    p99: number | null;
    /** How each run's version is known; `inferred` comes from span timing. */
    attribution: { declared: number; observed: number; inferred: number };
    run_details: {
        experiment_id: string;
        attribution: PerfAttribution;
        status: string | null;
        truncated: boolean;
        aborted: boolean;
        included: boolean;
    }[];
    /** Counts of runs; `excluded` = left out of the samples. */
    partial: {
        truncated: number;
        aborted: number;
        halted: number;
        deviated: number;
        excluded: number;
    };
    windows: {
        planned: number;
        completed: number;
        unanswered: number;
        /** Windows skipped behind an unanswered one. */
        lost: number;
        /** Fraction of the windows the load reached (0..1). */
        unanswered_share: number | null;
        /** Windows whose sample is a request given up on at its timeout. */
        censored: number;
    };
    /** The requests of all the side's runs, the partial ones too. */
    requests: {
        sent: number;
        failed: number;
        /** `null` when no requests were counted. */
        failure_share: number | null;
        runs_without_counts: number;
    };
    /** Percentiles of the samples (`p` 0..100), empty when there are none. */
    distribution: { p: number; value: number }[];
}

export type PerfAttribution = 'declared' | 'observed' | 'inferred';
export type PerfQuantile = 'p50' | 'p95' | 'p99';
export type PerfVerdictKind = 'improved' | 'unchanged' | 'regressed' | 'inconclusive';

/** `GET /api/perf`: the targets that have load evidence in the range. */
export interface PerfTargets {
    targets: {
        target: string;
        /** `null` = telemetry that names no environment. */
        environments: (string | null)[];
        runs: number;
        last_run_ns: number;
    }[];
    range: string;
    as_of_ns: number;
}

/** One stored row of the verdict history. */
export interface PerfStoredVerdict {
    target: string;
    probe: string;
    baseline_version: string;
    candidate_version: string;
    quantile: PerfQuantile;
    baseline_n: number;
    candidate_n: number;
    baseline_p50: number | null;
    baseline_p95: number | null;
    baseline_p99: number | null;
    candidate_p50: number | null;
    candidate_p95: number | null;
    candidate_p99: number | null;
    delta: number | null;
    delta_pct: number | null;
    ci_low: number | null;
    ci_high: number | null;
    confidence: number;
    margin: number;
    verdict: PerfVerdictKind;
    reasons: string[];
    computed_at_ns: number;
    envs: string[] | null;
}

/** The query of the perf read and of the store, which takes the same one. */
export interface PerfParams {
    probe?: string;
    quantile?: PerfQuantile;
    env?: string;
    baseline?: string;
    candidate?: string;
    range?: string;
    include?: 'partial';
}

/**
 * `GET /api/perf/{target}`: the regression verdict between the target's
 * candidate and baseline versions (`versions_seen` is in that order, newest
 * first) in ONE environment. `POST /api/perf/{target}/verdicts` with the same
 * query stores it and answers the same shape with `stored: true`;
 * `duplicate` says the latest stored row already held this evidence.
 */
export interface PerfVerdict {
    target: string;
    probe: string;
    /** The one environment the answer is for; `null` = untagged. */
    environment: string | null;
    environments_seen: (string | null)[];
    range: string;
    since_ns: number;
    selection: 'latest_deployment' | 'explicit';
    /** Which rule chose the pair, in words. */
    selection_rule: string;
    /** `running` while an old lake's version history is read back. */
    backfill: 'running' | 'done';
    include_partial: boolean;
    verdict: PerfVerdictKind;
    /** The code that decided, first of `reason_codes`. */
    reason: string | null;
    reason_codes: string[];
    reasons: string[];
    baseline: PerfSide | null;
    candidate: PerfSide;
    comparison: {
        quantile: PerfQuantile;
        delta: number | null;
        delta_pct: number | null;
        ci_low: number | null;
        ci_high: number | null;
        confidence: number;
        margin: number;
        iterations: number;
        seed: number;
        min_samples: number;
        min_runs: number;
        /** The interval rests on fewer than five runs on a side. */
        low_run_count?: boolean;
        /** Shares of failed requests (0..1); `null` when a side counted none. */
        failure_share: {
            baseline: number;
            candidate: number;
            delta: number;
            margin: number;
        } | null;
    };
    versions_seen: {
        version: string;
        first_seen_ns: number;
        last_seen_ns: number;
        last_deployed_ns: number;
        /** Deployed again after a later version. */
        redeployed: boolean;
    }[];
    unattributed_runs: {
        count: number;
        reasons: Record<string, number>;
        runs: { experiment_id: string; environment: string | null; reason: string }[];
    };
    runs_on_other_versions: number;
    stored: boolean;
    duplicate: boolean;
    /** Newest first, at most 10. */
    history: PerfStoredVerdict[];
    as_of_ns: number;
}

export type ReportTemplate =
    'executive-digest' | 'game-day' | 'evidence-pack' | 'dr-test' | 'dr-exercise';

export interface ReportMetaV2 {
    doc_id: string;
    type: ReportTemplate;
    title: string;
    created_ns: number;
    data_as_of_ns: number;
    bytes: number;
    sha256: string;
    params: {
        period: string | null;
        experiment_id: string | null;
        framework: string | null;
    };
}

// ---------------------------------------------------------------------------
// v0.5: org hierarchy rollups + manual evidence

export type RunStateV5 = 'passed' | 'stale' | 'partial' | 'failed' | 'never_run';

export interface OrgNodeScore {
    path: string;
    name: string;
    kind: string;
    /** Null when no leaf of the subtree is scored; its band is then `unknown`. */
    score: number | null;
    band: string;
    coverage: number;
    scored: number;
    expected: number;
    weakest: string | null;
    weight: number;
    children: OrgNodeScore[];
}

export interface ScoreTree extends OrgNodeScore {
    /** Null when the node has no score now or had none a period ago. */
    delta: number | null;
    /** `[instant, score]`; an instant with nothing scored has no point. */
    sparkline: [number, number][];
}

export interface ManualExperiment {
    id: string;
    experiment_name: string;
    exercise_type: string;
    executed_at_ns: number;
    hypothesis: string;
    method: string;
    outcome_status: string;
    hypothesis_met: boolean | null;
    findings: string | null;
    action_items: unknown;
    target_system: string | null;
    target_environment: string | null;
    blast_radius: string | null;
    recovery_time_s: number | null;
    duration_s: number | null;
    origin: string;
    entered_by: string;
    entered_at_ns: number;
    attestation: string;
    status: 'draft' | 'submitted' | 'verified' | 'rejected';
    reviewed_by: string | null;
    reviewed_at_ns: number | null;
    review_note: string | null;
    renewal_due_ns: number | null;
    framework_refs: string[] | null;
    /** The plan scenarios of RTS 2024/1774 the record names; absent before schema v26. */
    scenarios?: string[] | null;
    batch_id: string | null;
    content_hash: string;
    /** The planned RTO and RPO, and the actual RPO, in seconds. */
    rto_target_s?: number | null;
    rpo_target_s?: number | null;
    rpo_measured_s?: number | null;
    /** True complete, false loss or corruption found, null not checked. */
    data_verified?: boolean | null;
    participants?: ManualParticipant[] | null;
    /** The plan the record fulfils once it is verified. */
    plan_id?: string | null;
    hash_version?: number | null;
    /** `low`, `medium`, `high` or `critical`. */
    findings_severity?: string | null;
    /** Who ran the test, and whether `internal` or `external`. */
    tester?: string | null;
    tester_kind?: string | null;
    /** The TLPT block of a record of type `tlpt`. */
    tlpt_attestation_ref?: string | null;
    tlpt_attested_at_ns?: number | null;
    tlpt_summary_ref?: string | null;
}

/** Who ran a test: `internal` or `external`. */
export interface ManualTester {
    name: string;
    kind: string;
}

/** The TLPT facts of a record: the attestation and the test summary report. */
export interface ManualTlpt {
    attestation_ref: string | null;
    attested_at_ns: number | null;
    summary_report_ref: string | null;
}

/** What retested an action: a `run` by its id, or a `record` by its id. */
export interface ManualRetest {
    kind: string;
    id: string;
}

export interface ManualParticipant {
    name: string;
    role?: string | null;
}

/** One step of the timeline of an exercise. */
export interface ManualStep {
    ordinal?: number;
    title: string;
    actor?: string | null;
    started_at_ns?: number | null;
    ended_at_ns?: number | null;
    /** `done`, `failed` or `skipped`. */
    result?: string | null;
    note?: string | null;
}

/** One action of an exercise, with the person who owns it. */
export interface ManualAction {
    id?: string;
    ordinal?: number;
    title: string;
    owner: string;
    due_at_ns?: number | null;
    ticket?: string | null;
    /** `open`, `done` or `dropped`; set by the store. */
    status?: string;
    /** `low`, `medium`, `high` or `critical`. */
    severity?: string | null;
    /** What retested it, as the page sends it. */
    retest?: ManualRetest | null;
    /** What retested it, as the store keeps it. */
    retest_kind?: string | null;
    retest_id?: string | null;
}

/** What an exercise tested: `function`, `entity`, `registry`, `run` or `gameday`. */
export interface ManualLink {
    ordinal?: number;
    kind: string;
    linked_id: string;
    label?: string | null;
}

export interface ManualSignOffRow {
    id: string;
    role: string;
    signed_by: string;
    signed_at_ns: number;
    decision: 'approved' | 'rejected';
    note: string | null;
    signed_hash: string;
}

/** The answer to a sign-off: where the record stands now. */
export interface ManualSignOffResult {
    ok: boolean;
    status: ManualExperiment['status'];
}

export interface ManualAuditProblem {
    table: string;
    row: string;
    field: string | null;
    problem: string;
}

/** `GET /api/manual/experiments/{id}/audit/verify`, and the verify of a plan. */
export interface ManualVerdict {
    experiment_id?: string;
    plan_id?: string;
    ok: boolean;
    chain_valid: boolean;
    hash_version?: number;
    legacy_rows: number;
    problems: ManualAuditProblem[];
}

/** A planned manual exercise, as `GET /api/manual/plans` lists it. */
export interface ManualPlan {
    id: string;
    name: string;
    exercise_type: string;
    target_system: string | null;
    target_environment: string | null;
    function_id: string | null;
    scope: string | null;
    owner: string;
    planned_at_ns: number | null;
    due_at_ns: number;
    interval_days: number | null;
    rto_target_s: number | null;
    rpo_target_s: number | null;
    status: 'planned' | 'fulfilled' | 'cancelled';
    created_by: string;
    created_at_ns: number;
    updated_by: string | null;
    updated_at_ns: number | null;
}

/** One row of the audit trail of a record or a plan. */
export interface ManualAuditEntry {
    id: string;
    action: string;
    changed_by: string;
    changed_at_ns: number;
}

/** `GET /api/manual/plans/{id}`: the plan and its audit trail. */
export interface ManualPlanDetail {
    plan: ManualPlan;
    audit: ManualAuditEntry[];
}

/** The body of `POST /api/manual/plans`, and of `PATCH /api/manual/plans/{id}`
    with `updated_by` for `created_by`: a field sent as `null` is cleared. */
export interface ManualPlanInput {
    name: string;
    exercise_type: string;
    target_system: string | null;
    target_environment: string | null;
    function_id: string | null;
    scope: string | null;
    owner: string;
    planned_at_ns: number | null;
    due_at_ns?: number;
    interval_days: number | null;
    rto_target_s: number | null;
    rpo_target_s: number | null;
    created_by?: string;
    updated_by?: string;
}

/** The body of `POST /api/manual/import`. */
export interface ManualImportInput {
    label?: string | null;
    records: unknown[];
}

export interface ManualAuditRow {
    id: string;
    experiment_id: string;
    changed_by: string;
    changed_at_ns: number;
    action: string;
    diff: unknown;
    prev_hash: string | null;
    new_hash: string;
}

export interface EvidenceAttachment {
    id: string;
    experiment_id: string;
    kind: string;
    uri: string;
    label: string | null;
    file_hash: string | null;
    /** The type read from the bytes of a file, and its size; null for a link. */
    media_type?: string | null;
    size_bytes?: number | null;
    added_by: string;
    added_at_ns: number;
}

export interface ManualDetail {
    experiment: ManualExperiment;
    audit: ManualAuditRow[];
    attachments: EvidenceAttachment[];
    steps?: ManualStep[];
    actions?: ManualAction[];
    links?: ManualLink[];
    signoffs?: ManualSignOffRow[];
}

export interface ManualRecordInput {
    experiment_name: string;
    exercise_type: string;
    executed_at_ns: number;
    hypothesis: string;
    method: string;
    outcome_status: string;
    hypothesis_met?: boolean | null;
    findings?: string | null;
    target_system?: string | null;
    target_environment?: string | null;
    blast_radius?: string | null;
    recovery_time_s?: number | null;
    duration_s?: number | null;
    entered_by: string;
    attestation: string;
    renewal_due_ns?: number | null;
    framework_refs?: string[];
    /** Plan scenario ids of RTS 2024/1774, such as `premises_loss`. */
    scenarios?: string[];
    rto_target_s?: number | null;
    rpo_target_s?: number | null;
    rpo_measured_s?: number | null;
    data_verified?: boolean | null;
    participants?: ManualParticipant[];
    steps?: ManualStep[];
    /** The actions with owners: from schema v22 on, the actions of a record. */
    actions?: ManualAction[];
    links?: ManualLink[];
    plan_id?: string | null;
    findings_severity?: string | null;
    tester?: ManualTester | null;
    tlpt?: ManualTlpt | null;
}

// --- auth (tumultd session API) ---------------------------------------------

export type Role = 'viewer' | 'operator' | 'approver' | 'admin';

/** `POST /api/auth/login` 200 body. */
export interface LoginResponse {
    username: string;
    role: Role;
    must_change: boolean;
}

/**
 * `GET /api/me` — always 200. `auth_required: false` means the daemon has no
 * users (open local mode); the UI then behaves as if auth did not exist.
 */
export interface MeResponse {
    auth_required: boolean;
    authenticated: boolean;
    username?: string;
    role?: Role;
    must_change?: boolean;
    env_scopes?: string[];
    /**
     * Only a demo has it: true while admin signs in with the known password.
     * A demo takes any password, and asks for no change of it.
     */
    demo_sign_in?: boolean;
}

// --- admin: user management (tumultd admin API, Admin role) -------------------

/** `GET /api/users` row — never carries the password hash. */
export interface AdminUser {
    id: string;
    username: string;
    role: Role;
    must_change: boolean;
    disabled: boolean;
    created_at_ns: number;
    env_scopes: string[];
}

/** `POST /api/users` 201 body — `one_time_password` only when no password was supplied. */
export interface CreateUserResponse {
    id: string;
    username: string;
    role: Role;
    must_change: boolean;
    one_time_password?: string;
}

/** The alerts to list: the open ones, or the others. */
export type AlertState = 'open' | 'past';

/** What another tool sent of one alert, for Operator and up. */
export interface AlertSent {
    labels: Record<string, string>;
    description: string | null;
    runbook_url: string | null;
    source_url: string | null;
}

/** An alert of another tool. Its texts come from outside. */
export interface Alert {
    id: string;
    source: 'alertmanager' | 'grafana' | 'signoz' | 'dynatrace';
    environment: string;
    fingerprint: string;
    name: string;
    service: string | null;
    severity: string | null;
    summary: string | null;
    started_at_ns: number;
    resolved_at_ns: number | null;
    /** `unknown`: no connector reads it any more, so nobody can tell if it ended. */
    state: AlertState | 'unknown';
    first_seen_ns: number;
    last_seen_ns: number;
    /** How many messages told of it: 0 when only a connector found it. */
    notices: number;
    /** The connector that found it in its tool; null when only messages told of it. */
    connector: string | null;
    /** When that connector last found it. */
    confirmed_ns: number | null;
    /** The run it was noticed in, with the time from the fault to the alert. */
    run: { id: string; name: string | null; detected_after_ns: number } | null;
    /** The test it leads to. `null` for one that came during a run. */
    test: AlertTest | null;
    sent: AlertSent | null;
}

/** Whether Tumult can make a test of an alert, and else why not. */
export type AlertTest =
    | { can_make: true; suggestion: string; candidate: string; summary: TestSummary }
    | {
          can_make: false;
          why_not: string;
          what_to_do: string;
          suggestion?: string;
          put_away?: PutAway;
      };

/** That a person put a suggestion away, and why. */
export interface PutAway {
    reason: string;
    actor: string;
    at_ns: number;
}

/** One kind of alert on one service, and the test that repeats it. */
export interface AlertSuggestion {
    id: string;
    service: string;
    environment: string;
    symptom: string;
    /** What the alerts say of the service, such as "it went down". */
    says: string;
    alerts: {
        alerts: number;
        open: number;
        /** The incidents of incident tools that show the same. */
        incidents: number;
        open_incidents: number;
        /** The newest of them, at most three. */
        incidents_named: { owner: string; reference: string }[];
        first_started_at_ns: number;
        last_started_at_ns: number;
        /** Text of others, the newest first. */
        names: string[];
        more_names: number;
    };
    /** Put away before, and an alert came since. */
    came_back: boolean;
    put_away: PutAway | null;
    /** Absent for one that is put away. */
    test?: {
        candidate: string;
        function: string;
        summary: TestSummary;
        blast_radius: string;
        on_a_service: string | null;
        reads: SecretRead[];
    };
}

/** `GET /api/alerts/suggestions`. */
export interface AlertSuggestions {
    suggestions: AlertSuggestion[];
    total: number;
    put_away: AlertSuggestion[];
    /** How many kinds of alert lead to no test. */
    without_a_test: number;
}

/** How the receiver of alerts is: `off` with no token, `unknown` before the first alert. */
export interface AlertReceiver {
    state: 'off' | 'unknown' | 'degraded' | 'up';
    last_notice_ns: number | null;
}

/** `GET /api/alerts`. */
export interface AlertList {
    count: number;
    alerts: Alert[];
    truncated: boolean;
    view: 'full' | 'outline';
    receiver: AlertReceiver;
}

/** How a connector, or one feed of it, is: `unknown` before the first try. */
export type ConnectorState = 'unknown' | 'degraded' | 'up';

/** One thing a connector does: a feed it reads, or `runs` that it sends back. */
export interface ConnectorFeed {
    feed: string;
    state: ConnectorState;
    /** The end of the last window that was read. */
    read_to_ns: number | null;
    last_good_ns: number | null;
    last_try_ns: number | null;
    next_try_ns: number | null;
    /** How many facts the last good try brought; for `runs`, all that were sent. */
    facts: number | null;
    note: string | null;
    /** Why the last try failed, for Operator and up. */
    problem: string | null;
}

/** A tool of others that Tumult reads. */
export interface Connector {
    name: string;
    kind: string;
    environment: string;
    state: ConnectorState;
    feeds: ConnectorFeed[];
}

/** `GET /api/connectors`. */
export interface ConnectorList {
    /** `not_taken`: the operator named a file that breaks a rule. */
    file: 'none' | 'not_taken' | 'taken';
    view: 'full' | 'outline';
    connectors: Connector[];
}

/** One hourly series that a connector reads of a service. */
export interface OutsideSeries {
    environment: string;
    service: string;
    /** The name of the connector. */
    source: string;
    /** What was measured, such as `p99_ns`. */
    series: string;
    /** The numbers are made up, in a demo only. */
    made_up: boolean;
}

/** A run of Tumult in the time of something odd: a time, never a cause. */
export interface RunBeside {
    id: string;
    name: string | null;
    target: string | null;
    started_ns: number;
    ended_ns: number;
}

/** Hours that are not like the same hours of the weeks before. */
export interface OddHours extends OutsideSeries {
    from_ns: number;
    to_ns: number;
    direction: 'above' | 'below';
    value: number;
    usual: number;
    /** How far off the usual a typical hour is, as a share of it. */
    spread: number;
    runs: RunBeside[];
    more_runs: number;
}

/** Whether a series reaches its limit in the next seven days. */
export type ReachState = 'past' | 'expected' | 'possible' | 'no';

/** The next seven days of a series, by its worst hour of each day. */
export interface SeriesAhead extends OutsideSeries {
    last: number;
    days: { day_ns: number; low: number; expected: number; high: number }[];
    model: string;
    /** The threshold of an SLO on the service. */
    limit: { value: number; slo: string } | null;
    reach: { state: ReachState; day_ns: number | null } | null;
}

/** One service of `GET /api/metrics/services`. */
export interface ServiceRow {
    name: string;
    environments: string[];
    /** The busiest first. */
    routes: string[];
    more_routes: number;
}

/** `GET /api/metrics/services`: the services that answered requests. */
export interface ServiceList {
    range: string;
    services: ServiceRow[];
    /** Why the server cannot list them, and what to do. */
    notice: string | null;
}

/** `GET /api/forecast?service=`: a number of a service, and its forecast
    unless the horizon was 0. */
export interface ServiceSeries {
    unit: 'nanoseconds' | 'per_second' | 'ratio' | null;
    step_ns: number;
    from_ms: number;
    to_ms: number;
    series: {
        ts: number[];
        observed: (number | null)[];
        median?: (number | null)[];
        bands?: { level: number; lower: (number | null)[]; upper: (number | null)[] }[];
    };
    forecast: { context_points: number; insufficient_history: boolean } | null;
    provenance: ForecastProvenance | null;
}

/** What the readings in the time of a run did against the band from before it. */
export type RunWent =
    'above' | 'below' | 'stayed' | 'too_short' | 'no_readings' | 'too_little_history';

/** One run of `GET /api/forecast/runs`. */
export interface RunBand {
    id: string;
    name: string | null;
    start_ms: number;
    end_ms: number;
    went: RunWent;
    readings: number;
    outside: number;
    /** The reading farthest from the band, or the highest when none left it.
        `other_runs`: how many more runs were on at that time. */
    farthest: {
        ts_ms: number;
        value: number;
        lower: number;
        upper: number;
        other_runs: number;
    } | null;
    band: {
        ts: number[];
        median: (number | null)[];
        lower: (number | null)[];
        upper: (number | null)[];
    } | null;
    provenance: ForecastProvenance | null;
}

/** `GET /api/forecast/runs`: the runs in whose time a number of a service left
    its band, then the newest. */
export interface RunBands {
    step_ns: number;
    runs: RunBand[];
    more_runs: number;
}

/** `GET /api/odd-behaviour`. */
export interface OddBehaviour {
    as_of_ns: number;
    /** `silent`: the series whose newest hour is more than 3 hours old. */
    compared: { series: number; hours: number; hours_not_judged: number; silent: number };
    odd_total: number;
    odd: OddHours[];
    ahead: SeriesAhead[];
    too_little: (OutsideSeries & { hours: number; hours_missing: number })[];
}

/** The test to run before a service passes its limit, or why there is none.
    With `run_again` a run did it already, so its experiment is there. */
export type ExpectedTest =
    | { can_make: true; candidate: string; summary: TestSummary }
    | { can_make: false; why_not: string; what_to_do: string; run_again?: true };

/** `GET /api/alerts/expected`: the services that are expected to pass their
    limit in seven days, the soonest first. */
export interface ExpectedLimits {
    as_of_ns: number;
    expected: (SeriesAhead & { test: ExpectedTest })[];
    /** How many services have a forecast and a limit, a forecast only, and are
        past their limit already. */
    with_limit: number;
    without_limit: number;
    past: number;
    /** Whether a tool sent hourly numbers at all. */
    has_hours: boolean;
}

/** A symptom that a text about an incident may speak of. */
export interface CauseProposal {
    symptom: string;
    says: string;
    words: string[];
    /** The sentence it comes from: text of others. */
    sentence: string;
    under_a_cause: boolean;
    sentences: number;
}

/** What the read of a text found. Nothing of it is stored. */
export interface CausesRead {
    text_sha256: string;
    proposals: CauseProposal[];
}

/** A cause that a person confirmed. */
export interface IncidentCause {
    symptom: string;
    /** `null` for a symptom that this build does not know. */
    says: string | null;
    words: string[];
    from_a_text: boolean;
    confirmed_by: string;
    confirmed_at: string;
}

/** A missing test, with the id of its page. */
export interface TestToMake {
    candidate: string;
    environment: string;
    summary: TestSummary;
}

/** The test of one cause on one service. */
export type CauseTest = { service: string; symptom: string; says: string } & (
    | { state: 'tested'; at_ns: number }
    | { state: 'missing'; tests: TestToMake[] }
    | { state: 'run_again' }
    | { state: 'no_test'; why_not: string; what_to_do: string }
);

/** `GET /api/incidents/{lei}/{ref}/causes`. */
export interface IncidentCauses {
    causes: IncidentCause[];
    services: string[];
    tests: CauseTest[];
    /** Why no test is looked for: nobody can tell if the incident is over, or
        its tool took it back. */
    no_test: { why_not: string; what_to_do: string } | null;
    symptoms: { symptom: string; says: string }[];
}

/** The filters of `GET /api/alerts`; an empty one is left out. */
export interface AlertQuery {
    state?: AlertState;
    source?: Alert['source'];
    service?: string;
    environment?: string;
    range?: string;
    run?: string;
}

/** `GET /api/tokens` row — never carries the token hash. */
export interface ApiToken {
    id: string;
    user_id: string;
    username: string | null;
    name: string;
    created_at_ns: number;
    last_used_at_ns: number | null;
    revoked: boolean;
    expires_at_ns: number | null;
    kind: TokenKind;
    /** The one environment of a token for alerts, `null` for every other. */
    environment: string | null;
}

/** What a token opens: the API, MCP, or only the receiver of alerts. */
export type TokenKind = 'api' | 'mcp' | 'alerts';

/** `POST /api/tokens` 201 body — `token` is the plaintext, returned exactly once. */
export interface CreateTokenResponse {
    id: string;
    token: string;
    expires_at_ns: number | null;
}

/** `GET /api/webhooks` row — never carries the HMAC secret. */
export interface Webhook {
    id: string;
    name: string;
    url: string;
    events: string[];
    enabled: boolean;
    created_by: string | null;
    created_at_ns: number;
}

/** `POST /api/webhooks` 201 body — `secret` is returned exactly once. */
export interface CreateWebhookResponse extends Webhook {
    secret: string;
}

/** `GET /api/events` row — one cross-run audit event (hash-chained). */
export interface RunEvent {
    run_id: string;
    at_ns: number;
    event: string;
    detail: string | null;
    actor: string | null;
    prev_hash: string | null;
    new_hash: string | null;
    definition_name: string | null;
}

/** `GET /api/gamedays` row — campaign metadata. */
export interface GameDayEntry {
    id: string;
    name: string;
    content_hash: string;
    registered_at_ns: number;
    registered_by: string | null;
}

/** `GET /api/gamedays/{id}` — the parsed campaign plan. */
export interface GameDayDetail {
    id: string;
    title: string;
    description: string | null;
    tags: string[];
    regulatory: {
        frameworks: string[];
        requirements: { id: string; description: string; evidence: string }[];
    } | null;
    scoring: { pass_threshold: number; mttr_target_s: number; recovery_required: boolean };
    /** How the day is held; absent or `null` when the GameDay has no plan. */
    plan?: DayPlan | null;
    /** The environment to fill in; missing from a daemon before 3.1.2. */
    suggested_environment?: string | null;
    experiments: {
        path: string;
        compliance_maps: string[];
        registry_id: string;
        name: string | null;
    }[];
    registered_at_ns: number;
    registered_by: string | null;
}

/** How the day of a GameDay is held, as the GameDay keeps it. */
export interface DayPlan {
    /** RFC 3339 with an offset. */
    starts_at?: string;
    duration_min?: number;
    location?: string;
    aim?: Medal;
    teams: string[];
    roles: { role: string; who: string }[];
    agenda: { at_min: number; title: string }[];
}

/** A medal of a GameDay campaign; gold is the bar. */
export type Medal = 'gold' | 'silver' | 'bronze';

/** The lowest overall score of each medal, best first. */
export interface MedalTier {
    tier: Medal;
    from: number;
}

/** The parts of the score of a GameDay campaign, as `tumult gameday run` weighs them. */
export interface GameDayScore {
    overall: number;
    pass_rate: number | null;
    recovery_compliance: number | null;
    /** `null` when a declared load did not run: not measured. */
    load_impact_tolerance: number | null;
    compliance_coverage: number;
}

/** One step of a campaign on the scoreboard. */
export interface ScoreboardStep {
    run_id: string;
    experiment: string | null;
    state: string;
    verdict: 'pass' | 'fail' | 'no_evidence' | 'not_run';
    recovery: 'within' | 'late' | 'not_back' | 'not_measured' | 'not_watched';
    recovery_s: number | null;
    target_s: number | null;
    team: string;
}

/** Where a GameDay campaign ran. */
export type CampaignSource = 'cli' | 'daemon';

/** One campaign on the scoreboard: a finished one has a score. */
export interface ScoreboardCampaign {
    run_id: string;
    state: string;
    queued_at_ns: number;
    ended_at_ns: number | null;
    env: string | null;
    /** Where it ran: `cli` for `tumult gameday run`, else `daemon`. A
     *  daemon before 3.1.0 leaves it out. */
    source?: CampaignSource;
    score: GameDayScore | null;
    tier: Medal | null;
    /** The share of the plan whose steps ran; `score.overall` is the score of the steps times it. */
    reached?: number | null;
    /** Where a campaign that stopped did so, such as `stopped after 2 of 3 steps`. */
    stopped?: string | null;
    to_bar: number | null;
    delta: number | null;
    best: boolean;
    earned: string[];
    steps: ScoreboardStep[];
}

/** An achievement of a GameDay, and whether and when it was first earned. */
export interface Achievement {
    id: string;
    title: string;
    how: string;
    earned: boolean;
    times: number;
    first_run_id: string | null;
    first_at_ns: number | null;
}

/** `GET /api/gamedays/{id}/scoreboard`. */
export interface GameDayScoreboard {
    bar: number;
    tiers: MedalTier[];
    campaigns: ScoreboardCampaign[];
    best_run_id: string | null;
    achievements: Achievement[];
}

/** The score of one campaign on the board. */
export interface BoardScore {
    run_id: string;
    overall: number;
    tier: Medal | null;
    /** Where a campaign that stopped did so. */
    stopped?: string | null;
    ended_at_ns: number | null;
}

/** One GameDay on the board. */
export interface BoardGameDay {
    id: string;
    name: string;
    /** When the planned day starts, RFC 3339, if the GameDay has a plan. */
    starts_at?: string | null;
    /** The medal the teams aim for. */
    aim?: Medal | null;
    campaigns: number;
    /** Where its campaigns ran, sorted. A daemon before 3.1.0 leaves it out. */
    sources?: CampaignSource[];
    active: boolean;
    latest: BoardScore | null;
    best: BoardScore | null;
    delta: number | null;
    achievements: number;
    achievements_total: number;
}

/** One team on the leaderboard. */
export interface BoardTeam {
    rank: number;
    team: string;
    gamedays: number;
    steps: number;
    passed: number;
    failed: number;
    recovered_in_time: number;
    points: number;
}

/** `GET /api/gamedays/board`. */
export interface GameDayBoard {
    bar: number;
    tiers: MedalTier[];
    points: { played: number; passed: number; recovered_in_time: number };
    gamedays: BoardGameDay[];
    teams: BoardTeam[];
    /** Every achievement a campaign can earn, and how. */
    achievements?: { id: string; title: string; how: string }[];
}

/** `POST /api/gamedays/validate` response. */
export interface ValidateGameDayResponse {
    valid: boolean;
    gameday_registry_id: string;
    experiments: { path: string; registry_id: string }[];
    /** Each file in an older form, and what to write now. Missing from a daemon before 3.1.2. */
    warnings?: PlanWarning[];
}

/** `GET /api/schedules` row (plus the joined definition name). */
export interface Schedule {
    id: string;
    name: string;
    registry_id: string;
    definition_name: string | null;
    interval_s: number;
    vars_json: string | null;
    env: string;
    target: string | null;
    enabled: boolean;
    next_run_at_ns: number;
    last_run_at_ns: number | null;
    last_run_id: string | null;
    /** Missing from a daemon before 3.1.2, and in the answer to a new schedule. */
    last_run_state?: RunExecState | null;
    created_by: string | null;
    created_at_ns: number;
}

// --- UI execution: run registry + runs (tumultd run-control API) ------------

/**
 * `runs.state` values. Active (can still transition): queued / validating /
 * running / stopping / pending_approval (T10); everything else is terminal,
 * including T10's `rejected` (an approver refused) and `expired` (approval TTL
 * lapsed). (`RunState` above is already taken by the score-freshness enum.)
 */
export type RunExecState =
    | 'queued'
    | 'validating'
    | 'running'
    | 'stopping'
    | 'pending_approval'
    | 'passed'
    | 'deviated'
    | 'failed'
    | 'aborted'
    | 'orphaned'
    | 'rollback_pending'
    | 'rejected'
    | 'expired';

/** `POST /api/runs/{id}/retry-rollback`: how the rollback went. `note` says
    what nobody could check, or who closed the run and what may be left. */
export interface RetriedRollback {
    run_id: string;
    rollback: 'completed' | 'closed' | 'still pending';
    note?: string;
    reason?: string;
}

/** `GET /api/registry` row. */
export interface RegistryEntry {
    id: string;
    name: string;
    content_hash: string;
    registered_at_ns: number;
    registered_by: string | null;
    /** The draft it is, when no person registered it. */
    draft?: { id: string; version: number; environment: string } | null;
}

/** A step of a draft: the arguments it sets and where each came from. */
export interface DraftStep {
    function: string;
    arguments: { name: string; value: string; source: string }[];
}

/** One version of a draft. */
export interface DraftVersion {
    version: number;
    registry_id: string;
    content_hash: string;
    drafted_at_ns: number;
}

/** What a suggested test does, as the daemon tells it everywhere. */
export interface TestSummary {
    /** Such as "Freeze shop for 4 seconds". */
    does: string;
    /** Such as "It must be back within 10 seconds." */
    passes: string;
    steps: string[];
}

/** A secret that a test reads of the server when it runs: its names, and never
    its value. `what_to_do` is there when the tool policy does not list it. */
export interface SecretRead {
    secret: string;
    from: 'variable' | 'file';
    /** The name of the variable, or the path of the file. */
    name: string;
    listed: boolean;
    says: string;
    what_to_do: string | null;
}

/** What a suggested test and the draft of it both say. */
export interface SuggestedTest {
    name: string;
    environment: string;
    target: string | null;
    definition_toon: string;
    candidate: string;
    reasons: {
        /** Missing from a draft that was made before 3.1.4. */
        summary?: TestSummary;
        function: string;
        why: { rule: string; says: string; inputs: Record<string, string> }[];
        proves: { hypothesis: string; probe: string };
        blast_radius: string;
        fault: DraftStep;
    };
    tier: string | null;
    bound: boolean | null;
    reads: SecretRead[];
    next: string[];
}

/** `GET /api/candidates/{id}`: a suggested test that nobody made a draft of
    to look at it. `drafts` are those that were made of it. */
export interface CandidateDetail extends SuggestedTest {
    drafts: { id: string; says: string }[];
}

/** `GET /api/drafts/{id}`: a draft of an experiment with its reasons.
    `client` is the name the client of an agent gave itself. */
export interface DraftDetail extends SuggestedTest, DraftVersion {
    id: string;
    kind: string;
    drafted_by: string;
    client: string | null;
    versions: DraftVersion[];
    /** The number of the newest text; the shown one can be older. */
    newest_version: number;
    came_of_it: DraftOutcome;
}

/** `POST /api/drafts`: the draft, or why the daemon would not run it. */
export type MadeDraft = ({ valid: true } & DraftDetail) | { valid: false; error: string };

/** What came of a draft: its runs, the open risks that rest on them, and the
    re-test of the last run that broke something. */
export interface DraftOutcome {
    says: string;
    runs: {
        run_id: string;
        version: number;
        state: RunExecState;
        experiment_id: string | null;
        queued_at_ns: number;
        ended_at_ns: number | null;
    }[];
    risks: { id: string; rule: string; severity: string; title: string }[];
    retest: { of_run: string; state: 'due' | 'held'; by_run: string | null } | null;
}

/** `GET /api/registry/{id}` — one definition including the TOON source. */
export interface RegistryDefinition extends RegistryEntry {
    definition_toon: string;
}

/** One method/rollback/probe step in a dry-run plan. `timeout_s` lives on
    the provider for most provider types; both spots are tolerated. */
export interface DryRunStep {
    name: string;
    activity_type: string;
    provider: { type?: string; timeout_s?: number | null; [key: string]: unknown };
    timeout_s?: number | null;
    [key: string]: unknown;
}

/** `POST /api/runs/dry-run` plan (valid:true). Only the fields the UI
    renders are typed in detail; the rest ride along. */
export interface DryRunPlan {
    title: string;
    description: string;
    tags: string[];
    estimate: {
        expected_outcome?: string;
        expected_recovery_s?: number | null;
        confidence?: string | null;
        rationale?: string | null;
    } | null;
    baseline: unknown;
    hypothesis: { title: string; probes: DryRunStep[] } | null;
    guards: unknown;
    method: DryRunStep[];
    rollbacks: DryRunStep[];
    /** The rollbacks run only once the method started. */
    rollbacks_only_after_method: boolean;
    controls: unknown;
    regulatory: unknown;
    blast_radius: string | null;
    scope: DryRunScope;
}

/**
 * The dry-run plan's blast-radius summary (`plan.scope`): the declared note,
 * the actions with their target-identifying arguments, the guards and
 * the concurrent-fault cap. Always present — nulls/empty when undeclared.
 */
export interface DryRunScope {
    blast_radius: string | null;
    actions: {
        step: string;
        provider: string;
        action: string;
        targets: Record<string, unknown>;
    }[];
    guards: {
        name: string;
        probe: string;
        min_breaches: number;
        back_within_s?: number | null;
    }[];
    max_concurrent_faults: number | null;
    /** Nothing in the plan can act. A plan with no fault action can still have
     * a rollback, a control or a load. */
    only_measures: boolean;
    /** The target the definition declares; null without one. */
    target: { system: string; environment: string | null } | null;
    /** The different targets the steps aim at, and how many steps act and name none. */
    affects: {
        targets: { name: string; namespace: string | null }[];
        steps_without_target: number;
    };
}

/** One node of the Star Map that depends on a target. */
export interface MapDependant {
    id: string;
    kind: StarKind;
    label: string;
    /** 1 when it depends on the target directly. */
    hops: number;
    /** The node through which it depends on the target; null when directly. */
    through: string | null;
}

/** One node of the Star Map with the name of a target. */
export interface TargetNode {
    id: string;
    kind: StarKind;
    label: string;
    total: number;
    direct: number;
    /** The depth at which a focus on this node shows the others. */
    depth: number;
    /** The environment the map can be opened in; null for every one. */
    map_env: string | null;
    /** The nearest ones; `total` counts them all. */
    dependants: MapDependant[];
}

/** `GET /api/starmap/dependants`: what depends on each target. */
export interface MapDependants {
    as_of_ns: number;
    range: string;
    env: string | null;
    /** A source table was longer than its row limit; the answer is incomplete. */
    truncated: boolean;
    /** The nodes of a target, the one with the most dependants first; none when it is not on the map. */
    targets: { target: string; nodes: TargetNode[] }[];
}

/** One rule that says no to a plan: what it stops, and why. */
export interface DryRunRefusal {
    rule: string;
    reason: string;
    /** `run`: the run would not start. `approval`: its approval is held as things are now. */
    stops: 'run' | 'approval';
}

/** What a fault of a plan lacks: a person is warned, an agent is refused.
    `definition.old_form` is of the file, and stops no one. */
export interface PlanWarning {
    rule: string;
    reason: string;
}

export type DryRunResponse =
    | {
          valid: true;
          registry_id: string;
          plan: DryRunPlan;
          allowed: boolean;
          refusals: DryRunRefusal[];
          /** Whether a run waits for an approval; null when it would not start. */
          needs_approval?: boolean | null;
          /** Missing from a daemon before 3.1.2. */
          warnings?: PlanWarning[];
          /** A line for each step under an entry of the operator. */
          operator_steps?: string[];
          execution_hash?: string;
          binding_hash?: string;
          execution_context?: {
              env: string;
              target?: string | null;
              tier?: string;
              error?: string | null;
              /** Why no one could approve the run, or null when an approval could. */
              cannot_approve?: CannotApprove | null;
              /** Why the one who asks could not approve the run themselves; null when they could. */
              needs_another_person?: string | null;
              daemon_environment?: string | null;
              /** Who allowed the test of a run that needs no approval; null for any other. */
              starts_alone?: string | null;
              /** Missing from a daemon before 3.1.2; null when its list can not be read. */
              binding?: PlanAllowance | null;
          } | null;
      }
    | { valid: false; error: string; refusals?: DryRunRefusal[] };

/** Whether an admin allowed a plan in an environment and on a target, and what that changes. */
export interface PlanAllowance {
    allowed_here: boolean;
    /** The tier of a run once an admin allowed the plan here. */
    tier: 'T0' | ApprovalTier;
    /** Whether a person still approves each run then. */
    needs_approval: boolean;
    /** Who then approves each run; null when none waits. */
    approver_role: Role | null;
    /** Why the one who asks could not approve such a run; null when they could. */
    needs_another_person: string | null;
    /** What of the test keeps a run waiting, each with what to change. */
    stops: string[];
    /** How the fault ends of a run that starts at once, such as `the test undoes its fault`. */
    ends: string | null;
    /** What changed since an admin allowed the test here; null when nobody did. */
    changed: string[] | null;
    /** The setting that is missing when nobody said what kind of server this is. */
    how_to_start_alone: string | null;
    /** The list is a file that only the operator of the server changes. */
    kept_by_operator: boolean;
    you_may_change: boolean;
}

/** The run that a person means: a test, its values, and where it goes. */
export interface PlannedRun {
    registry_id: string;
    vars: Record<string, string>;
    env: string;
    target?: string;
}

/** One allowed test of `GET /api/bindings`. */
export interface AllowedTest {
    /** Null for a line that the operator wrote: nobody can remove it here. */
    id: string | null;
    name: string | null;
    registry_id: string | null;
    version: string | null;
    env: string;
    target: string | null;
    bound_by: string | null;
    bound_at_ns: number | null;
    /** It was allowed with an API token, and not by a person who signed in. */
    with_token: boolean;
    /** The values that fill the test. None for a line of 3.1.2 or of the operator. */
    vars?: Record<string, string>;
}

/** `GET /api/bindings`. */
export interface AllowedTests {
    count: number;
    bindings: AllowedTest[];
    kept_by_operator: boolean;
    you_may_change: boolean;
    daemon_environment: string | null;
    how_to_start_alone: string | null;
}

/** `GET /api/runs` / `GET /api/runs/{id}` run row. */
export interface RunRow {
    id: string;
    registry_id: string;
    state: RunExecState;
    /** Campaign parent when this run is a gameday child (schema v12). */
    gameday_id?: string | null;
    /** A JSON object: the vars of a run, or `env` of a campaign parent; null without either. */
    params_json: Record<string, unknown> | null;
    experiment_id: string | null;
    rollback_status: string | null;
    error: string | null;
    queued_at_ns: number;
    started_at_ns: number | null;
    ended_at_ns: number | null;
    definition_name: string | null;
    /** The draft it is a run of; the detail of a run has it. */
    draft?: { id: string; version: number } | null;
}

/** `GET /api/runs/{id}` audit entry (oldest first). */
export interface RunAuditEntry {
    run_id: string;
    at_ns: number;
    event: string;
    detail: string | null;
    actor: string | null;
}

// --- T10: approval workflow --------------------------------------------------

export type ApprovalTier = 'T1' | 'T2' | 'T3';

/**
 * Approval request for a gated run — the shape embedded in
 * `GET /api/runs/{id}` (`approval.request`) and returned per row by
 * `GET /api/approvals`.
 */
export interface ApprovalRequest {
    run_id: string;
    state: string;
    queued_at_ns: number;
    /** The vars of the run as a JSON object, as in `RunRow`. */
    params_json: Record<string, unknown> | null;
    definition_name: string | null;
    tier: ApprovalTier;
    /** SHA-256 pin of the approved definition bytes (64 hex chars). */
    pin_hash: string;
    env: string;
    target: string | null;
    /** One. A run of a version before 3.1.2 may have asked for two. */
    quorum_required: number;
    /** The role that approves it: `admin` for tier T3, else `approver`. */
    approver_role: Role;
    /** Goes up each time a change bound the request again; 1 for a new one. */
    binding: number;
    /** Each tool the approval binds, with its digest; null on a request of an older version. */
    tools: Record<string, string> | null;
    requested_by: string;
    /** The one who reads the page asked for the run. Only while it waits. */
    asked_by_you?: boolean;
    /** Why the one who asked may not approve it, and what to do; null when they may. */
    needs_another_person?: string | null;
    /** Where the operator says that the daemon runs; null when they say nothing. */
    daemon_environment?: string | null;
    /** False when the request named no environment, and `env` is the default. */
    env_stated?: boolean;
    requested_at_ns: number;
    expires_at_ns: number;
    /** Null while pending; set once the request was consumed (run dispatched). */
    consumed_at_ns: number | null;
    break_glass: boolean;
    break_glass_by: string | null;
    break_glass_justification: string | null;
    approved_count: number;
}

/**
 * Why no approval can release a gated run, as the API says it: a reason a
 * client can act on (`expired`, `autopilot_policy` or `approvers`) and a hint in plain words that says what to do.
 */
export interface CannotApprove {
    reason: string;
    hint: string;
}

/** What a page showed of a request when its reader released the run. */
export interface ShownRequest {
    pin_hash: string;
    binding: number;
}

/** `GET /api/approvals` queue row: the embedded request, and whether an approval can release it. */
export type ApprovalQueueRow = ApprovalRequest & {
    cannot_approve?: CannotApprove | null;
    /** The schedule that asked for the run; null for any other run. */
    schedule_name?: string | null;
};

/** `GET /api/approvals`: the runs that wait. */
export interface ApprovalQueue {
    count: number;
    queue: ApprovalQueueRow[];
    /** Where the operator says that the daemon runs; null when they say nothing. */
    daemon_environment?: string | null;
    /** For an admin of every environment: a sentence for each name that does not say whether it is production. */
    environment_notes?: string[];
}

/** One approver decision, oldest first in `approval.decisions`. */
export interface ApprovalDecision {
    run_id: string;
    approver: string;
    /** `voided`: an approval that no longer counts, as the plan or a tool changed after it. */
    decision: 'approved' | 'rejected' | 'voided';
    note: string | null;
    decided_at_ns: number;
}

export interface RunDetail {
    run: RunRow;
    /** A line for each step under an entry of the operator, kept before the first
        step ran; null for a run that keeps no record of them. */
    operator_steps?: string[] | null;
    audit: RunAuditEntry[];
    /** T10: always present; `request` is null when the run never gated. */
    approval: {
        request: ApprovalRequest | null;
        decisions: ApprovalDecision[];
        /** Why no approval can release the waiting run; null when one can. */
        cannot_approve?: CannotApprove | null;
        /** What is known of the approver, or that an admin used break-glass, when no other person is known to have approved the run; else null. */
        note?: string | null;
    };
}

// --- Authoring: fault catalog + scaffold -------------------------------------

/** One argument of a catalog action: the one its manifest declares, else
    one its script reads. Every arg renders as a plain text input. */
export interface CatalogArg {
    name: string;
    required: boolean;
    description: string;
    /** The kind the manifest declares, such as "whole number"; absent
        when the manifest declares none. */
    kind?: string;
}

/** Where a check looks from: outside the service (black box), told by the
    service (grey box), inside its code (white box), or at nothing. */
export type Layer = 'black' | 'grey' | 'white' | 'none';

/** A single fault action or probe in the fault catalog. */
export interface CatalogAction {
    plugin: string;
    name: string;
    description: string;
    kind: 'action' | 'probe';
    /** Absent on an action, and on a probe whose plugin does not say it. */
    layer?: Layer;
    /** The rule in words, when the layer changes with the arguments. */
    layer_note?: string;
    args: CatalogArg[];
    /** Its manifest declares no argument, so a step of it takes none. */
    takes_no_arguments?: boolean;
}

/** A fault domain and the actions grouped under it. */
export interface CatalogDomain {
    domain: string;
    label: string;
    actions: CatalogAction[];
}

/** `GET /api/authoring/catalog` response. */
export interface CatalogResponse {
    action_count: number;
    domains: CatalogDomain[];
}

/** `POST /api/authoring/scaffold` request — mirrors the MCP
    `tumult_scaffold_experiment` tool's argument schema. `plugin` is optional
    when `action` is fully qualified as `plugin::action`. */
export interface ScaffoldRequest {
    plugin?: string;
    action: string;
    args: Record<string, string>;
    target: string;
    probe_url?: string;
    probe_expect?: string;
    title?: string;
}

/** `POST /api/authoring/scaffold` response. `validation_error` is present
    only when `valid` is false. */
export interface ScaffoldResponse {
    action: string;
    toon: string;
    valid: boolean;
    validation_error?: string;
}

/** `POST /api/runs/validate` response. The endpoint validates AND registers
    (content-hash deduped): `registered` is false when the same TOON was
    already in the registry. */
export type ValidateToonResponse =
    | {
          valid: true;
          registry_id: string;
          name: string;
          registered: boolean;
          /** What to write now in a file of an older form. Missing from a daemon before 3.1.2. */
          warnings?: PlanWarning[];
      }
    | {
          valid: false;
          error: string;
          /** Each rule that refuses the file. Missing when the file itself does not hold. */
          refusals?: PlanWarning[];
      };

// --- Passive risk scan and posture (`/api/risks`, `/api/posture`) ---------

export type RiskSeverity = 'low' | 'medium' | 'high' | 'critical';

export interface RiskSuppression {
    risk_id: string;
    reason: string;
    actor: string;
    at_ns: number;
    expires_at_ns: number | null;
}

/** One finding of the passive scanner. `id` is stable across scans. */
export interface Risk {
    id: string;
    rule: string;
    severity: RiskSeverity;
    rank: number;
    title: string;
    detail: string;
    target: string | null;
    environment: string | null;
    subject: string;
    recommended_kind: string | null;
    evidence: string[];
    suppression: RiskSuppression | null;
    /** Whether Tumult can make a test of it. Absent for who may not ask. */
    test?: { can_make: true } | { can_make: false; why_not: string; what_to_do: string };
}

export interface CoverageCell {
    kind: string;
    status: 'covered' | 'stale' | 'missing';
    runs: number;
    last_run_ns: number | null;
}

export interface TargetCoverage {
    target: string;
    environment: string | null;
    criticality: string | null;
    cells: CoverageCell[];
}

export interface KindCoverage {
    kind: string;
    covered: number;
    stale: number;
    missing: number;
    ratio: number;
}

export interface Coverage {
    kinds: string[];
    targets: TargetCoverage[];
    portfolio: KindCoverage[];
}

export interface RiskSummary {
    total: number;
    critical: number;
    high: number;
    medium: number;
    low: number;
    suppressed: number;
}

/** `POST /api/risks/{id}/recommend`: the test that would close a finding. */
export interface RiskTest {
    experiment: {
        registry_id: string;
        name: string;
        /** The draft that was made; null when the test is one that was there. */
        draft: { id: string; version: number } | null;
    };
}

/** `GET /api/risks` */
export interface RiskReport {
    as_of_ns: number;
    risks: Risk[];
    suppressed: Risk[];
    summary: RiskSummary;
    coverage: Coverage;
}

export interface PostureComponents {
    nfr: number | null;
    coverage: number;
    freshness: number | null;
    recovery: number | null;
}

export interface TargetPosture {
    target: string;
    environment: string | null;
    criticality: string | null;
    score: number;
    band: string;
    components: PostureComponents;
}

/** One objective verdict from the latest run of an experiment, for the
    table of objectives. */
export interface NfrCell {
    target: string;
    environment: string | null;
    experiment: string;
    nfr_id: string;
    kind: string;
    state: 'met' | 'breached' | 'inconclusive' | string;
    criticality: string;
    threshold: number;
    observed: number | null;
    margin: number | null;
    /** Whether the run recovered. Absent when the verdict measured no recovery. */
    recovered?: boolean;
}

/** `GET /api/posture` */
export interface PostureResponse {
    as_of_ns: number;
    posture: { score: number; band: string; targets: TargetPosture[] };
    summary: RiskSummary;
    coverage: Coverage;
    top_risks: Risk[];
    nfrs: NfrCell[];
}

/** `POST /api/risks/{id}/suppress` response: the hash-chained row. */
export interface SuppressionRow extends RiskSuppression {
    id: string;
    prev_hash: string | null;
    new_hash: string;
}

// --- OpenTelemetry naming-contract conformance (`/api/otel/conformance`) ---

export interface ConformanceKey {
    key: string;
    present: number;
    required_for: 'target' | 'spine' | 'recommended';
}

export interface ServiceConformance {
    service: string;
    spans: number;
    last_seen_ns: number | null;
    level: 'none' | 'target' | 'spine';
    missing: string[];
    keys: ConformanceKey[];
}

/** `GET /api/otel/conformance` */
export interface ConformanceReport {
    as_of_ns: number;
    range: string;
    contract: { target: string[]; spine: string[]; recommended: string[] };
    summary: {
        services: number;
        spine: number;
        target: number;
        none: number;
        malformed_entity_ids: number;
    };
    services: ServiceConformance[];
    /** The canonical form of `ict.entity.id`, as a pattern. */
    entity_id_pattern: string;
    /** Ids that do not match it, exactly as the service sent them. */
    malformed_entity_ids: MalformedEntityId[];
    /** Whether more ids than `malformed_entity_ids_limit` were found. */
    malformed_entity_ids_truncated?: boolean;
    malformed_entity_ids_limit?: number;
}

export interface MalformedEntityId {
    service: string;
    /** As received, cut to 64 characters. */
    entity_id: string;
    /** Whether the id received was longer than what is shown. */
    truncated?: boolean;
    spans: number;
    last_seen_ns: number | null;
    flagged_at_ingest: boolean;
    reason: string;
}

// --- DORA coverage and maturity (`/api/dora`, `/api/maturity`) ---

export type EntityProfile = 'full' | 'simplified' | 'microenterprise';

export interface LegalEntityRef {
    lei: string;
    name: string;
    profile: string;
}

/** Fields every score document opens with. */
export interface ScoreHeader {
    as_of_ns: number;
    registry_version: string;
    lei: string | null;
    entity_name: string | null;
    profile: string;
    profile_label: string;
    profile_flags: string[];
    legal_entities: LegalEntityRef[];
    disclaimer?: string;
    /** The request scored another profile than the registered one. */
    profile_overridden: boolean;
    registered_profile: string | null;
    /** The caller sees part of the environments only. */
    scoped: boolean;
    scope_note: string | null;
    feeds: ScoreFeed[];
    params: ScoreParams;
    snapshot: ScoreSnapshot;
    proof_days: ProofDays;
    register_state: RegisterState;
    register_reason: string | null;
}

/** A feed the score reads, with what the org file declares of it. */
export interface ScoreFeed {
    name: string;
    declared: boolean;
    connected: boolean;
    reason: string | null;
}

/** The house parameters a document was scored with. */
export interface ScoreParams {
    source: 'defaults' | 'org_file' | 'last_valid_org_file';
    /** The org file was refused and never was valid: the defaults are in force. */
    fallback: boolean;
    /** The org file was refused and the last valid one is still in force. */
    held: boolean;
    reason: string | null;
    overridden: { key: string; value: unknown; default: unknown }[];
}

/** Whether the daily job stores days, and how many it has left out. */
export interface ScoreSnapshot {
    /** No day is stored while defaults stand in for a refused org file. */
    skipping: boolean;
    /** Days left out since the daemon started. */
    skipped: number;
    reason: string | null;
}

/** Days the proof tool stored for past dates: a test setting of the daemon. */
export interface ProofDays {
    enabled: boolean;
    counted: number;
    ignored: number;
    note: string | null;
}

/** Where the function register of the org file stands in the lake. */
export type RegisterState = 'none' | 'ok' | 'stale' | 'invalid';

/** One function's cell of a requirement row, in `GET /api/dora/{article}`. */
export interface DoraEvidenceRow {
    evidence_id: string;
    source: string;
    kind: string | null;
    exercise_type: string | null;
    experiment: string | null;
    at_ns: number;
    age_days: number;
    outcome: string;
    v: number;
    /**
     * What the run cost each active SLO it named, in the rows of Art. 24 and
     * 25. Absent for a run that named none, and from a daemon older than 3.1.1.
     */
    slos?: DoraSloCost[];
    /** `approved by the person who asked for it`: no other person looked at the run. Else absent. */
    approval?: string;
}

/** What a run cost an active SLO it named: why the test ran then, and what it cost. */
export interface DoraSloCost {
    slo_id: string;
    name: string;
    /**
     * The test advice band of the SLO when the run started (`room`, `care`,
     * `protect` or `freeze`); null when it was not kept.
     */
    band_at_start: string | null;
    /** The share of the error budget of one window the run burned; null when not read. */
    budget_burned: number | null;
}

export interface DoraRequirementCell {
    entity_id: string;
    tier: string;
    state: CellState;
    status: EvidenceStatus;
    /** The status in words: `none` reads `insufficient` while evidence is held. */
    status_text: string;
    streak_days: number;
    days_until_operating: number | null;
    reason: string | null;
    evidence?: DoraEvidenceRow[];
}

export interface DoraRequirement {
    id: string;
    cite: string;
    title: string;
    window_days: number | null;
    scope: string;
    scope_basis: 'regulation' | 'house';
    status: EvidenceStatus;
    /** The status in words: `none` reads `insufficient` while evidence is held. */
    status_text: string;
    expected: string;
    reason: string | null;
    /** A note for the reader of the row. Absent from a daemon older than 3.0.8. */
    help?: string | null;
    entities: DoraRequirementCell[];
}

/** `GET /api/dora/{article}` */
export interface DoraArticleReport extends ScoreHeader {
    article: string;
    title: string;
    requirements: DoraRequirement[];
}

export type CellState = 'known' | 'unknown' | 'no_events';
export type EvidenceStatus =
    'na' | 'unknown' | 'no_events' | 'none' | 'designed' | 'existing' | 'operating';
export type Standing = 'meets' | 'gap' | 'unknown' | 'no_events' | 'na';

export interface DoraRow {
    entity_id: string;
    label: string;
    tier: string | null;
}

export interface DoraFunction {
    entity_id: string;
    name: string;
    tier: string;
    registered: boolean;
    register_codes: string[];
    /** The code of the function in the register of information, as B_06.01 writes it. */
    roi_code: string | null;
    org_unit: string | null;
    rto_s: number | null;
    rpo_s: number | null;
    last_assessed_ns: number | null;
    last_assessed: string | null;
    coverage: number | null;
    unknown: number;
    band: string;
}

export interface DoraArticle {
    article: string;
    title: string;
    coverage: number | null;
    unknown: number;
    band: string;
    na: number;
    na_rows: number;
    status: Record<Standing, number> | null;
    sources: Record<'otel_only' | 'tested' | 'manual' | 'none' | 'unknown', number>;
}

export interface DoraCell {
    article: string;
    entity_id: string;
    coverage: number | null;
    unknown: number;
    state: CellState;
    status: EvidenceStatus;
    /** The status in words: `none` reads `insufficient` while evidence is held. */
    status_text: string;
    status_rank: number;
    gaps: number;
}

export interface DoraExpectation {
    id: string;
    article: string;
    cite: string;
    title: string;
    weight: number;
    expected: string;
    actual: EvidenceStatus;
    /** The actual status in words, as `status_text`. */
    actual_text: string;
    gap: number;
    standing: Standing;
    criticality: number;
    priority: number;
    short: string[];
    oldest_evidence_ns: number | null;
    oldest_evidence_date: string | null;
    days_until_operating: number | null;
    evidence: { id: string; source: string } | null;
    reason: string | null;
    /** A note for the reader of the row. Absent from a daemon older than 3.0.8. */
    help?: string | null;
    /** `house`: the regulation does not restrict the row this way, the house does. */
    scope_basis: 'regulation' | 'house';
    window_days: number | null;
}

export interface DoraReadiness {
    functions: number;
    registered: number;
    with_rto: number;
    with_rpo: number;
    with_assessment: number;
    complete: number;
    register: {
        connected: boolean;
        reconciled_ns: number | null;
        signed_by: string | null;
        signed_at: string | null;
        rows: number;
    };
    unmapped_services: string[];
}

/** Where one plan scenario of RTS 2024/1774 stands for a function. */
export type ScenarioState = 'passed' | 'failed' | 'overdue' | 'missing';

/** One plan scenario of one function. */
export interface DoraScenario {
    id: string;
    state: ScenarioState;
    /** `YYYY-MM-DD` of the newest test of the scenario. */
    last_tested_at: string | null;
    last_test: { id: string; source: 'run' | 'manual'; outcome: string } | null;
    /** `YYYY-MM-DD` of the newest test that passed, of any age. */
    last_passed_at: string | null;
}

/** The plan scenarios of one critical or important function. */
export interface DoraScenarioFunction {
    entity_id: string;
    name: string;
    tier: string;
    /** The registry row the function is scored on. */
    row: string;
    /** The value of the scenario row for the function, 0–1. */
    coverage: number | null;
    counts: Record<ScenarioState, number>;
    scenarios: DoraScenario[];
}

/** The plan scenarios of RTS 2024/1774 Arts. 25, 26, 39 and 40. */
export interface DoraScenarios {
    source: string;
    source_url: string;
    /** The registry rows scored from the scenarios. */
    rows: string[];
    window_days: number;
    note: string;
    catalogue: { id: string; title: string; cite: string }[];
    functions: DoraScenarioFunction[];
}

/** Where the evidence of an Art. 25(1) test type comes from. */
export type TestTypeSource = 'none' | 'runs' | 'records' | 'runs and records';

/** The runs and records of one Art. 25(1) test type in the window. */
export interface DoraTestTypeCount {
    id: string;
    runs: number;
    records: number;
    count: number;
    source: TestTypeSource;
}

/** The twelve test types of DORA Art. 25(1): a view, not a score. */
export interface DoraTestTypes {
    /** The registry row of Art. 25(1). */
    row: string;
    cite: string;
    source_url: string;
    window_days: number;
    note: string;
    catalogue: {
        id: string;
        title: string;
        run_kinds: string[];
        exercise_types: string[];
        /** The evidence of the type in words, or "left to other tools". */
        evidenced_by: string;
    }[];
    /** The twelve types for the legal entity, in catalogue order. */
    entity: DoraTestTypeCount[];
    functions: { entity_id: string; name: string; tier: string; types: DoraTestTypeCount[] }[];
}

/** `GET /api/dora` */
export interface DoraReport extends ScoreHeader {
    by: 'entity' | 'org';
    portfolio: { coverage: number | null; unknown: number; band: string };
    status: Record<Standing, number>;
    rows: DoraRow[];
    functions: DoraFunction[];
    articles: DoraArticle[];
    cells: DoraCell[];
    expectations: DoraExpectation[];
    na: { count: number; rows: { id: string; article: string; cite: string }[] };
    readiness: DoraReadiness;
    /** Absent from a daemon older than the plan scenarios. */
    scenarios?: DoraScenarios;
    /** Absent from a daemon older than the Art. 25(1) test types. */
    test_types?: DoraTestTypes;
}

export type MaturityComponent = 'conformance' | 'coverage' | 'slo' | 'recovery' | 'loop';

export interface PillarState {
    value: number | null;
    state: string;
    reason: string | null;
}

export interface MaturityNode {
    id: string;
    kind: string;
    label: string;
    parent: string | null;
    index: number;
    level: number;
    target: number;
    own: number | null;
    pillars: Record<string, PillarState>;
    rollup: { mean: number | null; weight: number; children: number };
    unknown_share: number;
    unknown: boolean;
    critical: boolean;
    cap: {
        rule: string;
        level: number | null;
        node_ids: string[];
        origin: string[];
        origin_state: string | null;
        reason: string | null;
    };
    drag: number | null;
    note: string | null;
}

/** A quarter of the history: a stored day, today, or nothing stored. */
export interface MaturityHistoryPoint {
    quarter: string;
    state: 'stored' | 'today' | 'no_data';
    /** Who stored the day: `snapshot` (the daily job) or `proof` (the proof tool). */
    source: string | null;
    as_of: string | null;
    as_of_ns: number | null;
    level: number | null;
    index: number | null;
    unknown_share: number | null;
    reason: string | null;
    /** The version of the function register the day was scored with; null when not recorded. */
    register_version: number | null;
    /** The SHA-256 of the house parameters the day was scored with. */
    params_hash: string | null;
    /** The version of the requirement registry the day was scored against. */
    registry_version: string | null;
}

/** `GET /api/maturity` */
export interface MaturityReport extends ScoreHeader {
    scale: { internal: boolean; source: string; levels: string[] };
    /** Level and index shown: the roll-up root's. */
    level: number;
    index: number;
    /** Level and index of the pillars alone, before the roll-up. */
    flat_level: number;
    flat_index: number;
    target: number;
    headline: string;
    gate_level: number;
    capped: boolean;
    cap: {
        rule: 'none' | 'gate' | 'weakest_critical_child';
        level: number | null;
        blocked_level?: number;
        component: string | null;
        node_ids?: string[];
        origin?: string[];
        reason: string | null;
    };
    components: Record<MaturityComponent, number | null>;
    component_states: Record<MaturityComponent, PillarState>;
    weights: Record<MaturityComponent, number>;
    gates: { level: number; passed: boolean; failing: string[] }[];
    /** Unknown share of the rolled-up index, the one shown. */
    unknown_share: number;
    /** Unknown share of the pillars alone. */
    flat_unknown_share: number;
    history: MaturityHistoryPoint[];
    rollup: MaturityNode | null;
    rollup_headline: string | null;
    by: 'node' | 'entity' | 'org' | null;
    nodes: MaturityNode[];
}

/** Which model produced a forecast; `fallback_reason` is set when the
    sidecar was configured but the built-in provider answered instead. It is
    a code (`unreachable`, `timeout`, `bad_response`, `rejected`, `busy`,
    `circuit_open`); the detail is in the daemon's log. */
export interface ForecastProvenance {
    model: string;
    version: string;
    weights_hash: string;
    fallback_reason: string | null;
}

/** Chart-ready series shared by the forecast and impact endpoints. */
export interface ForecastSeries {
    /** Epoch ms. */
    ts: number[];
    observed: (number | null)[];
    median: (number | null)[];
    bands: { level: number; lower: (number | null)[]; upper: (number | null)[] }[];
}

/** What a guard with `back_within_s` measured of the outage it waited for, in
    seconds from the start of the method. */
export interface PlannedOutage {
    guard: string;
    allowed_s: number;
    down_after_s: number;
    /** Absent: the target was not seen back. */
    back_after_s?: number | null;
}

/** What a check read, in `unit`: `ms`, `s`, `requests/s`, `requests` or `share` (0 to 1). */
export interface ProbeValues {
    unit: string;
    /** `null`: it was not read before the fault. */
    before: number | null;
    /** The highest and the lowest since the fault began. */
    highest: number | null;
    highest_ts_ms: number | null;
    lowest: number | null;
    last: number | null;
}

/** One probe's counterfactual in `GET /api/runs/{id}/impact`. A probe that
    could not be compared carries only `probe` and `error`. */
export interface ProbeImpact {
    probe: string;
    error?: string;
    values: ProbeValues;
    /** How many of its reads failed; `null` for a number of the load. */
    checks: { total: number; failed: number } | null;
    /** Whether there is a usual range to compare with. */
    comparison?: 'usable' | 'flat' | 'too_few_samples';
    /** Why there is none. */
    comparison_reason?: string | null;
    reference?: 'baseline' | 'post_backcast';
    step_ns?: number;
    /** The reference band had no width (a flat or exactly periodic series)
        and was floored: no multiple of it is given. */
    degenerate_band?: boolean;
    /** Epoch ms. The API also sends `*_ns`, which a double cannot hold. */
    fault?: { start_ms: number; end_ms: number };
    series?: ForecastSeries;
    impact?: {
        per_sample: (number | null)[];
        during_mean: number | null;
        during_peak: number | null;
        during_peak_ts_ms: number | null;
        during_outside_ratio: number | null;
        post_mean: number | null;
        samples_during: number;
        samples_post: number;
    };
    recovery?: {
        recovered_at_ms: number | null;
        recovery_time_s: number | null;
        /** `undetermined`: not watched long enough after the fault to say. */
        status?: 'recovered' | 'unrecovered' | 'undetermined';
        stable_steps: number;
        outside_during_fault: number;
        outside_after_fault: number;
        /** Observed samples after the fault end. */
        observed_after_fault?: number;
        /** Whether the last of them was inside the band; null when none. */
        ended_inside?: boolean | null;
    };
    forecast?: {
        context_points: number;
        insufficient_history: boolean;
        degenerate_band: boolean;
    };
    provenance?: ForecastProvenance;
}

/** `GET /api/runs/{id}/impact` */
export interface RunImpact {
    run_id: string;
    experiment_id: string;
    as_of_ms: number;
    stable_steps: number;
    /** What each guard measured of the outage it waited for. */
    planned_outages: PlannedOutage[];
    /**
     * Where the recovery comes from: the `checks` of the run, or for a run
     * stored before 3.0.4 the `usual_range` of its readings.
     */
    recovery_from: 'checks' | 'usual_range';
    /** From the first failed check to the first good one, as on every page. */
    recovery_time_s: number | null;
    /**
     * What `recovery_time_s` means: `recovered` (a time), `no_outage` (no
     * check failed), `unrecovered` (the target was not seen back),
     * `undetermined` (the run can not say) or `not_measurable` (no probe
     * could be evaluated at all).
     */
    recovery_status: 'recovered' | 'no_outage' | 'unrecovered' | 'undetermined' | 'not_measurable';
    /** Evaluated probes that never settled back inside their band. */
    unrecovered_probes?: number;
    /** Evaluated probes not sampled long enough after the fault to say. */
    undetermined_probes?: number;
    /** Probes whose impact could be evaluated. */
    evaluated_probes?: number;
    impact_peak: number | null;
    /** True when any probe's reference band was degenerate. */
    degenerate_band: boolean;
    provenance: ForecastProvenance | null;
    probes: ProbeImpact[];
}

// --- Incidents: `GET /api/incidents`, `GET /api/incidents/{lei}/{ref}` ---

/** The stage of a report of an incident. */
export type IncidentStage = 'initial' | 'intermediate' | 'final' | 'reclassified';

/** What a link of an incident points at in Tumult. */
export type IncidentLinkKind = 'function' | 'service' | 'workload' | 'test';

export interface IncidentLink {
    kind: IncidentLinkKind;
    target: string;
    added_by: string;
    added_at: string;
    import_id: string | null;
}

/** A record of activities: what the entity did, and when. */
export interface IncidentRecord {
    at: string;
    text: string;
}

/** What the score derives of an incident now. */
export interface IncidentState {
    /** Every linked test passed after the incident was over. */
    closed: boolean;
    /** A linked test ran before the incident occurred. */
    tested_before: boolean;
    /** How late each late report was, or is, as a sentence. */
    late: string[];
    /** Each report sent after its deadline by a time its file does not
        give, as a sentence: whether it was late is not known. */
    time_not_given: string[];
}

/** An incident as its newest reports give it. `fields` and `records`
    come only in the full view, for an Operator and up. */
export interface Incident {
    reference: string;
    authority_reference: string | null;
    stage: IncidentStage;
    major: boolean;
    submitted_at: string;
    versions: number;
    /** The date and time fields, by their number in the ITS template. */
    dates: Record<string, string>;
    links: IncidentLink[];
    /** `null` when the score does not read the incident: `not_scored` says why. */
    state: IncidentState | null;
    /** Why the incident has no state; `null` when it has one. */
    not_scored: string | null;
    fields?: Record<string, unknown>;
    records?: IncidentRecord[];
}

/** One report of an incident, as it was sent. */
export interface IncidentVersion {
    stage: IncidentStage;
    /** When it was sent, or, when `time_given` is false, the latest time it was sent by. */
    submitted_at: string;
    /** Whether its file gives the time it was sent. */
    time_given: boolean;
    recorded_at: string;
    authority_reference: string | null;
    import_id: string;
    source: string;
    content_sha256: string;
    fields?: Record<string, unknown>;
    records?: IncidentRecord[];
}

/** The answer of adding a link to an incident. */
export interface IncidentLinkAdded {
    added: boolean;
    /** Each test link that no run or manual record names yet. */
    warnings: string[];
}

/** The last file of incidents a legal entity imported. */
export interface IncidentImport {
    import_id: string;
    imported_at: string;
    imported_by: string;
    source_format: string;
    period: { from: string; to: string };
    incidents: number;
}

/** The incident feed as the DORA score reads it. */
export interface IncidentFeed {
    connected: boolean;
    reason: string | null;
    last_import: IncidentImport | null;
}

export type IncidentView = 'full' | 'outline';

export interface IncidentList {
    lei: string | null;
    view: IncidentView;
    /** Absent with no register; `null` for a legal entity not in it. */
    feed?: IncidentFeed | null;
    incidents: Incident[];
    /** The incidents that connectors read from incident tools, the newest first. */
    from_tools: { incidents: ToolIncident[]; truncated: boolean };
}

/** How an incident is in its tool. `withdrawn`: the tool says it was none, or
    no longer shows it. `unknown`: it was open, and no connector reads it any
    more, so nobody can tell if it ended. */
export type ToolIncidentStatus = 'open' | 'over' | 'withdrawn' | 'unknown';

/** An incident that a connector read from an incident tool. */
export interface ToolIncident {
    /** `tool:` and the name of the connector, where another incident has its LEI. */
    lei: string;
    connector: string;
    /** The kind of tool, such as `PagerDuty`. */
    tool: string;
    reference: string;
    environment: string;
    status: ToolIncidentStatus;
    /** Whether a connector reads it now. */
    is_read: boolean;
    /** When its connector last read the incidents of its tool. */
    last_read_at: string | null;
    severity: string | null;
    /** Text of others; `null` for a Viewer, and when the tool took it back. */
    title: string | null;
    link: string | null;
    started_at: string;
    ended_at: string | null;
    changed_at: string;
    first_seen_at: string;
    links: IncidentLink[];
    /** The test it leads to. */
    test: AlertTest;
    /** Text of others: only in the detail, and only for an Operator and up. */
    post_mortem?: string | null;
}

export interface IncidentDetail {
    lei: string;
    view: IncidentView;
    /** Absent for an incident of a tool. */
    incident?: Incident & { history: IncidentVersion[] };
    tool_incident?: ToolIncident;
}

// --- The DR view: `GET /api/dr` -------------------------------------------

/** Where a target stands in the DR test register. */
export type DrState = 'ok' | 'due' | 'overdue' | 'never_tested';

/** What a DR test shows about its RTO and RPO. */
export type DrVerdict = 'met' | 'breached' | 'not_recovered' | 'not_measured';

/** A DR test is a run of kind `dr` or a manual record of a DR type. */
export type DrOrigin = 'automated' | 'manual';

/** The query of `GET /api/dr`. Times are unix nanoseconds. */
export interface DrQuery {
    target?: string;
    environment?: string;
    from_ns?: number;
    to_ns?: number;
    limit?: number;
    cursor?: string;
}

/** The last DR test of a target that proves something. */
export interface DrLastTest {
    id: string;
    origin: DrOrigin;
    executed_at_ns: number;
    verdict: DrVerdict;
}

/** One target of the DR test register, read as of now. */
export interface DrTarget {
    system: string;
    environment: string | null;
    state: DrState;
    last_test: DrLastTest | null;
    /** None for a target never tested. */
    next_due_at_ns: number | null;
    interval_days: number;
    interval_source: 'plan' | 'function' | 'default';
    /** The planned DR exercise that covers the target. */
    plan: { id: string; due_at_ns: number } | null;
    rto_target_s: number | null;
    rpo_target_s: number | null;
    rto_measured_s: number | null;
    rpo_measured_s: number | null;
    recovered: boolean | null;
    /** The least the RTO was, when the last test did not recover. */
    rto_at_least_s: number | null;
    /** What asks for the next DR test first: the interval, or a change whose re-test is due sooner. */
    cause: 'interval' | 'change';
    /** The open re-test after a change that a DR test of the target answers. */
    retest: RetestDue | null;
}

/** One change of a service that a re-test after a change names. */
export interface ChangeSeen {
    /** The id of a recorded change; made from the service, environment, version and time for an observed one. */
    id: string;
    service: string;
    version: string;
    /** The version the service ran before, when known. */
    previous: string | null;
    at_ns: number;
    /** `observed` in the telemetry, or `declared` by a person or a CI job. */
    origin: 'observed' | 'declared';
    /** A commit, a pull request or a ticket. */
    reference: string | null;
}

/** A re-test after a substantive change that no test answered yet: one row, function and environment. */
export interface RetestDue {
    function: string;
    tier: string;
    /** The id of the DORA row that asks for it. */
    requirement: string;
    cite: string;
    environment: string | null;
    /** The test kinds that answer it. */
    kinds: string[];
    /** The changes, oldest first. */
    changes: ChangeSeen[];
    asked_at_ns: number;
    due_at_ns: number;
    state: 'asked' | 'overdue';
}

/** One DR test: a row of the lake view `dr_tests`. */
export interface DrTest {
    test_id: string;
    origin: DrOrigin;
    experiment_name: string | null;
    exercise_type: string | null;
    target_system: string | null;
    target_environment: string | null;
    executed_at_ns: number;
    outcome: string | null;
    rto_target_s: number | null;
    rto_measured_s: number | null;
    /** The least the RTO was, for a run that did not recover. */
    rto_at_least_s: number | null;
    recovered: boolean | null;
    /** The probes of the run saw no outage, so it measured no recovery. */
    no_outage: boolean | null;
    rpo_target_s: number | null;
    rpo_measured_s: number | null;
    data_verified: boolean | null;
    verdict: DrVerdict;
    /** The run id, or the id of the manual record. */
    evidence_id: string;
    reviewer: string | null;
    plan_id: string | null;
}

type DrVerdictCounts = Record<DrVerdict, number>;

/** The DR view of the environments of the caller. */
export interface DrView {
    as_of_ns: number;
    from_ns: number;
    to_ns: number;
    targets: DrTarget[];
    /** The tests of the period on this page, newest first. */
    tests: DrTest[];
    count: number;
    /** The tests of the period. */
    total: number;
    truncated: boolean;
    next_cursor: string | null;
    summary: {
        states: Record<DrState, number>;
        tests: { total: number; automated: DrVerdictCounts; manual: DrVerdictCounts };
    };
}

// --- SLOs: the service level objectives the lake keeps ----------------------

/** Where an SLO stands: saved, approved for use, or no longer in use. */
export type SloStatus = 'draft' | 'active' | 'retired';

/** What an SLI measures. */
export type SliKind = 'availability' | 'latency';

/** How much a missed SLO matters, as for an objective of a run. */
export type SloCriticality = 'blocking' | 'major' | 'minor';

/** One burn-rate alert of an SLO file: windows such as `5m`, `1h` or `3d`. */
export interface SloAlertSpec {
    name: string;
    long: string;
    short: string;
    burn_rate: number;
}

/** An SLO as its file is written, in JSON: the body of `POST /api/slos`. */
export interface SloSpec {
    id: string;
    name: string;
    service: string;
    environment?: string;
    function?: string;
    journey?: string;
    sli: {
        kind: SliKind;
        source: 'spans' | 'metric';
        metric?: string;
        operations?: string[];
        good?: { http_status_below?: number; threshold_ms?: number };
    };
    objective: { target: number; window_days: number };
    criticality?: SloCriticality;
    alerting?: SloAlertSpec[];
}

/** How an SLO stands over its window: the days up to the last complete UTC day. */
export interface SloEvaluation {
    from_day: string;
    to_day: string;
    /** The days of the window the lake has counted. */
    covered_days: number;
    good: number;
    valid: number;
    /** Share of the valid events that were good; null with no event. */
    attainment: number | null;
    /** Share of the error budget not spent, from 0 to 1; null with no event. */
    budget_left: number | null;
    met: boolean | null;
    /** How many times as fast as the target allows the window spent its budget. */
    burn_rate: number | null;
    /** The burn rate of the last day of the window. */
    burn_rate_last_day: number | null;
}

/** The newest version of an SLO, with how it stands: a row of `GET /api/slos`. */
export interface SloSummary {
    id: string;
    name: string;
    service: string;
    environment: string | null;
    function: string | null;
    journey: string | null;
    kind: SliKind;
    target: number;
    window_days: number;
    criticality: SloCriticality;
    status: SloStatus;
    version: number;
    saved_by: string;
    saved_at_ns: number;
    evaluation: SloEvaluation;
    /** How hard to test the SLO now, read from the error budget of its window. */
    test_advice: TestAdvice;
}

/**
 * How hard an SLO may be tested now, from its error budget: `TestBand` in
 * `tumult-core/src/slo/advice.rs`.
 */
export type TestBand = 'room' | 'care' | 'protect' | 'freeze';

/** The test advice of an SLO over its window, with the numbers it was read from. */
export interface TestAdvice {
    /** `null` when the window holds no event; the reason then says so. */
    band: TestBand | null;
    /** Why, in one plain sentence with the numbers that chose the band. */
    reason: string;
    budget_left: number | null;
    burn_rate: number | null;
}

/** A run that named an SLO, with what it cost it: a row of `GET /api/slos/{id}/runs`. */
export interface SloTestRun {
    run_id: string;
    /** The name of the experiment of the run. */
    experiment: string | null;
    started_at_ns: number;
    /** How the run ended, in the spelling of the journal, such as `deviated`. */
    status: string | null;
    /** What that ending says about the system: `RunVerdict` of the lake. */
    verdict: 'pass' | 'fail' | 'no_evidence' | null;
    /** The band of the test advice of the SLO when the run started; `null` when the run kept none. */
    band_at_start: TestBand | null;
    /** The share of the error budget of one window the run spent; `null` with no event. */
    budget_burned: number | null;
    bad_events: number | null;
}

/** The operations of an SLO that match no event of its window. */
export interface SloUnmatched {
    operations: string[];
    /** The valid events of the service in the window, with any operation. */
    service_valid: number;
}

/** A burn-rate alert of an SLO, as the daily counts of its window read it. */
export interface SloAlertReading extends SloAlertSpec {
    /**
     * Whether both windows burn at its rate. Null when daily counts cannot
     * settle it: a window under a day, and no other window below the rate.
     */
    firing: boolean | null;
    /** The burn rate of the long window; null with no event, or under a day. */
    long_burn_rate: number | null;
}

/** One SLO with its file, its days, its alerts and its versions: `GET /api/slos/{id}`. */
export interface SloDetail {
    slo: SloSummary;
    spec: SloSpec;
    yaml: string;
    days: { day: string; good: number; valid: number }[];
    alerts: SloAlertReading[];
    /** Newest first. */
    versions: { version: number; status: SloStatus; saved_by: string; saved_at_ns: number }[];
    /** Set when the SLO names operations and none matched an event of its window. */
    unmatched_operations: SloUnmatched | null;
}

/** What a save or a decision did to an SLO. */
export interface SloSaved {
    id: string;
    version: number;
    status: SloStatus;
    /** Whether the request added the version. */
    added: boolean;
}

/** An SLI the telemetry proposes, as an SLO to review: `GET /api/slo/suggest`. */
export interface ProposedSli {
    service: string;
    environment: string | null;
    operation: string;
    kind: SliKind;
    threshold_ms: number | null;
    query: { good: string; valid: string };
    good_events: number;
    valid_events: number;
    /** The days with valid events. */
    days: number;
    /** A share the service meets today. */
    target: number;
    notes: ('few_days' | 'few_events')[];
    slo: SloSpec;
}
