import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';
import { coverageLabels, coverageRows, disciplineLabel, STALE_AFTER_DAYS } from './coverage.js';
import type { CoverageCell, TargetCoverage } from './types.js';

const row = (target: string, environment: string | null) => ({ target, environment });

describe('coverageLabels', () => {
    it('labels a row by its target when the name is unique', () => {
        expect(coverageLabels([row('api', 'prod'), row('queue', null)])).toEqual(['api', 'queue']);
    });

    it('adds the environment when one target is tested in several', () => {
        const rows = [row('api', 'prod'), row('api', 'staging'), row('queue', 'prod')];
        expect(coverageLabels(rows)).toEqual(['api (prod)', 'api (staging)', 'queue']);
    });

    it('names a missing environment rather than leaving two equal labels', () => {
        expect(coverageLabels([row('api', null), row('api', 'prod')])).toEqual([
            'api (no environment)',
            'api (prod)',
        ]);
    });
});

describe('disciplineLabel', () => {
    it('names performance as the load and performance discipline', () => {
        expect(disciplineLabel('performance')).toBe('load / performance');
    });

    it('names robustness as the robustness and disaster recovery discipline', () => {
        expect(disciplineLabel('robustness')).toBe('robustness / dr');
    });

    it('leaves every other name as it is', () => {
        expect(['chaos', 'security', 'dr'].map(disciplineLabel)).toEqual([
            'chaos',
            'security',
            'dr',
        ]);
    });
});

describe('coverageRows', () => {
    const target = (name: string, ...states: CoverageCell['status'][]): TargetCoverage => ({
        target: name,
        environment: 'demo',
        criticality: null,
        cells: states.map((status, i) => ({
            kind: `kind-${i}`,
            status,
            runs: 0,
            last_run_ns: null,
        })),
    });
    const order = (rows: TargetCoverage[]) => coverageRows(rows).map((row) => row.label);

    it('puts the target with most gaps first, and a missing test before a stale one', () => {
        expect(
            order([
                target('one-stale', 'covered', 'stale'),
                target('no-gap', 'covered', 'covered'),
                target('all-missing', 'missing', 'missing'),
                target('one-missing', 'covered', 'missing'),
            ]),
        ).toEqual(['all-missing', 'one-missing', 'one-stale', 'no-gap']);
    });

    it('puts targets with the same gaps in the order of their names', () => {
        expect(order([target('b', 'missing'), target('a', 'missing')])).toEqual(['a', 'b']);
    });
});

describe('STALE_AFTER_DAYS', () => {
    it('is the number of days of the risk scan', () => {
        const model = readFileSync(
            fileURLToPath(new URL('../../../tumult-risk/src/model.rs', import.meta.url)),
            'utf8',
        );
        const days = /pub const STALE_AFTER_NS: i64 = (\d+) \* DAY_NS;/.exec(model)?.[1];

        expect(STALE_AFTER_DAYS).toBe(Number(days));
    });
});
