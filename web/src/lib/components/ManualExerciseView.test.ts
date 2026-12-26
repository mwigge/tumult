import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { ManualDetail, ManualExperiment } from '../types';
import ManualExerciseView from './ManualExerciseView.svelte';

const T = Date.UTC(2026, 10, 20, 10) * 1e6;

const experiment = {
    id: 'rec-1',
    exercise_type: 'failover',
    target_system: 'payments-db',
    target_environment: 'production',
    recovery_time_s: 600,
    rto_target_s: 900,
    rpo_target_s: 60,
    rpo_measured_s: 120,
    data_verified: true,
    participants: [
        { name: 'alice', role: 'DR lead' },
        { name: 'dave', role: null },
    ],
    action_items: ['Update the runbook'],
    plan_id: 'plan-1',
} as unknown as ManualExperiment;

const detail: ManualDetail = {
    experiment,
    audit: [],
    attachments: [],
    steps: [
        {
            ordinal: 1,
            title: 'Stop the primary',
            actor: 'alice',
            started_at_ns: T,
            ended_at_ns: T + 60e9,
            result: 'done',
            note: null,
        },
        { ordinal: 2, title: 'Promote the standby', result: 'failed', note: 'slow' },
    ],
    actions: [
        {
            ordinal: 1,
            title: 'Raise the pool size',
            owner: 'dave',
            due_at_ns: T,
            ticket: 'OPS-7',
            status: 'open',
        },
    ],
    links: [{ ordinal: 1, kind: 'function', linked_id: 'payments', label: 'Payments' }],
};

const shown = (d: ManualDetail, planName = '') =>
    render(ManualExerciseView, { props: { detail: d, planName } }).body;

describe('the DR detail of a record', () => {
    it('judges the recovery time and the recovery point against their targets', () => {
        const html = shown(detail);
        expect(html).toMatch(/RTO[\s\S]*900 s[\s\S]*600 s[\s\S]*met/);
        expect(html).toMatch(/RPO[\s\S]*60 s[\s\S]*120 s[\s\S]*missed/);
        expect(html).toContain('complete');
    });

    it('shows the steps in order with their results', () => {
        const html = shown(detail);
        const first = html.indexOf('Stop the primary');
        const second = html.indexOf('Promote the standby');
        expect(first).toBeGreaterThan(-1);
        expect(second).toBeGreaterThan(first);
        expect(html).toContain('badge ok');
        expect(html).toContain('badge fail');
        expect(html).toContain('1m 0s');
    });

    it('shows the participants, the actions with owners, the links and older actions', () => {
        const html = shown(detail, 'payments-db failover');
        expect(html).toContain('DR lead');
        expect(html).toContain('Raise the pool size');
        expect(html).toContain('dave');
        expect(html).toContain('OPS-7');
        expect(html).toContain('payments');
        expect(html).toContain('Update the runbook');
        expect(html).toContain('payments-db failover');
    });

    it('names the plan scenarios the record tested, and says nothing of none', () => {
        const tagged: ManualDetail = {
            ...detail,
            experiment: { ...experiment, scenarios: ['premises_loss', 'power_outage'] },
        };
        expect(shown(tagged)).toMatch(
            /Plan scenarios:[^<]*<span[^>]*>premises_loss, power_outage</,
        );
        expect(shown(detail)).not.toContain('Plan scenarios');
        const none = { ...detail, experiment: { ...experiment, scenarios: [] } };
        expect(shown(none)).not.toContain('Plan scenarios');
    });

    it('shows the severities, the tester, the TLPT block and what retested an action', () => {
        const tlpt: ManualDetail = {
            ...detail,
            experiment: {
                ...experiment,
                exercise_type: 'tlpt',
                findings_severity: 'high',
                tester: 'Red Team Ltd',
                tester_kind: 'external',
                tlpt_attestation_ref: 'ATT-1',
                tlpt_attested_at_ns: T,
                tlpt_summary_ref: 'TSR-1',
            },
            actions: [
                {
                    ordinal: 1,
                    title: 'Remove stale accounts',
                    owner: 'carol',
                    status: 'open',
                    severity: 'critical',
                    retest_kind: 'run',
                    retest_id: 'exp-retest-1',
                },
            ],
        };
        const html = shown(tlpt);
        expect(html).toMatch(/Findings severity:[\s\S]*badge fail[^>]*>high</);
        expect(html).toContain('Red Team Ltd');
        expect(html).toContain('external');
        expect(html).toMatch(/Attestation <b>ATT-1<\/b> of 2026-11-20/);
        expect(html).toContain('Test summary report <b>TSR-1</b>');
        expect(html).toContain('Remediation plan');
        expect(html).toMatch(/badge fail[^>]*>critical</);
        expect(html).toMatch(/retested by run[\s\S]*exp-retest-1/);
        const plain = shown(detail);
        expect(plain).not.toContain('TLPT');
        expect(plain).not.toContain('Tester:');
    });

    it('says what was not recorded', () => {
        const bare = {
            experiment: {
                ...experiment,
                rto_target_s: null,
                rpo_measured_s: null,
                data_verified: null,
                participants: null,
                action_items: [],
            },
            audit: [],
            attachments: [],
        } as ManualDetail;
        const html = shown(bare);
        expect(html).toContain('not checked');
        expect(html).toContain('No steps recorded.');
        expect(html).not.toContain('missed');
    });

    it('shows what was entered, so a reviewer can read what they sign', () => {
        const html = shown({
            ...detail,
            experiment: {
                ...experiment,
                executed_at_ns: T,
                entered_by: 'olle',
                hypothesis: 'The standby takes the writes',
                method: 'Stop the primary\nPromote the standby',
                outcome_status: 'partial',
                hypothesis_met: false,
                findings: 'The pool was too small',
                blast_radius: 'one database',
                duration_s: 1800,
                framework_refs: ['dora.art24.6'],
                attestation: 'I ran it as written',
            },
        });
        for (const entered of [
            'olle',
            'payments-db',
            'production',
            'The standby takes the writes',
            'Stop the primary\nPromote the standby',
            'The pool was too small',
            'one database',
            '1800 s',
            'dora.art24.6',
            'I ran it as written',
        ])
            expect(html).toContain(entered);
        expect(html).toMatch(/Outcome[\s\S]*>partial</);
        expect(html).toMatch(/Hypothesis held[\s\S]*>no</);
        expect(html).not.toContain('No findings recorded.');
        expect(shown(detail)).toContain('No findings recorded.');
    });
});
