// The words on allowed tests: an admin allows one test, with its values, in
// one environment and on one target. The API and the docs call it an
// execution binding. The daemon says what it changes for a plan
// (tumult-api/src/bindings.rs), and a page says no more than that.

import type { AllowedTest, DryRunResponse, PlanAllowance, PlannedRun } from './types';

/** Where the list of the allowed tests is. */
export const ALLOWED_TESTS = '/approvals#allowed-tests';

/** What the dry run says of allowing its plan, or null when it says nothing. */
export function allowanceOf(dry: DryRunResponse | null): PlanAllowance | null {
    return (dry?.valid && dry.execution_context?.binding) || null;
}

/** `dev`, or `dev on db-1` with a target. */
export function placeName(env: string, target?: string | null): string {
    return target ? `${env} on ${target}` : env;
}

/** What a run waits for now, before an admin allowed the test there. */
export function beforeText(dry: DryRunResponse | null, place: string): string {
    if (dry?.valid && !dry.allowed) return `An admin has to allow this test in ${place} first.`;
    return `Nobody allowed this test in ${place} yet, so an admin has to approve each run of it.`;
}

/** What each run of a schedule of this plan does as things are now. */
export function eachRunNow(dry: DryRunResponse): string {
    if (!dry.valid || !dry.allowed) return 'None of its runs would start.';
    if (dry.needs_approval === false) return 'Each run would start at once.';
    return 'Each run would wait until a person approves it, also at night.';
}

/** What each run of the test does once it is allowed there. */
export function eachRun(allowance: PlanAllowance): string {
    if (!allowance.needs_approval)
        return allowance.tier === 'T0'
            ? 'Each run starts at once, because the test only measures.'
            : 'Each run starts at once. This is not production, and the fault of the test can be undone.';
    if (allowance.how_to_start_alone) return allowance.how_to_start_alone;
    if (allowance.approver_role !== 'admin') return 'Each run still waits for an approver.';
    return allowance.needs_another_person
        ? 'Each run still waits for an admin, who is another person than the one who asks.'
        : 'Each run still waits for an admin, because its fault can not be undone, or it has more than one kind of fault.';
}

/** Who else gets something from it. It is true for every plan. */
export function forLimitedUsers(env: string): string {
    return `Operators who may use only some environments can start it in ${env}, when ${env} is one of theirs.`;
}

/** What to do for a reader who can not allow the test here. */
export function whomToAsk(allowance: PlanAllowance): string {
    return allowance.kept_by_operator
        ? 'The operator of this server keeps the list of allowed tests in a file. Ask them to add this test.'
        : 'Ask an admin who may use every environment. They make the dry run with the same values and allow the test. Send them this link:';
}

/** The page on which an admin allows the test of `run`, to send to one. */
export function pageToSend(origin: string, run: PlannedRun): string {
    const query = new URLSearchParams({ registry_id: run.registry_id, env: run.env });
    if (run.target) query.set('target', run.target);
    return `${origin}/runs/new?${query}`;
}

/** Who asks and allows while sign-in is off, as the daemon keeps it. */
const SIGN_IN_WAS_OFF = 'synthetic';

/** Who allowed a test of the list. */
export function allowedBy(test: AllowedTest): string {
    if (test.bound_by === SIGN_IN_WAS_OFF) return 'a person, while sign-in was off';
    return test.bound_by ?? 'the operator of the server';
}
