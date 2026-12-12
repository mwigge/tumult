import { describe, expect, it } from 'vitest';

import {
    agendaTime,
    fmtScore,
    untilText,
    goalText,
    medalWord,
    nextMedal,
    rankMark,
    scoreDelta,
    scoreParts,
    sourcesText,
    sourceWord,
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

    it('says where a campaign ran', () => {
        expect(sourceWord('cli')).toBe('CLI');
        expect(sourceWord('daemon')).toBe('daemon');
        // A daemon before 3.1.1 sends no source: each campaign is its own.
        expect(sourceWord(undefined)).toBe('daemon');
        expect(sourcesText(['cli', 'daemon'])).toBe('CLI, daemon');
        expect(sourcesText(['cli'])).toBe('CLI');
        expect(sourcesText([])).toBe('—');
        expect(sourcesText(undefined)).toBe('—');
    });

    it('shows a load that was not measured as a recovery that was not', () => {
        const parts = scoreParts({
            overall: 1,
            pass_rate: 1,
            recovery_compliance: 1,
            load_impact_tolerance: null,
            compliance_coverage: 1,
        });
        expect(parts[2]).toEqual({ label: 'Held under load', weight: '25%', value: '—' });
    });
});

describe('when a planned day is', () => {
    const start = Date.parse('2026-12-17T09:00:00+01:00');
    it('says how far it is', () => {
        expect(untilText(start, 120, start - 7 * 86_400_000)).toBe('in 7 days');
        expect(untilText(start, 120, start - 2 * 3_600_000)).toBe('in 2 h');
        expect(untilText(start, 120, start - 20 * 60_000)).toBe('in 20 min');
        expect(untilText(start, 120, start + 30 * 60_000)).toBe('on now');
        expect(untilText(start, 120, start + 5 * 86_400_000)).toBe('was 5 days ago');
    });

    it('gives an agenda item without a start as minutes from the start', () => {
        expect(agendaTime(undefined, 90)).toBe('+90 min');
    });
});
