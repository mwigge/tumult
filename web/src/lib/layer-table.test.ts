import { describe, expect, it } from 'vitest';

import { gapsOf, gapsTogether, seenAt } from './layer-table';
import type { LayerGap, LayerPlace, PlaceState } from './types';

// When the coverage by layer says a place was seen, and the gaps it counts.

const at = (state: PlaceState): LayerPlace => ({
    layer: 'grey',
    state,
    checked_ns: 1,
    recorded_ns: 2,
});

describe('the coverage by layer', () => {
    it.each([
        ['checked', 1],
        ['stale', 1],
        ['recorded', 2],
        ['gap', null],
        ['none', null],
        ['not_said', null],
        ['not_recorded', null],
    ] as const)('GIVEN a place that is %s WHEN dated THEN it is from %s', (state, ns) => {
        expect(seenAt(at(state))).toBe(ns);
    });

    it('GIVEN a table, or none yet WHEN its gaps are asked THEN each of every service is there', () => {
        const gap = {
            rule: 'never_from_outside' as const,
            text: 't',
            what_to_do: 'd',
            guide: 'g',
        };
        const row = { target: 'orders', environment: null, places: [] };
        const targets = [
            { ...row, gaps: [gap, gap] },
            { ...row, gaps: [] },
            { ...row, gaps: [gap] },
        ];
        expect(gapsOf({ as_of_ns: 1, days: 30, targets })).toHaveLength(3);
        expect(gapsOf(null)).toEqual([]);
    });
});

describe('the gaps below the table', () => {
    const gap = (rule: LayerGap['rule']): LayerGap => ({
        rule,
        text: `text of ${rule}`,
        what_to_do: 'Do it.',
        guide: `guide of ${rule}`,
    });
    const service = (target: string, environment: string | null, ...rules: LayerGap['rule'][]) => ({
        target,
        environment,
        places: [],
        gaps: rules.map(gap),
    });
    const told = (...targets: ReturnType<typeof service>[]) =>
        gapsTogether({ as_of_ns: 1, days: 30, targets }).map(
            ({ text, what_to_do, guide }) => `${text} ${what_to_do} ${guide}`,
        );

    it('GIVEN one service, or none WHEN told THEN it reads as the daemon wrote it', () => {
        expect(
            told(service('orders', 'demo', 'never_from_outside'), service('cart', null)),
        ).toEqual(['text of never_from_outside Do it. guide of never_from_outside']);
        expect(told(service('cart', null))).toEqual([]);
    });

    // The same sentences as in `tumult_coverage`: tumult-api/tests/api/layers.rs.
    it('GIVEN several services of one environment WHEN told THEN each kind of gap is there once', () => {
        expect(
            told(
                service('worker', 'demo', 'never_from_outside', 'nothing_says_why'),
                service('fine', 'demo'),
                service('host', 'demo', 'nothing_says_why', 'never_from_outside'),
            ),
        ).toEqual([
            'In the last 30 days, no test used these 2 services in demo as a user does: worker, host. Do it. guide of never_from_outside',
            'Tests of these 2 services in demo failed in the last 30 days, and Tumult has no metrics, logs or traces of them: worker, host. Send telemetry under these names, or add a check of their status. guide of nothing_says_why',
        ]);
    });

    it('GIVEN services of more environments, or of none WHEN told THEN each name says its own', () => {
        const [several] = told(
            service('orders', 'prod', 'never_from_outside'),
            service('orders', 'staging', 'never_from_outside'),
            service('cart', null, 'never_from_outside'),
        );
        expect(several).toContain(
            'these 3 services as a user does: orders (prod), orders (staging), cart (no environment).',
        );
        const none = told(
            service('orders', null, 'never_from_outside'),
            service('cart', null, 'never_from_outside'),
        );
        expect(none[0]).toContain('these 2 services as a user does: orders, cart.');
    });
});
