import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { ApprovalRequest, CannotApprove, RunDetail } from '../types';
import ApprovalActions from './ApprovalActions.svelte';

const NOW_NS = Date.UTC(2026, 11, 5) * 1e6;

const request: ApprovalRequest = {
    run_id: 'run-1',
    state: 'pending_approval',
    queued_at_ns: NOW_NS,
    params_json: null,
    definition_name: 'pg-failover',
    tier: 'T3',
    pin_hash: 'a'.repeat(64),
    env: 'dev',
    target: null,
    quorum_required: 2,
    requested_by: 'dave',
    requested_at_ns: NOW_NS,
    expires_at_ns: NOW_NS + 4 * 3600 * 1e9,
    consumed_at_ns: null,
    break_glass: false,
    break_glass_by: null,
    break_glass_justification: null,
    approved_count: 0,
};

const blocked: CannotApprove = {
    reason: 'execution_binding',
    hint: 'No one can approve this run. It has no execution binding for environment "dev".',
};

const shown = (cannotApprove: CannotApprove | null, isAdmin = false) => {
    const approval: RunDetail['approval'] = {
        request,
        decisions: [],
        cannot_approve: cannotApprove,
    };
    return render(ApprovalActions, {
        props: { runId: 'run-1', runState: 'pending_approval', approval, canDecide: true, isAdmin },
    }).body;
};

describe('the approval chain of a run that waits for approval', () => {
    it('offers approve and reject for a run an approval can release', () => {
        const html = shown(null);
        expect(html).toContain('>Approve<');
        expect(html).toContain('>Reject<');
        expect(html).not.toContain('No one can approve');
    });

    it('says why no one can approve the run, and offers reject but not approve', () => {
        const html = shown(blocked);
        expect(html).toContain('No one can approve this run.');
        expect(html).not.toContain('>Approve<');
        expect(html).toContain('>Reject<');
    });

    it('still offers break glass to an admin for such a run', () => {
        expect(shown(blocked, true)).toContain('>Break glass<');
    });
});
