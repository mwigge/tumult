import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { installChartHooks } from './charts';
import { tabTo } from './keyboard';
import { edge, node } from './starmap-demo';

// The Star Map as the blast radius of one target: the view that the page of
// a run links to. The API is mocked with the answer that the `blast_radius`
// tests of tumult-api pin; the names and the steps are those of the demo.

const STEPS: Record<string, number> = {
    'svc:demo-app': 1,
    'svc:order-archive': 1,
    'svc:api-worker': 2,
    'svc:batch-worker': 2,
    'svc:demo-agent': 2,
    'svc:demo-traffic': 2,
    'svc:checkout': 3,
    'svc:cdn-edge': 4,
};
const failed = { runs: 6, failed: 2, manual: 0, last_run_ns: 1_700_000_000e9, by_discipline: {} };
const service = (id: string) => node(id, 'service', id.slice(4), null, { env: null });
const depends = (from: string, to: string) => edge(`svc:${from}`, 'depends_on', `svc:${to}`);

const nodes = [
    ...Object.keys(STEPS).map(service),
    service('svc:demo-postgres'),
    node('sys:demo/demo-postgres', 'system', 'demo-postgres', null, { evidence: failed }),
];
const edges = [
    depends('demo-app', 'demo-postgres'),
    depends('order-archive', 'demo-postgres'),
    depends('api-worker', 'order-archive'),
    depends('batch-worker', 'order-archive'),
    depends('demo-agent', 'demo-app'),
    depends('demo-traffic', 'demo-app'),
    depends('checkout', 'api-worker'),
    depends('cdn-edge', 'checkout'),
];

const map = {
    as_of_ns: 1_700_000_000e9,
    range: '7d',
    env: 'demo',
    focus: 'svc:demo-postgres',
    focus_found: true,
    blast: {
        total: 8,
        direct: 2,
        steps: STEPS,
        same: ['sys:demo/demo-postgres'],
        parts: [],
        depth: 4,
        map_env: null,
    },
    depth: null,
    disclaimer: 'Evidence, not compliance.',
    truncated: false,
    maturity: null,
    counts: {
        nodes: 10,
        edges: 8,
        pruned: 100,
        clustered: 0,
        risks_open: 0,
        risks_suppressed: 0,
        risks_unplaced: 0,
        gaps: 0,
    },
    nodes,
    edges,
    clusters: [],
    possibly_same: { pairs: [], truncated: false },
};

const PATH = '/starmap?view=blast&focus=svc%3Ademo-postgres&env=demo';

async function mock(page: Page): Promise<string[]> {
    const asked: string[] = [];
    await installChartHooks(page);
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        if (url.pathname === '/api/me')
            await route.fulfill({
                json: { auth_required: false, authenticated: true, env_scopes: [] },
            });
        else if (url.pathname === '/api/starmap') {
            asked.push(url.search);
            await route.fulfill({
                json: url.searchParams.has('view') ? map : { ...map, blast: undefined },
            });
        } else await route.fulfill({ status: 404, json: { error: 'not found' } });
    });
    return asked;
}

interface Drawn {
    id: string;
    x: number;
    y: number;
    symbol: string;
    symbolSize: number;
}

/** What the chart draws: its nodes, its links and the zoom it is at. */
async function drawn(page: Page) {
    const read = () => {
        const w = window as Window & { __tumultCharts?: Record<string, unknown> };
        const option = w.__tumultCharts?.starmap as
            | { series: { data: Drawn[]; links: { source: string; target: string }[] }[] }
            | undefined;
        const series = option?.series[0];
        return {
            data: (series?.data ?? []).map(({ id, x, y, symbol, symbolSize }) => {
                return { id, x, y, symbol, symbolSize };
            }),
            links: (series?.links ?? []).map((l) => [l.source, l.target]),
        };
    };
    await expect.poll(async () => (await page.evaluate(read)).data.length).toBeGreaterThan(0);
    return page.evaluate(read);
}

const list = (page: Page) => page.getByRole('region', { name: 'nodes' }).getByRole('listitem');

test('the map shows the target and what depends on it, and nothing else', async ({ page }) => {
    await mock(page);
    await page.goto(PATH);

    const head = page.getByTestId('starmap-blast');
    await expect(head.getByRole('heading')).toHaveText('Blast radius of demo-postgres');
    await expect(head).toContainText('8 systems depend on demo-postgres, 2 of them directly.');
    await expect(head).toContainText('They are possibly the same: nothing joins them.');
    await expect(head).toContainText('Shown is demo, and what names no environment.');
    const { data, links } = await drawn(page);
    expect(data.map((d) => d.id).sort()).toEqual(nodes.map((n) => n.id).sort());
    expect(links).toHaveLength(8);
    expect(links.flat()).not.toContain('sys:demo/demo-postgres');
    // The target has a shape and a size of its own.
    const target = data.find((d) => d.id === 'svc:demo-postgres');
    expect(target?.symbol).toBe('diamond');
    const others = data.filter((d) => d.id !== 'svc:demo-postgres');
    expect(new Set(others.map((d) => d.symbol))).toEqual(new Set(['circle']));
    expect(Math.max(...others.map((d) => d.symbolSize))).toBeLessThan(target?.symbolSize ?? 0);
});

test('the list and the text for a screen reader follow the view', async ({ page }) => {
    await mock(page);
    await page.goto(PATH);
    await expect(list(page)).toHaveText([
        /^service\s+demo-postgres\s+the target$/,
        /^system\s+demo-postgres\s+possibly the same$/,
        /^service\s+demo-app\s+directly$/,
        /^service\s+order-archive\s+directly$/,
        /^service\s+api-worker\s+2 steps away$/,
        /^service\s+batch-worker\s+2 steps away$/,
        /^service\s+demo-agent\s+2 steps away$/,
        /^service\s+demo-traffic\s+2 steps away$/,
        /^service\s+checkout\s+3 steps away$/,
        /^service\s+cdn-edge\s+4 steps away$/,
    ]);
    await expect(
        page.getByRole('img', { name: /^Blast radius of demo-postgres\. 8 systems depend/ }),
    ).toHaveAttribute('aria-label', /directly: demo-app, order-archive\. 2 steps away: api-worker/);
});

test('a reload keeps the view and the places', async ({ page }) => {
    const asked = await mock(page);
    await page.clock.install();
    await page.goto(PATH);
    const before = await drawn(page);
    await page.clock.fastForward(31_000);
    await expect.poll(() => asked.length).toBe(2);
    expect(asked[1]).toBe(asked[0]);
    expect(asked[0]).toContain('view=blast');
    expect(asked[0]).not.toContain('depth');
    await expect(page.getByTestId('starmap-blast')).toBeVisible();
    expect((await drawn(page)).data).toEqual(before.data);
});

test('the keyboard opens everything around the target', async ({ page }) => {
    const asked = await mock(page);
    await page.goto(PATH);
    await tabTo(page, page.getByRole('button', { name: 'show everything around it' }));
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/starmap\?focus=svc%3Ademo-postgres&depth=4$/);
    await expect(page.getByText('Showing the neighbourhood of')).toBeVisible();
    await expect(page.getByTestId('starmap-blast')).toHaveCount(0);
    expect(asked.at(-1)).toBe('?range=7d&focus=svc%3Ademo-postgres&depth=4');
});

test('a click on a node opens its evidence and keeps the view', async ({ page }) => {
    await mock(page);
    await page.goto(PATH);
    await list(page).nth(1).getByRole('button').click();
    await expect(page).toHaveURL(/view=blast.*sel=sys/);
    await expect(page.getByTestId('starmap-blast')).toBeVisible();
    expect((await drawn(page)).data).toHaveLength(10);
});

for (const theme of ['light', 'dark']) {
    for (const width of [1440, 390]) {
        test(`the blast radius fits, ${theme} theme, ${width} px wide`, async ({ page }, info) => {
            await page.setViewportSize({ width, height: 1000 });
            await page.addInitScript((t) => localStorage.setItem('tumult.theme', t), theme);
            await mock(page);
            await page.goto(PATH);
            const { data } = await drawn(page);
            const at = new Map(data.map((d) => [d.id, width > 700 ? d.x : d.y]));
            for (const [from, to] of (await drawn(page)).links)
                expect(at.get(from), `${from} is behind ${to}`).toBeGreaterThan(at.get(to) ?? 0);
            const over = await page.evaluate(
                () => document.documentElement.scrollWidth - window.innerWidth,
            );
            expect(over).toBeLessThanOrEqual(0);
            await page.screenshot({
                path: info.outputPath(`map-${theme}-${width}.png`),
                fullPage: true,
            });
        });
    }
}
