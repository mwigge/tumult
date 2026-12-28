import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import type { Alert, AlertSuggestions } from '../src/lib/types';
import {
    alertList,
    EVIL,
    noticed,
    OPEN,
    PUT_AWAY,
    SUGGESTION,
    suggestionList,
} from './alerts-data';
import { NOW_MS } from './chart-theme-data';
import { targetOf } from './keyboard';

// The suggested tests from alerts: on the page Resilience, and from the
// alert to its suggestion and back. The API is mocked as the daemon gives it.

const resilience = targetOf('resilience').api;

interface Served {
    role?: string;
    list?: AlertSuggestions;
    alerts?: Alert[];
    /** The answer of `POST /api/drafts`. */
    made?: unknown;
}

/** Answer the API; the bodies that the page sent, by their path. */
async function serve(page: Page, served: Served): Promise<Record<string, unknown>> {
    const sent: Record<string, unknown> = {};
    let list = served.list ?? suggestionList([SUGGESTION]);
    await page.clock.setFixedTime(NOW_MS);
    await page.route('**/api/**', async (route) => {
        const request = route.request();
        const { pathname } = new URL(request.url());
        let body: unknown = resilience[pathname] ?? {};
        if (pathname === '/api/me')
            body = {
                authenticated: true,
                username: 'olga',
                role: served.role ?? 'operator',
                auth_required: true,
            };
        if (pathname === '/api/alerts') body = alertList(served.alerts ?? [OPEN]);
        if (pathname === '/api/alerts/suggestions') body = list;
        if (request.method() === 'POST') sent[pathname] = request.postDataJSON();
        if (pathname === '/api/drafts') body = served.made ?? {};
        if (pathname.endsWith('/put-away')) {
            list = suggestionList([], { put_away: [PUT_AWAY] });
            body = PUT_AWAY.put_away;
        }
        await route.fulfill({ status: 200, json: body });
    });
    return sent;
}

test('a suggestion says what came in, what the test does and what it shows', async ({ page }) => {
    await serve(page, {});
    await page.goto('/resilience');

    const one = page.getByTestId('alert-suggestions').getByRole('listitem');
    for (const text of [
        'checkout in staging: it does not answer, or is not healthy',
        '3 alerts, the last 12m ago',
        '“CheckoutNotReady”, “CheckoutTimeout”',
        '1 open',
        'The test freezes the container for some seconds, and wakes it up again.',
        'It repeats the symptom, not the cause.',
        'back within 10 seconds',
    ])
        await expect(one).toContainText(text);
    await expect(one.getByRole('link', { name: /3 alerts/ })).toHaveAttribute(
        'href',
        '/alerts?range=30d&service=checkout&environment=staging',
    );
});

test('one click makes the draft, and a refusal of the daemon is told', async ({ page }) => {
    const made = { valid: true, id: 'draft-1', version: 1 };
    const sent = await serve(page, { made });
    await page.goto('/resilience');
    await page.getByRole('button', { name: 'Make this test' }).click();
    await expect(page).toHaveURL(/\/drafts\/draft-1\?version=1$/);
    expect(sent['/api/drafts']).toEqual({ candidate: 'cand-1' });

    await page.unrouteAll();
    await serve(page, { made: { valid: false, error: 'docker is not there' } });
    await page.goto('/resilience');
    await page.getByRole('button', { name: 'Make this test' }).click();
    await expect(page.getByRole('alert')).toContainText('docker is not there');
    await expect(page).toHaveURL(/\/resilience$/);
});

test('a person puts a suggestion away with a reason, and reads it again', async ({ page }) => {
    const sent = await serve(page, {});
    await page.goto('/resilience');
    const panel = page.getByTestId('alert-suggestions');
    await panel.getByRole('button', { name: 'Put away', exact: true }).click();
    await expect(panel).toContainText('It comes back when the alert fires again.');
    await panel.getByRole('button', { name: 'Put it away' }).click();
    expect(sent, 'it asks for a reason').toEqual({});
    await panel.getByLabel('Reason').fill('planned work');
    await panel.getByRole('button', { name: 'Put it away' }).click();

    await expect(panel).toContainText('No alert leads to a test yet.');
    expect(sent['/api/alerts/suggestions/sug-1/put-away']).toEqual({ reason: 'planned work' });
    await expect(panel.getByTestId('put-away')).toHaveCount(0);
    await panel.getByRole('button', { name: '1 put away' }).click();
    await expect(panel.getByTestId('put-away')).toContainText('olga, 1h ago: planned work');
});

test('one that came back says who put it away and why', async ({ page }) => {
    const back = { ...SUGGESTION, came_back: true, put_away: PUT_AWAY.put_away };
    await serve(page, { list: suggestionList([back]) });
    await page.goto('/resilience');
    await expect(page.getByTestId('came-back')).toHaveText(
        'olga put this away 1h ago (planned work). The alert fired again after that.',
    );
});

test('one from an incident counts it and leads to it', async ({ page }) => {
    const alerts = {
        ...SUGGESTION.alerts,
        incidents: 2,
        open_incidents: 1,
        incidents_named: [{ owner: 'tool:pagerduty-team', reference: 'PT4KHLK' }],
    };
    await serve(page, { list: suggestionList([{ ...SUGGESTION, alerts }]) });
    await page.goto('/resilience');
    const panel = page.getByTestId('alert-suggestions');
    await expect(panel).toContainText('3 alerts and 2 incidents, the last');
    await expect(panel).toContainText('2 open');
    await expect(panel.getByRole('link', { name: 'PT4KHLK' })).toHaveAttribute(
        'href',
        '/incidents/tool%3Apagerduty-team/PT4KHLK',
    );
});

test('an empty list says how to get a suggestion', async ({ page }) => {
    await serve(page, { list: suggestionList([], { without_a_test: 2 }) });
    await page.goto('/resilience');
    const panel = page.getByTestId('alert-suggestions');
    await expect(panel).toContainText('a registered experiment has as its target');
    await expect(panel).toContainText('says for each alert why there is no test');
    await expect(panel.getByRole('link', { name: 'See the alerts' })).toHaveAttribute(
        'href',
        '/alerts',
    );
});

test('an alert leads to its test in one click and to its suggestion', async ({ page }) => {
    const sent = await serve(page, { made: { valid: true, id: 'draft-1', version: 1 } });
    await page.goto('/alerts');
    const row = page.getByRole('row', { name: /CheckoutSlow/ });
    await expect(row.getByRole('link', { name: 'why' })).toHaveAttribute(
        'href',
        '/resilience#sug-1',
    );
    await row.getByRole('button', { name: 'Make this test' }).click();
    await expect(page).toHaveURL(/\/drafts\/draft-1\?version=1$/);
    expect(sent['/api/drafts']).toEqual({ candidate: 'cand-1' });
});

test('an alert with no test says why and what to do', async ({ page }) => {
    const none = {
        can_make: false as const,
        why_not: 'No tool takes memory.',
        what_to_do: 'Write one.',
    };
    const away = { ...none, put_away: { reason: 'planned work', actor: 'olga', at_ns: 1 } };
    const alerts = [
        { ...OPEN, test: none },
        { ...OPEN, id: 'alert-2', name: 'CheckoutDown', test: away },
    ];
    await serve(page, { alerts });
    await page.goto('/alerts');
    await expect(page.getByRole('button', { name: 'Make this test' })).toHaveCount(0);
    await expect(page.getByRole('row', { name: /CheckoutSlow/ })).toContainText('none, see why');
    await expect(page.getByRole('row', { name: /CheckoutDown/ })).toContainText('put away');

    await page.getByRole('button', { name: 'CheckoutSlow' }).click();
    await expect(page.getByTestId('no-test')).toHaveText('No tool takes memory.');
    await expect(page.getByTestId('alert-detail')).toContainText('Write one.');
    await page.getByRole('button', { name: 'CheckoutDown' }).click();
    await expect(page.getByTestId('no-test')).toContainText('olga: planned work');
});

test('a viewer reads the suggestions and makes nothing', async ({ page }) => {
    await serve(page, { role: 'viewer' });
    await page.goto('/resilience');
    const panel = page.getByTestId('alert-suggestions');
    await expect(panel.getByRole('listitem')).toHaveCount(1);
    await expect(panel.getByRole('button')).toHaveCount(0);
    await page.goto('/alerts');
    await expect(page.getByRole('link', { name: 'why' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Make this test' })).toHaveCount(0);
});

test('hostile names and reasons stay text', async ({ page }) => {
    const hostile = {
        ...SUGGESTION,
        service: EVIL,
        alerts: { ...SUGGESTION.alerts, names: [EVIL] },
        came_back: true,
        put_away: { reason: EVIL, actor: EVIL, at_ns: 1 },
    };
    await serve(page, { list: suggestionList([hostile]) });
    await page.goto('/resilience');
    const panel = page.getByTestId('alert-suggestions');
    await expect(panel).toContainText(EVIL);
    await expect(panel.locator('img')).toHaveCount(0);
    expect(await page.evaluate(() => 'owned' in window)).toBe(false);
});

const LONG = 'payments_ledger_reconciliation_worker_of_the_second_region_eu_north';
const WHERE_IT_LEADS: Alert[] = [
    { ...OPEN, source: 'signoz', connector: 'signoz-demo', severity: 'warning' },
    { ...OPEN, id: 'long', name: `${LONG}NotReady`, service: LONG, environment: LONG },
    noticed('exp-1', 42, { service: 'checkout-metrics' }),
    {
        ...noticed('exp-2', 42, { name: 'OrdersFail' }),
        id: 'both',
        run: { id: 'exp-2', name: LONG, detected_after_ns: 42_000_000_000 },
        test: { can_make: false, why_not: 'No tool takes memory.', what_to_do: 'Write one.' },
    },
];

for (const width of [1440, 1280, 1024, 390]) {
    test(`which test an alert leads to is on the screen at ${width} px, with no sideways scroll`, async ({
        page,
    }, info) => {
        await page.setViewportSize({ width, height: 844 });
        await serve(page, { alerts: WHERE_IT_LEADS });
        await page.goto('/alerts');
        const panel = page.locator('.panel', { has: page.locator('table.data') });
        const leads = panel
            .getByRole('button', { name: 'Make this test' })
            .or(panel.getByRole('link', { name: 'why' }))
            .or(panel.getByText('none, see why'));
        await expect(leads).toHaveCount(5);
        await panel.getByRole('button', { name: 'CheckoutSlow' }).click();
        await expect(page.getByTestId('alert-detail')).toBeVisible();
        await page.screenshot({ path: info.outputPath(`alerts-${width}.png`), fullPage: true });

        const over = await page.evaluate(
            () => document.documentElement.scrollWidth - window.innerWidth,
        );
        expect(over, 'the page is no wider than the screen').toBeLessThanOrEqual(0);
        const hidden = await panel.evaluate((el) => el.scrollWidth - el.clientWidth);
        expect(hidden, 'px of the table outside its panel').toBeLessThanOrEqual(0);
        const edge = await panel.evaluate((el) => el.getBoundingClientRect().right);
        for (const lead of await leads.all()) {
            const box = await lead.boundingBox();
            expect(box && box.x + box.width, 'inside the panel').toBeLessThanOrEqual(edge);
        }
    });
}
