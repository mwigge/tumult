import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import {
    ALERT_PRESETS,
    alertText,
    bandText,
    blankDraft,
    budgetText,
    budgetTime,
    burnText,
    draftOf,
    isSaver,
    keptText,
    mayDecide,
    maySave,
    NAME_AN_SLO_URL,
    percent,
    sloHref,
    specOf,
    testRows,
    testThisSli,
    unmatchedText,
    windowText,
} from './slos';
import type { MeResponse, Role, SloSpec, SloTestRun } from './types';

/** A person who signed in with `role`. */
const signedIn = (role: Role): MeResponse => ({ auth_required: true, authenticated: true, role });

describe('who may change an SLO', () => {
    it('lets an operator and up save a draft, and anyone while sign-in is off', () => {
        expect(maySave(signedIn('viewer'))).toBe(false);
        for (const role of ['operator', 'approver', 'admin'] as const) {
            expect(maySave(signedIn(role)), role).toBe(true);
        }
        expect(maySave({ auth_required: false, authenticated: false })).toBe(true);
        expect(maySave({ auth_required: true, authenticated: false })).toBe(false);
        expect(maySave(null)).toBe(false);
    });

    it('lets an approver and an admin decide, and anyone while sign-in is off', () => {
        for (const role of ['viewer', 'operator'] as const) {
            expect(mayDecide(signedIn(role)), role).toBe(false);
        }
        for (const role of ['approver', 'admin'] as const) {
            expect(mayDecide(signedIn(role)), role).toBe(true);
        }
        expect(mayDecide({ auth_required: false, authenticated: false })).toBe(true);
        expect(mayDecide({ auth_required: true, authenticated: false, role: 'admin' })).toBe(false);
        expect(mayDecide(null)).toBe(false);
    });

    it('knows the approver who saved a draft, and no one while sign-in is off', () => {
        const ada: MeResponse = { ...signedIn('approver'), username: 'ada' };

        expect(isSaver(ada, 'ada')).toBe(true);
        expect(isSaver(ada, 'bo')).toBe(false);
        expect(isSaver(ada, undefined)).toBe(false);
        expect(isSaver({ ...ada, authenticated: false }, 'ada')).toBe(false);
        expect(isSaver({ auth_required: false, authenticated: true, username: 'ada' }, 'ada')).toBe(
            false,
        );
        expect(isSaver({ ...signedIn('approver') }, undefined)).toBe(false);
        expect(isSaver(null, 'ada')).toBe(false);
    });
});

/** The SLO a proposal of the orders route makes. */
const PROPOSED: SloSpec = {
    id: 'demo-app-get-orders-availability',
    name: 'demo-app GET /orders availability',
    service: 'demo-app',
    environment: 'demo',
    sli: {
        kind: 'availability',
        source: 'spans',
        operations: ['GET /orders'],
        good: { http_status_below: 500 },
    },
    objective: { target: 0.995, window_days: 28 },
    criticality: 'major',
};

describe('the page of an SLO node of the Star Map', () => {
    it('is the page of the SLO the node id names', () => {
        expect(sloHref('slo:orders-availability')).toBe('/slos/orders-availability');
        expect(sloHref('slo:a%2Fb')).toBe('/slos/a%2Fb');
    });
});

describe('the numbers of a window', () => {
    it('writes a share as a percent with two decimals, and a dash with no events', () => {
        expect(percent(0.9951)).toBe('99.51 %');
        expect(percent(1)).toBe('100.00 %');
        expect(percent(null)).toBe('—');
    });

    it('says how much of the budget is left, and that a spent budget is spent', () => {
        expect(budgetText(0.625)).toBe('62 % left');
        expect(budgetText(0)).toBe('spent');
        expect(budgetText(null)).toBe('no events');
    });

    it('writes a burn rate as a multiple of the rate the target allows', () => {
        expect(burnText(1.4)).toBe('1.40×');
        expect(burnText(0)).toBe('0.00×');
        expect(burnText(null)).toBe('—');
    });

    it('writes the window of the numbers as its first and last day', () => {
        expect(windowText({ from_day: '2026-11-10', to_day: '2026-12-07', covered_days: 28 })).toBe(
            '2026-11-10 to 2026-12-07',
        );
        expect(windowText({ from_day: '2026-11-10', to_day: '2026-12-07', covered_days: 3 })).toBe(
            '2026-11-10 to 2026-12-07, 3 of 28 days counted',
        );
    });
});

describe('an alert on the daily counts of the lake', () => {
    const ticket = { name: 'ticket', long: '3d', short: '6h', burn_rate: 1 };

    it('fires or stays quiet when the counts settle it', () => {
        expect(alertText({ ...ticket, firing: true, long_burn_rate: 2 })).toBe('firing');
        expect(alertText({ ...ticket, firing: false, long_burn_rate: 0.4 })).toBe('quiet');
    });

    it('may fire when its long window burns at its rate and days cannot tell the short one', () => {
        expect(alertText({ ...ticket, firing: null, long_burn_rate: 6.44 })).toBe(
            'may fire: the 3d window burns 6.44×, the 6h window needs counts finer than a day',
        );
    });

    it('needs finer counts when days cannot tell its long window either', () => {
        const page = { name: 'page', long: '1h', short: '5m', burn_rate: 14.4 };
        expect(alertText({ ...page, firing: null, long_burn_rate: null })).toBe(
            'needs counts finer than a day',
        );
    });
});

describe('the error budget of a target', () => {
    it('is the time the window lets the service fail', () => {
        expect(budgetTime(0.99, 28)).toBe('6 h 43 min');
        expect(budgetTime(0.995, 28)).toBe('3 h 22 min');
        expect(budgetTime(0.999, 28)).toBe('40 min');
        expect(budgetTime(0.9999, 1)).toBe('9 s');
    });

    it('is no time for a target that is not a share', () => {
        expect(budgetTime(Number.NaN, 28)).toBe('—');
        expect(budgetTime(1, 28)).toBe('—');
        expect(budgetTime(0.99, 0)).toBe('—');
    });
});

describe('the draft of the guided flow', () => {
    it('reads a proposal and gives back the same SLO', () => {
        const draft = draftOf(PROPOSED);

        expect(draft.targetPercent).toBe('99.5');
        expect(draft.operations).toBe('GET /orders');
        expect(specOf(draft)).toEqual(PROPOSED);
    });

    it('writes a target typed as a percent as the share the file holds', () => {
        const draft = { ...draftOf(PROPOSED), targetPercent: '99.9' };

        expect(specOf(draft).objective.target).toBe(0.999);
    });

    it('leaves out a field that is blank and trims the ones that are not', () => {
        const draft = {
            ...blankDraft(),
            id: ' orders-latency ',
            name: ' Orders are fast ',
            service: ' demo-app ',
            kind: 'latency' as const,
            thresholdMs: '300',
            operations: ' GET /orders \n\n POST /orders ',
        };

        expect(specOf(draft)).toEqual({
            id: 'orders-latency',
            name: 'Orders are fast',
            service: 'demo-app',
            sli: {
                kind: 'latency',
                source: 'spans',
                operations: ['GET /orders', 'POST /orders'],
                good: { threshold_ms: 300 },
            },
            objective: { target: 0.995, window_days: 28 },
            criticality: 'major',
        });
    });

    it('names the metric of a metric SLI, and the alerts that are on', () => {
        const draft = {
            ...draftOf(PROPOSED),
            source: 'metric' as const,
            metric: 'http.server.request.duration',
            page: true,
            ticket: true,
            fn: 'cif-0042',
            journey: 'place an order',
        };

        const spec = specOf(draft);

        expect(spec.sli.metric).toBe('http.server.request.duration');
        expect(spec.function).toBe('cif-0042');
        expect(spec.journey).toBe('place an order');
        expect(spec.alerting).toEqual([ALERT_PRESETS.page, ALERT_PRESETS.ticket]);
        expect(draftOf(spec)).toEqual(draft);
    });

    it('starts blank with the target and window the guide teaches', () => {
        const blank = blankDraft();

        expect([blank.targetPercent, blank.windowDays, blank.kind, blank.source]).toEqual([
            '99.5',
            '28',
            'availability',
            'spans',
        ]);
        expect(ALERT_PRESETS.page).toEqual({
            name: 'page',
            long: '1h',
            short: '5m',
            burn_rate: 14.4,
        });
        expect(ALERT_PRESETS.ticket).toEqual({
            name: 'ticket',
            long: '3d',
            short: '6h',
            burn_rate: 1,
        });
    });

    it('keeps the alerts of a saved SLO that are not the two of the flow', () => {
        const slow = { name: 'slow', long: '28d', short: '3d', burn_rate: 1 };
        const saved: SloSpec = { ...PROPOSED, alerting: [ALERT_PRESETS.page, slow] };

        const draft = draftOf(saved);

        expect([draft.page, draft.ticket]).toEqual([true, false]);
        expect(specOf(draft)).toEqual(saved);
    });

    it('keeps an alert named page with other windows as it is written', () => {
        const page = { name: 'page', long: '2h', short: '10m', burn_rate: 10 };

        const draft = draftOf({ ...PROPOSED, alerting: [page] });

        expect(draft.page).toBe(false);
        expect(specOf(draft).alerting).toEqual([page]);
    });
});

describe('a save of an id the lake keeps', () => {
    const kept = (status: 'draft' | 'active' | 'retired') => ({
        id: 'orders-availability',
        version: 2,
        status,
    });

    it('says a change of a draft adds a draft version', () => {
        expect(keptText(kept('draft'))).toBe(
            'The SLO orders-availability is kept: version 2, draft. Saving a change adds a new ' +
                'draft version of it.',
        );
    });

    it('says an active SLO counts for DORA again only once the new version is activated', () => {
        expect(keptText(kept('active'))).toBe(
            'The SLO orders-availability is kept: version 2, active. Saving a change adds a ' +
                'new draft version of it. An active SLO counts for DORA again once an approver ' +
                'activates that version.',
        );
    });

    it('says a save brings a retired SLO back as a draft', () => {
        expect(keptText(kept('retired'))).toBe(
            'The SLO orders-availability is kept: version 2, retired. Saving brings it back as ' +
                'a new draft version.',
        );
    });
});

describe('an SLO whose operations match no event', () => {
    const unmatched = (service_valid: number, operations = ['GET /orders']) => ({
        operations,
        service_valid,
    });

    it('says what an operation of an entry span is when the service sent others', () => {
        expect(
            unmatchedText('demo-app', 'spans', unmatched(4500, ['GET /orders', 'POST /x'])),
        ).toBe(
            'No entry span of demo-app in the window has the operations GET /orders, POST /x, ' +
                'while the service sent 4500 entry spans. An operation is the http.route of a ' +
                'span, such as /orders, else the span name.',
        );
    });

    it('says when the service sent no entry span at all', () => {
        expect(unmatchedText('demo-app', 'spans', unmatched(0))).toBe(
            'No entry span of demo-app in the window has the operation GET /orders, and the ' +
                'service sent no entry span in the window. Check the service and the ' +
                'environment of the SLO.',
        );
    });

    it('speaks of the points of the histogram of a metric SLI', () => {
        expect(unmatchedText('demo-app', 'metric', unmatched(80))).toBe(
            'No point of the histogram of demo-app in the window has the operation GET /orders, ' +
                'while the histogram counted 80 requests of the service. An operation is the ' +
                'http.route of a point, such as /orders.',
        );
        expect(unmatchedText('demo-app', 'metric', unmatched(0))).toBe(
            'No point of the histogram of demo-app in the window has the operation GET /orders, ' +
                'and the histogram has no point of the service in the window. Check the ' +
                'service, the environment and the histogram of the SLO.',
        );
    });
});

/** A run that named the SLO, with what it cost it. */
function tested(run_id: string, more: Partial<SloTestRun> = {}): SloTestRun {
    return {
        run_id,
        experiment: 'Orders go down',
        started_at_ns: 1_765_000_000_000_000_000,
        status: 'completed',
        verdict: 'pass',
        band_at_start: 'room',
        budget_burned: 0.0125,
        bad_events: 3,
        ...more,
    };
}

describe('the test advice of an SLO', () => {
    it('names the band, and says when the window gives none', () => {
        const bands = ['room', 'care', 'protect', 'freeze'] as const;
        expect(bands.map(bandText)).toEqual(['room', 'care', 'protect', 'freeze']);
        expect(bandText(null)).toBe('no band');
    });
});

describe('the tests of an SLO', () => {
    it('gives each run a row that opens the run, with its verdict, band at start and cost', () => {
        const rows = testRows([
            tested('run-2', {
                status: 'deviated',
                verdict: 'fail',
                band_at_start: 'care',
                budget_burned: 0.25,
                bad_events: 12,
            }),
            tested('run/1 %', {
                experiment: null,
                status: 'aborted',
                verdict: 'no_evidence',
                band_at_start: null,
                budget_burned: null,
                bad_events: null,
            }),
        ]);

        expect(rows).toEqual([
            {
                id: 'run-2',
                href: '/experiments/run-2',
                startedNs: 1_765_000_000_000_000_000,
                experiment: 'Orders go down',
                verdict: 'fail',
                verdictText: 'fail',
                status: 'deviated',
                band: 'care',
                burned: '25.00 %',
                bad: '12',
            },
            {
                id: 'run/1 %',
                href: '/experiments/run%2F1%20%25',
                startedNs: 1_765_000_000_000_000_000,
                experiment: '—',
                verdict: 'no_evidence',
                verdictText: 'no evidence',
                status: 'aborted',
                band: null,
                burned: 'no events',
                bad: '—',
            },
        ]);
    });

    it('leads Test this SLI to every experiment that named the SLO, of any age', () => {
        expect(testThisSli('orders/availability', [tested('run-1')])).toEqual({
            href: '/experiments?slo=orders%2Favailability',
            external: false,
        });
    });

    it('leads Test this SLI to the guide on naming an SLO when no run named it', () => {
        expect(testThisSli('orders-availability', [])).toEqual({
            href: NAME_AN_SLO_URL,
            external: true,
        });
    });

    it('links a section of the SLI and SLO guide that is there', () => {
        const [page, anchor] = NAME_AN_SLO_URL.replace('https://tumult.rs/', '').split('#');
        const guide = readFileSync(
            new URL(`../../../docs/${page.replace(/\.html$/, '.md')}`, import.meta.url),
            'utf8',
        );
        const anchors = [...guide.matchAll(/^#+ (.+)$/gm)].map(([, heading]) =>
            heading
                .toLowerCase()
                .replace(/[^a-z0-9 -]/g, '')
                .replace(/ /g, '-'),
        );
        expect(page).toBe('guides/slis-and-slos.html');
        expect(anchors).toContain(anchor);
    });
});
