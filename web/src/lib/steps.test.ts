import { describe, expect, it } from 'vitest';

import { held, stepAt } from './steps';

const TS = [0, 10_000, 20_000, 30_000];

describe('a line of readings that each cover a step', () => {
    it('holds each reading until the next one, and the last one to its end', () => {
        expect(held(TS, [1, 2, 3, 4], 10_000)).toEqual([
            [0, 1],
            [10_000, 2],
            [20_000, 3],
            [30_000, 4],
            [40_000, 4],
        ]);
    });

    it('ends at the end of the step before a gap, for steps of hours too', () => {
        const hour = 3_600_000;
        expect(held([0, hour, 2 * hour], [7, null, 9], hour)).toEqual([
            [0, 7],
            [hour, 7],
            [hour, null],
            [2 * hour, 9],
            [3 * hour, 9],
        ]);
    });
});

describe('the step at a time', () => {
    it('is the one that covers it', () => {
        expect(stepAt(TS, 10_000)).toBe(1);
        expect(stepAt(TS, 13_000)).toBe(1);
        // The end of the last step is still that step.
        expect(stepAt(TS, 40_000)).toBe(3);
        expect(stepAt(TS, -1)).toBe(-1);
    });
});
