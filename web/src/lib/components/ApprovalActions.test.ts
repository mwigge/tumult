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
    binding: 1,
    tools: {
        'tumult-process': `${'9c1f02ab34cd'}${'0'.repeat(52)}`,
        'tumult-hold': `built in, sha256 ${'e'.repeat(64)}`,
    },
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
    audit: RunDetail['audit'] = [],
) => {
    const approval: RunDetail['approval'] = {
        request: { ...request, ...changes },
        decisions,
        cannot_approve: cannotApprove,
    };
    return render(ApprovalActions, {
        props: {
            runId: 'run-1',
            runState: 'pending_approval',
            approval,
            audit,
            canDecide: true,
            isAdmin,
        },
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
            expect(html).not.toContain('needs an administrator to approve it');
        }
    });

    it('tells an approver that an administrator approves a tier T3 run', () => {
        const html = shown(null, false);
        expect(html).toContain(
            'A run of tier T3 needs an administrator to approve it. Ask one to open this page.',
        );
        expect(html).not.toContain('>Approve<');
        expect(html).toContain('>Reject<');
    });

    it('says what one approval binds, and does not speak of a quorum', () => {
        const html = shown(null, true);
        expect(html).toContain(
            'Your approval is for this run only: this plan and its tools, in this environment and on this target.',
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

    it('lists the tools an approval binds with their digests in short form', () => {
        const html = shown(null, true);
        expect(html).toContain('tumult-process');
        expect(html).toContain('>9c1f02ab34cd…<');
        expect(html).toContain('>built in, sha256 eeeeeeeeeeee…<');
        expect(html).not.toContain('This request changed');
        expect(shown(null, true, { tools: null })).toContain('it lists no tools');
        expect(shown(null, true, { tools: {} })).toContain('no tool that has a digest');
    });

    it('says that the request changed and what changed, the newest first', () => {
        const event = (event: string, detail: string | null, at_ns: number) => ({
            run_id: 'run-1',
            event,
            detail,
            actor: null,
            at_ns,
        });
        const html = shown(
            null,
            true,
            { binding: 3 },
            [],
            [
                event('requested', 'tier T3', NOW_NS),
                event(
                    'request_changed',
                    'the plan changed since the request: pin a is void',
                    NOW_NS + 1,
                ),
                event(
                    'approval_voided',
                    'the tool acme changed since the request: pin b',
                    NOW_NS + 2,
                ),
            ],
        );
        expect(html).toContain('This request changed after the run was asked for.');
        const [tool, plan] = ['the tool acme changed', 'the plan changed'].map((what) =>
            html.indexOf(what),
        );
        expect(tool).toBeGreaterThan(0);
        expect(plan).toBeGreaterThan(tool);
        expect(html).not.toContain('is void');
        expect(html).not.toContain('tier T3<');
    });

    const production =
        'You asked for this run, and it is for production, so another person has to approve it.';

    it('offers no decision to the one who asked for a run in production, and says why', () => {
        const own = { asked_by_you: true, needs_another_person: production };
        const html = shown(null, true, own);
        expect(html).toContain(production);
        expect(html).not.toContain('>Approve<');
        expect(html).not.toContain('>Reject<');
        expect(html).toContain('>Break glass<');
        const other = shown(null, true, { ...own, asked_by_you: false });
        expect(other).toContain('>Approve<');
        expect(other).not.toContain('You asked for this run');
    });

    it('lets the one who asked approve outside production, and says it openly', () => {
        const own = { asked_by_you: true, needs_another_person: null, daemon_environment: 'demo' };
        const html = shown(null, true, own);
        expect(html).toContain('>Approve<');
        expect(html).toContain('you may approve it yourself');
        expect(html).toContain('This daemon runs in demo.');
        expect(shown(null, true)).toContain('This daemon does not say where it runs.');
    });

    it('tells who asked that they may approve only when their role may approve the tier', () => {
        const own = { asked_by_you: true, needs_another_person: null };
        const html = shown(null, false, own);
        expect(html).not.toContain('you may approve it yourself');
        expect(html).toContain('needs an administrator to approve it');
        expect(html).not.toContain('>Approve<');
        const t2 = { ...own, tier: 'T2' as const, approver_role: 'approver' as const };
        expect(shown(null, false, t2)).toContain('you may approve it yourself');
    });

    it('says of the approver what the daemon says, and nothing it does not', () => {
        const by = (note: string | null) =>
            render(ApprovalActions, {
                props: {
                    runId: 'run-1',
                    runState: 'passed',
                    approval: { request, decisions: [], cannot_approve: null, note },
                    canDecide: true,
                    isAdmin: true,
                },
            }).body;
        for (const note of [
            'approved by the person who asked for it',
            'not known whether another person approved it',
        ]) {
            expect(by(note)).toContain(note);
        }
        expect(by(null)).not.toContain('person');
    });

    it('marks an environment that the request did not name', () => {
        expect(shown(null, true, { env_stated: false })).toContain('dev (not stated)');
        expect(shown(null, true)).not.toContain('not stated');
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
