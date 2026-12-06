import { describe, expect, it } from 'vitest';

import { CHART_LIMIT } from './dr';
import { RANGE_SECONDS } from './ranges';
import { DR_RECORDS_QUERY, GAME_DAY_RUNS, REPORT_PERIODS, drRecordChoices } from './reports';
import type { DrTest } from './types';

const DAY_NS = 86_400 * 1e9;
const NOW_NS = Date.UTC(2026, 11, 5, 12) * 1e6;

function drTest(over: Partial<DrTest>): DrTest {
    return {
        test_id: 'automated:run-1',
        origin: 'automated',
        experiment_name: 'ledger promote standby',
        exercise_type: null,
        target_system: 'ledger',
        target_environment: 'prod',
        executed_at_ns: NOW_NS,
        outcome: 'completed',
        rto_target_s: 10,
        rto_measured_s: 4,
        rto_at_least_s: null,
        recovered: true,
        no_outage: false,
        rpo_target_s: null,
        rpo_measured_s: null,
        data_verified: null,
        verdict: 'met',
        evidence_id: 'run-1',
        reviewer: null,
        plan_id: null,
        ...over,
    };
}

/** A manual DR test of the record `id`, `days` before now. */
const manual = (id: string, name: string, type: string, days: number) =>
    drTest({
        test_id: `manual:${id}`,
        origin: 'manual',
        experiment_name: name,
        exercise_type: type,
        executed_at_ns: NOW_NS - days * DAY_NS,
        evidence_id: id,
    });

describe('the periods of R1 and R2', () => {
    it('are every range of a day or more the API takes, up to 30 days', () => {
        expect(REPORT_PERIODS).toEqual(['24h', '7d', '14d', '30d']);
        for (const period of REPORT_PERIODS) expect(RANGE_SECONDS[period]).toBeDefined();
    });
});

describe('the runs R3 offers', () => {
    it('are the runs of the list alone, over no range, so every run on record', () => {
        expect(GAME_DAY_RUNS).toEqual({ origin: 'automated' });
    });
});

describe('the records R5 offers', () => {
    it('are read from every DR test on record, as many as one page of the API holds', () => {
        expect(DR_RECORDS_QUERY).toEqual({ from_ns: 0, limit: CHART_LIMIT });
    });

    it('are the manual tests of the DR view by their record id, in its order', () => {
        const tests = [
            manual('rec-9', 'cdn failover', 'failover', 1),
            drTest({ evidence_id: 'run-7' }),
            manual('rec-2', 'catalog restore', 'restore', 400),
        ];

        const choices = drRecordChoices(tests);

        expect(choices.map((choice) => choice.id)).toEqual(['rec-9', 'rec-2']);
        expect(choices[0].label).toMatch(/^cdn failover · failover · \d{4}-\d{2}-\d{2}$/);
        expect(choices[1].label).toMatch(/^catalog restore · restore · \d{4}-\d{2}-\d{2}$/);
    });

    it('name a record with no name by its id', () => {
        const [choice] = drRecordChoices([
            drTest({
                origin: 'manual',
                experiment_name: null,
                exercise_type: 'drill',
                evidence_id: 'rec-4',
            }),
        ]);

        expect(choice.label).toMatch(/^rec-4 · drill · \d{4}-\d{2}-\d{2}$/);
    });

    it('are none when the DR view holds no manual test', () => {
        expect(drRecordChoices([drTest({})])).toEqual([]);
    });
});
