// From an alert to a running test on a real daemon and lake, in three
// clicks: make the test, start it, approve it. The daemon runs the real
// steps of the draft. The container is a stand-in: a small program with the
// name docker, in a folder that is the whole PATH of the daemon, so no real
// Docker is ever reached.
import { spawnSync } from 'node:child_process';
import {
    chmodSync,
    mkdirSync,
    mkdtempSync,
    readFileSync,
    symlinkSync,
    writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

const DOCKER = `#!/bin/sh
state="$(dirname "$0")/state"
echo "$1" >> "$(dirname "$0")/calls"
case "$1" in
    inspect) while read -r now; do echo "$now"; done < "$state" ;;
    kill) echo exited > "$state" ;;
    start) echo running > "$state" ;;
    *) echo "the stand-in knows no $1" >&2; exit 1 ;;
esac
`;

const EXPERIMENT = `title: The shop survives a pause
target:
  system: shop
  environment: dev
method[1]:
  - name: pause
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: shop
`;

const MESSAGE = readFileSync(
    new URL('../../tumult-api/tests/api/alerts/alertmanager-firing.json', import.meta.url),
    'utf8',
);

let daemon: Daemon;
let bin: string;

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
    bin = join(mkdtempSync(join(tmpdir(), 'tumult-stand-in-')), 'bin');
    mkdirSync(bin, { mode: 0o755 });
    for (const tool of ['sh', 'dirname']) {
        const found = spawnSync('sh', ['-c', `command -v ${tool}`], { encoding: 'utf8' });
        symlinkSync(found.stdout.trim(), join(bin, tool));
    }
    writeFileSync(join(bin, 'docker'), DOCKER);
    chmodSync(join(bin, 'docker'), 0o755);
    writeFileSync(join(bin, 'state'), 'running\n');
    // A test server: the one who asks for a run may approve it there.
    daemon = await startDaemon(undefined, {
        PATH: bin,
        TUMULT_ENVIRONMENT: 'dev',
        KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: 'bootstrap-password-1',
    });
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
    await send('/api/runs/validate', { toon: EXPERIMENT });
    const made = { name: 'alertmanager', kind: 'alerts', environment: 'dev' };
    const { token } = await send('/api/tokens', made);
    const message = JSON.parse(MESSAGE);
    message.alerts = [{ ...message.alerts[0], labels: { alertname: 'ShopDown', service: 'shop' } }];
    await post('/api/alerts/alertmanager', message, token);

    await page.goto(`${daemon.base}/resilience`);
    const suggested = page.getByTestId('alert-suggestions').getByRole('listitem');
    await expect(suggested).toContainText('shop in dev: it went down');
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
    const calls = () => spawnSync('cat', [join(bin, 'calls')], { encoding: 'utf8' }).stdout;
    expect(calls(), 'nothing runs before the approval').toBe('');
    await page.getByRole('button', { name: 'Approve', exact: true }).click(); // 3

    await expect(page.getByRole('main').locator('.badge').first()).toHaveText('passed', {
        timeout: 90_000,
    });
    await page.screenshot({ path: info.outputPath('run.png'), fullPage: true });
    expect(calls()).toContain('kill\n');
    expect(readFileSync(join(bin, 'state'), 'utf8')).toBe('running\n');

    // The run passed, so the alert is answered.
    await page.goto(`${daemon.base}/resilience`);
    await expect(page.getByTestId('alert-suggestions')).toContainText('No alert leads to a test');
});
