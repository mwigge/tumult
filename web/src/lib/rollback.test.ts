import { afterEach, describe, expect, it, vi } from 'vitest';

import { ApiError, NoAnswer, api } from './api';
import { settled, settleFailed } from './rollback';

const stub = (status: number, body: unknown) => {
    const seen: { url: string; init?: RequestInit }[] = [];
    vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
        seen.push({ url, init });
        return Promise.resolve(new Response(JSON.stringify(body), { status }));
    });
    return seen;
};

afterEach(() => vi.unstubAllGlobals());

describe('the request to settle a failed rollback', () => {
    it('asks the route of the CLI, and to close only when asked to', async () => {
        const answer = { run_id: 'run/1', rollback: 'completed' };
        const seen = stub(200, answer);
        expect(await api.retryRollback('run/1')).toEqual(answer);
        await api.closeRollback('run/1');
        expect(seen.map((s) => [s.init?.method, s.url, s.init?.body])).toEqual([
            ['POST', '/api/runs/run%2F1/retry-rollback', '{}'],
            ['POST', '/api/runs/run%2F1/retry-rollback', '{"close":true}'],
        ]);
    });
});

describe('what the page says after the request', () => {
    const run_id = 'run-1';

    it('says that the rollback is complete and how the run ended', () => {
        for (const act of ['retry', 'close'] as const)
            expect(settled(act, { run_id, rollback: 'completed' })).toEqual({
                over: true,
                text: 'The rollback is complete. The run ended as aborted.',
            });
    });

    it('keeps the note of the daemon when nobody could check the run', () => {
        const note = 'the rollback steps ran, on a retry by alice; nobody could check';
        expect(settled('retry', { run_id, rollback: 'completed', note })).toEqual({
            over: true,
            text: `The run ended as aborted: ${note}.`,
        });
    });

    it('says that a closed run may still have its fault', () => {
        const note = 'closed by alice with its rollback not complete: a fault may still be active';
        expect(settled('close', { run_id, rollback: 'closed', note }).text).toBe(
            `The run ended as aborted: ${note}.`,
        );
        expect(settled('close', { run_id, rollback: 'closed' })).toEqual({
            over: true,
            text: 'The run ended as aborted: its rollback is not complete, so the fault may still be active.',
        });
    });

    it('never says that a run is settled while its rollback is still pending', () => {
        const answer = { run_id, rollback: 'still pending', reason: 'see the log' } as const;
        const retry = settled('retry', answer);
        expect(retry.over).toBe(false);
        expect(retry.text).toBe(
            'The rollback still did not complete, so the fault may still be active. The log of the daemon says why.',
        );
        const close = settled('close', answer);
        expect(close.over).toBe(false);
        expect(close.text).toBe(`The daemon did not close the run. ${retry.text}`);
    });
});

describe('an error of the daemon in plain words', () => {
    it.each([
        [403, 'forbidden', 'Only an administrator can settle a failed rollback.'],
        [404, 'unknown run id "x"', 'The daemon does not know this run any more.'],
        [
            409,
            'the run has no pending rollback',
            'This run has no failed rollback any more. Someone settled it before you.',
        ],
        [500, 'the store is busy', 'The daemon could not do it: the store is busy.'],
    ])('for the status %i', (status, reason, text) => {
        expect(settleFailed(new ApiError(reason, status))).toBe(text);
    });

    it('says that a lost answer does not mean that nothing ran', () => {
        expect(settleFailed(new NoAnswer(new TypeError('Failed to fetch')))).toBe(
            'The daemon did not answer. The rollback may still be running. Reload the page before you try again.',
        );
    });
});
