import { expect, test } from '@playwright/test';

import type { ExperimentRow, ManualExperiment, StarNode } from '../src/lib/types';
import { HOUR_NS, NOW_NS } from './chart-theme-data';
import { records } from './manual-data';
import { NOW_MS, PAGES, Refusal, serve } from './style-snapshot-pages';
import type { SnapshotPage } from './style-snapshot-pages';

// Small slips of the pages, found in the review of 3.0.9: a manual record
// leads to its page, a refused call reads as its reason, a filter stays in
// the URL, a date of another year shows its year, and the side bar, the
// GameDay count and the Star Map list say what is true.

test.use({ locale: 'en-US', timezoneId: 'UTC' });

const pageOf = (name: string) => PAGES.find((target) => target.name === name) as SnapshotPage;

/** The page `name` at `path`, with `api` over its own answers. */
const at = (name: string, path: string, api: SnapshotPage['api'] = {}): SnapshotPage => {
    const target = pageOf(name);
    return { ...target, path, api: { ...target.api, ...api } };
};

/** The paths and queries the page asked of the API. */
function calls(page: import('@playwright/test').Page): string[] {
    const asked: string[] = [];
    page.on('request', (request) => {
        const url = new URL(request.url());
        if (url.pathname.startsWith('/api/')) asked.push(`${url.pathname}${url.search}`);
    });
    return asked;
}

test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(NOW_MS);
});

test.describe('a manual record on the Experiments page', () => {
    const manualRow = (review: string): ExperimentRow => ({
        id: 'rec-9',
        name: 'restore drill',
        started_ns: NOW_NS - 3 * HOUR_NS,
        duration_ns: null,
        trace_id: null,
        target_system: 'ledger',
        target_technology: null,
        target_environment: 'prod',
        status: 'passed',
        deviations: null,
        duration_ms: null,
        journal_only: false,
        faults: null,
        origin: 'manual',
        review_status: review,
    });

    test('says it waits for review while it is submitted, and opens on the Manual page', async ({
        page,
    }) => {
        await serve(
            page,
            at('experiments', '/experiments', {
                '/api/experiments': { count: 1, experiments: [manualRow('submitted')] },
                '/api/manual/plans': { plans: [] },
                '/api/manual/experiments': { records: [] },
                '/api/manual/experiments/rec-9': new Refusal(404, { error: 'not found' }),
            }),
        );
        await page.goto('/experiments');

        const row = page.locator('table.data tbody tr').filter({ hasText: 'restore drill' });
        await expect(row).toContainText('waiting for review');
        const link = row.getByRole('link', { name: 'restore drill' });
        await expect(link).toHaveAttribute('href', '/manual?tab=records&record=rec-9');
        await row.locator('td').first().click();
        await expect(page).toHaveURL(/\/manual\?tab=records&record=rec-9$/);
    });

    test('is a plain manual record once it is verified', async ({ page }) => {
        await serve(
            page,
            at('experiments', '/experiments', {
                '/api/experiments': { count: 1, experiments: [manualRow('verified')] },
            }),
        );
        await page.goto('/experiments');

        const row = page.locator('table.data tbody tr').filter({ hasText: 'restore drill' });
        await expect(row).toContainText('manual');
        await expect(row).not.toContainText('waiting for review');
    });
});

test.describe('a page of something that is not there', () => {
    for (const [name, path, reason, back] of [
        ['experiment', '/experiments/nope', 'experiment not found', 'experiments'],
        ['trace', '/traces/nope', 'trace not found', 'traces'],
    ] as const) {
        test(`${path} says ${reason} without the name of the error class, and has a way back`, async ({
            page,
        }) => {
            const api = {
                [`/api/${path.split('/')[1]}/nope`]: new Refusal(404, { error: reason }),
            };
            await serve(page, at(name, path, api));
            await page.goto(path);

            const alert = page.getByRole('alert');
            await expect(alert).toHaveText(reason);
            await expect(alert).not.toContainText('ApiError');
            await expect(page.getByRole('link', { name: `← ${back}` })).toBeVisible();
        });
    }

    test('a run that is a journal only counts no spans above its note', async ({ page }) => {
        const exp = {
            ...(pageOf('experiments').api['/api/experiments'] as { experiments: ExperimentRow[] })
                .experiments[1],
        };
        await serve(
            page,
            at('experiment', '/experiments/cli-1', {
                '/api/experiments/cli-1': {
                    experiment: exp,
                    spans: [
                        {
                            ts_ns: NOW_NS - HOUR_NS,
                            trace_id: 't-9',
                            span_id: 's-1',
                            parent_span_id: null,
                            span_name: 'resilience.experiment',
                            span_kind: 'Internal',
                            duration_ns: 1_000_000,
                            status_code: 'Unset',
                            status_message: '',
                            service_name: 'tumult',
                            fault_type: null,
                            fault_subtype: null,
                            span_attrs: {},
                            events: null,
                        },
                    ],
                    logs: [],
                    metrics: [],
                },
            }),
        );
        await page.goto('/experiments/cli-1');

        await expect(page.getByTestId('no-trace')).toBeVisible();
        await expect(page.getByRole('heading', { name: /^Trace waterfall/ })).toHaveText(
            'Trace waterfall',
        );
    });
});

test('a manual record of another year shows its year', async ({ page }) => {
    const lastYear: ManualExperiment = {
        ...records[2],
        id: 'rec-old',
        experiment_name: 'old drill',
        executed_at_ns: Date.UTC(2025, 11, 19, 17, 17, 40) * 1_000_000,
    };
    await serve(
        page,
        at('manual', '/manual?tab=records', {
            '/api/manual/experiments': { records: [records[2], lastYear] },
        }),
    );
    await page.goto('/manual?tab=records');

    const rows = page.locator('tr[data-record]');
    await expect(rows.filter({ hasText: 'old drill' })).toContainText('Dec 19, 2025');
    await expect(rows.filter({ hasText: 'exercise rec-3' })).not.toContainText('2026');
});

test.describe('the DORA heatmap', () => {
    const orgRows = [{ entity_id: 'org:platform', label: 'platform', tier: null }];

    /** The DORA page whose answer has org units as rows when asked `by=org`. */
    const dora = () => {
        const target = pageOf('dora');
        const byEntity = target.api['/api/dora'] as (url: URL) => Record<string, unknown>;
        return at('dora', '/scores?view=dora', {
            '/api/dora': (url: URL) =>
                url.searchParams.get('by') === 'org'
                    ? { ...byEntity(url), by: 'org', rows: orgRows }
                    : byEntity(url),
        });
    };

    test('shows org units on request, and keeps the choice in the URL', async ({ page }) => {
        const asked = calls(page);
        await serve(page, dora());
        await page.goto('/scores?view=dora');
        await expect(page.getByRole('heading', { name: 'Articles × functions' })).toBeVisible();

        const rows = page.getByRole('group', { name: 'heatmap rows' });
        await rows.getByRole('button', { name: 'Org units' }).click();

        await expect(page).toHaveURL(/[?&]by=org(&|$)/);
        await expect(page.getByRole('heading', { name: 'Articles × org units' })).toBeVisible();
        expect(asked).toContain('/api/dora?by=org');
    });

    test('opens on org units from a shared link', async ({ page }) => {
        await serve(page, dora());
        await page.goto('/scores?view=dora&by=org');

        await expect(page.getByRole('heading', { name: 'Articles × org units' })).toBeVisible();
        const rows = page.getByRole('group', { name: 'heatmap rows' });
        await expect(rows.getByRole('button', { name: 'Org units' })).toHaveAttribute(
            'aria-pressed',
            'true',
        );
    });
});

test.describe('filters in the URL', () => {
    test('the state filter of Runs is in the URL and holds on a reload', async ({ page }) => {
        await serve(page, pageOf('runs'));
        await page.goto('/runs');
        await page
            .getByRole('group', { name: 'run state' })
            .getByRole('button', { name: 'failed' })
            .click();

        await expect(page).toHaveURL(/[?&]state=failed(&|$)/);
        await page.reload();
        const rows = page.locator('table.data tbody tr');
        await expect(rows).toHaveCount(1);
        await expect(rows).toContainText('the target did not answer');
    });

    test('the kind filter of Events is in the URL and asks for that kind', async ({ page }) => {
        const asked = calls(page);
        await serve(page, pageOf('events'));
        await page.goto('/events?kind=failed');

        const kinds = page.getByRole('group', { name: 'event kind' });
        await expect(kinds.getByRole('button', { name: 'failed' })).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        await expect.poll(() => asked.some((c) => c.includes('event=failed'))).toBe(true);

        await kinds.getByRole('button', { name: 'stops' }).click();
        await expect(page).toHaveURL(/[?&]kind=stop_requested(&|$)/);
    });

    test('the status filter of the manual records is in the URL', async ({ page }) => {
        const asked = calls(page);
        await serve(page, at('manual', '/manual?tab=records'));
        await page.goto('/manual?tab=records&status=verified');

        await expect(page.getByRole('combobox', { name: 'Status' })).toHaveValue('verified');
        await expect.poll(() => asked.some((c) => c.includes('status=verified'))).toBe(true);

        await page.getByRole('combobox', { name: 'Status' }).selectOption('rejected');
        await expect(page).toHaveURL(/[?&]status=rejected(&|$)/);
        await expect(page).toHaveURL(/[?&]tab=records(&|$)/);
    });
});

test('Author with no action chosen takes a file, and links the catalog', async ({ page }) => {
    await serve(page, at('author-new', '/author/new'));
    await page.goto('/author/new');

    await expect(page.getByLabel('Open a file')).toBeVisible();
    await expect(page.getByLabel('Experiment TOON')).toBeEmpty();
    await expect(page.getByRole('link', { name: 'Pick a fault' })).toHaveAttribute(
        'href',
        '/author',
    );
    await expect(page.getByRole('alert')).toHaveCount(0);
});

test('the fault catalog says where each probe looks from', async ({ page }) => {
    await serve(page, pageOf('author'));
    await page.goto('/author');

    await expect(page.getByTestId('layer-legend')).toContainText('Told (grey box)');
    await expect(page.getByTestId('layer-legend')).toContainText(
        'tumult-http is not in this list: it is Told when it asks /health, and Outside when it asks a page.',
    );
    await expect(page.getByRole('link', { name: 'Where did the test look from?' })).toHaveAttribute(
        'href',
        'https://tumult.rs/concepts/where-the-test-looked-from.html',
    );
    await expect(page.getByRole('row', { name: /^ping/ })).toContainText('Outside');
    await expect(page.getByRole('row', { name: /^add-latency/ })).toContainText('–');
});

test('a GameDay campaign counts every step of the plan', async ({ page }) => {
    await serve(page, pageOf('gameday'));
    await page.goto('/gamedays/gd-1');

    await expect(page.locator('.campaign')).toContainText('1/2 steps passed');
});

test('at 1440 x 900 every link of the side bar shows above its foot', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const runs = pageOf('runs');
    await serve(page, {
        ...runs,
        api: {
            ...runs.api,
            '/api/me': {
                auth_required: true,
                authenticated: true,
                username: 'admin',
                role: 'admin',
                env_scopes: [],
            },
        },
    });
    await page.goto('/runs');

    const nav = page.getByRole('navigation', { name: 'Main' });
    await expect(page.locator('.user-chip')).toBeVisible();
    await expect(nav.getByRole('link', { name: /Schedules/ })).toBeVisible();
    const [last, box] = await Promise.all([
        nav.getByRole('link', { name: /Schedules/ }).boundingBox(),
        nav.boundingBox(),
    ]);
    expect(last!.y + last!.height).toBeLessThanOrEqual(box!.y + box!.height);
    expect(await nav.evaluate((el) => el.scrollHeight <= el.clientHeight)).toBe(true);
});

test('the Star Map list tells two systems of one name apart by environment', async ({ page }) => {
    const target = pageOf('starmap');
    const demo = target.api['/api/starmap'] as (url: URL) => { nodes: StarNode[] };
    const cdn = (url: URL) => {
        const body = demo(url);
        const twin = body.nodes.find((n) => n.id === 'sys:demo/cdn') as StarNode;
        const production = { ...twin, id: 'sys:production/cdn', env: 'production' };
        return { ...body, nodes: [...body.nodes, production] };
    };
    await serve(page, { ...target, api: { '/api/starmap': cdn } });
    await page.goto('/starmap');

    await expect(page.locator('button[data-node="sys:production/cdn"]')).toContainText(
        'production',
    );
    await expect(page.locator('button[data-node="sys:demo/cdn"]')).toContainText('demo');
    await expect(page.locator('button[data-node="sys:demo/checkout"]')).not.toContainText('demo');
});
