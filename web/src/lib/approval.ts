// What a page offers for a gated run. The API says when no approval can
// release a run (`cannot_approve`, the rule of tumult-api/src/release.rs);
// a page reads it and shows its hint, and does not decide it again.

import type { CannotApprove, DryRunResponse } from './types';

/** Whether to offer Approve: to a person who may decide, for a run an approval can release. */
export function offersApprove(
    canDecide: boolean,
    blocked: CannotApprove | null | undefined,
): boolean {
    return canDecide && !blocked;
}

/** Why no one could approve the run a dry run would ask for, or null. */
export function dryRunBlocked(dry: DryRunResponse | null): CannotApprove | null {
    if (!dry?.valid) return null;
    return dry.execution_context?.cannot_approve ?? null;
}
