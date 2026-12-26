import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { show, targetOf } from './keyboard';
import { NOW_MS } from './style-snapshot-pages';

// What a person who is new to Krönika reads when something is not there, is
// off or is refused: what happened, and what to do next.

const ME = {
    auth_required: true,
    authenticated: true,
    username: 'olle',
    role: 'operator',
    must_change: false,
    env_scopes: [],
};

/** Answers of a daemon: `answers` by path, else an empty object. */
async function serve(page: Page, answers: Record<string, unknown>) {
    await page.clock.setFixedTime(NOW_MS);
    await page.route('**/api/**', (route) => {
        const path = new URL(route.request().url()).pathname;
        return route.fulfill({ json: path === '/api/me' ? ME : (answers[path] ?? {}) });
    });
}

test('a page that is not there says so, with a way on', async ({ page }) => {
    await serve(page, {});
    await page.goto('/no-such-page');

    await expect(page.getByRole('heading', { level: 1, name: 'Page not found' })).toBeVisible();
    await expect(page.getByRole('alert')).toContainText('There is no page at this address.');
    await expect(page.getByRole('link', { name: 'go to the overview' })).toHaveAttribute(
        'href',
        '/',
    );
});

test('a daemon that is off is told in plain words', async ({ page }) => {
    await page.route('**/api/**', (route) => route.abort());
    await page.goto('/runs');

    const alert = page.getByRole('alert');
    await expect(alert).toContainText('Krönika does not answer. Check that it runs');
    await expect(alert).not.toContainText('TypeError');
});

test('an answer with a status keeps the reason of the daemon', async ({ page }) => {
    const reason = 'your role is viewer, and this needs the role operator.';
    await page.route('**/api/**', (route) =>
        route.fulfill({ status: 403, json: { error: reason } }),
    );
    await page.goto('/runs');

    await expect(page.getByRole('alert')).toContainText(reason);
    await expect(page.getByRole('alert')).not.toContainText('does not answer');
});

test('the first visit to Runs and to New run leads to a first run', async ({ page }) => {
    await serve(page, {
        '/api/runs': { count: 0, runs: [] },
        '/api/registry': { definitions: [] },
    });
    await page.goto('/runs');
    await expect(page.getByText('No runs yet:')).toBeVisible();

    await page.getByRole('link', { name: 'start the first one with New run' }).click();
    await expect(page.getByText('There is no experiment to run yet.')).toBeVisible();
    await expect(page.getByRole('main').getByRole('link', { name: 'Author' })).toHaveAttribute(
        'href',
        '/author',
    );
});

test('the first visit to Schedules leads to a first experiment', async ({ page }) => {
    await serve(page, {
        '/api/schedules': { count: 0, schedules: [] },
        '/api/registry': { definitions: [] },
    });
    await page.goto('/schedules');

    await expect(page.getByText('No schedules yet.')).toBeVisible();
    await expect(page.getByText('There is no experiment to repeat yet.')).toBeVisible();
    await expect(page.getByRole('main').getByRole('link', { name: 'Author' })).toHaveAttribute(
        'href',
        '/author',
    );
});

test('an empty approval queue says what comes there, and whether to do something', async ({
    page,
}) => {
    const target = targetOf('approvals');
    const api = { ...target.api, '/api/approvals': { count: 0, queue: [] } };
    await show(page, { ...target, api });
    await expect(page.getByText('No run waits for approval.')).toBeVisible();
    await expect(page.getByRole('link', { name: 'New run' })).toHaveAttribute('href', '/runs/new');
});
