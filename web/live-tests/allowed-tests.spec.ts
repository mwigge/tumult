// A new admin allows a test with one click, on a real daemon and lake: from
// the dry run on New run, on the page of a GameDay and before a schedule.
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

/** A step that waits a moment: `kind` says whether it acts or measures. */
const experiment = (title: string, kind: 'action' | 'probe') => {
    const step = (name: string) => `  - name: ${name}
    activity_type: ${kind}
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 1
`;
    const undo = kind === 'action' ? `rollbacks[1]:\n${step('undo')}` : '';
    return `title: ${title}\nmethod[1]:\n${step('wait')}${undo}`;
};

let daemon: Daemon;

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

const register = async (toon: string) =>
    String((await post('/api/runs/validate', { toon })).registry_id);

test.beforeAll(async () => {
    // The steps are ones that Tumult provides, so the daemon needs no policy file.
    daemon = await startDaemon(undefined, { TUMULT_ENVIRONMENT: 'dev', TUMULT_TOOL_POLICY: '' });
});

test.afterAll(() => {
    daemon?.stop();
});

test('one click on New run, and the next run starts at once', async ({ page }) => {
    const id = await register(experiment('look at the shop', 'probe'));
    await page.goto(`${daemon.base}/runs/new?registry_id=${id}`);
    await page.getByLabel('Environment', { exact: true }).fill('dev');
    await page.getByRole('button', { name: 'Dry run', exact: true }).click();
    const box = page.getByTestId('allow-test');
    await expect(box).toContainText('an admin has to approve each run of it');
    expect(existsSync(join(daemon.home, 'lake.execution-bindings.json'))).toBe(false);

    await box.getByRole('button', { name: 'Allow this test in dev' }).click();
    await expect(box).toContainText('This test is allowed in dev.');
    await page.getByRole('button', { name: 'Start run' }).click();
    await expect(page.locator('.badge').first()).toHaveText('passed', { timeout: 60_000 });
    await expect(page.getByTestId('run-allowed')).toContainText('started without an approval');
});

test('a GameDay whose steps an admin allowed runs without an approval', async ({ page }) => {
    test.setTimeout(150_000);
    const toon = 'title: a day\nexperiments[1]:\n  - path: a.toon\n    compliance_maps[0]:\n';
    const made = await post('/api/gamedays/validate', {
        toon,
        experiments: { 'a.toon': experiment('stop the shop', 'action') },
    });
    await page.goto(`${daemon.base}/gamedays/${String(made.gameday_registry_id)}`);
    await page.getByLabel('Environment').fill('dev');
    const box = page.getByTestId('allow-gameday');
    await box.getByRole('button', { name: 'Look at the steps in dev' }).click();
    await box.getByRole('button', { name: 'Allow 1 step in dev' }).click();
    await expect(box).toContainText('Every step is allowed in dev.');
    await expect(box).toContainText('Each run starts at once.');
    await page.getByRole('button', { name: 'Run GameDay' }).click();
    // The daemon looks for the next step every 15 seconds.
    const step = page.getByRole('row', { name: /stop the shop/ }).getByRole('link');
    await expect(step).toHaveText('passed', { timeout: 90_000 });
    await step.click();
    await expect(page.getByTestId('run-allowed')).toContainText(
        'started without an approval: a person (sign-in was off) allowed this test in dev, on 20',
    );

    await page.goto(`${daemon.base}/approvals#allowed-tests`);
    const panel = page.getByTestId('allowed-tests');
    const row = panel.getByRole('row', { name: /stop the shop/ });
    await expect(row).toContainText('dev');
    await row.getByRole('button', { name: 'Remove' }).click();
    await row.getByRole('button', { name: 'Confirm' }).click();
    await expect(row).toHaveCount(0);
});

test('a schedule says what its runs do before it is made', async ({ page }) => {
    const id = await register(experiment('stop the queue', 'action'));
    await page.goto(`${daemon.base}/schedules`);
    await page.getByLabel('Name').fill('nightly');
    await page.getByLabel('Definition').selectOption(id);
    const box = page.getByTestId('schedule-runs');
    await expect(box).toContainText('Each run would wait until a person approves it');
    await box.getByRole('button', { name: 'Allow this test in dev' }).click();
    await expect(box).toContainText('Each run would start at once.');
    await page.getByRole('button', { name: 'Create schedule' }).click();
    await expect(page.getByRole('cell', { name: 'nightly' })).toBeVisible();
});
