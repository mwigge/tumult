import { readFileSync } from 'node:fs';
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import { dryRunBlocked, offersApprove, refusalWords, whoApproves } from './approval';
import PlanRefusals from './components/PlanRefusals.svelte';
import ScopeSummary from './components/ScopeSummary.svelte';
import type { CannotApprove, DryRunResponse, DryRunScope } from './types';

// The API says when no approval can release a gated run (`cannot_approve`,
// pinned by the API tests of tumult-api); the pages only read it.

const blocked: CannotApprove = {
    reason: 'approvers',
    hint: 'No one can complete the approval of this run.',
};

const scope: DryRunScope = {
    blast_radius: null,
    actions: [],
    guards: [],
    max_concurrent_faults: null,
    only_measures: true,
    target: null,
    affects: { targets: [], steps_without_target: 0 },
};

type ValidDryRun = Extract<DryRunResponse, { valid: true }>;

const dryRun = (cannotApprove: CannotApprove | null | undefined): ValidDryRun => ({
    valid: true,
    registry_id: 'reg-1',
    allowed: true,
    refusals: [],
    plan: {
        title: 'pg-failover',
        description: '',
        tags: [],
        estimate: null,
        baseline: null,
        hypothesis: null,
        guards: [],
        method: [],
        rollbacks: [],
        rollbacks_only_after_method: false,
        controls: [],
        regulatory: null,
        blast_radius: null,
        scope,
    },
    execution_context: { env: 'dev', tier: 'T3', error: null, cannot_approve: cannotApprove },
});

const reader = { canDecide: false, isAdmin: false };
const approver = { canDecide: true, isAdmin: false };
const admin = { canDecide: true, isAdmin: true };

describe('the approve button of a gated run', () => {
    it('is offered to a person who may decide, for a run an approval can release', () => {
        for (const person of [approver, admin]) {
            expect(offersApprove(person, 'approver', null)).toBe(true);
            expect(offersApprove(person, 'approver', undefined)).toBe(true);
        }
    });

    it('is offered only to an admin for a run an admin approves', () => {
        expect(offersApprove(admin, 'admin', null)).toBe(true);
        expect(offersApprove(approver, 'admin', null)).toBe(false);
    });

    it('is not offered for a run the API says no approval can release', () => {
        expect(offersApprove(admin, 'admin', blocked)).toBe(false);
        expect(offersApprove(approver, 'approver', blocked)).toBe(false);
    });

    it('is not offered to a person who may not decide', () => {
        expect(offersApprove(reader, 'approver', null)).toBe(false);
        expect(offersApprove(reader, 'admin', blocked)).toBe(false);
    });
});

describe('the dry run of a new run', () => {
    it('says why no one could approve the run it would ask for', () => {
        expect(dryRunBlocked(dryRun(blocked))).toEqual(blocked);
    });

    it('says nothing for a run an approval can release', () => {
        expect(dryRunBlocked(dryRun(null))).toBeNull();
        expect(dryRunBlocked(dryRun(undefined))).toBeNull();
    });

    it('says nothing before a dry run or for one that does not resolve', () => {
        expect(dryRunBlocked(null)).toBeNull();
        expect(dryRunBlocked({ valid: false, error: 'parse: no title' })).toBeNull();
    });

    it('says nothing for a dry run without an environment', () => {
        expect(dryRunBlocked({ ...dryRun(blocked), execution_context: null })).toBeNull();
    });
});

describe('who approves the run a dry run would ask for', () => {
    const asked = (tier: string, needs?: string | null): ValidDryRun => ({
        ...dryRun(null),
        execution_context: { env: 'dev', tier, needs_another_person: needs },
    });

    it('is another person in production and may be the one who asks elsewhere', () => {
        expect(whoApproves(asked('T3', 'it is for production'), 'admin')).toBe(
            'Another person has to approve this run, with the role admin. It is for production, or Tumult does not know what kind of server this is.',
        );
        for (const [tier, role, words] of [
            ['T3', 'admin', 'You may approve it yourself.'],
            ['T3', 'approver', 'An admin approves it.'],
            ['T3', 'operator', 'An admin approves it.'],
            ['T1', 'admin', 'You may approve it yourself.'],
            ['T2', 'approver', 'You may approve it yourself.'],
            ['T2', 'operator', 'An approver or an admin approves it.'],
            ['T1', null, 'An approver or an admin approves it.'],
        ] as const)
            expect(whoApproves(asked(tier, null), role), `${tier} ${role}`).toBe(words);
    });

    it('is said only for a run that needs an approval', () => {
        expect(whoApproves(asked('T0', null), 'admin')).toBeNull();
        expect(whoApproves(asked('T1'), 'admin')).toBeNull();
        expect(whoApproves({ valid: false, error: 'parse: no title' }, 'admin')).toBeNull();
        expect(whoApproves(null, 'admin')).toBeNull();
    });
});

describe('what the daemon holds against a plan', () => {
    const refusal = (rule: string, stops: 'run' | 'approval' = 'run') => ({
        rule,
        stops,
        reason: "step 'a-step': the text of the daemon",
    });

    it('shows the text of the daemon for each rule of the tool policy, and no copy of it', () => {
        const judge = readFileSync(
            new URL('../../../tumult-core/src/tool_policy/judge.rs', import.meta.url),
            'utf8',
        );
        const rules = [...judge.matchAll(/=> "(tool\.[a-z_]+)"/g)].map((found) => found[1] ?? '');
        expect(rules.length).toBeGreaterThan(20);
        for (const rule of rules) {
            expect(refusalWords(refusal(rule)), rule).toEqual({
                what: "Step 'a-step': the text of the daemon",
                todo: '',
            });
        }
        const page = render(PlanRefusals, {
            props: { refusals: [refusal('tool.http')] },
        }).body;
        expect(page.match(/the text of the daemon/g)).toHaveLength(1);
        expect(page).toContain('tool.http');
    });

    it('says what is wrong, what to do and the reason, and which of the two it stops', () => {
        const run = render(PlanRefusals, {
            props: { refusals: [refusal('tool.not_ready'), refusal('policy.enabled', 'approval')] },
        }).body;
        expect(run).toContain('This run would not start.');
        expect(run).toContain('Ask an administrator to install the program');
        expect(run).toContain('tool.not_ready');
        expect(run).toContain('the text of the daemon');
        const held = render(PlanRefusals, {
            props: { refusals: [refusal('policy.enabled', 'approval')] },
        }).body;
        expect(held).toContain('no one could approve it as things are now');
        expect(render(PlanRefusals, { props: { refusals: [] } }).body).not.toContain('daemon');
        expect(refusalWords(refusal('a.new.rule')).what).toContain('A rule of the daemon');
    });
});

describe('the scope of a plan with no fault in its method', () => {
    it('says that it only measures when nothing in the plan can act', () => {
        const said = render(ScopeSummary, { props: { scope } }).body;
        expect(said).toContain('this definition only measures');
        const acts = { ...scope, only_measures: false };
        const beside = render(ScopeSummary, { props: { scope: acts } }).body;
        expect(beside).not.toContain('only measures');
        expect(beside).toContain('a rollback, a control or a load');
    });
});
