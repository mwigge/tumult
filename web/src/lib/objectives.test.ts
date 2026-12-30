import { describe, expect, it } from 'vitest';
import { objectiveRows, observedText, verdictOf } from './objectives.js';
import type { NfrCell } from './types.js';

const cell = (target: string, state: string, change: Partial<NfrCell> = {}): NfrCell => ({
    target,
    environment: 'demo',
    experiment: 'pg-failover',
    nfr_id: 'rto',
    kind: 'rto',
    state,
    criticality: 'major',
    threshold: 5,
    observed: 2,
    margin: 3,
    ...change,
});

describe('verdictOf', () => {
    it('keeps met and breached, and reads every other state as no verdict', () => {
        expect(['met', 'breached', 'inconclusive', 'new-state'].map(verdictOf)).toEqual([
            'met',
            'breached',
            'no verdict',
            'no verdict',
        ]);
    });
});

describe('objectiveRows', () => {
    it('puts a breached objective first, then one with no verdict, then one that is met', () => {
        const rows = objectiveRows([
            cell('a', 'met'),
            cell('b', 'inconclusive'),
            cell('d', 'breached'),
            cell('c', 'breached'),
        ]);
        expect(rows.map((row) => row.label)).toEqual(['c', 'd', 'b', 'a']);
    });

    it('names the environment of a target that is measured in two', () => {
        const rows = objectiveRows([
            cell('a', 'met'),
            cell('a', 'met', { environment: 'prod' }),
            cell('a', 'met', { nfr_id: 'p99' }),
            cell('b', 'met', { nfr_id: 'p99' }),
            cell('b', 'met'),
        ]);
        expect(rows.map((row) => row.label)).toEqual([
            'a (demo)',
            'a (demo)',
            'a (prod)',
            'b',
            'b',
        ]);
    });
});

describe('observedText', () => {
    it('rounds the number that was observed', () => {
        expect(observedText(cell('a', 'met', { observed: 2.5174061799999996 }))).toBe('2.517');
    });

    it('says of a run that did not recover that its time is a lower bound', () => {
        expect(observedText(cell('a', 'breached', { observed: 30, recovered: false }))).toBe(
            'at least 30, not recovered',
        );
    });
});
