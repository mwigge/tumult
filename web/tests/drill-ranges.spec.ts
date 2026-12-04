import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { NOW_MS, PAGES, serve, STATES } from './style-snapshot-pages';
import type { SnapshotPage } from './style-snapshot-pages';

// The Traces and Logs pages offer the last 15 minutes, hour and 6 hours
// first. The range is in the URL and the API is asked for it. A trace
// opened from either page keeps the range, and so do its way back and the
// filters of its span drawer.

const DRILL = ['15m', '1h', '6h', '24h', '7d', '14d'];

const named = (list: SnapshotPage[], name: string) =>
    list.find((target) => target.name === name) as SnapshotPage;

/** The query of each call of the page, by path. */
type Asked = Record<string, URLSearchParams[]>;

/** `target` with every answer noting the query it was asked with in `asked`. */
function noting(target: SnapshotPage, asked: Asked): SnapshotPage {
    const api = Object.fromEntries(
        Object.entries(target.api).map(([path, answer]) => [
            path,
            (url: URL, method: string) => {
                (asked[path] ??= []).push(url.searchParams);
                return typeof answer === 'function' ? answer(url, method) : answer;
            },
        ]),
    );
    return { ...target, api };
}

/** The `range` of the last call of `path`, once there is one. */
const lastRange = (asked: Asked, path: string) => () => asked[path]?.at(-1)?.get('range');

const rangeSwitch = (page: Page) => page.getByRole('group', { name: 'time range' });

/** One trace in the list, the trace of the span drawer state. */
const oneTrace = {
    count: 1,
    traces: [
        {
            trace_id: 't-1',
            started_ns: NOW_MS * 1e6 - 600e9,
            duration_ns: 5_300_000_000,
            span_count: 4,
            error_count: 0,
            root_name: 'resilience.experiment',
            service_name: 'tumult',
            experiment_id: null,
            experiment_name: null,
            status: 'completed',
        },
    ],
};

test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(NOW_MS);
});

test('the Traces page offers 15m, 1h and 6h first, and a choice goes to the URL and to the API', async ({
    page,
}) => {
    const asked: Asked = {};
    await serve(page, noting(named(PAGES, 'traces'), asked));
    await page.goto('/traces');
    await expect(rangeSwitch(page).getByRole('button')).toHaveText(DRILL);

    await rangeSwitch(page).getByRole('button', { name: '15m', exact: true }).click();

    await expect(page).toHaveURL(/\/traces\?range=15m$/);
    await expect.poll(lastRange(asked, '/api/traces')).toBe('15m');
    await expect.poll(lastRange(asked, '/api/traces/durations')).toBe('15m');
});

test('the Logs page offers 15m, 1h and 6h first, and asks for the volume in the bucket of the range', async ({
    page,
}) => {
    const asked: Asked = {};
    await serve(page, noting(named(PAGES, 'logs'), asked));
    await page.goto('/logs');
    await expect(rangeSwitch(page).getByRole('button')).toHaveText(DRILL);

    await rangeSwitch(page).getByRole('button', { name: '1h', exact: true }).click();

    await expect(page).toHaveURL(/\/logs\?range=1h$/);
    await expect.poll(lastRange(asked, '/api/logs')).toBe('1h');
    await expect.poll(lastRange(asked, '/api/logs/volume')).toBe('1h');
    expect(asked['/api/logs/volume']?.at(-1)?.has('interval')).toBe(false);
});

test('a range in the URL is the chosen range and the range the API is asked for', async ({
    page,
}) => {
    const asked: Asked = {};
    await serve(page, noting(named(PAGES, 'logs'), asked));
    await page.goto('/logs?range=6h');

    const six = rangeSwitch(page).getByRole('button', { name: '6h', exact: true });
    await expect(six).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(lastRange(asked, '/api/logs/volume')).toBe('6h');
});

test('a trace opened from the list keeps the range, on its way back and in the filters of its spans', async ({
    page,
}) => {
    const drawer = named(STATES, 'trace-drawer');
    await serve(page, {
        ...drawer,
        api: { ...named(PAGES, 'traces').api, ...drawer.api, '/api/traces': oneTrace },
    });
    await page.goto('/traces?range=1h');

    const row = page.locator('a.row-link').first();
    await expect(row).toHaveAttribute('href', '/traces/t-1?range=1h');
    await row.click();
    await expect(page).toHaveURL(/\/traces\/t-1\?range=1h$/);
    await expect(page.locator('a.back')).toHaveAttribute('href', '/traces?range=1h');

    await page.locator('button.row').first().click();
    await page.locator('tr.attr-row').first().hover();
    await page.getByTitle('filter traces for db.system=postgresql').click();
    await expect(page).toHaveURL(/\/traces\?attr=db\.system%3Dpostgresql&range=1h$/);
});

test('a trace opened from a log keeps the range of the Logs page', async ({ page }) => {
    await serve(page, named(STATES, 'logs-filtered'));
    await page.goto('/logs?range=6h');

    await page.locator('tr.clickable').first().click();

    await expect(page.getByRole('link', { name: 'trace t-1' })).toHaveAttribute(
        'href',
        '/traces/t-1?range=6h',
    );
});
