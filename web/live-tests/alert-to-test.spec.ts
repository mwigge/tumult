// From an alert to a run that passed on a real daemon and lake, in three
// clicks: see the test, start it, approve it. The look keeps no draft. The Redis server is a
// stand-in: a program with the name redis-cli, in the folder that the tool
// policy of this daemon gives its steps. No server is reached.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

/** A host that no name server knows. */
const SHOP = 'shop.invalid';

/** It notes each call, and answers no one while its clients are paused. */
const REDIS_CLI = `#!/bin/sh
echo "$*" >> 'CALLS'
now=$(/bin/date +%s)
case "$*" in
    *"CLIENT PAUSE"*) echo $((now + 5)) > 'CALLS.until'; echo OK ;;
    *)
        until=$(/bin/cat 'CALLS.until' 2>/dev/null || echo 0)
        [ "$until" -le "$now" ] || /bin/sleep $((until - now))
        echo PONG ;;
esac
`;

const EXPERIMENT = `title: The cache of the shop answers
target:
  system: shop
  technology: redis
  environment: dev
method[1]:
  - name: pause
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-redis
      function: block-clients
      arguments:
        redis_host: ${SHOP}
`;

const MESSAGE = readFileSync(
    new URL('../../tumult-api/tests/api/alerts/alertmanager-firing.json', import.meta.url),
    'utf8',
);

let daemon: Daemon;
let calls: string;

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
    calls = join(daemon.home, 'calls');
    const bin = join(daemon.home, 'bin');
    mkdirSync(bin, { mode: 0o755 });
    const program = REDIS_CLI.replaceAll('CALLS', calls);
    writeFileSync(join(bin, 'redis-cli'), program, { mode: 0o755 });
    // The admin of the server lists the host, and the folders of the steps.
    const policy = `targets[1]: ${SHOP}\nstep_path[3]: "${bin}",/usr/bin,/bin\n`;
    writeFileSync(join(daemon.home, '.tumult', 'tools.toon'), policy, { mode: 0o600 });
});

test.afterAll(() => {
    daemon?.stop();
});

test('an alert becomes a running test in three clicks', async ({ page }, info) => {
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
    message.alerts = [
        { ...message.alerts[0], labels: { alertname: 'ShopNotReady', service: 'shop' } },
    ];
    await post('/api/alerts/alertmanager', message, token);

    const listed = await page.request.get(`${daemon.base}/api/alerts`);
    const [alert] = ((await listed.json()) as { alerts: { test: object }[] }).alerts;
    expect(alert.test, JSON.stringify(alert.test)).toMatchObject({ can_make: true });
    await page.goto(`${daemon.base}/resilience`);
    const suggested = page.getByTestId('alert-suggestions').getByRole('listitem');
    await expect(suggested).toContainText('Make everyone who uses shop wait for 5 seconds');
    await expect(suggested).toContainText('Suggested by 1 alert in dev');
    await page.screenshot({ path: info.outputPath('resilience.png'), fullPage: true });

    await page.goto(`${daemon.base}/alerts`);
    await expect(page.getByRole('row', { name: /ShopNotReady/ })).toBeVisible();
    await page.screenshot({ path: info.outputPath('alerts.png'), fullPage: true });
    await page.getByRole('link', { name: 'See the test' }).click(); // 1

    await expect(page.getByTestId('draft-why')).toContainText('This test repeats the symptom.');
    await expect(page.getByTestId('draft-next')).toContainText('You may approve it yourself.');
    const drafts = await page.request.get(`${daemon.base}/api/backlog`);
    expect(await drafts.json(), 'a look keeps no draft').toMatchObject({ total: 0 });
    await page.screenshot({ path: info.outputPath('draft.png'), fullPage: true });
    await page.getByRole('button', { name: 'Start this test' }).click(); // 2

    // The run has the words of the suggestion, from the request to the end.
    const words = 'Make everyone who uses shop wait for 5 seconds';
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(words);
    await expect(page.getByTestId('run-scope')).toContainText(`in dev. ${words}.`);
    await expect(page.getByText('You may approve it on this page.')).toBeVisible();
    await page.screenshot({ path: info.outputPath('waits.png'), fullPage: true });
    expect(existsSync(calls), 'nothing runs before the approval').toBe(false);
    await page.getByRole('button', { name: 'Approve', exact: true }).click(); // 3
    await expect(page.getByRole('main').locator('.badge').first()).toHaveText('passed', {
        timeout: 90_000,
    });
    expect(readFileSync(calls, 'utf8')).toContain('CLIENT PAUSE');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(words);
    await page.screenshot({ path: info.outputPath('run.png'), fullPage: true });

    // The run passed, so the alert is answered until it fires again.
    await page.goto(`${daemon.base}/resilience`);
    await expect(page.getByTestId('alert-suggestions')).toContainText('No alert leads to a test');
    await page.goto(`${daemon.base}/alerts`);
    await page.getByRole('button', { name: 'ShopNotReady' }).click();
    await expect(page.getByTestId('no-test')).toContainText('A run since the last alert');
});
