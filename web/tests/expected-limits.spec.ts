import { expect, test, type Page } from '@playwright/test';

import type { ExpectedLimits } from '../src/lib/types';
import { alertList, NO_CONNECTORS, OPEN } from './alerts-data';
import { NOW_MS } from './chart-theme-data';
import { EXPECTED, NOTHING_EXPECTED } from './odd-data';

// The API is mocked. The tests of the daemon prove what it answers.

/** Open Alerts at `path`. The forecast is `answer`, fails with `null`, or never comes with
    `'slow'`. The queries the page sent for it. */
async function openAlerts(
    page: Page,
    answer: ExpectedLimits | null | 'slow',
    path = '/alerts',
): Promise<string[]> {
    const asked: string[] = [];
    await page.clock.setFixedTime(NOW_MS);
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        if (url.pathname === '/api/alerts/expected') {
            asked.push(url.search);
            if (answer === 'slow') return;
            if (answer === null) {
                await route.fulfill({ status: 500, json: { error: 'the lake cannot be read' } });
                return;
            }
        }
        const bodies: Record<string, unknown> = {
            '/api/me': { authenticated: true, username: 'vera', role: 'viewer' },
            '/api/alerts': alertList([OPEN]),
            '/api/connectors': NO_CONNECTORS,
            '/api/alerts/expected': answer,
        };
        await route.fulfill({ json: bodies[url.pathname] ?? {} });
    });
    await page.goto(path);
    await expect(page.getByRole('row', { name: /CheckoutSlow/ })).toBeVisible();
    return asked;
}

test('a service on its way to its limit has a day, a range, a model and the test to run before', async ({
    page,
}) => {
    await openAlerts(page, EXPECTED);

    const panel = page.getByTestId('expected-limits');
    await expect(panel.getByRole('heading')).toHaveText('Expected in the next 7 days');
    await expect(panel).toContainText('These are forecasts, not alerts that came.');
    const row = page.getByTestId('expected-limit').first();
    await expect(row.getByText('Expected', { exact: true })).toBeVisible();
    await expect(row.locator('strong')).toHaveText(
        'orders is expected to reach its limit of 475 ms around Wed, Dec 2',
    );
    await expect(row).toContainText('staging, from signoz-team');
    await expect(row).toContainText('480 ms expected, from 450 ms to 510 ms');
    await expect(row.getByTestId('source')).toHaveText('predicted by the built-in model');
    await expect(row.getByRole('link', { name: 'orders-fast' })).toHaveAttribute(
        'href',
        '/slos/orders-fast',
    );
    await expect(row).toContainText(
        'Test to run before that: Run a slow query in orders for 4 seconds. It must stay healthy.',
    );
    await expect(row.getByRole('link', { name: 'See the test' })).toHaveAttribute(
        'href',
        '/drafts/cand-0123456789abcdef',
    );
    await expect(page.getByTestId('expected-sure')).toContainText(
        'No warning does not mean that all is well.',
    );
    await expect(page.getByTestId('expected-past')).toContainText(
        '1 service is past its limit already.',
    );
    // A forecast is not in the list of alerts.
    await expect(page.getByRole('row', { name: /orders/ })).toHaveCount(0);
});

test('with no test the row says why and what to do', async ({ page }) => {
    await openAlerts(page, EXPECTED);

    const [, again, madeUp] = await page.getByTestId('expected-limit').all();
    // The name of a service is text, whatever it holds.
    await expect(again.locator('strong')).toContainText('till<b> is expected');
    await expect(again).toContainText('A run of Tumult did this test on 2026-11-28');
    await expect(again).not.toContainText('No test to suggest');
    await expect(again.getByRole('link', { name: 'See its experiments' })).toHaveAttribute(
        'href',
        '/experiments?target=till%3Cb%3E',
    );
    await expect(madeUp.getByText('made up', { exact: true })).toBeVisible();
    await expect(madeUp).toContainText('No test to suggest. The numbers of this service are made');
    await expect(madeUp.getByRole('link', { name: 'See the test' })).toHaveCount(0);
    await expect(madeUp.getByRole('link', { name: 'Connect Tumult to your tools' })).toBeVisible();
});

test('with nothing expected there is one quiet line and no panel', async ({ page }) => {
    await openAlerts(page, { ...NOTHING_EXPECTED, with_limit: 3, past: 1, has_hours: true });
    const quiet = page.getByTestId('expected-quiet');
    await expect(quiet).toContainText('Tumult looked at 3 services with a limit.');
    await expect(quiet).toContainText('1 service is past its limit already. See Metrics.');
    await expect(page.getByTestId('expected-limits')).toHaveCount(0);

    await page.unrouteAll();
    await openAlerts(page, NOTHING_EXPECTED);
    await expect(quiet).toContainText('no connected tool sends hourly numbers yet.');
    await expect(quiet.getByRole('link', { name: 'What is needed' })).toBeVisible();
    await expect(page.getByTestId('expected-past')).toHaveCount(0);
    await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a forecast that is slow or fails leaves the alerts alone and says so itself', async ({
    page,
}) => {
    // Each of them waits for the list of alerts first.
    await openAlerts(page, 'slow');
    await expect(page.getByTestId('expected-loading')).toHaveText('Looking at the next 7 days…');

    await page.unrouteAll();
    await openAlerts(page, null);
    await expect(page.getByRole('alert')).toContainText(
        'Tumult could not look at the next 7 days: the lake cannot be read.',
    );
});

test('the filters for service and environment count, and the others do not', async ({ page }) => {
    const asked = await openAlerts(page, EXPECTED);
    expect(asked).toEqual(['']);
    await expect(page.getByTestId('expected-limits')).toContainText(
        'The filters for service and environment count here too. State, source and time do not',
    );

    await page.getByRole('button', { name: 'open', exact: true }).click();
    await page.getByRole('button', { name: '24h', exact: true }).click();
    await expect(page).toHaveURL(/state=open&range=24h$/);
    await page.getByRole('searchbox', { name: 'Environment' }).fill('staging');
    await page.getByRole('searchbox', { name: 'Environment' }).press('Enter');
    await expect.poll(() => asked).toEqual(['', '?environment=staging']);
    await page.getByRole('searchbox', { name: 'Service' }).fill('orders');
    await page.getByRole('searchbox', { name: 'Service' }).press('Enter');
    await expect.poll(() => asked.at(-1)).toBe('?service=orders&environment=staging');
});
