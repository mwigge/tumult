// The page of a run the daemon was asked for, read from a real daemon. The
// definition runs a command, so the daemon holds the run until someone
// approves it: the run has done nothing, and its page must not read as if
// it had. One approval then starts it, and it runs to its end.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { allowSteps, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const NOTE = 'one state file in the home of the daemon';

const EXPERIMENT = `title: A step breaks the state file
description: A probe reads a file, a step breaks it and a rollback heals it
blast_radius: ${NOTE}

steady_state_hypothesis:
  title: The state is ok
  probes[1]:
    - name: state
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "cat state"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "^ok$"

method[1]:
  - name: break
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo down > state"
      timeout_s: 5.0

rollbacks[1]:
  - name: heal
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo ok > state"
      timeout_s: 5.0
`;

let daemon: Daemon;
let runId = '';

async function post(path: string, body: unknown): Promise<Record<string, unknown>> {
    const answer = await fetch(`${daemon.base}${path}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(body),
    });
    const text = await answer.text();
    expect(answer.status, text).toBeLessThan(300);
    return JSON.parse(text) as Record<string, unknown>;
}

test.beforeAll(async () => {
    // A test server: the one who asks for a run may approve it there.
    daemon = await startDaemon(undefined, { TUMULT_ENVIRONMENT: 'dev' });
    writeFileSync(join(daemon.home, 'state'), 'ok\n');
    writeFileSync(join(daemon.home, 'experiment.toon'), EXPERIMENT);
    allowSteps(daemon, 'experiment.toon', ['state', 'break', 'heal']);
    const definition = await post('/api/runs/validate', { toon: EXPERIMENT });
    expect(definition).toMatchObject({ valid: true });
    const asked = await post('/api/runs', {
        registry_id: definition.registry_id,
        vars: {},
        env: 'dev',
    });
    expect(asked).toMatchObject({ state: 'pending_approval' });
    runId = String(asked.run_id);
});

test.afterAll(() => {
    daemon?.stop();
});

test('a run that waits for approval shows its blast radius as a plan', async ({ page }) => {
    await page.goto(`${daemon.base}/runs/${runId}`);

    const panel = page.getByTestId('run-scope');
    await expect(panel.getByRole('heading')).toHaveText('Planned blast radius');
    await expect(panel).toContainText(NOTE);
    await expect(panel.getByRole('listitem')).toContainText(['break']);
    // The step is a command: it names no target, and the page does not say 0.
    await expect(panel).toContainText(
        'No step names a target, so what this plan affects is not known.',
    );
    await expect(panel.getByTestId('run-scope-plan')).toHaveText(
        'What the definition of this run plans to hit. It is a plan, not a measure of what the run did.',
    );

    // The run did nothing: the file its step breaks still says ok.
    await expect(page.locator('.badge').first()).toHaveText('pending_approval');
    expect(readFileSync(join(daemon.home, 'state'), 'utf8')).toBe('ok\n');
});

test('a run that waits for approval says that one admin approves it', async ({ page }) => {
    await page.goto(`${daemon.base}/runs/${runId}`);
    // A run of a command needs one approval, and no one gave it yet.
    await expect(page.getByTestId('approval-count')).toHaveText('0/1');
    await expect(
        page.getByText(
            'Your approval is for this run only: this plan and its tools, in this environment and on this target.',
        ),
    ).toBeVisible();

    // The definition has no execution binding, so the run is tier T3.
    await page.goto(`${daemon.base}/approvals`);
    const row = page.getByRole('row').filter({ hasText: 'A step breaks the state file' });
    await expect(row).toContainText('T3');
    await expect(row).toContainText('one admin');
    await expect(row.getByRole('button', { name: 'Reject' })).toBeVisible();
});

test('a run for production is not offered to the one who asked for it', async ({ page }) => {
    const definition = await post('/api/runs/validate', { toon: EXPERIMENT });
    const asked = await post('/api/runs', {
        registry_id: definition.registry_id,
        vars: {},
        env: 'prod',
    });
    await page.goto(`${daemon.base}/runs/${String(asked.run_id)}`);

    // The one identity asked, so the page says that no one can approve it.
    await expect(page.getByText('who did not ask for it')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Approve' })).toHaveCount(0);
    await post(`/api/runs/${String(asked.run_id)}/stop`, {});
});

test('one approval starts the run, and it runs to its end', async ({ page }) => {
    // Once the step broke the file, the run watches 30 s for a recovery.
    test.setTimeout(120_000);
    await page.goto(`${daemon.base}/runs/${runId}`);
    await expect(page.getByText('This daemon runs in dev.')).toBeVisible();
    await page.getByRole('button', { name: 'Approve' }).click();

    // The step breaks the file, so the run deviates, and its rollback heals it.
    await expect(page.locator('.badge').first()).toHaveText('deviated', { timeout: 90_000 });
    await expect(page.getByTestId('approval-count')).toHaveText('1/1');
    await expect(page.getByText('approved by the person who asked for it').first()).toBeVisible();
    expect(readFileSync(join(daemon.home, 'state'), 'utf8')).toBe('ok\n');
});
