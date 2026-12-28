// The sign-in of the demo in the browser, against a real daemon: the page
// says the name and the password, and they open the door with no change. Then
// the page Performance has something to show, although no tool is connected.
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

let daemon: Daemon;

test.beforeAll(async () => {
    daemon = await startDaemon(undefined, {
        TUMULT_ENVIRONMENT: 'demo',
        KRONIKA_DEMO_SIGN_IN: '1',
        KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: 'admin',
    });
});

test.afterAll(() => {
    daemon?.stop();
});

test('a person signs in to a new demo with what the page says, and changes nothing', async ({
    page,
}) => {
    await page.goto(`${daemon.base}/login?next=${encodeURIComponent('/users')}`);
    await expect(
        page.getByText('This is the demo. Sign in as admin with the password admin.'),
    ).toBeVisible();
    await page.getByLabel('Username').fill('admin');
    await page.getByLabel('Password', { exact: true }).fill('admin');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(`${daemon.base}/users`);

    // admin makes a person with the same short password, who keeps it too.
    await page.getByRole('textbox', { name: 'Username' }).fill('carol');
    await page.getByLabel('Password (optional)').fill('admin');
    await page.getByRole('button', { name: 'Create user' }).click();
    const carol = page.locator('tr.clickable', { hasText: 'carol' });
    await expect(carol).toContainText('active');
    await expect(carol).not.toContainText('must change password');

    await page.getByRole('button', { name: 'Log out' }).click();
    await expect(page).toHaveURL(/\/login/);
    await page.getByLabel('Username').fill('carol');
    await page.getByLabel('Password', { exact: true }).fill('admin');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.locator('.user-chip .username')).toHaveText('carol');
});

test('the page Performance of a new demo shows what is odd, and says that it is made up', async ({
    page,
}, info) => {
    await page.goto(`${daemon.base}/login?next=${encodeURIComponent('/performance')}`);
    await page.getByLabel('Username').fill('admin');
    await page.getByLabel('Password', { exact: true }).fill('admin');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByTestId('odd')).toBeVisible();

    // The seed of the demo saves this SLO as admin, and bob activates it.
    const file = new URL('../../demo/kronika/slos/made-up/search-speed.json', import.meta.url);
    const slo = JSON.parse(readFileSync(file, 'utf8')) as { id: string };
    const post = async (path: string, data: object) => {
        const headers = { origin: daemon.base };
        const answer = await page.request.post(`${daemon.base}${path}`, { data, headers });
        expect(answer.ok(), `${path}: ${await answer.text()}`).toBe(true);
    };
    const bob = { username: 'bob', password: 'admin' };
    await post('/api/slos', slo);
    await post('/api/users', { ...bob, role: 'approver' });
    await post('/api/auth/login', bob);
    await post(`/api/slos/${slo.id}/activate`, {});

    await page.setViewportSize({ width: 1440, height: 1000 });
    await page.reload();
    await expect(page.getByTestId('odd-made-up')).toContainText('No tool sent them.');
    await expect(page.getByTestId('odd-limit')).toContainText(
        'made-up-search is expected to reach its limit of 500 ms',
    );
    const odd = page.getByTestId('odd-time');
    await expect(odd).toHaveCount(1);
    await expect(odd).toContainText('made-up-shop answered slower than usual');
    await page.screenshot({ path: info.outputPath('performance-1440.png'), fullPage: true });
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({ path: info.outputPath('performance-390.png'), fullPage: true });

    await page.getByRole('link', { name: 'made-up-search-speed' }).click();
    await expect(page.getByRole('heading', { level: 1 })).toContainText('Made up');
    await page.setViewportSize({ width: 1440, height: 1000 });
    await page.screenshot({ path: info.outputPath('slo-1440.png'), fullPage: true });
});
