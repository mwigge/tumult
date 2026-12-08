// The SLOs of the lake as the pages show them: the numbers of a window, the
// error budget a target leaves, and the draft of the guided flow of
// /slos/new, which turns the fields a person types into the file of an SLO.
// The API checks every rule of the file; the draft only writes it.

import type {
    MeResponse,
    Role,
    SloAlertSpec,
    SloCriticality,
    SloEvaluation,
    SloSpec,
    SliKind,
} from './types';

const DASH = '—';
const MINUTES_IN_A_DAY = 1440;

/** Whether `me` signed in with one of `roles`, or sign-in is off. */
function signedInAs(me: MeResponse | null, roles: Role[]): boolean {
    if (!me) return false;
    if (!me.auth_required) return true;
    return me.authenticated && me.role !== undefined && roles.includes(me.role);
}

/** Whether `me` may save a draft: an operator and up. The API checks it again. */
export function maySave(me: MeResponse | null): boolean {
    return signedInAs(me, ['operator', 'approver', 'admin']);
}

/** Whether `me` may activate or retire an SLO: an approver or an admin. */
export function mayDecide(me: MeResponse | null): boolean {
    return signedInAs(me, ['approver', 'admin']);
}

/**
 * The page of the SLO an `slo:<id>` node of the Star Map names. The id of
 * the node is already one path segment: the map encodes `%`, `/` and `|`.
 */
export function sloHref(nodeId: string): string {
    return `/slos/${nodeId.replace(/^slo:/, '')}`;
}

/** A share as a percent with two decimals, such as `99.51 %`; a dash with no events. */
export function percent(share: number | null): string {
    return share === null ? DASH : `${(share * 100).toFixed(2)} %`;
}

/** The share of the error budget left, as words. */
export function budgetText(left: number | null): string {
    if (left === null) return 'no events';
    if (left <= 0) return 'spent';
    return `${Math.floor(left * 100)} % left`;
}

/** A burn rate: how many times as fast as the target allows the budget burns. */
export function burnText(rate: number | null): string {
    return rate === null ? DASH : `${rate.toFixed(2)}×`;
}

/** The days the numbers come from, and how many of them the lake has counted. */
export function windowText(
    evaluation: Pick<SloEvaluation, 'from_day' | 'to_day' | 'covered_days'>,
    windowDays = 28,
): string {
    const span = `${evaluation.from_day} to ${evaluation.to_day}`;
    if (evaluation.covered_days >= windowDays) return span;
    return `${span}, ${evaluation.covered_days} of ${windowDays} days counted`;
}

/**
 * The error budget of `target` over `windowDays` days as a time: how long
 * the service may fail in the window, such as `3 h 22 min`.
 */
export function budgetTime(target: number, windowDays: number): string {
    const share = 1 - target;
    if (!(share > 0 && share < 1) || !(windowDays > 0)) return DASH;
    const minutes = share * windowDays * MINUTES_IN_A_DAY;
    if (minutes < 1) return `${Math.round(minutes * 60)} s`;
    const whole = Math.round(minutes);
    if (whole < 60) return `${whole} min`;
    const hours = Math.floor(whole / 60);
    return `${hours} h ${whole - hours * 60} min`;
}

/**
 * The two burn-rate alerts the SLO guide teaches: a page when 2 % of the
 * budget burns in an hour, and a ticket when 10 % burns in three days.
 */
export const ALERT_PRESETS = {
    page: { name: 'page', long: '1h', short: '5m', burn_rate: 14.4 },
    ticket: { name: 'ticket', long: '3d', short: '6h', burn_rate: 1 },
} as const satisfies Record<string, SloAlertSpec>;

/** The fields of the guided flow, as a person types them. */
export interface SloDraft {
    id: string;
    name: string;
    service: string;
    environment: string;
    /** One operation on each line: `http.route`, else the span name. */
    operations: string;
    kind: SliKind;
    source: 'spans' | 'metric';
    metric: string;
    /** The status code a good event stays below, for availability. */
    statusBelow: string;
    /** The time a good event takes at most, for latency. */
    thresholdMs: string;
    targetPercent: string;
    windowDays: string;
    criticality: SloCriticality;
    fn: string;
    journey: string;
    page: boolean;
    ticket: boolean;
}

/** An empty draft, with the target and the window the guide starts from. */
export function blankDraft(): SloDraft {
    return {
        id: '',
        name: '',
        service: '',
        environment: '',
        operations: '',
        kind: 'availability',
        source: 'spans',
        metric: '',
        statusBelow: '500',
        thresholdMs: '',
        targetPercent: '99.5',
        windowDays: '28',
        criticality: 'major',
        fn: '',
        journey: '',
        page: false,
        ticket: false,
    };
}

/** A share as the percent a person types: `0.995` is `99.5`. */
function percentText(share: number): string {
    return String(Number((share * 100).toFixed(6)));
}

/** The draft of the SLO `spec`, such as a proposal. */
export function draftOf(spec: SloSpec): SloDraft {
    const alerts = spec.alerting ?? [];
    const on = (name: string) => alerts.some((alert) => alert.name === name);
    const good = spec.sli.good ?? {};
    return {
        id: spec.id,
        name: spec.name,
        service: spec.service,
        environment: spec.environment ?? '',
        operations: (spec.sli.operations ?? []).join('\n'),
        kind: spec.sli.kind,
        source: spec.sli.source,
        metric: spec.sli.metric ?? '',
        statusBelow: good.http_status_below === undefined ? '' : String(good.http_status_below),
        thresholdMs: good.threshold_ms === undefined ? '' : String(good.threshold_ms),
        targetPercent: percentText(spec.objective.target),
        windowDays: String(spec.objective.window_days),
        criticality: spec.criticality ?? 'major',
        fn: spec.function ?? '',
        journey: spec.journey ?? '',
        page: on(ALERT_PRESETS.page.name),
        ticket: on(ALERT_PRESETS.ticket.name),
    };
}

/** `{ [key]: value }` when `value` is not blank, else nothing. */
function given<K extends string>(key: K, value: string): Partial<Record<K, string>> {
    const text = value.trim();
    return text === '' ? {} : ({ [key]: text } as Record<K, string>);
}

/** The rule that makes an event good, from the fields of its kind. */
function goodOf(draft: SloDraft): SloSpec['sli']['good'] | undefined {
    const text = draft.kind === 'availability' ? draft.statusBelow : draft.thresholdMs;
    if (text.trim() === '') return undefined;
    const value = Number(text);
    return draft.kind === 'availability' ? { http_status_below: value } : { threshold_ms: value };
}

/** The file of the SLO a draft makes, as the API takes it. */
export function specOf(draft: SloDraft): SloSpec {
    const operations = draft.operations
        .split('\n')
        .map((operation) => operation.trim())
        .filter((operation) => operation !== '');
    const good = goodOf(draft);
    const alerting = [
        ...(draft.page ? [ALERT_PRESETS.page] : []),
        ...(draft.ticket ? [ALERT_PRESETS.ticket] : []),
    ];
    return {
        id: draft.id.trim(),
        name: draft.name.trim(),
        service: draft.service.trim(),
        ...given('environment', draft.environment),
        ...given('function', draft.fn),
        ...given('journey', draft.journey),
        sli: {
            kind: draft.kind,
            source: draft.source,
            ...(draft.source === 'metric' ? given('metric', draft.metric) : {}),
            ...(operations.length > 0 ? { operations } : {}),
            ...(good ? { good } : {}),
        },
        objective: {
            target: Number((Number(draft.targetPercent) / 100).toFixed(8)),
            window_days: Number(draft.windowDays),
        },
        criticality: draft.criticality,
        ...(alerting.length > 0 ? { alerting: alerting.map((alert) => ({ ...alert })) } : {}),
    };
}
