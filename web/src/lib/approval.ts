// What a page offers for a gated run. The API says when no approval can
// release a run (`cannot_approve`, the rule of tumult-api/src/release.rs);
// a page reads it and shows its hint, and does not decide it again.

import type { CannotApprove, DryRunResponse, Role } from './types';

/** What the person who reads a page may do with a gated run. */
export interface Decider {
    canDecide: boolean;
    isAdmin: boolean;
}

/** Whether an administrator has to approve the run, and this person is none. */
export function needsAdmin(person: Decider, approverRole: Role): boolean {
    return approverRole === 'admin' && !person.isAdmin;
}

/**
 * Whether to offer Approve: to a person who may approve as `approverRole`,
 * for a run an approval can release.
 */
export function offersApprove(
    person: Decider,
    approverRole: Role,
    blocked: CannotApprove | null | undefined,
): boolean {
    return person.canDecide && !needsAdmin(person, approverRole) && !blocked;
}

/** Why no one could approve the run a dry run would ask for, or null. */
export function dryRunBlocked(dry: DryRunResponse | null): CannotApprove | null {
    if (!dry?.valid) return null;
    return dry.execution_context?.cannot_approve ?? null;
}
