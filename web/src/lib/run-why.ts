// Why a run did not pass, and what to do next, from the evidence of the run.
// The words are those that `tumult run` ends with
// (tumult-cli/src/commands/why.rs), so a run reads the same in both places.
// A reason is the one the journal keeps: what it hides stays hidden.

import type { EvidenceStep, RunEvidence } from './types';

/** How many failed steps are told; the rest are counted. */
const MOST_STEPS = 3;

/** How many characters of one reason are told. */
const MOST_CHARACTERS = 300;

export interface RunWhy {
    why: string;
    /** One line for each of the first failed steps. */
    steps: string[];
    /** How many failed steps are not told. */
    more: number;
    /** What to do next, before the link to the steps; empty when that is all. */
    next: string;
}

/** `text` on one line, cut at the most a page tells. */
function oneLine(text: string | null): string {
    const joined = (text ?? '')
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => line !== '')
        .join(' / ');
    if (joined.length <= MOST_CHARACTERS) return joined;
    return `${joined.slice(0, MOST_CHARACTERS)}…`;
}

/** Why `step` failed: its error, else the value its tolerance does not take. */
function reason(step: EvidenceStep): string {
    const error = oneLine(step.error);
    const read = oneLine(step.output);
    if (error && read && error.includes('tolerance')) return `${error}: it gave '${read}'`;
    if (error) return error;
    if (read) return `it gave '${read}', and its tolerance does not allow that`;
    return 'it gave no reason';
}

function told(steps: EvidenceStep[], kind: string): Pick<RunWhy, 'steps' | 'more'> {
    return {
        steps: steps
            .slice(0, MOST_STEPS)
            .map((step) => `${kind} '${oneLine(step.name)}': ${reason(step)}`),
        more: Math.max(0, steps.length - MOST_STEPS),
    };
}

/**
 * Why the run with `evidence`, whose journal ended with `status`, did not
 * pass. Null for a run that passed, and for one with no evidence.
 */
export function runWhy(status: string | null, evidence: RunEvidence | null): RunWhy | null {
    if (!evidence) return null;
    const failed = evidence.steps.filter((step) => step.status !== 'succeeded');
    switch (status) {
        case 'aborted':
            return {
                why: 'Your system was not healthy before the test, so Tumult did not start the method.',
                ...told(
                    failed.filter((step) => step.phase === 'hypothesis_before'),
                    'check',
                ),
                next: 'Start your system, or correct the check, then run it again.',
            };
        case 'halted':
            return {
                why: 'A guard stopped the run, as the target got worse than the experiment allows.',
                steps: [],
                more: 0,
                next: '',
            };
        case 'interrupted':
            return { why: 'The run was stopped before its end.', steps: [], more: 0, next: '' };
        case 'failed':
        case 'deviated':
            break;
        default:
            return null;
    }
    if (failed.length === 0) {
        return {
            why: 'The run did not end as the experiment expects.',
            steps: [],
            more: 0,
            next: '',
        };
    }
    const count = failed.length === 1 ? '1 step' : `${failed.length} steps`;
    return {
        why: `${count} did not go as the experiment expects.`,
        ...told(failed, 'step'),
        next: '',
    };
}
