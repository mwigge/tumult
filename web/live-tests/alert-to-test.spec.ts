// From an alert to a test on a real daemon and lake: two clicks lead to a run
// that one more click, the approval, would start. The test never approves
// it. The steps of a run take their programs from the folders of the system,
// so an approved run would act on the Docker of this machine.
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { binary, startDaemon } from './daemon';
import type { Daemon } from './daemon';

/** A container that no machine has. */
const SHOP = 'tumult-no-such-shop';

const EXPERIMENT = `title: The shop survives a pause
target:
  system: ${SHOP}
  environment: dev
method[1]:
  - name: pause
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: ${SHOP}
`;

const MESSAGE = readFileSync(
    new URL('../../tumult-api/tests/api/alerts/alertmanager-firing.json', import.meta.url),
    'utf8',
);

let daemon: Daemon;

async function post(path: string, body: unknown, token?: string): Promise<{ token?: string }> {
    const answer = await fetch(`${daemon.base}${path}`, {
        method: 'POST',
        headers: {
            'content-type': 'application/json',
            ...(token ? { authorization: `Bearer ${token}` } : {}),
        },
        body: JSON.stringify(body),
    });
    const text = await answer.text();
    expect(answer.status, `${path}: ${text}`).toBeLessThan(300);
    return JSON.parse(text) as { token?: string };
}

test.beforeAll(async () => {
    // A test server: the one who asks for a run may approve it there.
    daemon = await startDaemon(undefined, {
        TUMULT_ENVIRONMENT: 'dev',
        KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: 'bootstrap-password-1',
    });
    // The admin of the server lists the container, as for every test of it.
    const policy = join(daemon.home, '.tumult', 'tools.toon');
    const listed = spawnSync(
        binary('TUMULT_BIN'),
        ['tools', 'allow-target', SHOP, '--policy', policy],
        { cwd: daemon.home, env: daemon.env(), encoding: 'utf8' },
    );
    expect(listed.status, listed.stderr).toBe(0);
});

test.afterAll(() => {
    daemon?.stop();
});

test('an alert becomes a run that waits for its approval in two clicks', async ({ page }, info) => {
    test.setTimeout(180_000);
    const send = async (path: string, data: unknown) => {
        const answer = await page.request.post(`${daemon.base}${path}`, {
            data,
            headers: { origin: daemon.base },
        });
        const text = await answer.text();
        expect(answer.status(), `${path}: ${text}`).toBeLessThan(300);
        return text ? (JSON.parse(text) as { token?: string }) : {};
    };
    const [first, chosen] = ['bootstrap-password-1', 'the-chosen-password-2'];
    await send('/api/auth/login', { username: 'admin', password: first });
    await send('/api/auth/change-password', { current_password: first, new_password: chosen });
    await send('/api/auth/login', { username: 'admin', password: chosen });
    const kept = await send('/api/runs/validate', { toon: EXPERIMENT });
    expect(kept, JSON.stringify(kept)).toMatchObject({ valid: true });
    const made = { name: 'alertmanager', kind: 'alerts', environment: 'dev' };
    const { token } = await send('/api/tokens', made);
    const message = JSON.parse(MESSAGE);
    message.alerts = [{ ...message.alerts[0], labels: { alertname: 'ShopDown', service: SHOP } }];
    await post('/api/alerts/alertmanager', message, token);

    const listed = await page.request.get(`${daemon.base}/api/alerts`);
    const [alert] = ((await listed.json()) as { alerts: { test: object }[] }).alerts;
    expect(alert.test, JSON.stringify(alert.test)).toMatchObject({ can_make: true });
    await page.goto(`${daemon.base}/resilience`);
    const suggested = page.getByTestId('alert-suggestions').getByRole('listitem');
    await expect(suggested).toContainText(`${SHOP} in dev: it went down`);
    await page.screenshot({ path: info.outputPath('resilience.png'), fullPage: true });

    await page.goto(`${daemon.base}/alerts`);
    await expect(page.getByRole('row', { name: /ShopDown/ })).toBeVisible();
    await page.screenshot({ path: info.outputPath('alerts.png'), fullPage: true });
    await page.getByRole('button', { name: 'Make this test' }).click(); // 1

    await expect(page.getByTestId('draft-why')).toContainText('This test repeats the symptom.');
    await expect(page.getByTestId('draft-start')).toContainText('You may approve it yourself.');
    await page.screenshot({ path: info.outputPath('draft.png'), fullPage: true });
    await page.getByRole('button', { name: 'Start this test' }).click(); // 2

    await expect(page.getByText('You may approve it on this page.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Approve', exact: true })).toBeEnabled(); // 3
    await expect(page.getByRole('main').locator('.badge').first()).toHaveText('pending_approval');
    await page.screenshot({ path: info.outputPath('run.png'), fullPage: true });

    // A person puts the suggestion away, and the alert says so.
    await page.goto(`${daemon.base}/resilience`);
    await suggested.getByRole('button', { name: 'Put away', exact: true }).click();
    await suggested.getByLabel('Reason').fill('planned work');
    await suggested.getByRole('button', { name: 'Put it away' }).click();
    await expect(page.getByTestId('alert-suggestions')).toContainText('1 put away');
    await page.goto(`${daemon.base}/alerts`);
    await page.getByRole('button', { name: 'ShopDown' }).click();
    await expect(page.getByTestId('no-test')).toContainText('admin: planned work');
});
