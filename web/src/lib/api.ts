// Fetch wrappers for the Tumult query API (same origin when embedded in
// tumultd; vite dev proxies /api to a local daemon).

import { goto } from '$app/navigation';
import { signInHref } from './return-path';
import type {
    AdminUser,
    AlertList,
    AlertQuery,
    AlertSuggestions,
    AllowedTest,
    AllowedTests,
    ApiToken,
    ApprovalQueue,
    ApprovalTier,
    AskResponse,
    CreateTokenResponse,
    CreateUserResponse,
    CandidateDetail,
    CatalogResponse,
    CausesRead,
    ConnectorList,
    CreateWebhookResponse,
    Dimensions,
    DraftDetail,
    DryRunResponse,
    ExperimentDetail,
    GameDayBoard,
    GameDayDetail,
    GameDayEntry,
    GameDayScoreboard,
    ExperimentRow,
    ExperimentWindow,
    ExpectedLimits,
    LayerCoverage,
    LogEntry,
    MadeDraft,
    LoginResponse,
    LogVolume,
    EvidenceAttachment,
    ManualDetail,
    ManualExperiment,
    MapDependants,
    ManualImportInput,
    ManualPlan,
    ManualPlanDetail,
    ManualPlanInput,
    ManualRecordInput,
    ManualSignOffResult,
    ManualVerdict,
    MeResponse,
    MetricCatalogEntry,
    MetricDefInfo,
    MetricQueryResult,
    OddBehaviour,
    Overview,
    PlannedRun,
    ConformanceReport,
    DoraArticleReport,
    DoraReport,
    DrQuery,
    DrView,
    IncidentCauses,
    IncidentDetail,
    IncidentLinkAdded,
    IncidentLinkKind,
    IncidentList,
    MaturityReport,
    PostureResponse,
    ProposedSli,
    PutAway,
    RiskReport,
    RiskTest,
    SuppressionRow,
    RegistryDefinition,
    RegistryEntry,
    ReportFile,
    ReportMetaV2,
    ReportTemplate,
    RunDetail,
    RetriedRollback,
    RunEvent,
    ShownRequest,
    RunBands,
    RunImpact,
    ServiceList,
    ServiceSeries,
    RunRow,
    ScaffoldRequest,
    ScaffoldResponse,
    Schedule,
    SloDetail,
    SloSaved,
    SloSpec,
    SloSummary,
    SloTestRun,
    StarMap,
    GateVerdict,
    PerfParams,
    PerfTargets,
    PerfVerdict,
    ScoreTree,
    TraceDetail,
    TraceDurations,
    TraceRow,
    ValidateGameDayResponse,
    ValidateToonResponse,
    Webhook,
    TokenKind,
} from './types';

// A 401 on any non-auth endpoint means the session is gone (or absent) — send
// the user to /login, unless we are already there. The link carries the page
// and query the user was on, to go back to after sign in. Auth endpoints
// themselves (login failure, wrong current password) surface their 401 to the
// caller.
function redirectOnUnauthorized(resp: Response, path: string): void {
    if (
        resp.status === 401 &&
        !path.startsWith('/api/auth/') &&
        window.location.pathname !== '/login'
    ) {
        void goto(signInHref(window.location));
    }
}

/** The query string of the perf read and of the store; empty values are omitted. */
function perfQuery(params: PerfParams): string {
    const q = new URLSearchParams();
    if (params.probe) q.set('probe', params.probe);
    if (params.quantile) q.set('quantile', params.quantile);
    if (params.env) q.set('env', params.env);
    if (params.baseline) q.set('baseline', params.baseline);
    if (params.candidate) q.set('candidate', params.candidate);
    if (params.range) q.set('range', params.range);
    if (params.include) q.set('include', params.include);
    const qs = q.toString();
    return qs ? `?${qs}` : '';
}

/** A request the API answered with an error status. `status` lets a caller
    tell "nothing there" (404) from "not allowed" (403) and "it broke" (5xx). */
export class ApiError extends Error {
    readonly status: number;

    constructor(message: string, status: number) {
        super(message);
        this.name = 'ApiError';
        this.status = status;
    }

    /** The reason alone: a page prints `String(e)`, and the name of the class means nothing to a user. */
    override toString(): string {
        return this.message;
    }
}

/** Krönika got no answer at all: it is off, or the network is. An answer with
    an error status is an `ApiError`, which keeps its own reason. */
export class NoAnswer extends Error {
    constructor(cause: unknown) {
        super(
            'Krönika does not answer. Check that it runs and that you are online, then load the page again.',
            { cause },
        );
        this.name = 'NoAnswer';
    }

    /** The text alone, as in `ApiError`. */
    override toString(): string {
        return this.message;
    }
}

/** The answer to the `fetch` in `call`, or a `NoAnswer` when nothing answers. */
async function answered(call: Promise<Response>): Promise<Response> {
    try {
        return await call;
    } catch (e) {
        throw new NoAnswer(e);
    }
}

/** A file the API would not make, with each fault to fix before it does. */
export class ExportRefused extends ApiError {
    readonly faults: string[];

    constructor(message: string, status: number, faults: string[]) {
        super(message, status);
        this.name = 'ExportRefused';
        this.faults = faults;
    }
}

/** The `faults` of a JSON body: the texts of its list, else none. */
function faultsOf(body: unknown): string[] {
    const faults = (body as { faults?: unknown } | null)?.faults;
    if (!Array.isArray(faults)) return [];
    return faults.filter((fault): fault is string => typeof fault === 'string');
}

/** The error of an answer that is not ok: the `error` of a JSON body, else
    the text of a plain body (a proxy, or a daemon older than 3.0.9, answers
    in plain text), else the status. */
async function failure(resp: Response, path: string): Promise<ApiError> {
    redirectOnUnauthorized(resp, path);
    const text = (await resp.text().catch(() => '')).trim();
    let reason = text;
    try {
        const body = JSON.parse(text);
        reason = typeof body?.error === 'string' ? body.error : '';
    } catch {
        // Not JSON: the text is the reason.
    }
    return new ApiError(reason || `HTTP ${resp.status}`, resp.status);
}

/** A request whose body or answer is not JSON: the answer, when it is ok. */
async function raw(method: string, path: string, init: RequestInit = {}): Promise<Response> {
    const resp = await answered(fetch(path, { ...init, method }));
    if (!resp.ok) throw await failure(resp, path);
    return resp;
}

async function get<T>(path: string): Promise<T> {
    const resp = await answered(fetch(path));
    if (!resp.ok) throw await failure(resp, path);
    return (await resp.json().catch(() => ({}))) as T;
}

async function send<T>(method: string, path: string, payload: unknown): Promise<T> {
    const resp = await answered(
        fetch(path, {
            method,
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify(payload),
        }),
    );
    if (!resp.ok) throw await failure(resp, path);
    return (await resp.json().catch(() => ({}))) as T;
}

/** The query of `params`, without the empty ones. */
const filled = (params: Record<string, string>): string =>
    new URLSearchParams(Object.entries(params).filter(([, v]) => v !== '')).toString();

export const api = {
    login: (username: string, password: string) =>
        send<LoginResponse>('POST', '/api/auth/login', { username, password }),

    logout: () => send<{ ok: boolean }>('POST', '/api/auth/logout', {}),

    changePassword: (currentPassword: string, newPassword: string) =>
        send<{ changed: boolean }>('POST', '/api/auth/change-password', {
            current_password: currentPassword,
            new_password: newPassword,
        }),

    me: () => get<MeResponse>('/api/me'),

    overview: (range: string) => get<Overview>(`/api/overview?range=${range}`),

    experiments: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<{ count: number; experiments: ExperimentRow[] }>(
            `/api/experiments${qs ? `?${qs}` : ''}`,
        );
    },

    experiment: (id: string) => get<ExperimentDetail>(`/api/experiments/${encodeURIComponent(id)}`),

    experimentWindows: (fromNs: number, toNs: number) =>
        get<{ count: number; runs: ExperimentWindow[] }>(
            `/api/experiments/windows?from=${fromNs}&to=${toNs}`,
        ),

    dimensions: () => get<Dimensions>('/api/dimensions'),

    metrics: () => get<{ metrics: MetricDefInfo[] }>('/api/metrics'),

    reports: () => get<{ reports: ReportFile[] }>('/api/reports'),

    // --- Passive risk scan + posture ---------------------------------------

    risks: (env = '') =>
        get<RiskReport>(`/api/risks${env ? `?env=${encodeURIComponent(env)}` : ''}`),

    posture: (env = '') =>
        get<PostureResponse>(`/api/posture${env ? `?env=${encodeURIComponent(env)}` : ''}`),

    layerCoverage: () => get<LayerCoverage>('/api/coverage/layers'),

    otelConformance: (range = '24h', env = '') =>
        get<ConformanceReport>(
            `/api/otel/conformance?range=${range}${env ? `&env=${encodeURIComponent(env)}` : ''}`,
        ),

    // --- DORA coverage and the internal maturity level -----------------------

    dora: (lei = '', by: 'entity' | 'org' = 'entity') =>
        get<DoraReport>(`/api/dora?by=${by}${lei ? `&lei=${encodeURIComponent(lei)}` : ''}`),

    doraArticle: (article: string, lei = '') =>
        get<DoraArticleReport>(
            `/api/dora/${encodeURIComponent(article)}${lei ? `?lei=${encodeURIComponent(lei)}` : ''}`,
        ),

    maturity: (lei = '', by: 'node' | 'entity' | 'org' = 'node') =>
        get<MaturityReport>(
            `/api/maturity?by=${by}${lei ? `&lei=${encodeURIComponent(lei)}` : ''}`,
        ),

    /** Template B_06.01 of the register of information as its CSV file, for
        one legal entity or, with none, for all. A refusal is an
        `ExportRefused` with each fault to fix. */
    roiB0601: async (lei = '') => {
        const query = lei ? `?lei=${encodeURIComponent(lei)}` : '';
        const resp = await answered(fetch(`/api/roi/b_06.01.csv${query}`));
        const path = `/api/roi/b_06.01.csv${query}`;
        if (resp.ok) return resp.blob();
        const body = await resp
            .clone()
            .json()
            .catch(() => null);
        const error = await failure(resp, path);
        throw new ExportRefused(error.message, error.status, faultsOf(body));
    },

    // --- Incidents: imported reports of major ICT-related incidents --------

    /** The incidents of one legal entity; with none, of the first one registered. */
    incidents: (lei = '') =>
        get<IncidentList>(`/api/incidents${lei ? `?lei=${encodeURIComponent(lei)}` : ''}`),

    /** One incident with each report as it was sent. */
    incident: (lei: string, reference: string) =>
        get<IncidentDetail>(
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}`,
        ),

    /** Link a kept incident to a function, service, workload or test (Operator). */
    addIncidentLink: (lei: string, reference: string, kind: IncidentLinkKind, target: string) =>
        send<IncidentLinkAdded>(
            'POST',
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}/links`,
            { kind, target },
        ),

    /** Remove a link of a kept incident (Operator). */
    removeIncidentLink: async (
        lei: string,
        reference: string,
        kind: IncidentLinkKind,
        target: string,
    ) => {
        const query = new URLSearchParams({ kind, target });
        const resp = await raw(
            'DELETE',
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}/links?${query}`,
        );
        return (await resp.json()) as { removed: boolean };
    },

    /** The causes a person confirmed, and the test of each. */
    incidentCauses: (lei: string, reference: string) =>
        get<IncidentCauses>(
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}/causes`,
        ),

    /** The symptoms that `text` may speak of, or without one the post-mortem
        that Tumult keeps. Nothing is stored (Operator). */
    readCauses: (lei: string, reference: string, text?: string) =>
        send<CausesRead>(
            'POST',
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}/causes/read`,
            { text },
        ),

    /** Confirm a symptom, with the words and the digest of a read or by hand (Operator). */
    confirmCause: (
        lei: string,
        reference: string,
        cause: { symptom: string; words?: string[]; text_sha256?: string },
    ) =>
        send<{ confirmed: boolean }>(
            'POST',
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}/causes`,
            cause,
        ),

    /** Take a confirmed symptom back (Operator). */
    withdrawCause: async (lei: string, reference: string, symptom: string) => {
        const query = new URLSearchParams({ symptom });
        const resp = await raw(
            'DELETE',
            `/api/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}/causes?${query}`,
        );
        return (await resp.json()) as { withdrawn: boolean };
    },

    // --- Alerts: what other tools sent, and what Tumult reads there ----------

    /** The alerts of other tools. An empty filter is left out. */
    alerts: (query: AlertQuery = {}) => {
        const given = Object.entries(query).filter(([, value]) => value);
        const q = new URLSearchParams(given).toString();
        return get<AlertList>(`/api/alerts${q ? `?${q}` : ''}`);
    },

    /** How far each connector is with the tool it reads. */
    connectors: () => get<ConnectorList>('/api/connectors'),

    /** The services that are expected to pass their limit in seven days. */
    expectedLimits: (query: { service: string; environment: string }) => {
        const given = Object.entries(query).filter(([, value]) => value);
        const q = new URLSearchParams(given).toString();
        return get<ExpectedLimits>(`/api/alerts/expected${q ? `?${q}` : ''}`);
    },

    alertSuggestions: () => get<AlertSuggestions>('/api/alerts/suggestions'),

    putSuggestionAway: (id: string, reason: string, actor?: string) =>
        send<PutAway>('POST', `/api/alerts/suggestions/${encodeURIComponent(id)}/put-away`, {
            reason,
            ...(actor ? { actor } : {}),
        }),

    /** The services that behave in an odd way or are on their way to a limit. */
    oddBehaviour: () => get<OddBehaviour>('/api/odd-behaviour'),

    // --- The DR view: due register and DR tests -----------------------------

    /** The DR view of a period; times are unix nanoseconds. An empty filter is left out. */
    dr: (query: DrQuery = {}) => {
        const q = new URLSearchParams();
        const fields: [string, string | number | undefined][] = [
            ['target', query.target],
            ['environment', query.environment],
            ['from', query.from_ns],
            ['to', query.to_ns],
            ['limit', query.limit],
            ['cursor', query.cursor],
        ];
        for (const [name, value] of fields) {
            if (value !== undefined && value !== '') q.set(name, String(value));
        }
        const qs = q.toString();
        return get<DrView>(`/api/dr${qs ? `?${qs}` : ''}`);
    },

    // --- SLOs: the list, one SLO, the guided flow and the decisions --------

    slos: () => get<{ slos: SloSummary[] }>('/api/slos'),

    slo: (id: string) => get<SloDetail>(`/api/slos/${encodeURIComponent(id)}`),

    /** The runs that named the SLO `id`, newest first: the tests of the SLO. */
    sloRuns: (id: string) =>
        get<{ runs: SloTestRun[] }>(`/api/slos/${encodeURIComponent(id)}/runs`),

    /** The SLIs the telemetry of the last `range` proposes, of one service or of all. */
    suggestSlis: (service = '', range = '7d') =>
        get<{ range: string; slis: ProposedSli[] }>(
            `/api/slo/suggest?range=${range}${service ? `&service=${encodeURIComponent(service)}` : ''}`,
        ),

    /** The file of an SLO, or the first rule it breaks. Nothing is stored. */
    checkSlo: (spec: SloSpec) => send<{ yaml: string }>('POST', '/api/slo/check', spec),

    /** Save an SLO as a draft. */
    saveSlo: (spec: SloSpec) => send<SloSaved>('POST', '/api/slos', spec),

    activateSlo: (id: string) =>
        send<SloSaved>('POST', `/api/slos/${encodeURIComponent(id)}/activate`, {}),

    retireSlo: (id: string) =>
        send<SloSaved>('POST', `/api/slos/${encodeURIComponent(id)}/retire`, {}),

    /** Make a draft of a test that fits the target of a finding, or find the test to run again. */
    testForRisk: (id: string) =>
        send<RiskTest>('POST', `/api/risks/${encodeURIComponent(id)}/recommend`, {}),

    suppressRisk: (id: string, reason: string, expiresInDays?: number, actor?: string) =>
        send<SuppressionRow>('POST', `/api/risks/${encodeURIComponent(id)}/suppress`, {
            reason,
            ...(expiresInDays ? { expires_in_days: expiresInDays } : {}),
            ...(actor ? { actor } : {}),
        }),

    gate: (
        target: string,
        params: { min_score?: number; max_age_days?: number; env?: string } = {},
    ) => {
        const q = new URLSearchParams();
        if (params.min_score !== undefined) q.set('min_score', String(params.min_score));
        if (params.max_age_days !== undefined) q.set('max_age_days', String(params.max_age_days));
        if (params.env) q.set('env', params.env);
        const qs = q.toString();
        return get<GateVerdict>(`/api/gate/${encodeURIComponent(target)}${qs ? `?${qs}` : ''}`);
    },

    perfTargets: (range = '') =>
        get<PerfTargets>(`/api/perf${range ? `?range=${encodeURIComponent(range)}` : ''}`),

    perf: (target: string, params: PerfParams = {}) =>
        get<PerfVerdict>(`/api/perf/${encodeURIComponent(target)}${perfQuery(params)}`),

    /** Stores the verdict of the same query; `duplicate` tells 200 from 201. */
    storePerfVerdict: (target: string, params: PerfParams = {}) =>
        send<PerfVerdict>(
            'POST',
            `/api/perf/${encodeURIComponent(target)}/verdicts${perfQuery(params)}`,
            {},
        ),

    reportsV2: () => get<{ reports: ReportMetaV2[] }>('/api/reports/v2'),

    generateReportV2: (req: {
        type: ReportTemplate;
        period?: string;
        experiment_id?: string;
        framework?: string;
        /** `dr-test`: the target system, its environment and the period in unix nanoseconds. */
        target?: string;
        environment?: string;
        from?: number;
        to?: number;
        /** `dr-exercise`: the id of the manual record. */
        record_id?: string;
    }) => send<ReportMetaV2>('POST', '/api/reports/v2/generate', req),

    generateReport: (metric: string) =>
        send<{ name: string }>('POST', '/api/reports/generate', { metric }),

    logs: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<{ count: number; logs: LogEntry[] }>(`/api/logs${qs ? `?${qs}` : ''}`);
    },

    logsVolume: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<LogVolume>(`/api/logs/volume${qs ? `?${qs}` : ''}`);
    },

    traces: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<{ count: number; traces: TraceRow[] }>(`/api/traces${qs ? `?${qs}` : ''}`);
    },

    traceDurations: (range: string) => get<TraceDurations>(`/api/traces/durations?range=${range}`),

    trace: (id: string) => get<TraceDetail>(`/api/traces/${encodeURIComponent(id)}`),

    metricsCatalog: () => get<{ metrics: MetricCatalogEntry[] }>('/api/metrics/catalog'),

    metricQuery: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<MetricQueryResult>(`/api/metrics/query${qs ? `?${qs}` : ''}`);
    },

    /** The services that answered requests in the range. */
    services: (range: string) => get<ServiceList>(`/api/metrics/services?range=${range}`),

    /** A number of a service. With `horizon: '0'` its readings alone, at once. */
    serviceSeries: (params: Record<string, string>) =>
        get<ServiceSeries>(`/api/forecast?${filled(params)}`),

    /** The newest runs in the time of a number of a service, each with what was expected. */
    serviceRuns: (params: Record<string, string>) =>
        get<RunBands>(`/api/forecast/runs?${filled(params)}`),

    starmap: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<StarMap>(`/api/starmap${qs ? `?${qs}` : ''}`);
    },

    /** What the Star Map knows to depend on each of `targets`. */
    mapDependants: (targets: string[], env?: string) => {
        const qs = new URLSearchParams(targets.map((name) => ['target', name]));
        if (env) qs.set('env', env);
        return get<MapDependants>(`/api/starmap/dependants?${qs}`);
    },

    ask: async (question: string): Promise<AskResponse> => {
        // Deliberately not routed through send(): a non-ok response whose body
        // carries `configured` (LLM not set up) is a valid answer, not an error.
        const resp = await answered(
            fetch('/api/ask', {
                method: 'POST',
                headers: { 'content-type': 'application/json' },
                body: JSON.stringify({ question }),
            }),
        );
        const body = await resp.json().catch(() => ({}));
        if (!resp.ok && !('configured' in body)) {
            redirectOnUnauthorized(resp, '/api/ask');
            // Carry the status so callers can special-case e.g. 422 (scoped user
            // asking a question that can't be confined to their environments).
            const err = new Error(body.error ?? `HTTP ${resp.status}`) as Error & {
                status?: number;
            };
            err.status = resp.status;
            throw err;
        }
        return body as AskResponse;
    },

    scoreTree: (node: string, range: string) =>
        get<ScoreTree>(`/api/scores/tree?node=${encodeURIComponent(node)}&range=${range}`),

    manualList: (status: string) =>
        get<{ records: ManualExperiment[] }>(
            `/api/manual/experiments${status ? `?status=${status}` : ''}`,
        ),

    manualDetail: (id: string) =>
        get<ManualDetail>(`/api/manual/experiments/${encodeURIComponent(id)}`),

    manualCreate: (rec: ManualRecordInput) =>
        send<{ id: string }>('POST', '/api/manual/experiments', rec),

    manualUpdate: (id: string, rec: ManualRecordInput) =>
        send<{ ok: boolean }>('PUT', `/api/manual/experiments/${encodeURIComponent(id)}`, rec),

    manualSubmit: (id: string, by: string, attestation?: string) =>
        send<{ ok: boolean }>('POST', `/api/manual/experiments/${encodeURIComponent(id)}/submit`, {
            by,
            attestation: attestation ?? null,
        }),

    /** An approving sign-off: it verifies the record. */
    manualVerify: (id: string, reviewer: string, note?: string) =>
        send<ManualSignOffResult>(
            'POST',
            `/api/manual/experiments/${encodeURIComponent(id)}/verify`,
            { reviewer, note: note ?? null },
        ),

    manualReject: (id: string, reviewer: string, note: string) =>
        send<ManualSignOffResult>(
            'POST',
            `/api/manual/experiments/${encodeURIComponent(id)}/reject`,
            { reviewer, note },
        ),

    manualAuditVerify: (id: string) =>
        get<ManualVerdict>(`/api/manual/experiments/${encodeURIComponent(id)}/audit/verify`),

    /** A file as evidence: its bytes as the body, its name in the query. */
    manualAttachFile: async (id: string, file: File, addedBy: string) => {
        const query = new URLSearchParams({ name: file.name });
        if (addedBy.trim()) query.set('added_by', addedBy.trim());
        const resp = await raw(
            'POST',
            `/api/manual/experiments/${encodeURIComponent(id)}/attachments?${query}`,
            { headers: { 'content-type': 'application/octet-stream' }, body: file },
        );
        return (await resp.json()) as EvidenceAttachment;
    },

    /** A link (`url` or `ticket`) as evidence. */
    manualAttachLink: (
        id: string,
        link: { kind: string; uri: string; label: string | null; added_by: string },
    ) =>
        send<{ id: string }>(
            'POST',
            `/api/manual/experiments/${encodeURIComponent(id)}/attachments`,
            link,
        ),

    /** The bytes of an attached file. */
    manualDownload: async (id: string, attachmentId: string) => {
        const resp = await raw(
            'GET',
            `/api/manual/experiments/${encodeURIComponent(id)}/attachments/${encodeURIComponent(attachmentId)}/file`,
        );
        return resp.blob();
    },

    manualImport: (body: ManualImportInput) =>
        send<{ batch_id: string; ids: string[] }>('POST', '/api/manual/import', body),

    manualPlans: (status = '') =>
        get<{ plans: ManualPlan[] }>(
            `/api/manual/plans${status ? `?status=${encodeURIComponent(status)}` : ''}`,
        ),

    /** One plan with its audit trail, oldest row first. */
    manualPlanDetail: (id: string) =>
        get<ManualPlanDetail>(`/api/manual/plans/${encodeURIComponent(id)}`),

    manualPlanAuditVerify: (id: string) =>
        get<ManualVerdict>(`/api/manual/plans/${encodeURIComponent(id)}/audit/verify`),

    manualPlanCreate: (plan: ManualPlanInput) =>
        send<{ id: string }>('POST', '/api/manual/plans', plan),

    /** Each field sent replaces the stored one; `null` clears it. */
    manualPlanEdit: (id: string, patch: Partial<ManualPlanInput>) =>
        send<{ ok: boolean }>('PATCH', `/api/manual/plans/${encodeURIComponent(id)}`, patch),

    manualPlanCancel: (id: string, by: string, reason?: string) =>
        send<{ ok: boolean }>('POST', `/api/manual/plans/${encodeURIComponent(id)}/cancel`, {
            by,
            reason: reason ?? null,
        }),

    // --- UI execution: registry + runs ----------------------------------------

    registry: () => get<{ count: number; definitions: RegistryEntry[] }>('/api/registry'),

    registryDefinition: (id: string) =>
        get<{ definition: RegistryDefinition; suggested_environment?: string | null }>(
            `/api/registry/${encodeURIComponent(id)}`,
        ),

    /** A suggested test, with nothing kept. */
    candidate: (id: string) => get<CandidateDetail>(`/api/candidates/${encodeURIComponent(id)}`),

    makeDraft: (candidate: string) => send<MadeDraft>('POST', '/api/drafts', { candidate }),

    draft: (id: string, version?: string) =>
        get<DraftDetail>(
            `/api/drafts/${encodeURIComponent(id)}` +
                (version ? `?version=${encodeURIComponent(version)}` : ''),
        ),

    dryRun: (registry_id: string, vars: Record<string, string>, env?: string, target?: string) =>
        send<DryRunResponse>('POST', '/api/runs/dry-run', { registry_id, vars, env, target }),

    /** The dry run of a suggested test, as its draft would have it. */
    dryRunOfCandidate: (candidate: string, env: string, target?: string) =>
        send<DryRunResponse>('POST', '/api/runs/dry-run', { candidate, env, target }),

    startRun: (
        registry_id: string,
        vars: Record<string, string>,
        env: string,
        target?: string,
        execution_hash?: string,
    ) =>
        send<{ run_id: string; state: string; tier?: ApprovalTier }>('POST', '/api/runs', {
            registry_id,
            vars,
            env,
            target,
            execution_hash,
        }),

    runs: (state?: string, limit = 100) => {
        const qs = new URLSearchParams();
        if (state) qs.set('state', state);
        qs.set('limit', String(limit));
        return get<{ count: number; runs: RunRow[] }>(`/api/runs?${qs}`);
    },

    run: (id: string) => get<RunDetail>(`/api/runs/${encodeURIComponent(id)}`),

    // Counterfactual impact of a run; rejects (404) when it has no samples.
    runImpact: (id: string) => get<RunImpact>(`/api/runs/${encodeURIComponent(id)}/impact`),

    stopRun: (id: string) =>
        send<{ run_id: string; stop: string }>(
            'POST',
            `/api/runs/${encodeURIComponent(id)}/stop`,
            {},
        ),

    /** Run the failed rollback of a run once more (admin only). */
    retryRollback: (id: string) =>
        send<RetriedRollback>('POST', `/api/runs/${encodeURIComponent(id)}/retry-rollback`, {}),

    /** Try the failed rollback once more, and end the run also when it fails
        again (admin only). */
    closeRollback: (id: string) =>
        send<RetriedRollback>('POST', `/api/runs/${encodeURIComponent(id)}/retry-rollback`, {
            close: true,
        }),

    // --- T10: approval workflow -------------------------------------------------

    approvals: () => get<ApprovalQueue>('/api/approvals'),

    // An approval and a break-glass send what the page showed, so the
    // daemon refuses them when the request changed in the meantime.
    approveRun: (id: string, shown: ShownRequest, note?: string) =>
        send<{ run_id: string; state: 'queued' | 'pending_approval' }>(
            'POST',
            `/api/runs/${encodeURIComponent(id)}/approve`,
            { note: note ?? null, pin: shown.pin_hash, binding: shown.binding },
        ),

    rejectRun: (id: string, note?: string) =>
        send<{ run_id: string; state: 'rejected' }>(
            'POST',
            `/api/runs/${encodeURIComponent(id)}/reject`,
            { note: note ?? null },
        ),

    breakGlass: (id: string, shown: ShownRequest, justification: string) =>
        send<{ run_id: string; state: 'queued'; break_glass: boolean }>(
            'POST',
            `/api/runs/${encodeURIComponent(id)}/break-glass`,
            { justification, pin: shown.pin_hash, binding: shown.binding },
        ),

    // --- Admin: user management -------------------------------------------------

    users: () => get<{ users: AdminUser[] }>('/api/users'),

    createUser: (req: {
        username: string;
        password?: string;
        role: string;
        env_scopes?: string[];
    }) => send<CreateUserResponse>('POST', '/api/users', req),

    setUserRole: (id: string, role: string) =>
        send<{ ok: boolean }>('POST', `/api/users/${encodeURIComponent(id)}/role`, { role }),

    setUserDisabled: (id: string, disabled: boolean) =>
        send<{ ok: boolean }>('POST', `/api/users/${encodeURIComponent(id)}/disable`, { disabled }),

    resetUserPassword: (id: string, password: string) =>
        send<{ ok: boolean; must_change: boolean }>(
            'POST',
            `/api/users/${encodeURIComponent(id)}/password`,
            { password },
        ),

    setUserScopes: (id: string, environments: string[]) =>
        send<{ ok: boolean }>('POST', `/api/users/${encodeURIComponent(id)}/scopes`, {
            environments,
        }),

    stopAllRuns: () =>
        send<{ requested: number; stopped: number; skipped_terminal: number }>(
            'POST',
            '/api/runs/stop-all',
            {},
        ),

    schedules: () => get<{ count: number; schedules: Schedule[] }>('/api/schedules'),

    events: (params: Record<string, string>) => {
        const qs = new URLSearchParams(
            Object.entries(params).filter(([, v]) => v !== ''),
        ).toString();
        return get<{ count: number; events: RunEvent[] }>(`/api/events${qs ? `?${qs}` : ''}`);
    },

    webhooks: () =>
        get<{ count: number; webhooks: Webhook[]; known_events?: string[] }>('/api/webhooks'),

    createWebhook: (req: { name: string; url: string; events?: string[] }) =>
        send<CreateWebhookResponse>('POST', '/api/webhooks', req),

    setWebhookEnabled: (id: string, enabled: boolean) =>
        send<{ ok: boolean }>('POST', `/api/webhooks/${encodeURIComponent(id)}/enable`, {
            enabled,
        }),

    deleteWebhook: (id: string) =>
        send<{ ok: boolean }>('POST', `/api/webhooks/${encodeURIComponent(id)}/delete`, {}),

    gamedays: () => get<{ count: number; gamedays: GameDayEntry[] }>('/api/gamedays'),

    gameday: (id: string) => get<GameDayDetail>(`/api/gamedays/${encodeURIComponent(id)}`),

    gamedayBoard: () => get<GameDayBoard>('/api/gamedays/board'),

    gamedayScoreboard: (id: string) =>
        get<GameDayScoreboard>(`/api/gamedays/${encodeURIComponent(id)}/scoreboard`),

    validateGameday: (toon: string, experiments: Record<string, string>) =>
        send<ValidateGameDayResponse>('POST', '/api/gamedays/validate', { toon, experiments }),

    startCampaign: (id: string, env: string) =>
        send<{ run_id: string; state: string; steps: number }>(
            'POST',
            `/api/gamedays/${encodeURIComponent(id)}/runs`,
            { env },
        ),

    // The runs of a GameDay definition, newest first: its campaign parents.
    gamedayCampaigns: (gamedayId: string) =>
        get<{ count: number; runs: RunRow[] }>(
            `/api/runs?registry_id=${encodeURIComponent(gamedayId)}&limit=10`,
        ),

    campaignRuns: (parentId: string) =>
        get<{ count: number; runs: RunRow[] }>(
            `/api/runs?gameday_id=${encodeURIComponent(parentId)}&limit=100`,
        ),

    createSchedule: (req: {
        name: string;
        registry_id: string;
        interval_s: number;
        vars?: Record<string, string>;
        env?: string;
        target?: string;
    }) => send<Schedule>('POST', '/api/schedules', req),

    setScheduleEnabled: (id: string, enabled: boolean) =>
        send<{ ok: boolean }>('POST', `/api/schedules/${encodeURIComponent(id)}/enable`, {
            enabled,
        }),

    deleteSchedule: (id: string) =>
        send<{ ok: boolean }>('POST', `/api/schedules/${encodeURIComponent(id)}/delete`, {}),

    allowedTests: () => get<AllowedTests>('/api/bindings'),

    /** Allow the test that the dry run with the token `execution_hash` showed. */
    allowTest: (req: PlannedRun & { execution_hash?: string }) =>
        send<{ binding: AllowedTest }>('POST', '/api/bindings', req),

    disallowTest: (id: string) =>
        send<{ ok: boolean }>('POST', `/api/bindings/${encodeURIComponent(id)}/delete`, {}),

    tokens: () => get<{ tokens: ApiToken[] }>('/api/tokens'),

    createToken: (req: {
        name: string;
        user_id?: string;
        expires_at_ns?: number;
        kind?: TokenKind;
        environment?: string;
    }) => send<CreateTokenResponse>('POST', '/api/tokens', req),

    revokeToken: (id: string) =>
        send<{ ok: boolean }>('POST', `/api/tokens/${encodeURIComponent(id)}/revoke`, {}),

    // --- Authoring: fault catalog + scaffold ------------------------------------

    catalog: () => get<CatalogResponse>('/api/authoring/catalog'),

    scaffold: (req: ScaffoldRequest) =>
        send<ScaffoldResponse>('POST', '/api/authoring/scaffold', req),

    /** Validates AND registers an experiment TOON (content-hash deduped) —
      the explicit registration step after authoring. */
    validateToon: (toon: string, vars: Record<string, string> = {}) =>
        send<ValidateToonResponse>('POST', '/api/runs/validate', { toon, vars }),
};

// --- formatting helpers ----------------------------------------------------

export function fmtKpi(value: number | null, unit: string): string {
    if (value === null || value === undefined || Number.isNaN(value)) return '—';
    if (unit === 'ratio') return `${(value * 100).toFixed(1)}%`;
    if (unit === 'seconds') return `${value.toFixed(1)}s`;
    return `${Math.round(value)}`;
}

export function fmtDelta(
    delta: number | null,
    unit: string,
): { text: string; cls: 'up' | 'down' | 'flat' } {
    if (delta === null || delta === undefined || Number.isNaN(delta)) {
        return { text: '', cls: 'flat' };
    }
    // A change shows as much as its value does: a tenth of a point or of a
    // second, or a whole count.
    const eps = unit === 'ratio' ? 0.0005 : unit === 'seconds' ? 0.05 : 0.5;
    const sign = delta >= 0 ? '+' : '';
    const text =
        unit === 'ratio'
            ? `${sign}${(delta * 100).toFixed(1)}pp`
            : unit === 'seconds'
              ? `${sign}${delta.toFixed(1)}s`
              : `${sign}${Math.round(delta)}`;
    return { text, cls: delta > eps ? 'up' : delta < -eps ? 'down' : 'flat' };
}

/**
 * A time to the second. The year shows when it is not the current year:
 * "19 Dec" of last year must not read as a date to come, and a time of
 * this year stays short in a table.
 */
export function fmtTs(ns: number, nowMs = Date.now()): string {
    const at = new Date(ns / 1_000_000);
    const otherYear = at.getFullYear() !== new Date(nowMs).getFullYear();
    return at.toLocaleString(undefined, {
        ...(otherYear ? { year: 'numeric' } : {}),
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
    });
}

export function fmtAgo(ns: number): string {
    const s = Math.max(0, (Date.now() - ns / 1_000_000) / 1000);
    if (s < 60) return `${Math.round(s)}s ago`;
    if (s < 3600) return `${Math.round(s / 60)}m ago`;
    if (s < 86400) return `${Math.round(s / 3600)}h ago`;
    return `${Math.round(s / 86400)}d ago`;
}

/** Future-time counterpart of {@link fmtAgo} (next-fire countdowns). */
export function fmtIn(ns: number): string {
    const s = (ns / 1_000_000 - Date.now()) / 1000;
    if (s <= 0) return 'due';
    if (s < 60) return `in ${Math.round(s)}s`;
    if (s < 3600) return `in ${Math.round(s / 60)}m`;
    if (s < 86400) return `in ${Math.round(s / 3600)}h`;
    return `in ${Math.round(s / 86400)}d`;
}

/** Seconds → compact interval label (`900` → "15m", `86400` → "1d"). */
export function fmtInterval(s: number): string {
    if (s % 604800 === 0) return `${s / 604800}w`;
    if (s % 86400 === 0) return `${s / 86400}d`;
    if (s % 3600 === 0) return `${s / 3600}h`;
    if (s % 60 === 0) return `${s / 60}m`;
    return `${s}s`;
}

export function fmtDuration(ns: number | null): string {
    if (ns === null || ns === undefined) return '—';
    const ms = ns / 1_000_000;
    if (ms < 1000) return `${Math.round(ms)}ms`;
    if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
    return `${Math.floor(ms / 60_000)}m ${Math.round((ms % 60_000) / 1000)}s`;
}

export function shortId(id: string): string {
    return id.length > 8 ? id.slice(0, 8) : id;
}

/**
 * Run states in which a run can still transition — keep polling. Anything
 * not in this set is treated as terminal, so unknown future terminal states
 * stop the poll loop automatically. `pending_approval` (T10) is active: the
 * run is parked until one person approves it, the request is rejected, or
 * its TTL lapses.
 */
export const ACTIVE_RUN_STATES: ReadonlySet<string> = new Set([
    'queued',
    'validating',
    'running',
    'stopping',
    'pending_approval',
]);
