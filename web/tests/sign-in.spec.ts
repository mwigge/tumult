import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { NOW_MS, PAGES } from './style-snapshot-pages';

// Signing in brings the user back to the page and the query they came
// from, also through the change of a one-time password. A password change
// ends every session of the user, the current one too, so the page asks
// for a sign in with the new password and calls nothing in between. A
// stand-in daemon answers as tumultd does: 401 to a call without a
// session, and the sign-in and password endpoints as the auth module.

const DR_LINK = '/dr?target=ledger&environment=prod';
const SIGN_IN_LINK = `/login?next=${encodeURIComponent(DR_LINK)}`;
const PASSWORD = 'the password of bob';
const ONE_TIME = 'a one-time password';
const NEW_PASSWORD = 'a new password of bob';

/** The answers of the pages a user lands on once signed in. */
const answers: Record<string, unknown> = Object.assign(
    {},
    ...PAGES.filter((target) => ['dr', 'overview'].includes(target.name)).map((t) => t.api),
);

interface Calls {
    /** Each call refused for want of a session: the method, the path and the query. */
    refused: string[];
    /** Each call answered with data. */
    served: string[];
}

/** A daemon with the one user bob, who signs in with `password`. */
async function daemon(page: Page, password: string, mustChange: boolean): Promise<Calls> {
    const calls: Calls = { refused: [], served: [] };
    const account = { password, mustChange };
    let session = false;
    await page.route('**/api/**', async (route) => {
        const request = route.request();
        const url = new URL(request.url());
        const call = `${request.method()} ${url.pathname}${url.search}`;
        if (url.pathname === '/api/auth/login') {
            const body = request.postDataJSON();
            if (body.username !== 'bob' || body.password !== account.password) {
                await route.fulfill({ status: 401, json: { error: 'invalid credentials' } });
                return;
            }
            session = true;
            await route.fulfill({
                json: { username: 'bob', role: 'viewer', must_change: account.mustChange },
            });
            return;
        }
        if (url.pathname === '/api/me') {
            await route.fulfill({
                json: session
                    ? {
                          auth_required: true,
                          authenticated: true,
                          username: 'bob',
                          role: 'viewer',
                          must_change: account.mustChange,
                          env_scopes: [],
                      }
                    : { auth_required: true, authenticated: false },
            });
            return;
        }
        if (!session) {
            calls.refused.push(call);
            await route.fulfill({ status: 401, json: { error: 'authentication required' } });
            return;
        }
        if (url.pathname === '/api/auth/change-password') {
            const body = request.postDataJSON();
            if (body.current_password !== account.password) {
                await route.fulfill({ status: 401, json: { error: 'invalid credentials' } });
                return;
            }
            account.password = body.new_password;
            account.mustChange = false;
            // A password change ends every session of the user.
            session = false;
            await route.fulfill({ json: { changed: true } });
            return;
        }
        const answer = answers[url.pathname];
        if (answer === undefined) {
            await route.fulfill({ status: 404, json: { error: 'no mock' } });
            return;
        }
        calls.served.push(call);
        await route.fulfill({
            json: typeof answer === 'function' ? answer(url, request.method()) : answer,
        });
    });
    return calls;
}

/** The path and the query the browser is at. */
const here = (page: Page) => {
    const url = new URL(page.url());
    return `${url.pathname}${url.search}`;
};

/** Sign in as bob with `password`. */
async function signIn(page: Page, password: string) {
    await page.getByLabel('Username').fill('bob');
    await page.getByLabel('Password', { exact: true }).fill(password);
    await page.getByRole('button', { name: 'Sign in' }).click();
}

const drHeading = (page: Page) =>
    page.getByRole('heading', { level: 1, name: 'Disaster recovery', exact: true });

test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(NOW_MS);
});

test('signing in brings you back to the page and the query you came from', async ({ page }) => {
    const calls = await daemon(page, PASSWORD, false);
    await page.goto(DR_LINK);
    await expect.poll(() => here(page)).toBe(SIGN_IN_LINK);
    expect(calls.refused.length, 'the page was refused before the sign in').toBeGreaterThan(0);

    await signIn(page, PASSWORD);

    await expect.poll(() => here(page)).toBe(DR_LINK);
    await expect(drHeading(page)).toBeVisible();
    await expect
        .poll(() => calls.served.some((call) => call.startsWith('GET /api/dr?target=ledger')))
        .toBe(true);
});

test('after the first password change you sign in with the new password and go back to the page you came from', async ({
    page,
}) => {
    const calls = await daemon(page, ONE_TIME, true);
    await page.goto(DR_LINK);
    await expect.poll(() => here(page)).toBe(SIGN_IN_LINK);
    await signIn(page, ONE_TIME);
    await page.getByLabel('New password', { exact: true }).fill(NEW_PASSWORD);
    await page.getByLabel('Confirm new password').fill(NEW_PASSWORD);
    const refusedBefore = calls.refused.length;

    await page.getByRole('button', { name: 'Set new password' }).click();

    await expect(page.getByRole('status')).toHaveText(
        'Your password is changed. Sign in with your new password.',
    );
    await expect(page.getByLabel('Username')).toHaveValue('bob');
    await expect(page.getByLabel('Password', { exact: true })).toHaveValue('');
    await page.waitForLoadState('networkidle');
    expect(here(page)).toBe(SIGN_IN_LINK);
    expect(calls.refused.slice(refusedBefore), 'no call fails after the change').toEqual([]);

    await signIn(page, NEW_PASSWORD);

    await expect.poll(() => here(page)).toBe(DR_LINK);
    await expect(drHeading(page)).toBeVisible();
});

for (const next of ['//example.com/dr', 'https://example.com/dr', '/login']) {
    test(`a sign-in link that returns to ${next} takes you to the overview`, async ({ page }) => {
        await daemon(page, PASSWORD, false);
        await page.goto(`/login?${new URLSearchParams({ next })}`);

        await signIn(page, PASSWORD);

        await expect.poll(() => here(page)).toBe('/');
        await expect(
            page.getByRole('heading', { level: 1, name: 'Overview', exact: true }),
        ).toBeVisible();
    });
}
