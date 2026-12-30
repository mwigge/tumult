// The table of objectives of the Resilience page: one row for each verdict
// of the latest run of each experiment.

import { BAND, UNSCORED } from './chart-theme';
import { coverageLabels } from './coverage';
import { fmtValue, notRecoveredAfter } from './evidence';
import type { StateLook } from './state-look';
import type { NfrCell } from './types';

export type Verdict = 'breached' | 'no verdict' | 'met';

/** How each verdict looks, in the order of the rows and of the legend. */
export const VERDICT_STATES: Readonly<Record<Verdict, StateLook>> = {
    breached: { word: 'breached', sign: '×', color: BAND.poor, filled: true },
    'no verdict': { word: 'no verdict', sign: '?', color: UNSCORED, filled: false },
    met: { word: 'met', sign: '✓', color: BAND.good, filled: true },
};
const ORDER = Object.keys(VERDICT_STATES) as Verdict[];

/** The verdict that the state of an objective is: only met and breached decide. */
export const verdictOf = (state: string): Verdict =>
    state === 'met' || state === 'breached' ? state : 'no verdict';

export interface ObjectiveRow extends NfrCell {
    label: string;
    verdict: Verdict;
}

/** The rows of the table: what is breached first, then by target and objective. */
export function objectiveRows(cells: NfrCell[]): ObjectiveRow[] {
    const labels = coverageLabels(cells);
    return cells
        .map((cell, i) => ({ ...cell, label: labels[i], verdict: verdictOf(cell.state) }))
        .sort(
            (a, b) =>
                ORDER.indexOf(a.verdict) - ORDER.indexOf(b.verdict) ||
                a.label.localeCompare(b.label) ||
                a.nfr_id.localeCompare(b.nfr_id),
        );
}

/** What the run observed. The time of a run that did not recover is a lower bound, and says so. */
export function observedText(cell: Pick<NfrCell, 'observed' | 'recovered'>): string {
    const observed = fmtValue(cell.observed);
    if (cell.recovered !== false || cell.observed === null) return observed;
    return notRecoveredAfter(observed);
}
