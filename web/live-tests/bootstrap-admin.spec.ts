// The first admin of a daemon started with KRONIKA_BOOTSTRAP_ADMIN_PASSWORD,
// in the browser against a real daemon: the first sign in asks for a new
// password, and the Webhooks page names the events a webhook can take.
import { expect, test } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

const BOOTSTRAP_PASSWORD = 'bootstrap-password-1';
const NEW_PASSWORD = 'the-chosen-password-2';

let daemon: Daemon;

test.beforeAll(async () => {
    daemon = await startDaemon(undefined, {
        KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: BOOTSTRAP_PASSWORD,
    });
});

test.afterAll(() => {
    daemon?.stop();
});

test('the bootstrap admin sets a new password at the first sign in', async ({ page }) => {
    await page.goto(`${daemon.base}/login?next=${encodeURIComponent('/webhooks')}`);
    await page.getByLabel('Username').fill('admin');
    await page.getByLabel('Password', { exact: true }).fill(BOOTSTRAP_PASSWORD);
    await page.getByRole('button', { name: 'Sign in' }).click();

    await expect(page.getByText('Set a new password to continue.')).toBeVisible();
    await page.getByLabel('New password', { exact: true }).fill(NEW_PASSWORD);
    await page.getByLabel('Confirm new password').fill(NEW_PASSWORD);
    await page.getByRole('button', { name: 'Set new password' }).click();
    await expect(page.getByRole('status')).toHaveText(
        'Your password is changed. Sign in with your new password.',
    );

    await page.getByLabel('Username').fill('admin');
    await page.getByLabel('Password', { exact: true }).fill(NEW_PASSWORD);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(`${daemon.base}/webhooks`);

    // The Webhooks page names the events next to the field, from the daemon.
    const names = page.getByTestId('webhook-event-names');
    await expect(names).toContainText('enqueued');
    await expect(names).toContainText('passed');
    await expect(names).toContainText('rollback_failed');
});
