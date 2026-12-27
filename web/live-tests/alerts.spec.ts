// The alerts of another tool, on a real daemon and lake: an admin makes the
// token in Krönika, a sender posts the message of Alertmanager with it, and
// the page shows the alert, open and then past. Hostile text stays text.
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

const ONE_TIME = 'bootstrap-password-1';
const PASSWORD = 'the-chosen-password-2';
const HOSTILE = '<img src=x onerror="window.owned = true">';
const MESSAGE = readFileSync(
    new URL('../../tumult-api/tests/api/alerts/alertmanager-firing.json', import.meta.url),
    'utf8',
);

let daemon: Daemon;

/** Send `message` as Alertmanager does, with `token`; the status. */
async function send(token: string, message: unknown): Promise<number> {
    const answer = await fetch(`${daemon.base}/api/alerts/alertmanager`, {
        method: 'POST',
        headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
        body: JSON.stringify(message),
    });
    return answer.status;
}

async function signIn(page: Page) {
    const post = async (path: string, data: unknown) => {
        const answer = await page.request.post(`${daemon.base}${path}`, {
            data,
            headers: { origin: daemon.base },
        });
        expect(answer.status(), path).toBeLessThan(300);
    };
    await post('/api/auth/login', { username: 'admin', password: ONE_TIME });
    const change = { current_password: ONE_TIME, new_password: PASSWORD };
    await post('/api/auth/change-password', change);
    // The change ended the session.
    await post('/api/auth/login', { username: 'admin', password: PASSWORD });
}

test.beforeAll(async () => {
    daemon = await startDaemon(undefined, {
        KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: ONE_TIME,
        // The setting names the service: without it, the label `service` does.
        KRONIKA_ALERT_SERVICE_LABELS: 'job',
    });
});

test.afterAll(() => {
    daemon?.stop();
});

test('the alerts of a team reach the page, with a token made in Krönika', async ({
    page,
}, info) => {
    test.setTimeout(120_000);
    await signIn(page);

    await page.goto(`${daemon.base}/alerts`);
    await expect(page.getByTestId('alert-receiver')).toContainText('off');
    await expect(page.getByTestId('alertmanager-config')).toContainText(
        `url: ${daemon.base}/api/alerts/alertmanager`,
    );
    await page.screenshot({ path: info.outputPath('connect.png'), fullPage: true });

    await page.goto(`${daemon.base}/users`);
    await page.getByLabel('Name', { exact: true }).fill('alertmanager');
    await page.getByLabel('What the token is for').selectOption('alerts');
    await page.getByLabel('Environment of the alerts').fill('staging');
    await page.getByRole('button', { name: 'Mint token' }).click();
    const token = (await page.getByText(/^kro_/).textContent())?.trim() ?? '';
    await expect(page.getByRole('row', { name: /alertmanager/ })).toContainText(
        'alerts of staging',
    );
    await page.screenshot({ path: info.outputPath('token.png'), fullPage: true });

    const firing = JSON.parse(MESSAGE);
    firing.alerts[1].labels.alertname = HOSTILE;
    firing.alerts[1].annotations.summary = HOSTILE;
    expect(await send('kro_wrong', firing)).toBe(401);
    expect(await send(token, firing)).toBe(200);

    await page.goto(`${daemon.base}/alerts`);
    const slow = page.getByRole('row', { name: /CheckoutSlow/ });
    for (const text of ['open', 'critical', 'checkout-metrics', 'staging'])
        await expect(slow).toContainText(text);
    await expect(page.getByRole('button', { name: HOSTILE })).toBeVisible();
    await slow.getByRole('button').click();
    await expect(page.getByTestId('alert-detail')).toContainText('The 95th percentile');
    await expect(page.getByRole('main').locator('img')).toHaveCount(0);
    expect(await page.evaluate(() => 'owned' in window)).toBe(false);
    await page.screenshot({ path: info.outputPath('alerts.png'), fullPage: true });

    const ended = JSON.parse(MESSAGE);
    ended.status = 'resolved';
    ended.alerts = [{ ...ended.alerts[0], status: 'resolved', endsAt: new Date().toISOString() }];
    expect(await send(token, ended)).toBe(200);
    await page.goto(`${daemon.base}/alerts?state=open`);
    await expect(page.getByRole('button', { name: HOSTILE })).toBeVisible();
    await expect(page.getByRole('row', { name: /CheckoutSlow/ })).toHaveCount(0);
});
