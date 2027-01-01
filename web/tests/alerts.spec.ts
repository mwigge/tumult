import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import type { Alert, AlertList, ConnectorList } from '../src/lib/types';
import {
    alertList,
    EVIL,
    noticed,
    NO_ALERTS,
    NO_CONNECTORS,
    NOT_READ,
    OPEN,
    SIGNOZ,
} from './alerts-data';
import { NOW_MS } from './chart-theme-data';
import { NOTHING_EXPECTED } from './odd-data';

// The route of the alerts is mocked as the API gives it. The API tests of
// the daemon prove the filters, the scopes and what a Viewer reads.

const RUN = 'exp-1';

/** Answer the API with `list`; the queries the page sent to the alerts. */
async function serve(
    page: Page,
    list: AlertList,
    connectors: ConnectorList = NO_CONNECTORS,
): Promise<string[]> {
    const asked: string[] = [];
    await page.clock.setFixedTime(NOW_MS);
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        let body: unknown = {};
        if (url.pathname === '/api/me')
            body = { authenticated: true, username: 'olga', role: 'operator', auth_required: true };
        if (url.pathname === '/api/alerts') {
            asked.push(url.search);
            body = list;
        }
        if (url.pathname === '/api/connectors') body = connectors;
        if (url.pathname === '/api/alerts/expected') body = NOTHING_EXPECTED;
        if (url.pathname === `/api/experiments/${RUN}`)
            body = {
                experiment: { id: RUN, name: 'pg-failover', started_ns: 1, status: 'completed' },
                spans: [],
                logs: [],
                metrics: [],
                evidence: null,
            };
        await route.fulfill({ status: 200, json: body });
    });
    return asked;
}

test('the page is in the menu after Incidents and lists the open and the past alerts', async ({
    page,
}) => {
    await serve(page, alertList([OPEN, noticed(RUN, 42)]));
    await page.goto('/');
    await expect(page.getByRole('link', { name: 'Alerts' })).toBeVisible();
    const names = await page
        .locator('nav.nav a')
        .evaluateAll((links) => links.map((a) => (a.lastChild?.textContent ?? '').trim()));
    expect(names.indexOf('Alerts')).toBe(names.indexOf('Incidents') + 1);
    await page.getByRole('link', { name: 'Alerts' }).click();
    await expect(page.locator('.page-head h1')).toHaveText('Alerts');

    const open = page.getByRole('row', { name: /CheckoutSlow/ });
    for (const text of ['open', 'critical', 'checkout', 'staging', 'still open', 'Alertmanager'])
        await expect(open).toContainText(text);
    const past = page.getByRole('row', { name: /PaymentsDown/ });
    for (const text of ['past', '5m 0s', 'Grafana', 'fired 42.0s after the fault'])
        await expect(past).toContainText(text);
    await expect(past.getByRole('link', { name: 'pg-failover' })).toHaveAttribute(
        'href',
        `/experiments/${RUN}`,
    );
    await expect(page.getByTestId('alert-receiver')).toContainText('up');
    await expect(page.getByTestId('alert-receiver')).toContainText('The last alert came 2m ago.');
});

test('each filter goes into the address and into the request', async ({ page }) => {
    const asked = await serve(page, alertList([OPEN]));
    await page.goto('/alerts');
    await expect.poll(() => asked.at(-1)).toBe('?range=7d');

    await page.getByRole('button', { name: 'open', exact: true }).click();
    await page.getByRole('button', { name: 'Grafana', exact: true }).click();
    await page.getByRole('button', { name: '24h', exact: true }).click();
    await page.getByRole('searchbox', { name: 'Service' }).fill('checkout');
    await page.getByRole('searchbox', { name: 'Service' }).press('Enter');
    await expect
        .poll(() => new URLSearchParams(asked.at(-1)).toString())
        .toBe('state=open&source=grafana&range=24h&service=checkout');
    await expect(page).toHaveURL(/state=open&source=grafana&range=24h&service=checkout$/);

    await page.getByRole('button', { name: 'Alertmanager', exact: true }).click();
    await expect.poll(() => asked.at(-1)).toContain('source=alertmanager');
    await page
        .getByRole('group', { name: 'source of the alerts' })
        .getByRole('button', { name: 'all' })
        .click();
    await expect(page).toHaveURL(/state=open&range=24h&service=checkout$/);
});

test('an empty page says how to connect Alertmanager, with the lines to copy', async ({ page }) => {
    await serve(page, NO_ALERTS);
    await page.goto('/alerts');

    await expect(page.getByTestId('alert-receiver')).toContainText('No token for alerts yet');
    const lines = page.getByTestId('alertmanager-config');
    await expect(lines).toContainText(`url: ${new URL(page.url()).origin}/api/alerts/alertmanager`);
    await expect(lines).toContainText('credentials_file: /etc/alertmanager/tumult-token');

    // With filters, the page says that they are the reason.
    await page.goto('/alerts?state=open');
    await expect(page.getByTestId('connect-alerts')).toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Clear the filters' })).toBeVisible();
});

test('hostile text of an alert stays text and a bad address is no link', async ({ page }) => {
    const hostile: Alert = {
        ...OPEN,
        name: EVIL,
        service: EVIL,
        severity: EVIL,
        summary: EVIL,
        test: null,
        sent: {
            labels: { [EVIL]: EVIL },
            description: EVIL,
            runbook_url: 'javascript:window.owned = true',
            source_url: OPEN.sent?.source_url ?? null,
        },
    };
    await serve(page, alertList([hostile]));
    await page.goto('/alerts');
    await page.getByRole('button', { name: EVIL }).click();

    const detail = page.getByTestId('alert-detail');
    await expect(detail).toContainText(EVIL);
    await expect(detail.getByRole('link')).toHaveCount(1);
    await expect(page.locator('main img, .panel img')).toHaveCount(0);
    expect(await page.evaluate(() => 'owned' in window)).toBe(false);
});

test('a Viewer reads no labels and is told who does', async ({ page }) => {
    await serve(page, alertList([{ ...OPEN, sent: null }], { view: 'outline' }));
    await page.goto('/alerts');
    await expect(page.getByTestId('alerts-outline-note')).toContainText(
        'An Operator also reads the labels',
    );
    await page.getByRole('button', { name: 'CheckoutSlow' }).click();
    await expect(page.getByTestId('alert-detail')).toContainText('3 in all');
    await expect(page.getByTestId('alert-detail')).not.toContainText('Description');
});

test('the page of a run says which alerts saw its fault and how fast', async ({ page }) => {
    const asked = await serve(
        page,
        alertList([
            noticed(RUN, 75),
            noticed(RUN, 42, { name: 'OrdersFail' }),
            noticed(RUN, 90, {
                name: 'MadeUp',
                source: 'dynatrace',
                connector: 'dynatrace-stand-in',
            }),
        ]),
    );
    await page.goto(`/experiments/${RUN}`);
    await expect(page.getByTestId('time-to-detect')).toContainText('Time to detect: 42.0s');
    // The link is the service and the time. It is no proof of the cause.
    await expect(page.getByTestId('time-to-detect')).toContainText(
        'This alert is on the same service and came after the fault. Check that it is about it.',
    );
    await expect(page.getByRole('row', { name: /PaymentsDown/ })).toContainText('1m 15s');
    await expect(
        page.getByRole('cell', { name: 'Dynatrace dynatrace-stand-in', exact: true }),
    ).toBeVisible();
    expect(asked).toEqual([`?run=${RUN}`]);
});

test('the page claims no cause for an alert', async ({ page }) => {
    await serve(page, alertList([noticed(RUN, 42)]));
    await page.goto('/alerts');
    await expect(page.getByRole('columnheader', { name: 'During the run' })).toBeVisible();
    await expect(page.locator('body')).not.toContainText('caused');
});

test('a run that no alert saw says so, and a Tumult without alerts says nothing', async ({
    page,
}) => {
    await serve(page, alertList([]));
    await page.goto(`/experiments/${RUN}`);
    await expect(page.getByTestId('run-alerts')).toContainText('No alert on the service');

    await page.unrouteAll();
    await serve(page, NO_ALERTS);
    await page.goto(`/experiments/${RUN}`);
    await expect(page.getByTestId('no-evidence')).toBeVisible();
    await expect(page.getByTestId('run-alerts')).toHaveCount(0);
});

test('an admin makes a token for the alerts of one environment', async ({ page }) => {
    let sent: unknown = null;
    const token = {
        id: 't-1',
        user_id: 'u-1',
        username: 'root',
        name: 'alertmanager',
        created_at_ns: 1,
        last_used_at_ns: null,
        revoked: false,
        expires_at_ns: null,
        kind: 'alerts',
        environment: 'staging',
    };
    await page.route('**/api/**', async (route) => {
        const { pathname } = new URL(route.request().url());
        let body: unknown = {};
        if (pathname === '/api/me')
            body = { authenticated: true, username: 'root', role: 'admin', auth_required: true };
        if (pathname === '/api/users') body = { users: [] };
        if (pathname === '/api/tokens') body = { tokens: [token] };
        if (route.request().method() === 'POST') {
            sent = route.request().postDataJSON();
            body = { ...token, token: 'kro_shown_once' };
        }
        await route.fulfill({ status: 200, json: body });
    });
    await page.goto('/users');
    await expect(page.getByRole('row', { name: /alertmanager/ })).toContainText(
        'alerts of staging',
    );

    const mint = page.getByRole('button', { name: 'Mint token' });
    await page.getByLabel('Name', { exact: true }).fill('alertmanager');
    await page.getByLabel('What the token is for').selectOption('alerts');
    await expect(mint).toBeDisabled();
    await page.getByLabel('Environment of the alerts').fill('staging');
    await mint.click();
    await expect(page.getByText('kro_shown_once')).toBeVisible();
    expect(sent).toEqual({ name: 'alertmanager', kind: 'alerts', environment: 'staging' });
});

test('each connector has a line with its state, and what fails says why', async ({ page }) => {
    const found: Alert = {
        ...OPEN,
        source: 'signoz',
        notices: 0,
        connector: 'signoz-demo',
        confirmed_ns: OPEN.last_seen_ns,
    };
    await serve(page, alertList([found]), SIGNOZ);
    await page.goto('/alerts');

    const line = page.getByTestId('connector');
    await expect(line).toHaveCount(1);
    for (const text of ['signoz-demo', 'degraded', 'services, calls', 'last good read 2m ago'])
        await expect(line).toContainText(text);
    await expect(line).toContainText('calls: the server could not be reached');
    await expect(line).toContainText('It last worked 1h ago.');
    await expect(line.locator('img')).toHaveCount(0);
    const row = page.getByRole('row', { name: /CheckoutSlow/ });
    // Two connectors can read the same kind of tool, and one can be a stand-in.
    await expect(row.getByRole('cell', { name: 'SigNoz signoz-demo' })).toBeVisible();
    await row.getByRole('button', { name: 'CheckoutSlow' }).click();
    await expect(page.getByTestId('alert-detail')).toContainText('by the connector signoz-demo');
    await expect(page.locator('.page-head')).toContainText(
        'What your tools sent or Tumult read from them',
    );
});

test('an alert whose connector is gone is not called open, and nobody says that it ended', async ({
    page,
}) => {
    await serve(page, alertList([NOT_READ, OPEN]));
    await page.goto('/alerts');

    const row = page.getByRole('row', { name: /CartSlow/ });
    await expect(row).toContainText('unknown');
    await expect(row).toContainText('open when last read, 3h ago');
    for (const claim of ['still open', 'past', 'lasted'])
        await expect(row).not.toContainText(claim);
    await expect(row.getByRole('link', { name: 'See the test' })).toHaveCount(0);
    await row.getByRole('button', { name: 'CartSlow' }).click();
    const said = page.getByTestId('not-read');
    await expect(said).toContainText('It was open when Tumult last read it, ');
    await expect(said).toContainText(
        'The connector dynatrace-stand-in does not read the alerts of staging any more, so Tumult cannot tell if it ended.',
    );
    await expect(page.getByTestId('alert-detail')).toContainText(
        'Look for it in Dynatrace. To let Tumult read it again, put the connector back into the connectors file with alerts in its list read, and start tumultd again.',
    );
    await expect(page.getByTestId('no-test')).toHaveCount(0);

    await page.getByRole('button', { name: 'CheckoutSlow' }).click();
    await expect(page.getByTestId('not-read')).toHaveCount(0);
});

test('with a tool that brings alerts, an empty page asks nobody to connect one', async ({
    page,
}) => {
    const [signoz] = SIGNOZ.connectors;
    const alerts = { ...signoz.feeds[0], feed: 'alerts', facts: 0 };
    const reads = { ...SIGNOZ, connectors: [{ ...signoz, feeds: [alerts] }] };
    await serve(page, NO_ALERTS, reads);
    await page.goto('/alerts');
    await expect(page.getByTestId('connector')).toContainText('alerts; last good read');
    await expect(page.getByTestId('connect-alerts')).toHaveCount(0);
    await expect(page.getByText('No alert started in this time')).toBeVisible();
});

test('a connectors file that was not taken is told on the page', async ({ page }) => {
    await serve(page, NO_ALERTS, { ...NO_CONNECTORS, file: 'not_taken' });
    await page.goto('/alerts');
    await expect(page.getByTestId('connectors-not-taken')).toContainText('The log of tumultd');
    await expect(page.getByTestId('connector')).toHaveCount(0);
});
