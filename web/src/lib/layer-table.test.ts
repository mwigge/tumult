import { describe, expect, it } from 'vitest';

import { gapsOf, seenAt } from './layer-table';
import type { LayerPlace, PlaceState } from './types';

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
