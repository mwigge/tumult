import { expect, test } from '@playwright/test';

import { NOW_MS, PAGES, serve } from './style-snapshot-pages';
import type { SnapshotPage } from './style-snapshot-pages';

// A server in the form of a demo has `demo_sign_in` in the answer to
// GET /api/me: true while admin has the known password, and false once a
// person chose another one. No other server has it.

const LINE = 'This is the demo. Sign in as admin with the password admin.';

const pageOf = (name: string, me: Record<string, unknown>): SnapshotPage => {
    const target = PAGES.find((found) => found.name === name) as SnapshotPage;
    return { ...target, api: { ...target.api, '/api/me': me } };
};

const NOBODY = { auth_required: true, authenticated: false };
const ADMIN = {
    auth_required: true,
    authenticated: true,
    username: 'admin',
    role: 'admin',
    env_scopes: [],
};

test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(NOW_MS);
});

test('the sign-in page of a new demo says the name and the password in one line', async ({
    page,
}) => {
    await serve(page, pageOf('login', { ...NOBODY, demo_sign_in: true }));
    await page.goto('/login');
    await expect(page.getByText(LINE)).toBeVisible();
});

for (const [server, me] of [
    ['a demo with another password', { ...NOBODY, demo_sign_in: false }],
    ['a server that is no demo', NOBODY],
] as const)
    test(`the sign-in page of ${server} says no password`, async ({ page }) => {
        await serve(page, pageOf('login', me));
        await page.goto('/login');
        await expect(page.getByLabel('Username')).toBeVisible();
        await page.waitForLoadState('networkidle');
        await expect(page.getByText('This is the demo')).toHaveCount(0);
        await expect(page.locator('body')).not.toContainText('password admin');
    });

test('an admin of a demo sets a short password that the person keeps', async ({ page }) => {
    await serve(page, pageOf('users', { ...ADMIN, demo_sign_in: false }));
    await page.goto('/users');
    await page.locator('tr.clickable').first().click();
    const row = page.locator('tr.detail-row');

    await expect(row).toContainText('The user keeps this password.');
    await expect(row.getByRole('button', { name: 'Reset' })).toBeDisabled();
    await row.getByLabel('New password').fill('admin');
    await expect(row.getByRole('button', { name: 'Reset' })).toBeEnabled();

    await page.getByRole('textbox', { name: 'Username' }).fill('carol');
    await page.getByLabel('Password (optional)').fill('admin');
    await expect(page.getByRole('button', { name: 'Create user' })).toBeEnabled();
    await expect(page.locator('main')).not.toContainText('one-time');
    await expect(page.locator('main')).not.toContainText('12');
});

test('an admin of any other server sets a one-time password of 12 characters', async ({ page }) => {
    await serve(page, pageOf('users', ADMIN));
    await page.goto('/users');
    await page.locator('tr.clickable').first().click();
    const row = page.locator('tr.detail-row');

    await expect(row).toContainText('The user must change it at next login.');
    await row.getByLabel('New one-time password').fill('eleven-char');
    await expect(row.getByRole('button', { name: 'Reset' })).toBeDisabled();
    await row.getByLabel('New one-time password').fill('twelve-chars');
    await expect(row.getByRole('button', { name: 'Reset' })).toBeEnabled();

    await page.getByRole('textbox', { name: 'Username' }).fill('carol');
    await page.getByLabel('Password (optional)').fill('eleven-char');
    await expect(page.getByRole('button', { name: 'Create user' })).toBeDisabled();
    await expect(page.locator('main')).toContainText('12+ characters if set');
});
