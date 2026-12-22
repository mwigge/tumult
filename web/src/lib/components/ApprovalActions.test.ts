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
    quorum_required: 1,
    approver_role: 'admin',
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
    reason: 'approvers',
    hint: 'No one can approve this run. An administrator who did not ask for it has to.',
};

const shown = (
    cannotApprove: CannotApprove | null,
    isAdmin: boolean,
    changes: Partial<ApprovalRequest> = {},
    decisions: RunDetail['approval']['decisions'] = [],
) => {
    const approval: RunDetail['approval'] = {
        request: { ...request, ...changes },
        decisions,
        cannot_approve: cannotApprove,
    };
    return render(ApprovalActions, {
        props: { runId: 'run-1', runState: 'pending_approval', approval, canDecide: true, isAdmin },
    }).body;
};

describe('the approval chain of a run that waits for approval', () => {
    it('offers approve and reject for a run an approval can release', () => {
        for (const html of [
            shown(null, true),
            shown(null, false, { tier: 'T2', approver_role: 'approver' }),
        ]) {
            expect(html).toContain('>Approve<');
            expect(html).toContain('>Reject<');
            expect(html).not.toContain('No one can approve');
            expect(html).not.toContain('An administrator approves');
        }
    });

    it('tells an approver that an administrator approves a tier T3 run', () => {
        const html = shown(null, false);
        expect(html).toContain('An administrator approves a run of tier T3.');
        expect(html).not.toContain('>Approve<');
        expect(html).toContain('>Reject<');
    });

    it('says what one approval binds, and does not speak of a quorum', () => {
        const html = shown(null, true);
        expect(html).toContain(
            'One approval binds this plan to its environment and target, for this run.',
        );
        expect(html).toMatch(/data-testid="approval-count"[^>]*>0\/1</);
        expect(html.toLowerCase()).not.toContain('quorum');
    });

    it('shows the approvals an older run was started with', () => {
        const html = shown(null, true, { quorum_required: 2, approved_count: 2 });
        expect(html).toMatch(/data-testid="approval-count"[^>]*>2\/2</);
    });

    it('shows an approval that a change voided as void, not as a rejection', () => {
        const given = { run_id: 'run-1', approver: 'root', note: null, decided_at_ns: NOW_NS };
        const html = shown(null, true, {}, [{ ...given, decision: 'voided' }]);
        expect(html).toContain('approval void');
        expect(html).not.toContain('rejected');
        const decided = shown(null, true, {}, [
            { ...given, decision: 'approved' },
            { ...given, decision: 'rejected' },
        ]);
        expect(decided).toContain('✓ approved');
        expect(decided).toContain('✗ rejected');
    });

    it('says why no one can approve the run, and offers reject but not approve', () => {
        const html = shown(blocked, true);
        expect(html).toContain('No one can approve this run.');
        expect(html).not.toContain('>Approve<');
        expect(html).toContain('>Reject<');
    });

    it('still offers break glass to an admin for such a run', () => {
        expect(shown(blocked, true)).toContain('>Break glass<');
    });
});
