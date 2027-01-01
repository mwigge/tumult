import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { EVIL, expectShownAsText, installChartHooks, showTip } from './charts';
import { layerCoverage, outsideGap, service } from './layer-coverage-data';
import { busyStar, edge, node } from './starmap-demo';
import { PAGES } from './style-snapshot-pages';

// How each service was seen, on the Star Map: the letters of the lens Layers,
// the words of the list and the drawer. The API is mocked here, with the one
// answer for the map and for the table on Resilience.

const NOW_NS = Date.now() * 1e6;
const COVERAGE = layerCoverage(NOW_NS);

type Service = ReturnType<typeof service>;

/** A map with a service for each of `services`, and a host. */
function mapOf(services: Service[]) {
    const nodes = [
        node('org:', 'org', '(company)', null),
        node('host:1', 'host', 'worker-1', 'org:'),
        ...services.map(({ target }) => node(`svc:${target}`, 'service', target, 'org:')),
    ];
    const edges = services.map(({ target }) => edge(`svc:${target}`, 'runs_on', 'host:1'));
    return {
        as_of_ns: NOW_NS,
        range: '7d',
        env: null,
        focus: null,
        focus_found: null,
        depth: null,
        disclaimer: 'Evidence toward a requirement, not a statement of compliance.',
        truncated: false,
        maturity: null,
        counts: {
            nodes: nodes.length,
            edges: edges.length,
            pruned: 0,
            clustered: 0,
            risks_open: 0,
            risks_suppressed: 0,
            risks_unplaced: 0,
            gaps: 0,
        },
        nodes,
        edges,
        layers: {
            days: 30,
            nodes: Object.fromEntries(services.map((one) => [`svc:${one.target}`, one])),
        },
        clusters: [],
        possibly_same: { pairs: [], truncated: false },
    };
}

async function open(
    page: Page,
    path: string,
    services: Service[] = COVERAGE.targets,
    drawn: object = {},
) {
    await installChartHooks(page);
    const api: Record<string, unknown> = {
        ...PAGES.find(({ name }) => name === 'resilience')?.api,
        '/api/starmap': { ...mapOf(services), ...drawn },
        '/api/coverage/layers': { ...COVERAGE, targets: services },
    };
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const body = api[url.pathname];
        if (body === undefined) await route.fulfill({ status: 404, json: { error: 'no' } });
        else await route.fulfill({ json: typeof body === 'function' ? body(url, 'GET') : body });
    });
    await page.goto(path);
}

/** The captions under the nodes, as the chart writes them. */
const captions = (page: Page) =>
    page.evaluate(() => {
        interface Series {
            data: unknown[];
            label: { formatter: (p: unknown) => string };
        }
        const w = window as Window & { __tumultCharts?: Record<string, { series?: Series[] }> };
        const series = w.__tumultCharts?.starmap?.series?.[0];
        return (series?.data ?? []).map((data) => series?.label.formatter({ data }) ?? '');
    });

const flat = (texts: string[]) => texts.map((text) => text.replace(/\s+/g, ' ').trim());
const list = (page: Page) => page.getByRole('region', { name: 'nodes' });
const nodeButton = (page: Page, name: string) => list(page).getByRole('button', { name });

test('GIVEN services that were seen from other places WHEN the lens is on THEN letters, list and legend say it', async ({
    page,
}) => {
    await open(page, '/starmap');
    await expect.poll(() => captions(page)).toContain('orders');
    await expect(page.getByTestId('starmap-layer-key')).toHaveCount(0);
    await expect(nodeButton(page, 'orders')).not.toContainText('Outside');

    await page.getByRole('group', { name: 'lens' }).getByRole('button', { name: 'layers' }).click();

    await expect(page).toHaveURL(/lens=layers/);
    await expect
        .poll(async () => flat(await captions(page)))
        .toEqual([
            '(company)',
            'worker-1',
            'orders {kind|O×TI}',
            'payments {kind|O}',
            'legacy {kind|O?T?I▲}',
        ]);
    await expect(nodeButton(page, 'orders')).toContainText(
        'Outside gap · Told checked · Inside recorded',
    );
    await expect(nodeButton(page, 'legacy')).toContainText(
        'Outside not recorded · Told not said · Inside stale',
    );
    await expect(nodeButton(page, 'payments')).toContainText('Told none');
    await expect(nodeButton(page, 'worker-1')).not.toContainText('Outside');
    const key = page.getByTestId('starmap-layer-key');
    await expect(key).toContainText('in the last 30 days, whatever range the map shows');
    await expect(key).toContainText('O outside, T told, I inside. A node');
    await expect(key).toContainText(
        'O?: not said, or not recorded until the test runs again. It is no gap.',
    );
    await expect(key).toContainText('Outside (black box)');
    await expect(page.getByTestId('starmap-key')).toContainText('× a gap in how it was seen');
});

test('GIVEN one answer of the daemon WHEN the drawer and the table on Resilience show a service THEN they say the same', async ({
    page,
}) => {
    const drawn: Record<string, string[]> = {};
    for (const { target } of COVERAGE.targets) {
        await open(page, `/starmap?sel=svc%3A${target}`);
        const drawer = page.getByTestId('starmap-drawer');
        const section = drawer
            .locator('section')
            .filter({ has: page.getByRole('heading', { name: 'How we see it' }) });
        await expect(section).toContainText('In staging, in the last 30 days');
        expect(await section.locator('dt').allInnerTexts()).toEqual(['Outside', 'Told', 'Inside']);
        drawn[target] = flat(await section.locator('dd').allInnerTexts());
        await expect(section.getByTestId('layer-gaps')).toHaveCount(target === 'orders' ? 1 : 0);
    }
    expect(drawn.orders).toEqual(['× gap', '✓ checked 2d ago', '● recorded 1d ago']);

    await open(page, '/resilience');
    await page.getByRole('button', { name: 'By layer (× 1 gap)' }).click();
    const table = page.getByRole('table', { name: 'Coverage by layer' });
    for (const { target } of COVERAGE.targets) {
        const cells = table.getByRole('row', { name: target }).getByRole('cell');
        expect(flat(await cells.allInnerTexts()), target).toEqual(drawn[target]);
    }
});

test('GIVEN a host WHEN its drawer opens THEN it does not say how a service was seen', async ({
    page,
}) => {
    await open(page, '/starmap?sel=host%3A1&lens=layers');

    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByRole('heading', { name: 'worker-1' })).toBeVisible();
    await expect(drawer).not.toContainText('How we see it');
});

test('GIVEN a keyboard only WHEN the lens is chosen and a service opened THEN the drawer says how it was seen', async ({
    page,
}) => {
    await open(page, '/starmap');
    await page.getByRole('group', { name: 'lens' }).getByRole('button', { name: 'layers' }).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('starmap-layer-key')).toBeVisible();

    await list(page).getByRole('searchbox').focus();
    await page.keyboard.type('orders');
    await page.keyboard.press('Tab');
    await expect(nodeButton(page, 'orders')).toBeFocused();
    await page.keyboard.press('Enter');

    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByRole('heading', { name: 'orders', exact: true })).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(drawer.getByRole('button', { name: 'Close' })).toBeFocused();
    await expect(drawer.getByRole('link', { name: 'Show me how' })).toHaveAttribute(
        'href',
        /guides\/add-an-outside-check\.html$/,
    );
});

test('GIVEN a phone of 412 px WHEN the lens is on and a drawer is open THEN the page does not go sideways', async ({
    page,
}) => {
    await page.setViewportSize({ width: 412, height: 915 });
    await open(page, '/starmap?lens=layers&sel=svc%3Aorders');

    await expect(page.getByTestId('starmap-layer-key')).toBeVisible();
    await expect(page.getByRole('heading', { name: 'How we see it' })).toBeVisible();
    const wider = (at: Element) => at.scrollWidth - at.clientWidth;
    expect(await page.locator('html').evaluate(wider)).toBe(0);
    expect(await page.getByTestId('starmap-drawer').evaluate(wider)).toBe(0);
});

/** The names written on the map, in pixels, as the font of the chart measures them. */
const writtenNames = (page: Page) =>
    page.evaluate(() => {
        interface Item {
            x: number;
            y: number;
            symbolSize: number;
            label: { show: boolean };
        }
        interface Series {
            data: Item[];
            left: number;
            top: number;
            label: { fontSize: number; formatter: (p: unknown) => string };
        }
        interface Option {
            series?: Series[];
            textStyle?: { fontFamily?: string };
        }
        const option = (window as Window & { __tumultCharts?: Record<string, Option> })
            .__tumultCharts?.starmap;
        const series = option?.series?.[0];
        const chart = document.querySelector('[data-chart=starmap]');
        const pen = document.createElement('canvas').getContext('2d');
        if (!series || !chart || !pen) return null;
        const span = (v: number[]) => Math.max(...v) - Math.min(...v);
        const [w, h] = [span(series.data.map((d) => d.x)), span(series.data.map((d) => d.y))];
        const scale = Math.min(
            (chart.clientWidth - 2 * series.left) / w,
            (chart.clientHeight - 2 * series.top) / h,
        );
        const names = series.data
            .filter((d) => d.label.show)
            .map((data) => {
                const [name] = series.label.formatter({ data }).split('\n');
                pen.font = `${series.label.fontSize}px ${option?.textStyle?.fontFamily}`;
                const y = data.y * scale + data.symbolSize / 2;
                return { name, x: data.x * scale, y, w: pen.measureText(name).width };
            });
        const over = names.flatMap((a, i) =>
            names
                .slice(0, i)
                .filter((b) => Math.abs(a.x - b.x) < (a.w + b.w) / 2 && Math.abs(a.y - b.y) < 11)
                .map((b) => `${a.name} over ${b.name}`),
        );
        return { count: names.length, over, across: w * scale, down: h * scale };
    });

for (const [width, height, count] of [
    [412, 600, 35],
    [1440, 500, 85],
]) {
    test(`GIVEN the map of the demo WHEN the page is ${width} px wide THEN no name lies over another, and the map takes the height`, async ({
        page,
    }) => {
        await page.setViewportSize({ width, height: 915 });
        const { nodes, edges } = busyStar(NOW_NS);
        await open(page, '/starmap', [], { nodes, edges });

        for (const lens of ['evidence', 'layers']) {
            await page
                .getByRole('group', { name: 'lens' })
                .getByRole('button', { name: lens })
                .click();
            await expect.poll(async () => (await writtenNames(page))?.count).toBeGreaterThan(count);
            const map = await writtenNames(page);
            expect(map?.over, lens).toEqual([]);
            expect(map?.down, lens).toBeGreaterThan(height);
        }
    });
}

test('GIVEN a service with markup in its name WHEN the lens is on THEN its tooltip has the words, as text', async ({
    page,
}) => {
    const evil = service(EVIL, [['gap'], ['none'], ['none']], [outsideGap(EVIL)]);
    await open(page, '/starmap?lens=layers', [evil]);

    const tip = await showTip(page, 'starmap', { seriesIndex: 0, dataIndex: 2, dataType: 'node' });

    await expect(tip).toContainText('Outside gap · Told none · Inside none');
    await expectShownAsText(page, tip);
});
