import { describe, expect, it } from 'vitest';

import {
    fmtScore,
    goalText,
    medalWord,
    nextMedal,
    rankMark,
    scoreDelta,
    scoreParts,
} from './gameday';

const TIERS = [
    { tier: 'gold', from: 0.9 },
    { tier: 'silver', from: 0.75 },
    { tier: 'bronze', from: 0.5 },
] as const;

describe('the GameDay scoreboard words', () => {
    it('names the next medal and how far it is', () => {
        expect(nextMedal(0.8625, TIERS)?.tier).toBe('gold');
        expect(nextMedal(0.8625, TIERS)?.gap).toBeCloseTo(0.0375);
        expect(nextMedal(0.6, TIERS)?.tier).toBe('silver');
        expect(nextMedal(0.2, TIERS)?.tier).toBe('bronze');
        expect(nextMedal(0.9, TIERS)).toBeNull();
    });

    it('says the goal in words', () => {
        expect(goalText(0.8625, TIERS)).toBe('0.04 to gold');
        expect(goalText(1, TIERS)).toBe('Over the bar: gold');
    });

    it('signs the change since the campaign before', () => {
        expect(scoreDelta(0.1375)).toEqual({ text: '+0.14', cls: 'up' });
        expect(scoreDelta(-0.2)).toEqual({ text: '−0.20', cls: 'down' });
        expect(scoreDelta(0.001)).toEqual({ text: '±0.00', cls: 'flat' });
        expect(scoreDelta(null)).toEqual({ text: '', cls: 'flat' });
    });

    it('prints scores, medals and ranks', () => {
        expect(fmtScore(0.8625)).toBe('0.86');
        expect(fmtScore(null)).toBe('—');
        expect(medalWord(null)).toBe('no medal');
        expect(medalWord('silver')).toBe('silver');
        expect(rankMark(1)).toBe('🥇');
        expect(rankMark(4)).toBe('4');
    });

    it('lists the four parts of the score with their weights', () => {
        const parts = scoreParts({
            overall: 0.86,
            pass_rate: 0.75,
            recovery_compliance: null,
            load_impact_tolerance: 1,
            compliance_coverage: 0.5,
        });
        expect(parts.map((p) => [p.label, p.weight, p.value])).toEqual([
            ['Pass rate', '30%', '75%'],
            ['Recovery in time', '25%', '—'],
            ['Held under load', '25%', '100%'],
            ['Compliance covered', '20%', '50%'],
        ]);
    });
});
