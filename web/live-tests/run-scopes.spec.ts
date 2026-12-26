// The page of a run for a user who may see one environment, read from a real
// daemon. The user may not see `dev`, the environment of a dry run that
// names none, so the page has to ask for the plan in the environment of the
// run. The run waits for its approval and does nothing.
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { binary, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const ONE_TIME = 'bootstrap-password-1';
const ADMIN_PASSWORD = 'the-chosen-password-2';
const USER_ONE_TIME = 'one-time-password-3';
const USER_PASSWORD = 'the-chosen-password-4';
const DEMO = readFileSync(
    new URL('../../demo/experiments/demo-container.toon', import.meta.url),
    'utf8',
);

const TOPOLOGY = readFileSync(new URL('../../demo/kronika/topology.toml', import.meta.url), 'utf8');

let daemon: Daemon;
let runPage = '';

test.beforeAll(async () => {
    daemon = await startDaemon(undefined, { KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: ONE_TIME });
    // The admin lists the container as a target and the host that the guard
    // asks. No step of the run starts.
    const entries = [
        ['allow-target', 'demo-postgres'],
        ['allow-host', 'demo-app:8080'],
    ];
    for (const entry of entries) {
        const done = spawnSync(binary('TUMULT_BIN'), ['tools', ...entry], {
            cwd: daemon.home,
            env: daemon.env(),
            encoding: 'utf8',
        });
        expect(done.status, done.stderr).toBe(0);
    }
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
    expect(made, JSON.stringify(made)).toMatchObject({ valid: true });
    const registry_id = made.registry_id;
    const asked = await post(page, '/api/runs', { registry_id, vars: {}, env: 'demo' });
    expect(asked).toMatchObject({ state: 'pending_approval' });
    runPage = `${daemon.base}/runs/${String(asked.run_id)}`;

    await firstSignIn(page, 'olga', USER_ONE_TIME, USER_PASSWORD);
    await page.goto(runPage);

    const panel = page.getByTestId('run-scope');
    await expect(panel).toContainText('container_id: demo-postgres');
    await expect(panel).toContainText('Declared target: demo-postgres in demo');
    await expect(panel).toContainText('Affects 1 target: demo-postgres.');
    // No telemetry and no run yet: the target is not on the map.
    await expect(panel.getByTestId('map-dependants')).toHaveCount(0);
});

test('the page names what depends on the target, and its link shows them alone on the map', async ({
    page,
}, info) => {
    await post(page, '/api/auth/login', { username: 'admin', password: ADMIN_PASSWORD });
    const sent = await page.request.post(`${daemon.base}/api/topology`, {
        data: TOPOLOGY,
        headers: { origin: daemon.base, 'content-type': 'application/toml' },
    });
    expect(sent.status(), await sent.text()).toBe(200);
    await page.goto(runPage);

    const map = page.getByTestId('map-dependants');
    const first = map.getByRole('listitem');
    await expect(first.nth(0)).toHaveText(/^demo-app\s+service, directly$/);
    await expect(first.nth(1)).toHaveText(/^order-archive\s+service, directly$/);
    const names = await map.locator('li .mono').allTextContents();
    await page.getByTestId('run-scope').screenshot({ path: info.outputPath('real-panel.png') });

    const answer = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/starmap');
    await map.getByRole('link', { name: 'Open the blast radius on the Star Map' }).click();
    const shown = (await (await answer).json()) as {
        focus_found: boolean;
        nodes: { label: string }[];
        blast: { total: number };
    };
    expect(shown.focus_found).toBe(true);
    // The map holds the target and what the page of the run names, no more.
    expect(shown.nodes.map((n) => n.label).sort()).toEqual([...names, 'demo-postgres'].sort());
    expect(shown.blast.total).toBe(names.length);
    const said = `${names.length} systems depend on demo-postgres, 2 of them directly.`;
    await expect(page.getByTestId('starmap-blast')).toContainText(said);
    // The way out shows more, also what names no environment.
    await page.setViewportSize({ width: 1440, height: 1000 });
    await page.screenshot({ path: info.outputPath('real-map.png') });
    await page.getByRole('button', { name: 'show everything around it' }).click();
    await expect(page.getByText('Showing the neighbourhood of')).toContainText('svc:demo-postgres');
    const nodes = page.getByRole('region', { name: 'nodes' }).getByRole('listitem');
    await expect(nodes.filter({ hasText: 'storage' })).toHaveCount(1);
});
