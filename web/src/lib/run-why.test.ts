import { describe, expect, it } from 'vitest';

import { runWhy } from './run-why';
import type { EvidenceStep, RunEvidence } from './types';

const step = (more: Partial<EvidenceStep>): EvidenceStep => ({
    phase: 'method',
    name: 'hang',
    activity_type: 'action',
    status: 'failed',
    started_at_ns: 0,
    duration_ms: 1,
    output: null,
    error: null,
    ...more,
});
const of = (status: string | null, steps: EvidenceStep[]) =>
    runWhy(status, { steps } as unknown as RunEvidence);

describe('why a run did not pass', () => {
    it('says nothing of a run that passed, that has no evidence, or whose end is not known', () => {
        expect(of('completed', [step({})])).toBeNull();
        expect(of(null, [step({})])).toBeNull();
        expect(runWhy('failed', null)).toBeNull();
    });

    it('names each failed step with its reason, and counts those past three', () => {
        const passed = step({ name: 'fine', status: 'succeeded' });
        const many = ['a', 'b', 'c', 'd', 'e'].map((name) => step({ name, error: 'no' }));
        expect(of('failed', [passed, ...many])).toEqual({
            why: '5 steps did not go as the experiment expects.',
            steps: ["step 'a': no", "step 'b': no", "step 'c': no"],
            more: 2,
            next: '',
        });
        expect(of('deviated', [many[0]!])).toMatchObject({
            why: '1 step did not go as the experiment expects.',
            more: 0,
        });
    });

    it.each([
        ['login failed\n\n  try again ', null, 'login failed / try again'],
        ['refused', 'down', 'refused'],
        [
            'the output is outside the tolerance',
            'down',
            "the output is outside the tolerance: it gave 'down'",
        ],
        [null, 'down', "it gave 'down', and its tolerance does not allow that"],
        [null, null, 'it gave no reason'],
        ['x'.repeat(301), null, `${'x'.repeat(300)}…`],
    ])('tells the error %j and the output %j', (error, output, said) => {
        expect(of('failed', [step({ error, output })])?.steps).toEqual([`step 'hang': ${said}`]);
    });

    it('tells only the first check of a system that was down before', () => {
        const before = step({ phase: 'hypothesis_before', name: 'answers', error: 'down' });
        const undo = step({ phase: 'rollback', name: 'undo', error: 'nothing to undo' });
        expect(of('aborted', [before, undo])).toMatchObject({
            why: expect.stringContaining('was not healthy before the test'),
            steps: ["check 'answers': down"],
            next: 'Start your system, or correct the check, then run it again.',
        });
    });

    it('says who stopped a run that was stopped', () => {
        expect(of('halted', [])?.why).toContain('A guard stopped the run');
        expect(of('interrupted', [])?.why).toBe('The run was stopped before its end.');
        expect(of('deviated', [])?.why).toBe('The run did not end as the experiment expects.');
    });
});
