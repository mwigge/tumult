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

const shown = (blockedHint: string | null) =>
    render(RunHeader, {
        props: {
            run,
            runId: 'run-1',
            active: true,
            canStop: true,
            awaitingTier: 'T3',
            triggerActor: 'dave',
            blockedHint,
        },
    }).body;

describe('the notice of a run that was just asked for', () => {
    it('says the run starts once the quorum is met when an approval can release it', () => {
        expect(shown(null)).toContain('the run starts once the quorum is met');
    });

    it('says why no one can approve the run instead', () => {
        const html = shown('No one can approve this run.');
        expect(html).toContain('No one can approve this run.');
        expect(html).not.toContain('the run starts once the quorum is met');
    });
});
