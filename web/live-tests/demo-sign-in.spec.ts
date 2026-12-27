// The sign-in of the demo in the browser, against a real daemon: the page
// says the name and the password, and they open the door with no change.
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
