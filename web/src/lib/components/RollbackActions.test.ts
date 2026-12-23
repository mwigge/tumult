import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { RunExecState } from '../types';
import RollbackActions from './RollbackActions.svelte';

const shown = (runState: RunExecState, isAdmin: boolean) =>
    render(RollbackActions, {
        props: { runId: 'run-1', runState, isAdmin, onsettled: () => undefined },
    }).body;

describe('the panel of a failed rollback', () => {
    it('gives an admin both ways out, and asks before each', () => {
        const html = shown('rollback_pending', true);
        expect(html).toContain('Failed rollback');
        expect(html).toContain('its fault may still be active');
        expect(html).toMatch(/aria-expanded="false"[^>]*>\s*Retry the rollback\s*</);
        expect(html).toMatch(/aria-expanded="false"[^>]*>\s*Close the run\s*</);
        expect(html).not.toContain('Confirm');
    });

    it('tells any other user the state and who can act, with no button', () => {
        const html = shown('rollback_pending', false);
        expect(html).toContain('its fault may still be active');
        expect(html).toContain('An administrator can retry the rollback or close the run here.');
        expect(html).not.toContain('<button');
    });

    it.each<RunExecState>([
        'queued',
        'validating',
        'running',
        'stopping',
        'pending_approval',
        'passed',
        'deviated',
        'failed',
        'aborted',
        'orphaned',
        'rejected',
        'expired',
    ])('is not there for a run that is %s', (state) => {
        const html = shown(state, true);
        expect(html).not.toContain('Failed rollback');
        expect(html).not.toContain('<button');
    });
});
