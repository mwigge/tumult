// What the page of a run says after an administrator retried a failed
// rollback, or closed the run without it.
import { ApiError } from './api.js';
import type { RetriedRollback } from './types.js';

/** The two ways to settle a failed rollback. */
export type SettleAct = 'retry' | 'close';

const PENDING =
    'The rollback still did not complete, so the fault may still be active. The log of the daemon says why.';

const FAILED: Record<number, string> = {
    403: 'Only an administrator can settle a failed rollback.',
    404: 'The daemon does not know this run any more.',
    409: 'This run has no failed rollback any more. Someone settled it before you.',
};

/** What the daemon answered to `act`, and whether the run is over now. */
export function settled(act: SettleAct, answer: RetriedRollback): { over: boolean; text: string } {
    if (answer.rollback === 'still pending') {
        const not = act === 'close' ? 'The daemon did not close the run. ' : '';
        return { over: false, text: `${not}${PENDING}` };
    }
    if (answer.note) return { over: true, text: `The run ended as aborted: ${answer.note}.` };
    if (answer.rollback === 'closed')
        return {
            over: true,
            text: 'The run ended as aborted: its rollback is not complete, so the fault may still be active.',
        };
    return { over: true, text: 'The rollback is complete. The run ended as aborted.' };
}

/** Why the request failed, in plain words. */
export function settleFailed(error: unknown): string {
    if (error instanceof ApiError)
        return FAILED[error.status] ?? `The daemon could not do it: ${error.message}.`;
    return 'The daemon did not answer. The rollback may still be running. Reload the page before you try again.';
}
