import { describe, expect, it } from 'vitest';

import {
    INCIDENTS_GUIDE_URL,
    LINK_KINDS,
    LINK_TARGET_HINTS,
    OUTLINE_NOTE,
    addedText,
    datesOf,
    emptyText,
    feedText,
    fieldRows,
    incidentHref,
    lateLines,
    linkHref,
    loopLabel,
    loopText,
    mayLink,
    occurred,
    sentText,
    stageLabel,
    testedBeforeText,
    when,
} from './incidents';
import type { Incident, IncidentFeed, IncidentLink, IncidentVersion, MeResponse } from './types';

const LEI = '529900T8BM49AURSDO55';

function incident(over: Partial<Incident> = {}): Incident {
    return {
        reference: 'INC-1',
        authority_reference: null,
        stage: 'final',
        major: true,
        submitted_at: '2026-03-30T15:00:00Z',
        versions: 3,
        dates: {},
        links: [],
        state: { closed: false, tested_before: false, late: [], time_not_given: [] },
        not_scored: null,
        ...over,
    };
}

function link(kind: IncidentLink['kind'], target: string): IncidentLink {
    return {
        kind,
        target,
        added_by: 'olga',
        added_at: '2026-03-02T12:30:00Z',
        import_id: 'imp-1',
    };
}

const feed = (over: Partial<IncidentFeed> = {}): IncidentFeed => ({
    connected: true,
    reason: null,
    last_import: {
        import_id: 'imp-1',
        imported_at: '2026-12-07T10:15:30Z',
        imported_by: 'olga',
        source_format: 'tumult-v1',
        period: { from: '2026-01-01', to: '2026-12-31' },
        incidents: 1,
    },
    ...over,
});

describe('incidents', () => {
    it('names each stage as the report it is', () => {
        expect(stageLabel('initial')).toBe('initial notification');
        expect(stageLabel('intermediate')).toBe('intermediate report');
        expect(stageLabel('final')).toBe('final report');
        expect(stageLabel('reclassified')).toBe('reclassified as non-major');
    });

    it('writes a time of the API in UTC to the minute', () => {
        expect(when('2026-03-02T08:10:59Z')).toBe('2026-03-02 08:10 UTC');
    });

    it('lists the dates of an incident in the order it lived them, by name', () => {
        const dates = datesOf(
            incident({
                dates: {
                    '4.8': '2026-03-20T12:00:00Z',
                    '2.2': '2026-03-02T08:10:00Z',
                    '3.2': '2026-03-02T07:55:00Z',
                    '9.9': '2026-03-21T00:00:00Z',
                },
            }),
        );
        expect(dates).toEqual([
            { id: '3.2', label: 'Occurred', at: '2026-03-02T07:55:00Z' },
            { id: '2.2', label: 'Detected', at: '2026-03-02T08:10:00Z' },
            { id: '4.8', label: 'Resolved', at: '2026-03-20T12:00:00Z' },
            { id: '9.9', label: 'Field 9.9', at: '2026-03-21T00:00:00Z' },
        ]);
    });

    it('takes the time an incident occurred, else the time it was detected or classified', () => {
        const at = (dates: Record<string, string>) => occurred(incident({ dates }));
        expect(at({ '3.2': 'a', '2.2': 'b', '2.3': 'c' })).toBe('a');
        expect(at({ '2.2': 'b', '2.3': 'c' })).toBe('b');
        expect(at({ '2.3': 'c' })).toBe('c');
        expect(at({})).toBeNull();
    });

    it('says whether the loop of an incident is closed, open or not scored', () => {
        expect(
            loopLabel({ closed: true, tested_before: false, late: [], time_not_given: [] }),
        ).toBe('closed');
        expect(
            loopLabel({ closed: false, tested_before: true, late: [], time_not_given: [] }),
        ).toBe('open');
        expect(loopLabel(null)).toBe('not scored');
    });

    it('says why an open incident is open: no test linked, or none passed since', () => {
        const open = { closed: false, tested_before: false, late: [], time_not_given: [] };
        expect(loopText(incident({ state: open }))).toBe(
            'No test is linked, so it never closes. Link the test of its failure mode.',
        );
        expect(loopText(incident({ state: open, links: [link('test', 'db-failover')] }))).toBe(
            'A linked test has not passed since the incident was over.',
        );
        expect(loopText(incident({ state: { ...open, closed: true } }))).toBe(
            'Every linked test passed after the incident was over.',
        );
        expect(
            loopText(
                incident({ state: null, not_scored: 'the legal entity is not in the register' }),
            ),
        ).toBe('Not scored: the legal entity is not in the register.');
    });

    it('says why the score does not read an incident, as the API gives it', () => {
        const later = 'its first report counts as sent at 2026-12-09 23:59 UTC, after now';
        expect(loopText(incident({ state: null, not_scored: later }))).toBe(
            `Not scored: ${later}.`,
        );
        expect(loopText(incident({ state: null, not_scored: null }))).toBe(
            'Not scored: the score does not read it.',
        );
    });

    it('says a report was sent by a time when its file gives no time of its own', () => {
        const version = (time_given: boolean): IncidentVersion => ({
            stage: 'initial',
            submitted_at: '2026-03-02T23:59:59Z',
            time_given,
            recorded_at: '2026-12-07T09:00:00Z',
            authority_reference: null,
            import_id: 'imp-1',
            source: 'dora-its',
            content_sha256: 'sha',
        });
        expect(sentText(version(true))).toBe('2026-03-02 23:59 UTC');
        expect(sentText(version(false))).toBe('by 2026-03-02 23:59 UTC');
    });

    it('lists each late report, then each whose time is not given', () => {
        const state = {
            closed: false,
            tested_before: false,
            late: ['INC-1: final report not submitted, due 2026-04-04 23:59 UTC'],
            time_not_given: ['INC-1: initial notification sent by 2026-03-02 23:59 UTC'],
        };
        expect(lateLines(state)).toEqual([state.late[0], state.time_not_given[0]]);
        expect(lateLines(null)).toEqual([]);
    });

    it('lets an Operator and up with no environment scope change the links', () => {
        const signedIn = (role: MeResponse['role'], env_scopes: string[] = []): MeResponse => ({
            auth_required: true,
            authenticated: true,
            username: 'u',
            role,
            env_scopes,
        });
        expect(mayLink(null)).toBe(false);
        expect(mayLink({ auth_required: false, authenticated: false })).toBe(true);
        expect(mayLink(signedIn('viewer'))).toBe(false);
        expect(mayLink(signedIn('operator'))).toBe(true);
        expect(mayLink(signedIn('approver'))).toBe(true);
        expect(mayLink(signedIn('admin'))).toBe(true);
        expect(mayLink(signedIn('admin', ['staging']))).toBe(false);
        expect(mayLink({ auth_required: true, authenticated: false })).toBe(false);
    });

    it('says whether a link was new, then each warning of the daemon', () => {
        expect(addedText(true, [])).toBe('Linked.');
        expect(addedText(false, [])).toBe('It was linked already.');
        expect(addedText(true, ["test 'x' matches no run or manual record yet"])).toBe(
            "Linked. test 'x' matches no run or manual record yet",
        );
    });

    it('offers each kind of link with a hint of its target', () => {
        expect(LINK_KINDS).toEqual(['function', 'service', 'workload', 'test']);
        expect(LINK_TARGET_HINTS.test).toBe('the title of the experiment');
        expect(LINK_TARGET_HINTS.function).toBe('a function id of the register, such as cif-0001');
    });

    it('says whether a linked test ran before the incident', () => {
        expect(
            testedBeforeText({ closed: false, tested_before: true, late: [], time_not_given: [] }),
        ).toBe('A linked test ran before it occurred.');
        expect(
            testedBeforeText({ closed: false, tested_before: false, late: [], time_not_given: [] }),
        ).toBe('No linked test ran before it occurred.');
    });

    it('links a function to the DORA page, a service and a test to their runs', () => {
        expect(linkHref(link('function', 'cif-0001'), LEI)).toBe(`/scores?view=dora&lei=${LEI}`);
        expect(linkHref(link('service', 'payments api'), LEI)).toBe(
            '/experiments?target=payments%20api',
        );
        expect(linkHref(link('test', 'db failover — site B'), LEI)).toBe(
            `/experiments?q=${encodeURIComponent('db failover — site B')}`,
        );
        expect(linkHref(link('workload', 'wl:shop/deployment/api'), LEI)).toBeNull();
    });

    it('opens an incident at its legal entity and reference, each part escaped', () => {
        expect(incidentHref(LEI, 'INC/7 a')).toBe(`/incidents/${LEI}/INC%2F7%20a`);
    });

    it('says when the feed was last fed, or why it is not connected', () => {
        expect(feedText(feed())).toBe(
            'last import 2026-12-07 10:15 UTC: 1 incident for 2026-01-01 to 2026-12-31',
        );
        const none = feed({
            last_import: { ...feed().last_import!, incidents: 0 },
        });
        expect(feedText(none)).toBe(
            'last import 2026-12-07 10:15 UTC: no incident for 2026-01-01 to 2026-12-31',
        );
        const stale = feed({ connected: false, reason: 'no file in the year before' });
        expect(feedText(stale)).toBe('no file in the year before');
        expect(feedText(null)).toBe('not scored: the legal entity is not in the register');
        expect(feedText(undefined)).toBe('no legal entity in the register');
    });

    it('tells an empty list with no import from an import that said there was none', () => {
        expect(emptyText(feed({ connected: false, last_import: null }))).toBe(
            'No incident imported yet.',
        );
        expect(emptyText(feed())).toBe('The last import said there was no incident in its period.');
        expect(emptyText(undefined)).toBe('No incident imported yet.');
    });

    it('lists the text fields for an Operator by number, with a name where it has one', () => {
        expect(
            fieldRows({
                '4.6': 'Restarts a frozen worker.',
                '1.1': 'final_report',
                '2.1': 'INC-1',
                '2.2': '2026-03-02T08:10:00Z',
                '2.10': 'More.',
                '2.4': 'Card payments failed.',
                '2.5': ['critical_services_affected', 'data_losses'],
                '2.9': true,
                '3.4': 1200,
            }),
        ).toEqual([
            { id: '2.4', label: 'Description', value: 'Card payments failed.' },
            {
                id: '2.5',
                label: 'Classification criteria',
                value: 'critical_services_affected, data_losses',
            },
            { id: '2.9', label: 'Business continuity plan activated', value: 'yes' },
            { id: '2.10', label: 'Other information', value: 'More.' },
            { id: '3.4', label: 'Field 3.4', value: '1200' },
            { id: '4.6', label: 'Resolution', value: 'Restarts a frozen worker.' },
        ]);
    });

    it('says what a Viewer does not see, and links the guide', () => {
        expect(OUTLINE_NOTE).toBe(
            'Your role reads the ids, stages, dates and links. An Operator also reads the text of each report.',
        );
        expect(INCIDENTS_GUIDE_URL).toBe(
            'https://tumult.rs/guides/dora-incidents.html#read-the-incidents',
        );
    });
});
