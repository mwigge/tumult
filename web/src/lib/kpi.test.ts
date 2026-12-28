import { describe, expect, it } from 'vitest';

import { BAND } from './chart-theme';
import { changeLook } from './kpi';

// The change of a key number: a rise is good for one number and bad for
// another, so the card says which in a word.

describe('changeLook', () => {
    it.each([
        ['pass_rate', 'up', '▲', 'better', BAND.good],
        ['pass_rate', 'down', '▼', 'worse', BAND.poor],
        ['coverage', 'up', '▲', 'better', BAND.good],
        ['coverage', 'down', '▼', 'worse', BAND.poor],
        ['deviation_rate', 'up', '▲', 'worse', BAND.poor],
        ['deviation_rate', 'down', '▼', 'better', BAND.good],
        ['mttr_s', 'up', '▲', 'worse', BAND.poor],
        ['mttr_s', 'down', '▼', 'better', BAND.good],
    ] as const)('GIVEN %s WHEN it goes %s THEN it reads %s %s', (name, way, sign, word, color) => {
        expect(changeLook(name, way)).toEqual({ sign, word, color });
    });

    it('GIVEN more or fewer runs WHEN shown THEN that is neither good nor bad', () => {
        expect(changeLook('experiments', 'up')).toEqual({ sign: '▲', word: '', color: null });
        expect(changeLook('experiments', 'down')).toEqual({ sign: '▼', word: '', color: null });
    });

    it('GIVEN no change to speak of WHEN shown THEN it says so', () => {
        expect(changeLook('mttr_s', 'flat')).toEqual({ sign: '', word: 'no change', color: null });
    });
});
