import { describe, expect, it } from 'vitest';

import {
    ALERT_PRESETS,
    blankDraft,
    budgetText,
    budgetTime,
    burnText,
    draftOf,
    mayDecide,
    maySave,
    percent,
    sloHref,
    specOf,
    windowText,
} from './slos';
import type { MeResponse, Role, SloSpec } from './types';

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
});
