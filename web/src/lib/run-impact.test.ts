import { describe, expect, it } from 'vitest';

import { guardLook, guardText, recoveryText, shadeOf, valueText, worstText } from './run-impact';
import type { RunImpact } from './types';

// What the Impact panel says of a run, in words: what the guard measured,
// what the checks saw, and the values they read with their unit.

const outage = { guard: 'orders-db-guard', allowed_s: 10, down_after_s: 1, back_after_s: 5.14 };

describe('what the guard measured', () => {
    it('GIVEN a target that was back WHEN told THEN it is after how long, of how long', () => {
        expect(guardLook(outage).word).toBe('back in time');
        expect(guardText(outage)).toBe('after 5.1 s, of 10 s allowed');
    });

    it('GIVEN a target that was not back WHEN told THEN it says so with another sign', () => {
        const down = { ...outage, back_after_s: undefined };
        expect(guardLook(down).word).toBe('not seen back');
        expect(guardLook(down).sign).not.toBe(guardLook(outage).sign);
        expect(guardText(down)).toBe('in the 10 s it had');
    });
});

describe('what the checks saw', () => {
    const run = (over: Partial<RunImpact>) =>
        recoveryText({
            recovery_from: 'checks',
            recovery_status: 'recovered',
            recovery_time_s: 4,
            probes: [],
            ...over,
        } as RunImpact);

    it.each([
        [{}, 'The checks failed for 4.0 s, and then passed again.'],
        [
            { recovery_status: 'no_outage', recovery_time_s: null },
            'No check failed while the run watched.',
        ],
        [
            { recovery_status: 'unrecovered', recovery_time_s: null },
            'The checks did not pass again while the run watched.',
        ],
        [
            { recovery_status: 'undetermined', recovery_time_s: null },
            'How long the target was down is not known: a step of the run failed.',
        ],
        // A run stored before 3.0.4 did not say what its checks saw.
        [
            { recovery_from: 'usual_range', recovery_time_s: 12 },
            'Its readings were back in their usual range 12.0 s after the last step.',
        ],
        [
            { recovery_from: 'usual_range', recovery_status: 'unrecovered', recovery_time_s: null },
            'Not all readings were back in their usual range while the run watched.',
        ],
        [
            {
                recovery_from: 'usual_range',
                recovery_status: 'undetermined',
                recovery_time_s: null,
            },
            'Whether it recovered is not known: there are too few readings after the last step.',
        ],
        [
            {
                recovery_from: 'usual_range',
                recovery_status: 'not_measurable',
                recovery_time_s: null,
            },
            'Whether it recovered is not known: no check could be compared.',
        ],
    ] as [Partial<RunImpact>, string][])(
        'GIVEN %o WHEN told THEN it is a sentence',
        (over, text) => {
            expect(run(over)).toBe(text);
        },
    );
});

describe('a run whose checks all passed', () => {
    const check = (highest: number | null, checks: object | null = { total: 13, failed: 0 }) => ({
        values: { unit: 'ms', highest },
        checks,
    });
    const passed = (...probes: object[]) =>
        recoveryText({
            recovery_from: 'checks',
            recovery_status: 'no_outage',
            recovery_time_s: null,
            probes,
        } as unknown as RunImpact);

    it('GIVEN a check that hung and then passed WHEN told THEN it says how long it took', () => {
        expect(passed(check(8), check(3_076))).toBe(
            'No check failed while the run watched. The slowest took 3.1 s to answer.',
        );
    });

    it('GIVEN checks that were all fast WHEN told THEN the same sentence holds', () => {
        expect(passed(check(9))).toBe(
            'No check failed while the run watched. The slowest took 9 ms to answer.',
        );
        expect(passed(check(1_000))).toContain('took 1.0 s to answer');
    });

    it('GIVEN a number of the load WHEN told THEN it is no check that answered', () => {
        expect(passed(check(8), check(4_000, null))).toContain('took 8 ms to answer');
        expect(passed(check(null), check(4_000, null))).toBe(
            'No check failed while the run watched.',
        );
    });
});

describe('what the shade of the chart marks', () => {
    const START = 1_700_000_000_000;
    const probe = (start_ms: number) => ({ fault: { start_ms, end_ms: START + 15_000 } });
    const run = (planned_outages: object[]) =>
        ({
            planned_outages,
            probes: [{ error: 'no sample' }, probe(START + 1_000), probe(START)],
        }) as unknown as RunImpact;
    const fault = { start_ms: START + 1_000, end_ms: START + 15_000 } as NonNullable<
        RunImpact['probes'][number]['fault']
    >;

    it('GIVEN a guard that measured the outage WHEN drawn THEN it is the time the target was away', () => {
        expect(shadeOf(run([outage]), fault)).toEqual({
            label: 'the target was away, as the guard saw it',
            windows: [{ from: START + 1_000, to: START + 5_140 }],
        });
    });

    it('GIVEN a target that was not seen back WHEN drawn THEN the shade goes on to the last step', () => {
        const down = { ...outage, back_after_s: null };
        expect(shadeOf(run([down]), fault).windows).toEqual([
            { from: START + 1_000, to: START + 15_000 },
        ]);
    });

    it('GIVEN no guard that measured one WHEN drawn THEN it is the steps of the run, and says so', () => {
        expect(shadeOf(run([]), fault)).toEqual({
            label: 'while the steps of the run ran',
            windows: [{ from: START + 1_000, to: START + 15_000 }],
        });
    });
});

describe('the values that a check read', () => {
    it.each([
        [84, 'ms', '84 ms'],
        [3214, 'ms', '3,214 ms'],
        [0.26, 'ms', '0.3 ms'],
        [0.25, 'share', '25 %'],
        [0.0042, 'share', '0.4 %'],
        [41.26, 'requests/s', '41.3 requests/s'],
        [120, 'requests', '120 requests'],
        [null, 'ms', 'not measured'],
    ] as const)('GIVEN %s in %s WHEN shown THEN it is %s', (value, unit, text) => {
        expect(valueText(value, unit)).toBe(text);
    });

    it('GIVEN a number that a fault makes fall WHEN shown THEN its worst is the lowest', () => {
        const values = {
            before: null,
            highest: 90,
            highest_ts_ms: 1,
            lowest: 3,
            last: 88,
        };
        expect(worstText({ ...values, unit: 'requests/s' })).toBe('lowest 3 requests/s');
        expect(worstText({ ...values, unit: 'ms' })).toBe('90 ms');
    });
});
