import { describe, expect, it } from 'vitest';

import {
    allowanceOf,
    allowedBy,
    beforeText,
    eachRun,
    eachRunNow,
    forLimitedUsers,
    isStopped,
    pageToSend,
    placeName,
    whomToAsk,
} from './allowed';
import type { AllowedTest, DryRunResponse, PlanAllowance } from './types';

const allowance: PlanAllowance = {
    allowed_here: false,
    tier: 'T1',
    needs_approval: true,
    approver_role: 'approver',
    needs_another_person: null,
    how_to_start_alone: null,
    stops: [],
    ends: 'the test undoes its fault',
    changed: null,
    kept_by_operator: false,
    you_may_change: true,
};
const dry = (fields: object) => ({ valid: true, allowed: true, ...fields }) as DryRunResponse;

describe('the words on an allowed test', () => {
    it('promise that a run starts at once only when the daemon says that none waits', () => {
        const alone = { ...allowance, needs_approval: false, approver_role: null };
        expect(eachRun({ ...alone, tier: 'T0' })).toContain('only measures');
        expect(eachRun(alone)).toBe(
            'Each run starts at once. This is not production, and the test undoes its fault.',
        );
        expect(eachRun(allowance)).toBe('Each run still waits for an approver.');
    });

    it('say why an admin still approves each run', () => {
        const t3 = { ...allowance, tier: 'T3' as const, approver_role: 'admin' as const };
        expect(eachRun(t3)).toBe('Each run still waits for an admin.');
        expect(eachRun({ ...t3, stops: ['no rollback'] })).toContain('What stops it:');
        const production = { ...t3, needs_another_person: 'It is for production.' };
        expect(eachRun(production)).toContain('another person');
        const how = 'The admin adds TUMULT_ENVIRONMENT=dev.';
        expect(eachRun({ ...production, how_to_start_alone: how })).toBe(how);
    });

    it('say what a run waits for now, or that it may not run', () => {
        expect(beforeText(dry({}), 'dev')).toContain('an admin has to approve each run');
        expect(beforeText(dry({ allowed: false }), 'dev on db')).toBe(
            'An admin has to allow this test in dev on db first.',
        );
    });

    it('say what the runs of a schedule would do now', () => {
        expect(eachRunNow(dry({ needs_approval: true }))).toContain('would wait');
        expect(eachRunNow(dry({ needs_approval: false }))).toContain('start at once');
        expect(eachRunNow(dry({ allowed: false }))).toContain('None');
    });

    it('say that the test changed since it was allowed', () => {
        const binding = { ...allowance, changed: ['the tool acme changed'] };
        const seen = dry({ execution_context: { env: 'dev', binding } });
        expect(beforeText(seen, 'dev')).toContain('changed since');
    });

    it('tell a refusal that no admin changes by allowing the test', () => {
        const refused = (rule: string) =>
            isStopped(dry({ refusals: [{ rule, reason: '', stops: 'run' }] }));
        expect(refused('tool.not_ready')).toBe(true);
        expect(refused('execution.not_bound')).toBe(false);
        expect(isStopped(null)).toBe(true);
    });

    it('name whom to ask: the operator for a file, else an admin', () => {
        expect(whomToAsk(allowance)).toContain('Ask an admin');
        expect(whomToAsk({ ...allowance, kept_by_operator: true })).toContain('The operator');
    });

    it('give the page to send to an admin', () => {
        const run = { registry_id: 'r 1', vars: {}, env: 'dev' };
        expect(pageToSend('http://k', run)).toBe('http://k/runs/new?registry_id=r+1&env=dev');
        expect(pageToSend('http://k', { ...run, target: 'db' })).toContain('&target=db');
    });

    it('name who allowed a test, with sign-in off and in a file too', () => {
        const by = (bound_by: string | null, with_token = false) =>
            allowedBy({ bound_by, with_token } as AllowedTest);
        expect(by('root')).toBe('root');
        expect(by('root', true)).toBe('root, with an API token');
        expect(by('synthetic')).toBe('a person, while sign-in was off');
        expect(by(null)).toBe('the operator of the server');
    });

    it('name the place with its target', () => {
        expect(placeName('dev')).toBe('dev');
        expect(placeName('dev', 'db')).toBe('dev on db');
        expect(forLimitedUsers('dev')).toContain('start it in dev');
    });

    it('are for a dry run that says it, and no other', () => {
        expect(allowanceOf(null)).toBeNull();
        expect(allowanceOf(dry({ execution_context: null }))).toBeNull();
        expect(allowanceOf(dry({ execution_context: { env: 'dev' } }))).toBeNull();
        expect(allowanceOf(dry({ execution_context: { env: 'dev', binding: allowance } }))).toBe(
            allowance,
        );
    });
});
