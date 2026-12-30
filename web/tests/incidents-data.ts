// The answers of the incident routes for the mocked tests of the Incidents
// pages and their style snapshots: one incident of the demo entity as the
// full view gives it to an Operator, and as the outline view gives it to a
// Viewer, with no text.
import type { Page } from '@playwright/test';

import type {
    CausesRead,
    Incident,
    IncidentCauses,
    IncidentDetail,
    IncidentFeed,
    IncidentLinkAdded,
    IncidentList,
    IncidentVersion,
    ToolIncident,
} from '../src/lib/types';
import { NO_CAUSES } from './odd-data';

export const LEI = '529900T8BM49AURSDO55';
export const REFERENCE = 'DEMO-INC-1';
export const DESCRIPTION = 'Demo: the order API stopped taking payments.';
export const RECORD = 'Demo: on call paged, failover to the standby pool started.';
export const LATE =
    'DEMO-INC-1: intermediate report sent 21 h 30 min after its deadline (2026-11-10 12:30 UTC)';
export const TEST = 'api-worker freeze — heartbeat recovers after SIGSTOP injection';

const FIELDS = {
    '1.1': 'final_report',
    '2.1': REFERENCE,
    '2.4': DESCRIPTION,
    '2.5': ['critical_services_affected', 'duration_and_service_downtime'],
    '3.23': ['system_failure'],
    '3.34': 'Demo: failed over to the standby worker pool.',
    '4.1': ['system_failure_malfunction'],
    '4.6': 'Demo: the worker pool restarts a frozen worker. The api-worker freeze test checks it.',
};

const RECORDS = [{ at: '2026-11-07T08:20:00Z', text: RECORD }];

export const FEED: IncidentFeed = {
    connected: true,
    reason: null,
    last_import: {
        import_id: 'imp-0001',
        imported_at: '2026-12-07T09:00:00Z',
        imported_by: 'admin',
        source_format: 'tumult-v1',
        period: { from: '2026-11-07', to: '2026-12-07' },
        incidents: 1,
    },
};

export const version = (
    stage: IncidentVersion['stage'],
    submitted_at: string,
    time_given = true,
): IncidentVersion => ({
    stage,
    submitted_at,
    time_given,
    recorded_at: '2026-12-07T09:00:00Z',
    authority_reference: null,
    import_id: 'imp-0001',
    source: 'dora-its',
    content_sha256: `${stage}-sha`,
    fields: FIELDS,
    records: RECORDS,
});

/** The incident of the demo as an Operator reads it. */
export function fullIncident(over: Partial<Incident> = {}): Incident {
    return {
        reference: REFERENCE,
        authority_reference: null,
        stage: 'final',
        major: true,
        submitted_at: '2026-11-27T15:00:00Z',
        versions: 3,
        dates: {
            '3.2': '2026-11-07T07:55:00Z',
            '2.2': '2026-11-07T08:10:00Z',
            '2.3': '2026-11-07T09:00:00Z',
            '3.3': '2026-11-07T11:40:00Z',
            '4.7': '2026-11-25T16:00:00Z',
            '4.8': '2026-11-27T12:00:00Z',
        },
        links: [
            {
                kind: 'function',
                target: 'cif-0001',
                added_by: 'admin',
                added_at: '2026-12-07T09:00:00Z',
                import_id: 'imp-0001',
            },
            {
                kind: 'service',
                target: 'api-worker',
                added_by: 'admin',
                added_at: '2026-12-07T09:00:00Z',
                import_id: 'imp-0001',
            },
            {
                kind: 'test',
                target: TEST,
                added_by: 'admin',
                added_at: '2026-12-07T09:00:00Z',
                import_id: 'imp-0001',
            },
        ],
        state: { closed: true, tested_before: false, late: [LATE], time_not_given: [] },
        not_scored: null,
        fields: FIELDS,
        records: RECORDS,
        ...over,
    };
}

/** The same incident with no text, as a Viewer reads it. */
export function outline<T extends { fields?: unknown; records?: unknown }>(entry: T): T {
    const copy = { ...entry };
    delete copy.fields;
    delete copy.records;
    return copy;
}

const HISTORY: IncidentVersion[] = [
    version('initial', '2026-11-07T12:30:00Z'),
    version('intermediate', '2026-11-11T10:00:00Z'),
    version('final', '2026-11-27T15:00:00Z'),
];

export function list(
    view: 'full' | 'outline',
    incidents: Incident[] = [fullIncident()],
    feed: IncidentFeed | null = FEED,
    fromTools: ToolIncident[] = [],
): IncidentList {
    const shown = view === 'full' ? incidents : incidents.map(outline);
    const from_tools = { incidents: fromTools, truncated: false };
    return { lei: LEI, view, feed, incidents: shown, from_tools };
}

export function detail(
    view: 'full' | 'outline',
    over: Partial<Incident> = {},
    reports: IncidentVersion[] = HISTORY,
): IncidentDetail {
    const history = view === 'full' ? reports : reports.map(outline);
    const incident = { ...fullIncident(over), history };
    return { lei: LEI, view, incident: view === 'full' ? incident : outline(incident) };
}

/** A title and a post-mortem that try to be more than text. */
export const EVIL = '<img src=x onerror="window.owned=1"> [here](javascript:alert(1))';

/** An incident of PagerDuty that is over, with a test, as an Operator reads it. */
export function toolIncident(over: Partial<ToolIncident> = {}): ToolIncident {
    return {
        lei: 'tool:pagerduty-team',
        connector: 'pagerduty-team',
        tool: 'PagerDuty',
        reference: 'PT4KHLK',
        environment: 'staging',
        status: 'over',
        is_read: true,
        last_read_at: '2026-12-01T12:05:00Z',
        severity: 'P1',
        title: 'orders-db is down',
        link: 'https://team.pagerduty.example/incidents/PT4KHLK',
        started_at: '2026-12-01T10:00:00Z',
        ended_at: '2026-12-01T10:42:00Z',
        changed_at: '2026-12-01T12:00:00Z',
        first_seen_at: '2026-12-01T10:05:00Z',
        links: [
            {
                kind: 'service',
                target: 'orders-db',
                added_by: 'connector pagerduty-team',
                added_at: '2026-12-01T10:05:00Z',
                import_id: 'read-0001',
            },
        ],
        test: {
            can_make: true,
            suggestion: 'sug-1',
            candidate: 'cand-1',
            summary: {
                does: 'Stop orders-db for 2 seconds and start it again',
                passes: 'It must be back within 10 seconds.',
                steps: ['Stop orders-db for 2 seconds and start it again.'],
            },
        },
        ...over,
    };
}

/** The answer for one incident of a tool. */
export function toolDetail(
    view: 'full' | 'outline',
    over: Partial<ToolIncident> = {},
): IncidentDetail {
    const tool_incident = toolIncident(over);
    return { lei: tool_incident.lei, view, tool_incident };
}

const me = (role: 'viewer' | 'operator') => ({
    auth_required: true,
    authenticated: true,
    username: role === 'viewer' ? 'vicky' : 'olga',
    role,
    env_scopes: [],
});

/** Serve the incident routes as the API gives them to `role`: a Viewer
    the outline view, an Operator the full one. A change of a link gets
    `answers.added` or `{"removed": true}`. Returns the paths asked, a
    change with its method first. */
export async function serveIncidents(
    page: Page,
    role: 'viewer' | 'operator',
    answers: {
        list?: IncidentList;
        detail?: IncidentDetail;
        added?: IncidentLinkAdded;
        /** The causes until one is confirmed. */
        causes?: IncidentCauses;
        /** The causes after that. */
        confirmed?: IncidentCauses;
        read?: CausesRead;
    } = {},
): Promise<string[]> {
    const view = role === 'viewer' ? 'outline' : 'full';
    const asked: string[] = [];
    let causes = answers.causes ?? NO_CAUSES;
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const method = route.request().method();
        asked.push(`${method === 'GET' ? '' : `${method} `}${url.pathname}${url.search}`);
        let body: unknown = {};
        if (url.pathname === '/api/me') body = me(role);
        else if (url.pathname === '/api/incidents') body = answers.list ?? list(view);
        else if (url.pathname.endsWith('/causes/read')) {
            asked.push(`body ${route.request().postData()}`);
            body = answers.read;
        } else if (method === 'POST' && url.pathname.endsWith('/causes')) {
            causes = answers.confirmed ?? causes;
            body = { confirmed: true };
        } else if (method === 'POST') body = answers.added ?? { added: true, warnings: [] };
        else if (method === 'DELETE') body = { removed: true };
        else if (url.pathname.endsWith('/causes')) body = causes;
        else if (url.pathname.startsWith('/api/incidents/')) body = answers.detail ?? detail(view);
        await route.fulfill({ status: 200, json: body });
    });
    return asked;
}
