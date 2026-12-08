import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import type { SloSpec, StarMap } from '../src/lib/types';
import { NOW_MS } from './chart-theme-data';
import { latency, latencyDetail, orders, ordersDetail, proposals, sloList } from './slo-data';
import { PAGES, Refusal, serve } from './style-snapshot-pages';
import type { SnapshotPage } from './style-snapshot-pages';

// The SLO pages on a mocked API: the list, the guided flow from a proposal
// to a saved draft, and the decisions of an approver on the page of an
// SLO. The answers stand in for the daemon; the API tests check the rules
// on a real lake.

const SAVED_ID = 'demo-app-demo-get-orders-availability';

/** Open `path` with the answers `api`, as the user `me`. */
async function open(page: Page, path: string, api: SnapshotPage['api'], me?: unknown) {
    const target: SnapshotPage = {
        name: 'slos-e2e',
        path,
        heading: null,
        api: me ? { ...api, '/api/me': me } : api,
    };
    const missing = await serve(page, target);
    await page.clock.setFixedTime(NOW_MS);
    await page.goto(path);
    return missing;
}

/** The text of each cell of each row of the first table of the page. */
async function rows(page: Page): Promise<string[][]> {
    return page
        .locator('table.data')
        .first()
        .locator('tbody tr')
        .evaluateAll((trs) =>
            trs.map((tr) =>
                [...tr.querySelectorAll('th, td')].map((cell) =>
                    (cell.textContent ?? '').replace(/\s+/g, ' ').trim(),
                ),
            ),
        );
}

test('the SLOs page lists each SLO with how it stands, beside the evidence pages', async ({
    page,
}) => {
    const missing = await open(page, '/slos', { '/api/slos': sloList });

    await expect(page.getByRole('heading', { level: 1, name: 'SLOs' })).toBeVisible();
    await expect(
        page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'SLOs' }),
    ).toHaveClass(/active/);
    expect(await rows(page)).toEqual([
        [
            'Orders answer orders-availability',
            'demo-app · demo availability',
            'active',
            '99.50 % 28 days',
            '99.82 % met',
            '64 % left',
            '1.20×',
        ],
        [
            'Orders are fast orders-latency',
            'demo-app · demo latency',
            'draft',
            '99.00 % 28 days',
            '— not checked',
            'no events',
            '—',
        ],
    ]);
    await expect(page.getByRole('link', { name: 'Orders answer' })).toHaveAttribute(
        'href',
        '/slos/orders-availability',
    );
    await expect(page.getByRole('link', { name: 'New SLO' })).toHaveAttribute('href', '/slos/new');
    expect(missing).toEqual([]);
});

test('a lake with no SLO says so and links to the guided flow', async ({ page }) => {
    await open(page, '/slos', { '/api/slos': { slos: [] } });

    await expect(page.getByText('No SLO yet.')).toBeVisible();
    await expect(page.getByRole('link', { name: 'Define the first SLO' })).toHaveAttribute(
        'href',
        '/slos/new',
    );
});

test('a team starts from a proposal, checks the file and saves a draft', async ({ page }) => {
    const checked: SloSpec[] = [];
    const saved: SloSpec[] = [];
    const missing = await open(page, '/slos/new', {
        '/api/slo/suggest': proposals,
        '/api/slo/check': { yaml: `id: ${SAVED_ID}\n` },
        '/api/slos': { id: SAVED_ID, version: 1, status: 'draft', added: true },
        [`/api/slos/${SAVED_ID}`]: ordersDetail,
    });
    page.on('request', (request) => {
        const path = new URL(request.url()).pathname;
        if (request.method() !== 'POST') return;
        if (path === '/api/slo/check') checked.push(request.postDataJSON());
        if (path === '/api/slos') saved.push(request.postDataJSON());
    });

    await page.getByRole('button', { name: 'Propose SLIs' }).click();
    await page.getByRole('button', { name: `Use ${SAVED_ID}` }).click();

    await expect(page.getByLabel('Service *')).toHaveValue('demo-app');
    await expect(page.getByLabel(/Target, in %/)).toHaveValue('99.5');
    await expect(page.getByTestId('slo-budget')).toContainText(
        'Error budget: 3 h 22 min of 28 days',
    );
    const save = page.getByRole('button', { name: 'Save as draft' });
    await expect(save).toBeDisabled();

    await page.getByRole('button', { name: 'Check the SLO' }).click();
    await expect(page.getByTestId('slo-file')).toContainText(`id: ${SAVED_ID}`);
    await expect(save).toBeEnabled();

    // A field changed after the check needs a check again.
    await page.getByLabel(/Page:/).check();
    await expect(save).toBeDisabled();
    await expect(page.getByText('The fields changed since the check')).toBeVisible();
    await page.getByRole('button', { name: 'Check the SLO' }).click();
    await expect(save).toBeEnabled();
    await save.click();

    await expect(page).toHaveURL(new RegExp(`/slos/${SAVED_ID}$`));
    const want = {
        ...proposals.slis[0].slo,
        alerting: [{ name: 'page', long: '1h', short: '5m', burn_rate: 14.4 }],
    };
    expect(checked.at(-1)).toEqual(want);
    expect(saved).toEqual([want]);
    expect(missing).toEqual([]);
});

test('a rule the SLO breaks shows the reason of the API, and the draft is not saved', async ({
    page,
}) => {
    const reason = 'invalid SLO: objective.target must be above 0 and below 1, got 1.5';
    await open(page, '/slos/new', {
        '/api/slo/check': new Refusal(400, { error: reason }),
    });

    await page.getByRole('button', { name: 'A blank SLO' }).click();
    await page.getByLabel('Service *').fill('demo-app');
    await page.getByLabel(/Target, in %/).fill('150');
    await page.getByRole('button', { name: 'Check the SLO' }).click();

    await expect(page.getByRole('alert')).toHaveText(`The SLO breaks a rule: ${reason}`);
    await expect(page.getByRole('button', { name: 'Save as draft' })).toBeDisabled();
});

test('an approver activates a draft on its page and the page shows it active', async ({ page }) => {
    let active = false;
    const activated = { ...latencyDetail, slo: { ...latency, status: 'active', version: 2 } };
    await open(page, '/slos/orders-latency', {
        '/api/slos/orders-latency': () => (active ? activated : latencyDetail),
        '/api/slos/orders-latency/activate': () => {
            active = true;
            return { id: 'orders-latency', version: 2, status: 'active', added: true };
        },
    });

    await expect(page.getByRole('heading', { level: 1, name: 'Orders are fast' })).toBeVisible();
    await expect(page.getByText('A draft counts its days but not for DORA.')).toBeVisible();
    await expect(page.getByText('No day counted yet.')).toBeVisible();
    await page.getByRole('button', { name: 'Activate' }).click();

    await expect(page.locator('.page-head .badge')).toHaveText('active');
    await expect(page.getByRole('button', { name: 'Activate' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Retire' })).toBeVisible();
});

test('a refused decision shows the reason of the API and leaves the SLO as it was', async ({
    page,
}) => {
    const reason = 'approver ada is the requester; self-approval is forbidden';
    await open(page, '/slos/orders-latency', {
        '/api/slos/orders-latency': latencyDetail,
        '/api/slos/orders-latency/activate': new Refusal(403, { error: reason }),
    });

    await page.getByRole('button', { name: 'Activate' }).click();

    await expect(page.getByRole('alert')).toHaveText(`The SLO was not changed: ${reason}`);
    await expect(page.locator('.page-head .badge')).toHaveText('draft');
});

test('the page of an SLO shows its numbers, its days, its alerts and its versions', async ({
    page,
}) => {
    const viewer = { auth_required: true, authenticated: true, username: 'vic', role: 'viewer' };
    await open(
        page,
        '/slos/orders-availability',
        { '/api/slos/orders-availability': ordersDetail },
        viewer,
    );

    const tiles = page.locator('.panel.meta');
    await expect(tiles).toHaveText([
        /Attainment\s*99\.82 %\s*the target is met/,
        /Error budget\s*64 % left\s*3 h 22 min in the window/,
        /Burn rate\s*0\.36×\s*last day 1\.20×/,
        /Objective\s*99\.50 %\s*availability over 28 days/,
    ]);
    expect(await rows(page)).toEqual([
        ['2026-11-11', '3560', '3570', '99.72 %'],
        ['2026-11-12', '3571', '3571', '100.00 %'],
        ['2026-11-13', '3540', '3561', '99.41 %'],
    ]);
    await expect(page.getByText('needs counts finer than a day')).toHaveCount(2);
    await expect(page.getByText('id: orders-availability')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Activate' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Retire' })).toHaveCount(0);
});

test('an SLO that is not there shows the error with the way back', async ({ page }) => {
    await open(page, '/slos/nope', {
        '/api/slos/nope': new Refusal(404, { error: 'no SLO nope' }),
    });

    await expect(page.getByRole('alert')).toHaveText('Failed to load the SLO nope: no SLO nope');
    await expect(page.getByRole('link', { name: '← SLOs' })).toHaveAttribute('href', '/slos');
});

test('an SLO on the Star Map opens its page from the drawer', async ({ page }) => {
    const starmap = PAGES.find((target) => target.name === 'starmap') as SnapshotPage;
    const base = starmap.api['/api/starmap'] as StarMap | ((url: URL) => StarMap);
    const withSlo = (url: URL): StarMap => {
        const map = typeof base === 'function' ? base(url) : base;
        const system = map.nodes.find((n) => n.id === 'sys:demo/checkout');
        if (!system) throw new Error('the demo map has no checkout system');
        const service = {
            ...system,
            id: 'svc:demo-app',
            kind: 'service' as const,
            label: 'demo-app',
            parent: system.id,
            slo_count: 1,
        };
        const slo = {
            ...system,
            id: `slo:${orders.id}`,
            kind: 'slo' as const,
            label: orders.name,
            parent: null,
            declared: true,
        };
        const edge = {
            id: `${slo.id}|measures|${service.id}`,
            from: slo.id,
            to: service.id,
            rel: 'measures' as const,
            source: 'declared' as const,
        };
        return { ...map, nodes: [...map.nodes, service, slo], edges: [...map.edges, edge] };
    };
    await serve(page, { ...starmap, api: { ...starmap.api, '/api/starmap': withSlo } });
    await page.clock.setFixedTime(NOW_MS);

    await page.goto(`/starmap?sel=${encodeURIComponent(`slo:${orders.id}`)}`);

    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer).toContainText(orders.name);
    await expect(drawer.getByRole('link', { name: 'SLO page' })).toHaveAttribute(
        'href',
        `/slos/${orders.id}`,
    );

    await page.goto(`/starmap?sel=${encodeURIComponent('svc:demo-app')}`);
    await expect(drawer.getByRole('link', { name: 'SLOs (1)' })).toHaveAttribute('href', '/slos');
});
