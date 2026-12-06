// The Reports page: what it offers each compliance report. Each choice
// comes from a list of the API, so the page offers only what the API makes
// a report of.

import { CHART_LIMIT, localDay } from './dr';
import { RANGES } from './ranges';
import type { DrQuery, DrTest } from './types';

/** The periods R1 and R2 offer: the ranges of a day or more the API takes, up to 30 days. */
export const REPORT_PERIODS: readonly string[] = RANGES;

/**
 * The query of the runs R3 offers. R3 is of a run, so the list leaves out
 * the manual records. It names no range: every run on record, newest
 * first, as many as the list holds.
 */
export const GAME_DAY_RUNS: Record<string, string> = { origin: 'automated' };

/** The query of the DR view R5 reads its records from: every DR test on record, as many as one page holds. */
export const DR_RECORDS_QUERY: DrQuery = { from_ns: 0, limit: CHART_LIMIT };

/** A record R5 offers: the id the API takes and the name the page shows. */
export interface RecordChoice {
    id: string;
    label: string;
}

/**
 * The records R5 offers, in the order of the DR view: its manual tests.
 * The view holds a manual record when it is submitted or verified, of a
 * type the house counts as DR and in an environment of the reader. Those
 * are the records the API makes R5 of.
 */
export function drRecordChoices(tests: DrTest[]): RecordChoice[] {
    return tests
        .filter((test) => test.origin === 'manual')
        .map((test) => ({
            id: test.evidence_id,
            label: [
                test.experiment_name ?? test.evidence_id,
                test.exercise_type,
                localDay(test.executed_at_ns),
            ]
                .filter((part) => part)
                .join(' · '),
        }));
}
