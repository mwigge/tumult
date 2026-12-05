import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { DAY_MS, drTargets, drTests } from './dr-data';
import { records } from './manual-data';

// The Reports page makes each compliance report of the API, R1 to R5, and
// posts the body the API takes for it. It offers R3 and R5 the runs and
// records of the lists of the API, which hold only what the API reports
// on. The API is mocked.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const NOW = Date.UTC(2026, 10, 25, 12);

const meta = {
    doc_id: 'doc-1',
    type: 'dr-test',
    title: 'DR test report',
    created_ns: NOW * 1e6,
    data_as_of_ns: NOW * 1e6,
    bytes: 2048,
    sha256: 'ab'.repeat(32),
    params: { period: null, experiment_id: null, framework: null },
};

/** Two runs of the list, newest first. */
const runs = [
    { id: 'run-new', name: 'ledger failover', started_ns: (NOW - DAY_MS) * 1e6 },
    { id: 'run-old', name: 'cache loss', started_ns: (NOW - 40 * DAY_MS) * 1e6 },
];

interface MockedApi {
    /** The bodies posted to make a report. */
    posted: unknown[];
    /** The query of each `GET` of a path, such as `origin=automated`. */
    queries: Map<string, string[]>;
}

/** Mocks `/api`; `metrics` is the answer of `GET /api/metrics`, or its status. */
async function mockApi(page: Page, metrics: object | number = { metrics: [] }): Promise<MockedApi> {
    const mocked: MockedApi = { posted: [], queries: new Map() };
    await page.clock.setFixedTime(NOW);
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const path = url.pathname;
        mocked.queries.set(path, [...(mocked.queries.get(path) ?? []), url.search.slice(1)]);
        let body: unknown = {};
        if (path === '/api/me') body = me;
        else if (path === '/api/reports/v2/generate') {
            mocked.posted.push(route.request().postDataJSON());
            body = meta;
        } else if (path === '/api/reports/v2' || path === '/api/reports') body = { reports: [] };
        else if (path === '/api/experiments') body = { experiments: runs };
        else if (path === '/api/metrics' && typeof metrics === 'number') {
            await route.fulfill({ status: metrics, json: { error: 'internal error' } });
            return;
        } else if (path === '/api/metrics') body = metrics;
        else if (path === '/api/dr') body = { targets: drTargets(NOW), tests: drTests(NOW) };
        else if (path === '/api/manual/experiments') body = { records };
        await route.fulfill({ json: body });
    });
    return mocked;
}

/** Choose the template of `label`, which the page must offer. */
async function pickTemplate(page: Page, label: string) {
    const template = page.getByLabel('template');
    await expect(template.locator('option'), 'the templates of the page').toContainText([label]);
    await template.selectOption({ label });
}

const generate = (page: Page) =>
    page.getByRole('button', { name: 'Generate', exact: true }).first().click();

test('the R1 and R2 forms offer every period of a day or more up to 30 days', async ({ page }) => {
    const { posted } = await mockApi(page);
    await page.goto('/reports');
    for (const label of ['R1 · Executive digest', 'R2 · Evidence pack']) {
        await pickTemplate(page, label);
        const period = page.getByLabel('period', { exact: true });
        await expect(period.locator('option')).toHaveText([
            'last 24h',
            'last 7d',
            'last 14d',
            'last 30d',
        ]);
        await period.selectOption({ label: 'last 30d' });
        await generate(page);
    }

    await expect.poll(() => posted).toHaveLength(2);
    expect(posted).toEqual([
        { type: 'executive-digest', period: '30d' },
        { type: 'evidence-pack', period: '30d', framework: 'dora' },
    ]);
});

test('the R3 form offers the runs of the list over no range and no manual record', async ({
    page,
}) => {
    const { posted, queries } = await mockApi(page);
    await page.goto('/reports');
    await pickTemplate(page, 'R3 · Game-day report');
    const experiment = page.getByLabel('experiment', { exact: true });
    await expect(experiment.locator('option')).toHaveText([
        /^ledger failover · /,
        /^cache loss · /,
    ]);
    await experiment.selectOption('run-old');
    await generate(page);

    await expect.poll(() => posted).toHaveLength(1);
    expect(posted[0]).toEqual({ type: 'game-day', period: '7d', experiment_id: 'run-old' });
    expect(queries.get('/api/experiments')).toEqual(['origin=automated']);
});

test('the R4 form posts a target of the DR register, its environment and the period', async ({
    page,
}) => {
    const { posted } = await mockApi(page);
    await page.goto('/reports');
    await pickTemplate(page, 'R4 · DR test report');
    const target = page.getByLabel('target', { exact: true });
    await expect(target.locator('option')).toHaveText([
        'archive · prod',
        'billing · prod',
        'catalog · prod',
        'ledger · prod',
        'orders · prod',
        'payments-db · prod',
        'search · staging',
    ]);
    await target.selectOption({ label: 'search · staging' });
    await page.getByLabel('period').selectOption({ label: '90 days' });
    await generate(page);

    await expect.poll(() => posted).toHaveLength(1);
    expect(posted[0]).toEqual({
        type: 'dr-test',
        target: 'search',
        environment: 'staging',
        from: (NOW - 90 * DAY_MS) * 1e6,
        to: NOW * 1e6,
    });
});

test('the R5 form offers the manual DR tests of all time and posts one', async ({ page }) => {
    const { posted, queries } = await mockApi(page);
    await page.goto('/reports');
    await pickTemplate(page, 'R5 · DR exercise report');
    const record = page.getByLabel('record', { exact: true });
    // The DR view holds the submitted or verified records of a DR type
    // alone; the runs of kind dr are no record.
    await expect(record.locator('option')).toHaveText([
        /^ledger failover drill · drill · \d{4}-\d{2}-\d{2}$/,
        /^ledger failover by hand · failover · \d{4}-\d{2}-\d{2}$/,
        /^catalog restore · restore · \d{4}-\d{2}-\d{2}$/,
    ]);
    await record.selectOption('01CATALOGRESTORE');
    await generate(page);

    await expect.poll(() => posted).toHaveLength(1);
    expect(posted[0]).toEqual({ type: 'dr-exercise', record_id: '01CATALOGRESTORE' });
    expect(queries.get('/api/dr')).toEqual(['from=0&limit=1000']);
    expect(queries.has('/api/manual/experiments'), 'the page reads no manual list').toBe(false);
});

test('the quick digests say why there is no metric and what to do', async ({ page }) => {
    const notice =
        'No quick digests: the metrics folder of tumultd is missing. Set ' +
        'KRONIKA_METRICS_DIR to the folder of your metric definitions, or start ' +
        'tumultd in the folder that holds metrics/.';
    await mockApi(page, { metrics: [], notice });
    await page.goto('/reports');

    await expect(page.getByText(notice)).toBeVisible();
    await expect(page.getByLabel('metric', { exact: true })).toBeDisabled();
});

test('the quick digests say when the metrics do not load', async ({ page }) => {
    await mockApi(page, 500);
    await page.goto('/reports');

    await expect(page.getByRole('alert')).toContainText('Failed to load the metrics');
});
