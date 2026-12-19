// The Incidents page: how each stage, date, field and loop state of an
// imported incident reads, what the incident feed says, where each link of
// an incident goes, and who may change the links. A field is named by its
// number in the incident template of ITS (EU) 2025/302.

import type {
    Incident,
    IncidentFeed,
    IncidentLink,
    IncidentLinkKind,
    IncidentStage,
    IncidentState,
    IncidentVersion,
    MeResponse,
    Role,
} from './types';

/** How to import incidents and read them: the DORA score guide. */
export const INCIDENTS_GUIDE_URL =
    'https://tumult.rs/guides/dora-incidents.html#read-the-incidents';

/** What a Viewer is told about the text it does not see. */
export const OUTLINE_NOTE =
    'Your role reads the ids, stages, dates and links. An Operator also reads the text of each report.';

const STAGES: Readonly<Record<IncidentStage, string>> = {
    initial: 'initial notification',
    intermediate: 'intermediate report',
    final: 'final report',
    reclassified: 'reclassified as non-major',
};

/** The report a stage is. */
export const stageLabel = (stage: IncidentStage): string => STAGES[stage];

/** The date and time fields of the template, in the order an incident lives them. */
const DATE_FIELDS: readonly (readonly [string, string])[] = [
    ['3.2', 'Occurred'],
    ['2.2', 'Detected'],
    ['2.3', 'Classified as major'],
    ['3.3', 'Services recovered'],
    ['4.7', 'Root cause addressed'],
    ['4.8', 'Resolved'],
    ['4.16', 'Recurring incidents'],
];

/** The names of the other fields the page shows by name. */
const FIELD_NAMES: Readonly<Record<string, string>> = {
    '1.2': 'Entity that reported',
    '2.4': 'Description',
    '2.5': 'Classification criteria',
    '2.7': 'Discovery',
    '2.8': 'Origin at a third-party provider',
    '2.9': 'Business continuity plan activated',
    '2.10': 'Other information',
    '3.15': 'Duration',
    '3.16': 'Service downtime',
    '3.22': 'Critical services affected',
    '3.23': 'Type of the incident',
    '3.33': 'Temporary actions taken',
    '3.34': 'Temporary actions',
    '4.1': 'Root causes, high level',
    '4.2': 'Root causes, detailed',
    '4.3': 'Root causes, additional',
    '4.5': 'Root causes',
    '4.6': 'Resolution',
    '4.15': 'Recurring non-major incidents',
};

/** Fields the page shows elsewhere: the stage, the references and the dates. */
const SHOWN_ELSEWHERE = new Set(['1.1', '2.1', '3.1', ...DATE_FIELDS.map(([id]) => id)]);

const fieldName = (id: string) => FIELD_NAMES[id] ?? `Field ${id}`;

/** A time of the API (UTC, with `Z`) to the minute: `2026-03-02 08:10 UTC`. */
export function when(at: string): string {
    return `${at.slice(0, 10)} ${at.slice(11, 16)} UTC`;
}

export interface DateRow {
    id: string;
    label: string;
    at: string;
}

/** The dates of an incident by name, known fields first in the order of its life. */
export function datesOf(incident: Incident): DateRow[] {
    const known = DATE_FIELDS.filter(([id]) => incident.dates[id] !== undefined).map(
        ([id, label]) => ({ id, label, at: incident.dates[id] }),
    );
    const named = new Set(DATE_FIELDS.map(([id]) => id));
    const other = Object.keys(incident.dates)
        .filter((id) => !named.has(id))
        .sort(byNumber)
        .map((id) => ({ id, label: fieldName(id), at: incident.dates[id] }));
    return [...known, ...other];
}

/** When the incident occurred, else when it was detected or classified. */
export function occurred(incident: Incident): string | null {
    const { dates } = incident;
    return dates['3.2'] ?? dates['2.2'] ?? dates['2.3'] ?? null;
}

/** The loop of an incident in one word. */
export function loopLabel(state: IncidentState | null): 'closed' | 'open' | 'not scored' {
    if (!state) return 'not scored';
    return state.closed ? 'closed' : 'open';
}

/** Why the loop of an incident is closed or open, or why it is not scored. */
export function loopText(incident: Incident): string {
    const { state } = incident;
    if (!state) return `Not scored: ${incident.not_scored ?? 'the score does not read it'}.`;
    if (state.closed) return 'Every linked test passed after the incident was over.';
    if (!incident.links.some((l) => l.kind === 'test')) {
        return 'No test is linked, so it never closes. Link the test of its failure mode.';
    }
    return 'A linked test has not passed since the incident was over.';
}

/** Whether the failure mode of the incident was tested before it occurred. */
export function testedBeforeText(state: IncidentState): string {
    return state.tested_before
        ? 'A linked test ran before it occurred.'
        : 'No linked test ran before it occurred.';
}

/** Where a link of an incident opens: a function on the DORA page, a
    service and a test on the Experiments page. A workload has no page. */
export function linkHref(link: IncidentLink, lei: string): string | null {
    const target = encodeURIComponent(link.target);
    switch (link.kind) {
        case 'function':
            return `/scores?view=dora&lei=${encodeURIComponent(lei)}`;
        case 'service':
            return `/experiments?target=${target}`;
        case 'test':
            return `/experiments?q=${target}`;
        case 'workload':
            return null;
    }
}

/** When a report was sent, to the minute, or the latest time it was sent
    by when its file gives no time of its own. */
export function sentText(version: IncidentVersion): string {
    const at = when(version.submitted_at);
    return version.time_given ? at : `by ${at}`;
}

/** What the page says under the reports: each late report, then each
    report sent after its deadline by a time its file does not give. */
export function lateLines(state: IncidentState | null): string[] {
    if (!state) return [];
    return [...state.late, ...state.time_not_given];
}

/** The kinds of link, in the order of the API. */
export const LINK_KINDS: readonly IncidentLinkKind[] = ['function', 'service', 'workload', 'test'];

/** What the target of each kind of link is, as a hint in the empty field. */
export const LINK_TARGET_HINTS: Readonly<Record<IncidentLinkKind, string>> = {
    function: 'a function id of the register, such as cif-0001',
    service: 'a service name, such as payments-api',
    workload: 'a workload name',
    test: 'the title of the experiment',
};

/** What a Viewer is told about the links it cannot change. */
export const LINK_NOTE =
    'An Operator adds and removes links here, or with tumult incident link and unlink.';

const LINKERS: readonly Role[] = ['operator', 'approver', 'admin'];

/** Whether `me` may add and remove links: an Operator and up, with no
    environment scope, as an incident belongs to no environment. The API
    checks it again. */
export function mayLink(me: MeResponse | null): boolean {
    if (!me) return false;
    if (!me.auth_required) return true;
    if ((me.env_scopes ?? []).length > 0) return false;
    return me.authenticated && me.role !== undefined && LINKERS.includes(me.role);
}

/** What the page says after a link was added: whether it was new, then
    each warning. */
export function addedText(added: boolean, warnings: readonly string[]): string {
    const head = added ? 'Linked.' : 'It was linked already.';
    return [head, ...warnings].join(' ');
}

/** The page of one incident. */
export function incidentHref(lei: string, reference: string): string {
    return `/incidents/${encodeURIComponent(lei)}/${encodeURIComponent(reference)}`;
}

const incidentsText = (n: number) =>
    n === 0 ? 'no incident' : `${n} incident${n === 1 ? '' : 's'}`;

/** What the incident feed says: the last import, or why it is not connected. */
export function feedText(feed: IncidentFeed | null | undefined): string {
    if (feed === undefined) return 'no legal entity in the register';
    if (feed === null) return 'not scored: the legal entity is not in the register';
    const last = feed.last_import;
    if (!feed.connected || !last) return feed.reason ?? 'not connected';
    const { from, to } = last.period;
    return `last import ${when(last.imported_at)}: ${incidentsText(last.incidents)} for ${from} to ${to}`;
}

/** What an empty list says: nothing imported, or a file that said there was none. */
export function emptyText(feed: IncidentFeed | null | undefined): string {
    if (feed?.connected && feed.last_import) {
        return 'The last import said there was no incident in its period.';
    }
    return 'No incident imported yet.';
}

export interface FieldRow {
    id: string;
    label: string;
    value: string;
}

/** Field numbers in the order of the template: `2.9` before `2.10`, `1.3a` after `1.3`. */
function byNumber(a: string, b: string): number {
    return a.localeCompare(b, 'en', { numeric: true });
}

function valueText(value: unknown): string {
    if (Array.isArray(value)) return value.map(valueText).join(', ');
    if (typeof value === 'boolean') return value ? 'yes' : 'no';
    if (typeof value === 'string') return value;
    return JSON.stringify(value);
}

/** The fields of a report the page shows as text, by number. */
export function fieldRows(fields: Record<string, unknown>): FieldRow[] {
    return Object.keys(fields)
        .filter((id) => !SHOWN_ELSEWHERE.has(id))
        .sort(byNumber)
        .map((id) => ({ id, label: fieldName(id), value: valueText(fields[id]) }));
}
