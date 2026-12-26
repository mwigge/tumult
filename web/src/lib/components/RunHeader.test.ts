import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { RunRow } from '../types';
import RunHeader from './RunHeader.svelte';

const NOW_NS = Date.UTC(2026, 11, 5) * 1e6;

const run: RunRow = {
    id: 'run-1',
    registry_id: 'reg-1',
    state: 'pending_approval',
    gameday_id: null,
    params_json: null,
    experiment_id: null,
    rollback_status: null,
    error: null,
    queued_at_ns: NOW_NS,
    started_at_ns: null,
    ended_at_ns: null,
    definition_name: 'pg-failover',
};

const shown = (blockedHint: string | null, awaitingTier = 'T3', youMayApprove = false) =>
    render(RunHeader, {
        props: {
            run,
            runId: 'run-1',
            active: true,
            canStop: true,
            awaitingTier,
            triggerActor: 'dave',
            blockedHint,
            youMayApprove,
        },
    }).body.replace(/\s+/g, ' ');

describe('the notice of a run that was just asked for', () => {
    it('says who has to approve it, and how they get to know', () => {
        const admin = shown(null);
        expect(admin).toContain('the run starts once an admin approves it');
        expect(admin).toContain('Send them the link to this page.');
        expect(shown(null, 'T1')).toContain(
            'the run starts once an approver or an admin approves it',
        );
    });

    it('tells a reader who may approve it that they may', () => {
        const html = shown(null, 'T3', true);
        expect(html).toContain('You may approve it on this page.');
        expect(html).not.toContain('Send them');
    });

    it('says why no one can approve the run instead', () => {
        const html = shown('No one can approve this run.');
        expect(html).toContain('No one can approve this run.');
        expect(html).not.toContain('the run starts once');
    });
});

describe('the evidence of a run', () => {
    const header = (active: boolean) =>
        render(RunHeader, {
            props: {
                run: { ...run, state: active ? 'running' : 'passed', experiment_id: 'exp-1' },
                runId: 'run-1',
                active,
                canStop: true,
                awaitingTier: null,
                triggerActor: null,
            },
        }).body;

    it('is a link once the run ended, as a run has its id before', () => {
        expect(header(true)).toContain('exp-1');
        expect(header(true)).not.toContain('href="/experiments/exp-1"');
        expect(header(false)).toContain('href="/experiments/exp-1"');
    });
});
