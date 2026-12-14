import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import type { SloSpec, StarMap } from '../src/lib/types';
import { NOW_MS } from './chart-theme-data';
import {
    latency,
    latencyDetail,
    orders,
    ordersDetail,
    ordersSpec,
    proposals,
    sloList,
} from './slo-data';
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
            '99.82 % met',
            '64 % left',
            '1.20×',
            '99.50 % 28 days',
            'active',
            'demo-app · demo availability',
        ],
        [
            'Orders are fast orders-latency',
            '— not checked',
            'no events',
            '—',
            '99.00 % 28 days',
            'draft',
            'demo-app · demo latency',
        ],
    ]);
    await expect(page.getByRole('link', { name: 'Orders answer' })).toHaveAttribute(
        'href',
        '/slos/orders-availability',
    );
    await expect(page.getByRole('link', { name: 'New SLO' })).toHaveAttribute('href', '/slos/new');
    expect(missing).toEqual([]);
});

test('on a phone the numbers of each SLO show beside its name without a scroll', async ({
    page,
}) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page, '/slos', { '/api/slos': sloList });

    for (const name of ['Attainment', 'Budget left']) {
        const box = await page.getByRole('columnheader', { name }).boundingBox();
        expect(box, name).not.toBeNull();
        expect((box?.x ?? 0) + (box?.width ?? 0), name).toBeLessThanOrEqual(390);
    }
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
    let stored = false;
    const missing = await open(page, '/slos/new', {
        '/api/slo/suggest': proposals,
        '/api/slo/check': { yaml: `id: ${SAVED_ID}\n` },
        '/api/slos': () => {
            stored = true;
            return { id: SAVED_ID, version: 1, status: 'draft', added: true };
        },
        [`/api/slos/${SAVED_ID}`]: () =>
            stored ? ordersDetail : new Refusal(404, { error: `no SLO ${SAVED_ID}` }),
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
    await expect(page.getByTestId('slo-exists')).toHaveCount(0);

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

test('the approver who saved a draft is not offered to activate it, and is told why', async ({
    page,
}) => {
    const ada = { auth_required: true, authenticated: true, username: 'ada', role: 'approver' };
    await open(page, '/slos/orders-latency', { '/api/slos/orders-latency': latencyDetail }, ada);

    await expect(page.getByText('You saved it, so another approver activates it.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Retire' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Activate' })).toHaveCount(0);
});

test('a refused decision shows the reason of the API and leaves the SLO as it was', async ({
    page,
}) => {
    const reason = 'ada saved this draft of the SLO orders-latency; another approver activates it';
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
    const alerts = page.locator('table:has(caption:text("burn-rate alert")) tbody tr');
    await expect(alerts).toHaveText([
        /page\s*1h and 5m\s*14\.40×\s*needs counts finer than a day/,
        /ticket\s*3d and 6h\s*1\.00×\s*quiet/,
    ]);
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

const operator = { auth_required: true, authenticated: true, username: 'ada', role: 'operator' };

/** The bodies of the saves of `page`, as they are sent. */
function saves(page: Page): SloSpec[] {
    const sent: SloSpec[] = [];
    page.on('request', (request) => {
        const path = new URL(request.url()).pathname;
        if (request.method() === 'POST' && path === '/api/slos') sent.push(request.postDataJSON());
    });
    return sent;
}

test('an SLO whose operations match no entry span says what an operation is', async ({ page }) => {
    const detail = {
        ...latencyDetail,
        unmatched_operations: { operations: ['GET /orders'], service_valid: 4500 },
    };
    await open(page, '/slos/orders-latency', { '/api/slos/orders-latency': detail });

    await expect(page.getByTestId('slo-unmatched')).toHaveText(
        'No entry span of demo-app in the window has the operation GET /orders, while the ' +
            'service sent 4500 entry spans. An operation is the http.route of a span, such as ' +
            '/orders, else the span name.',
    );
});

test('an operator edits an SLO from its page and saves the change as a new draft', async ({
    page,
}) => {
    const missing = await open(
        page,
        '/slos/orders-availability',
        {
            '/api/slos/orders-availability': ordersDetail,
            '/api/slo/check': { yaml: 'id: orders-availability\n' },
            '/api/slos': { id: 'orders-availability', version: 3, status: 'draft', added: true },
        },
        operator,
    );
    const saved = saves(page);

    await expect(page.getByRole('button', { name: 'Activate' })).toHaveCount(0);
    await page.getByRole('link', { name: 'Edit' }).click();

    await expect(page).toHaveURL(/\/slos\/new\?from=orders-availability$/);
    await expect(page.getByRole('heading', { level: 1, name: 'Edit SLO' })).toBeVisible();
    await expect(page.getByLabel('Id *')).toHaveValue('orders-availability');
    await expect(page.getByLabel('Service *')).toHaveValue('demo-app');
    await expect(page.getByLabel(/Page:/)).toBeChecked();
    await page.getByLabel(/Target, in %/).fill('99.9');
    await page.getByRole('button', { name: 'Check the SLO' }).click();
    await expect(page.getByTestId('slo-exists')).toHaveText(
        'The SLO orders-availability is kept: version 2, active. Saving a change adds a new ' +
            'draft version of it. An active SLO counts for DORA again once an approver ' +
            'activates that version.',
    );
    await page.getByRole('button', { name: 'Save as draft' }).click();

    await expect(page).toHaveURL(/\/slos\/orders-availability$/);
    expect(saved).toEqual([{ ...ordersSpec, objective: { target: 0.999, window_days: 28 } }]);
    expect(missing).toEqual([]);
});

test('a blank SLO with the id of a kept SLO is warned before it is saved', async ({ page }) => {
    await open(
        page,
        '/slos/new',
        {
            '/api/slo/check': { yaml: 'id: orders-latency\n' },
            '/api/slos/orders-latency': latencyDetail,
        },
        operator,
    );

    await page.getByRole('button', { name: 'A blank SLO' }).click();
    await page.getByLabel('Service *').fill('demo-app');
    await page.getByLabel('Id *').fill('orders-latency');
    await page.getByLabel('Name *').fill('Orders are fast');
    await page.getByRole('button', { name: 'Check the SLO' }).click();

    await expect(page.getByTestId('slo-exists')).toContainText(
        'The SLO orders-latency is kept: version 1, draft.',
    );
});

test('an operator brings back a retired SLO as a draft from its page', async ({ page }) => {
    let back = false;
    const retired = { ...latencyDetail, slo: { ...latency, status: 'retired', version: 2 } };
    const draft = { ...latencyDetail, slo: { ...latency, status: 'draft', version: 3 } };
    await open(
        page,
        '/slos/orders-latency',
        {
            '/api/slos/orders-latency': () => (back ? draft : retired),
            '/api/slos': () => {
                back = true;
                return { id: 'orders-latency', version: 3, status: 'draft', added: true };
            },
        },
        operator,
    );
    const saved = saves(page);

    await expect(page.getByText('A retired SLO is no longer counted.')).toBeVisible();
    await page.getByRole('button', { name: 'Bring back as draft' }).click();

    await expect(page.locator('.page-head .badge')).toHaveText('draft');
    await expect(page.getByRole('button', { name: 'Bring back as draft' })).toHaveCount(0);
    expect(saved).toEqual([latencyDetail.spec]);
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
