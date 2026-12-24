// What a page offers for a gated run. The API says when no approval can
// release a run (`cannot_approve`, the rule of tumult-api/src/release.rs);
// a page reads it and shows its hint, and does not decide it again.

import type {
    ApprovalRequest,
    CannotApprove,
    DryRunRefusal,
    DryRunResponse,
    Role,
    RunAuditEntry,
} from './types';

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

/** What a page reads of a request to know whether its reader asked for the run. */
type OwnRun = Pick<ApprovalRequest, 'asked_by_you' | 'needs_another_person'>;

/**
 * Why the reader, who asked for the run, may not decide on it, as the API
 * says it. Null for anyone else, and for a run outside production.
 */
export function ownRunBlocked(request: OwnRun): string | null {
    return (request.asked_by_you && request.needs_another_person) || null;
}

/** What the reader is told who may approve the run they asked for. */
export const OWN_RUN =
    'You asked for this run. It is not for production, so you may approve it yourself: read the plan first. The records will say that no other person looked at it.';

/** Where the daemon runs, in one sentence for the one who approves. */
export function daemonPlace(environment: string | null | undefined): string {
    return environment
        ? `This daemon runs in ${environment}.`
        : 'This daemon does not say where it runs.';
}

/** Why no one could approve the run a dry run would ask for, or null. */
export function dryRunBlocked(dry: DryRunResponse | null): CannotApprove | null {
    if (!dry?.valid) return null;
    return dry.execution_context?.cannot_approve ?? null;
}

/** Whether the one who asks for the run may approve it too; null when it needs no approval. */
export function whoApproves(dry: DryRunResponse | null): string | null {
    const context = dry?.valid ? dry.execution_context : null;
    if (!context?.tier || context.tier === 'T0' || context.needs_another_person === undefined)
        return null;
    const role = context.tier === 'T3' ? 'admin' : 'approver or admin';
    return context.needs_another_person
        ? `Another person with the role ${role} has to approve this run.`
        : `You may approve this run yourself when your role is ${role}: it is not for production.`;
}

/** A digest in its short form, such as `sha256 9c1f02ab34cd…`. */
export function shortDigest(digest: string): string {
    return digest.replace(/([0-9a-f]{12})[0-9a-f]{52}/, '$1…');
}

/** The events that say a change bound the request again. */
const CHANGES = new Set(['request_changed', 'approval_voided']);

/**
 * What changed since the run was asked for, the newest first, as the audit
 * trail says it: `the tool x changed`.
 */
export function requestChanges(audit: RunAuditEntry[]): { at_ns: number; what: string }[] {
    return audit
        .filter((entry) => CHANGES.has(entry.event))
        .map((entry) => ({
            at_ns: entry.at_ns,
            what: (entry.detail ?? 'the request changed').split(' since the request')[0] ?? '',
        }))
        .reverse();
}

/** A rule in plain words: what it holds against the plan, and what to do. */
interface RuleWords {
    what: string;
    todo: string;
}

const ALLOW_STEP = 'Use a tool of Tumult, or ask an administrator to allow this exact step.';
const ALLOW_TARGET = 'Ask an administrator to list this target in the tool policy.';
const FIX_STEP = 'Correct the step in the definition.';
const ASK_POLICY = 'Ask an administrator to look at the tool policy.';

const RULES: Record<string, RuleWords> = {
    definition: {
        what: 'The definition does not pass its checks.',
        todo: 'Correct the definition, then register it again.',
    },
    'slo.not_in_use': {
        what: 'An objective names an SLO that is not in use.',
        todo: 'Save the SLO again, or name another one.',
    },
    'execution.not_bound': {
        what: 'This plan is bound to another environment or target.',
        todo: 'Pick the environment and target of its binding, or ask an administrator for one.',
    },
    'run_queue.off': {
        what: 'This daemon runs nothing.',
        todo: 'Start the run on a daemon that has a run queue.',
    },
    'tool.not_ready': {
        what: 'A tool of the plan is not ready on the machine of the daemon.',
        todo: 'Ask an administrator to install the program or to mend the tool policy.',
    },
    'tool.server_source': {
        what: 'The plan reads a variable or a secret file that the tool policy does not list.',
        todo: 'Ask an administrator to list it.',
    },
    'tool.process_not_listed': { what: 'A step starts a program of its own.', todo: ALLOW_STEP },
    'tool.entry_expired': {
        what: 'The permission of a step ended.',
        todo: 'Ask an administrator to renew it.',
    },
    'tool.plugin_not_provided': {
        what: 'A step names a plugin that this daemon does not have.',
        todo: 'Correct the name, or ask an administrator to allow the plugin.',
    },
    'tool.remote_not_listed': {
        what: 'A step runs a command on another host.',
        todo: 'Ask an administrator to allow this exact command.',
    },
    'tool.remote_host_not_listed': {
        what: 'A step signs in to a host that is not listed.',
        todo: ALLOW_TARGET,
    },
    'tool.image_not_listed': {
        what: 'A step starts an image that is not listed.',
        todo: 'Use the image of Tumult, or ask an administrator to list this one.',
    },
    'tool.load_tool_not_provided': {
        what: 'The load uses a tool that Tumult does not have.',
        todo: 'Use k6 or oha.',
    },
    'tool.control_variable_set': {
        what: 'A step sets a value that only Tumult sets.',
        todo: FIX_STEP,
    },
    'tool.step_variable_refused': {
        what: 'A step sets a variable that a step may not set.',
        todo: FIX_STEP,
    },
    'tool.service_step_variable_refused': {
        what: 'A step sets a setting of the daemon.',
        todo: FIX_STEP,
    },
    'tool.http': {
        what: 'A step calls an address that it may not call.',
        todo: 'Correct the address, or ask an administrator to list the host.',
    },
    'tool.native_name_filled': {
        what: 'A value fills the name of a function or an argument.',
        todo: 'Write the name in the definition.',
    },
    'tool.function_not_listed': {
        what: 'A step uses a function that needs a permission here.',
        todo: 'Ask an administrator to allow the function.',
    },
    'tool.target_not_listed': {
        what: 'A step names a target that is not listed.',
        todo: ALLOW_TARGET,
    },
    'tool.target_metadata': {
        what: 'A step names an address of the network or cloud itself.',
        todo: 'Name the address of your own service.',
    },
    'tool.target_not_a_host': { what: 'A target is not a plain host or address.', todo: FIX_STEP },
    'tool.target_not_a_port': { what: 'A port is not a plain number.', todo: FIX_STEP },
    'tool.target_every_address': {
        what: 'A step names no target, so it would reach every address.',
        todo: 'Name the target in the step.',
    },
    'tool.cloud_not_listed': {
        what: 'A cloud function is not listed.',
        todo: 'Ask an administrator to allow the function.',
    },
    'tool.cloud_destroys': {
        what: 'A cloud function destroys something.',
        todo: 'Ask an administrator to allow it as one that destroys.',
    },
    'tool.cluster_wide': {
        what: 'A step names no namespace, so it would reach the whole cluster.',
        todo: 'Name the namespace in the step.',
    },
    'tool.noop_server_value': {
        what: 'A step that does nothing holds a secret or a value of the daemon.',
        todo: FIX_STEP,
    },
    'tool.network_policy_namespace': {
        what: 'A network policy names another namespace than its step.',
        todo: FIX_STEP,
    },
    'tool.docker_socket_needed': {
        what: 'A step needs the Docker socket, and this daemon reaches Docker another way.',
        todo: 'Use a function of tumult-containers, or run the step with the CLI on your machine.',
    },
    'tool.docker_context_unknown': {
        what: 'A step needs the Docker socket, and it is not known how this daemon reaches Docker.',
        todo: 'Ask an administrator to set DOCKER_HOST for the steps of the daemon.',
    },
    'tool.argument_name_twice': { what: 'A step names one argument twice.', todo: FIX_STEP },
    'tool.argument_name_case': { what: 'An argument is written in another case.', todo: FIX_STEP },
    'tool.argument_form': { what: 'An argument has a value it does not take.', todo: FIX_STEP },
    'tool.argument_not_declared': {
        what: 'A step gives an argument that its function does not have.',
        todo: FIX_STEP,
    },
    autopilot_policy: {
        what: 'The limits of the daemon are not known, as its autopilot policy did not load.',
        todo: 'Ask an administrator to mend the file and restart the daemon.',
    },
    'policy.enabled': {
        what: 'The autopilot policy is turned off.',
        todo: 'Ask an administrator to turn it on.',
    },
    'target.enrolled': {
        what: 'The autopilot policy does not enroll this target.',
        todo: 'Ask an administrator to enroll it.',
    },
    'ambient.no_concurrent_experiment': {
        what: 'Another run is active.',
        todo: 'Wait until it ends.',
    },
    'budget.daily_runs_remaining': {
        what: 'The runs of the last 24 hours reached the limit.',
        todo: 'Wait, or ask an administrator to raise the limit.',
    },
    'slo.no_freeze_hold': {
        what: 'An SLO of this plan is in freeze.',
        todo: 'Wait until its error budget is back.',
    },
    'schedule.business_hours': {
        what: 'It is outside business hours.',
        todo: 'Ask for the approval in business hours.',
    },
};

/** The refusal `refusal` in plain words, with what to do about it. */
export function refusalWords(refusal: DryRunRefusal): RuleWords {
    const known = RULES[refusal.rule];
    if (known) return known;
    return refusal.rule.startsWith('tool.')
        ? { what: 'The tool policy refuses a step.', todo: ASK_POLICY }
        : { what: 'A rule of the daemon holds this plan.', todo: 'Read the reason below.' };
}
