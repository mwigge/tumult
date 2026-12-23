// The page of a run for a user who may see one environment, read from a real
// daemon. The user may not see `dev`, the environment of a dry run that
// names none, so the page has to ask for the plan in the environment of the
// run. The run waits for its approval and does nothing.
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

const ONE_TIME = 'bootstrap-password-1';
const ADMIN_PASSWORD = 'the-chosen-password-2';
const USER_ONE_TIME = 'one-time-password-3';
const USER_PASSWORD = 'the-chosen-password-4';
const DEMO = readFileSync(
    new URL('../../demo/experiments/demo-container.toon', import.meta.url),
    'utf8',
);

let daemon: Daemon;

test.beforeAll(async () => {
    daemon = await startDaemon(undefined, { KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: ONE_TIME });
});

test.afterAll(() => {
    daemon?.stop();
});

/** POST with the session of `page`. */
async function post(page: Page, path: string, data: unknown): Promise<Record<string, unknown>> {
    const answer = await page.request.post(`${daemon.base}${path}`, {
        data,
        headers: { origin: daemon.base },
    });
    const text = await answer.text();
    expect(answer.status(), `${path}: ${text}`).toBeLessThan(300);
    return text ? (JSON.parse(text) as Record<string, unknown>) : {};
}

/** Sign in for the first time, with a new password in place of the one-time one. */
async function firstSignIn(page: Page, username: string, oneTime: string, password: string) {
    await post(page, '/api/auth/login', { username, password: oneTime });
    await post(page, '/api/auth/change-password', {
        current_password: oneTime,
        new_password: password,
    });
    await post(page, '/api/auth/login', { username, password });
}

test('a user with scopes sees the blast radius of a run in their environment', async ({ page }) => {
    await firstSignIn(page, 'admin', ONE_TIME, ADMIN_PASSWORD);
    await post(page, '/api/users', {
        username: 'olga',
        password: USER_ONE_TIME,
        role: 'operator',
        env_scopes: ['demo'],
    });
    const made = await post(page, '/api/runs/validate', { toon: DEMO });
    const registry_id = made.registry_id;
    const asked = await post(page, '/api/runs', { registry_id, vars: {}, env: 'demo' });
    expect(asked).toMatchObject({ state: 'pending_approval' });

    await firstSignIn(page, 'olga', USER_ONE_TIME, USER_PASSWORD);
    await page.goto(`${daemon.base}/runs/${String(asked.run_id)}`);

    const panel = page.getByTestId('run-scope');
    await expect(panel).toContainText('container_id: demo-postgres');
    await expect(panel).toContainText('Declared target: demo-postgres in demo');
    await expect(panel).toContainText('Affects 1 target: demo-postgres.');
    // No telemetry and no run yet: the target is not on the map.
    await expect(panel.getByTestId('map-dependants')).toHaveCount(0);
});
