// The coverage table: a row for each target and a column for each
// discipline. A target tested in two environments has two rows; the
// environment is added to tell them apart.

import { BAND } from './chart-theme';
import type { StateLook } from './state-look';
import type { CoverageCell, TargetCoverage } from './types';

/** Evidence older than this is stale: `STALE_AFTER_NS` of the risk scan, in days. */
export const STALE_AFTER_DAYS = 30;

/** How each state of a cell looks, in the order of the legend. */
export const COVERAGE_STATES: Readonly<Record<CoverageCell['status'], StateLook>> = {
    covered: { word: 'covered', sign: '✓', color: BAND.good, filled: true },
    stale: { word: 'stale', sign: '▲', color: BAND.fair, filled: true },
    missing: { word: 'missing', sign: '×', color: BAND.poor, filled: false },
};

export interface CoverageRow {
    target: string;
    environment: string | null;
}

/** One label per row, in order: the target, plus its environment when the target has several. */
export function coverageLabels(rows: CoverageRow[]): string[] {
    const environments = new Map<string, Set<string | null>>();
    for (const { target, environment } of rows)
        environments.set(target, (environments.get(target) ?? new Set()).add(environment));
    return rows.map(({ target, environment }) => {
        if ((environments.get(target)?.size ?? 0) < 2) return target;
        return `${target} (${environment ?? 'no environment'})`;
    });
}

const count = (row: TargetCoverage, status: CoverageCell['status']) =>
    row.cells.filter((cell) => cell.status === status).length;

/**
 * The rows of the table with their labels. The target with most gaps comes
 * first, where a gap is a cell that is not covered; of two with as many, the
 * one with more missing tests, then the first by name. The criticality of a
 * target is no part of it: the API knows none for these rows yet.
 */
export function coverageRows(targets: TargetCoverage[]): (TargetCoverage & { label: string })[] {
    const labels = coverageLabels(targets);
    return targets
        .map((row, i) => ({ ...row, label: labels[i] }))
        .sort(
            (a, b) =>
                count(a, 'covered') - count(b, 'covered') ||
                count(b, 'missing') - count(a, 'missing') ||
                a.label.localeCompare(b.label),
        );
}

const DISCIPLINE_LABELS: Record<string, string> = {
    performance: 'load / performance',
    robustness: 'robustness / dr',
};

/**
 * The name a discipline is shown under. Load and performance are one
 * discipline, and disaster recovery is part of robustness.
 */
export function disciplineLabel(kind: string): string {
    return DISCIPLINE_LABELS[kind] ?? kind;
}
