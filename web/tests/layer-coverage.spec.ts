import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { EVIL, expectShownAsText } from './charts';
import { PAGES } from './style-snapshot-pages';

// The coverage by layer on Resilience: which services were only asked how
// they feel, and what to add. The API is mocked here.

const DAY_NS = 86_400e9;
const ago = (days: number) => Date.now() * 1e6 - days * DAY_NS;

const place = (layer: string, state: string, days: number | null = null) => ({
    layer,
    state,
    checked_ns: state === 'checked' || state === 'stale' ? ago(days ?? 0) : null,
    recorded_ns: state === 'recorded' ? ago(days ?? 0) : null,
});

const outsideGap = (target: string) => ({
    rule: 'never_from_outside',
    text: `In the last 30 days, no test of ${target} in staging used it as a user does.`,
    what_to_do: 'Add a check of a page or a request.',
    guide: 'https://tumult.rs/guides/read-the-evidence.html#add-a-check-from-outside',
});

const service = (target: string, states: [string, number?][], gaps: unknown[] = []) => ({
    target,
    environment: 'staging',
    places: ['black', 'grey', 'white'].map((layer, i) => place(layer, ...states[i])),
    gaps,
});

const COVERAGE = {
    as_of_ns: ago(0),
    days: 30,
    targets: [
        service('orders', [['gap'], ['checked', 2], ['recorded', 1]], [outsideGap('orders')]),
        service('payments', [['checked', 5], ['none'], ['none']]),
        service('legacy', [['not_recorded'], ['not_said'], ['stale', 40]]),
    ],
};

/** The panel, with the answer `layers` to its request. */
async function open(page: Page, layers: unknown, status = 200) {
    const api = PAGES.find(({ name }) => name === 'resilience')?.api ?? {};
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const body = api[url.pathname];
        if (url.pathname === '/api/coverage/layers') await route.fulfill({ status, json: layers });
        else if (body === undefined) await route.fulfill({ status: 404, json: { error: 'no' } });
        else await route.fulfill({ json: typeof body === 'function' ? body(url, 'GET') : body });
    });
    await page.goto('/resilience');
    return page
        .locator('section.panel')
        .filter({ has: page.getByRole('heading', { name: 'Coverage gaps' }) });
}

test('GIVEN a service that was only asked how it feels WHEN the switch is pressed THEN the table and what to add are there', async ({
    page,
}) => {
    const panel = await open(page, COVERAGE);

    await expect(
        panel.getByRole('table', { name: 'Test coverage by target and kind of test' }),
    ).toBeVisible();
    await panel.getByRole('button', { name: 'By layer (× 1 gap)' }).click();

    const table = panel.getByRole('table', { name: 'Coverage by layer' });
    const words = async (target: string) =>
        (await table.getByRole('row', { name: target }).getByRole('cell').allInnerTexts()).map(
            (text) => text.replace(/\s+/g, ' ').trim(),
        );
    expect(await words('orders')).toEqual(['× gap', '✓ checked 2d ago', '● recorded 1d ago']);
    expect(await words('payments')).toEqual(['✓ checked 5d ago', '– none', '– none']);
    expect(await words('legacy')).toEqual(['? not recorded', '? not said', '▲ stale 40d ago']);
    await expect(table.locator('xpath=..')).toHaveCSS('border-top-style', 'solid');

    const told = panel.getByTestId('layer-gaps').getByRole('listitem');
    await expect(told).toHaveCount(1);
    await expect(told).toContainText('no test of orders in staging used it as a user does');
    await expect(told.getByRole('link', { name: 'Show me how' })).toHaveAttribute(
        'href',
        /#add-a-check-from-outside$/,
    );
    // The legend has each sign of the table, and the names of the boxes.
    await expect(panel.getByLabel('What the signs mean').getByRole('listitem')).toHaveCount(7);
    await expect(panel).toContainText('Outside (black box)');

    await panel.getByRole('button', { name: 'By kind of test' }).click();
    await expect(table).toHaveCount(0);
});

test('GIVEN no gap WHEN the page is open THEN the switch counts none', async ({ page }) => {
    const targets = COVERAGE.targets.slice(1);
    const panel = await open(page, { ...COVERAGE, targets });

    await panel.getByRole('button', { name: 'By layer', exact: true }).click();

    await expect(panel.getByRole('table', { name: 'Coverage by layer' })).toBeVisible();
    await expect(panel.getByTestId('layer-gaps')).toHaveCount(0);
});

test('GIVEN no run with a target, or a daemon that fails WHEN the switch is pressed THEN the panel says so', async ({
    page,
}) => {
    const panel = await open(page, { ...COVERAGE, targets: [] });
    await panel.getByRole('button', { name: 'By layer' }).click();
    await expect(panel).toContainText('No run of an experiment names its target yet');

    await page.unrouteAll();
    const failed = await open(page, { error: 'internal error' }, 500);
    await expect(page.getByTestId('risks')).toBeVisible();
    await failed.getByRole('button', { name: 'By layer' }).click();
    await expect(failed.getByRole('alert')).toContainText('Failed to load the coverage by layer');
});

test('GIVEN many services WHEN the table is open THEN it shows 15, and the rest with their gaps on request', async ({
    page,
}) => {
    const targets = Array.from({ length: 30 }, (_, i) =>
        service(`svc-${i}`, [['gap'], ['checked', 1], ['none']], [outsideGap(`svc-${i}`)]),
    );
    const panel = await open(page, { ...COVERAGE, targets });
    await panel.getByRole('button', { name: 'By layer (× 30 gaps)' }).click();

    const rows = panel.getByRole('table', { name: 'Coverage by layer' }).locator('tbody tr');
    const told = panel.getByTestId('layer-gaps').getByRole('listitem');
    await expect(rows).toHaveCount(15);
    await expect(told).toHaveCount(15);
    await panel.getByRole('button', { name: 'Show all 30 services' }).click();
    await expect(rows).toHaveCount(30);
    await expect(told).toHaveCount(30);
});

test('GIVEN a service with markup in its name WHEN the table is open THEN it is text', async ({
    page,
}) => {
    const targets = [service(EVIL, [['gap'], ['none'], ['none']], [outsideGap(EVIL)])];
    const panel = await open(page, { ...COVERAGE, targets });
    await panel.getByRole('button', { name: 'By layer (× 1 gap)' }).click();

    await expectShownAsText(page, panel);
});

test('GIVEN a phone of 412 px WHEN the table is open THEN the page does not go sideways and the whole table is in view', async ({
    page,
}) => {
    await page.setViewportSize({ width: 412, height: 915 });
    const panel = await open(page, COVERAGE);
    await panel.getByRole('button', { name: 'By layer (× 1 gap)' }).click();

    const table = panel.getByRole('table', { name: 'Coverage by layer' });
    await expect(table).toBeVisible();
    const wider = (at: Element) => at.scrollWidth - at.clientWidth;
    expect(await page.locator('html').evaluate(wider)).toBe(0);
    expect(await table.locator('xpath=..').evaluate(wider)).toBe(0);
});
