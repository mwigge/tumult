import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { installChartHooks } from './charts';

// What the two charts of the home page count, what each colour is, and
// what its cards and lists say.

const NOW_MS = Date.UTC(2026, 10, 15, 23);
const NOW_NS = NOW_MS * 1_000_000;
const HOUR_NS = 3_600_000_000_000;
const DAY_S = 86_400;

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const overview = {
    range: '24h',
    from_ns: NOW_NS - 24 * HOUR_NS,
    to_ns: NOW_NS,
    kpis: [],
    experiments_per_day: [{ ts: NOW_MS / 1000, v: 3, pass: 1, fail: 1, no_evidence: 1 }],
    targets: [],
    faults: [],
};

type Bodies = Record<string, unknown>;

async function mockApi(page: Page, answers: Bodies) {
    await installChartHooks(page);
    await page.route('**/api/**', async (route) => {
        const body = answers[new URL(route.request().url()).pathname];
        if (body === undefined) await route.fulfill({ status: 404, json: { error: 'not found' } });
        else await route.fulfill({ json: body });
    });
}

/** The colour of each swatch of the legend of chart `id`, in order. */
const swatches = (page: Page, id: string) =>
    page
        .locator(`[data-legend="${id}"] .swatch`)
        .evaluateAll((all) =>
            all.map((el) => (el as HTMLElement).style.getPropertyValue('--swatch')),
        );

interface Option {
    yAxis?: { name?: string }[];
    visualMap?: { max: number; inRange: { color: string[] } }[];
    series?: {
        name?: string;
        stack?: string;
        data?: unknown[];
        itemStyle?: { color?: string };
    }[];
}

/** The option of chart `id` as the page drew it, or null before it is drawn. */
const optionOf = (page: Page, id: string) =>
    page.evaluate((chart) => {
        const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
            .__tumultCharts;
        const option = charts?.[chart] as Option | undefined;
        if (!option) return null;
        // Only the parts asserted: an option also holds functions.
        return {
            yAxis: option.yAxis?.map((axis) => ({ name: axis.name })),
            visualMap: option.visualMap?.map((map) => ({ max: map.max, inRange: map.inRange })),
            series: option.series?.map((series) => ({
                name: series.name,
                stack: series.stack,
                data: series.data,
                itemStyle: series.itemStyle && { color: series.itemStyle.color },
            })),
        } as Option;
    }, id);

test('overview: the per-day chart stacks the runs of each day by outcome in the colours of its legend', async ({
    page,
}) => {
    await mockApi(page, {
        '/api/me': me,
        '/api/overview': {
            ...overview,
            experiments_per_day: [
                { ts: NOW_MS / 1000 - DAY_S, v: 2, pass: 1, fail: 1, no_evidence: 0 },
                { ts: NOW_MS / 1000, v: 6, pass: 3, fail: 2, no_evidence: 1 },
            ],
            faults: [
                { fault_type: 'injection', fault_subtype: 'tumult-network', count: 2 },
                { fault_type: 'injection', fault_subtype: 'tumult-process', count: 1 },
            ],
        },
    });
    await page.goto('/');

    await expect(page.getByRole('heading', { level: 2, name: 'Runs per day' })).toBeVisible();
    await expect(page.locator('[data-chart="per-day"]')).toHaveAttribute(
        'aria-label',
        'Count of runs per day. Each bar is split by outcome in the colours of the legend.',
    );
    await expect.poll(async () => (await optionOf(page, 'per-day'))?.yAxis?.[0]?.name).toBe('runs');
    await expect(page.locator('[data-legend="per-day"] .item')).toHaveText([
        'runs by outcome:',
        'completed',
        'deviated, failed, halted',
        'aborted, interrupted, not ended',
    ]);
    // One part of each bar for each colour of the legend, one bar a day.
    const parts = (await optionOf(page, 'per-day'))?.series ?? [];
    expect(parts.map(({ stack, data }) => ({ stack, data }))).toEqual([
        { stack: 'runs', data: [1, 3] },
        { stack: 'runs', data: [1, 2] },
        { stack: 'runs', data: [0, 1] },
    ]);
    expect(parts.map((part) => part.itemStyle?.color)).toEqual(await swatches(page, 'per-day'));

    await expect(page.getByRole('heading', { level: 2, name: 'Fault injections' })).toBeVisible();
    await expect(page.locator('[data-chart="faults"]')).toHaveAttribute(
        'aria-label',
        'Fault injection steps per kind and plugin',
    );
    await expect
        .poll(async () =>
            (await optionOf(page, 'faults'))?.series?.[0]?.data?.map(
                (d) => (d as { name: string }).name,
            ),
        )
        .toEqual(['injection / tumult-network', 'injection / tumult-process']);
});

test('overview: the calendar of a week names the two ends of its colour scale', async ({
    page,
}) => {
    await mockApi(page, {
        '/api/me': me,
        '/api/overview': {
            ...overview,
            range: '7d',
            from_ns: NOW_NS - 7 * 24 * HOUR_NS,
            experiments_per_day: [
                { ts: NOW_MS / 1000 - 2 * DAY_S, v: 1, pass: 1, fail: 0, no_evidence: 0 },
                { ts: NOW_MS / 1000 - DAY_S, v: 4, pass: 2, fail: 1, no_evidence: 1 },
                { ts: NOW_MS / 1000, v: 2, pass: 0, fail: 2, no_evidence: 0 },
            ],
        },
    });
    await page.goto('/?range=7d');

    await expect(page.locator('[data-chart="per-day"]')).toHaveAttribute(
        'aria-label',
        'Count of runs per day as a calendar.',
    );
    await expect(page.locator('[data-legend="per-day"] .item')).toHaveText([
        'runs per day:',
        '0',
        '4',
    ]);
    const map = (await optionOf(page, 'per-day'))?.visualMap?.[0];
    expect({ max: map?.max, ends: [map?.inRange.color[0], map?.inRange.color.at(-1)] }).toEqual({
        max: 4,
        ends: await swatches(page, 'per-day'),
    });
    await expect(
        page.getByText('No fault injection step was recorded in this window.'),
    ).toBeVisible();
});

test('overview: a change in seconds keeps a tenth and its unit, and says if it is better', async ({
    page,
}) => {
    const recovery = {
        name: 'mttr_s',
        label: 'Mean time to recover',
        unit: 'seconds',
        value: 0.2,
        delta: 0.183,
        spark: [],
    };
    const deviated = { ...recovery, name: 'deviation_rate', unit: 'ratio', delta: -0.05 };
    const kpis = [
        recovery,
        deviated,
        { ...recovery, name: 'experiments', unit: 'count', delta: 6 },
    ];
    await mockApi(page, { '/api/me': me, '/api/overview': { ...overview, kpis } });
    await page.goto('/');

    await expect(page.locator('.kpi .value').first()).toHaveText('0.2s');
    // More is not always better: a word says which, beside the arrow.
    await expect(page.locator('.kpi .delta')).toHaveText([
        '▲ +0.2s worse',
        '▼ -5.0pp better',
        '▲ +6',
    ]);
});

test('overview: an empty list of targets says which runs fill it', async ({ page }) => {
    await mockApi(page, { '/api/me': me, '/api/overview': overview });
    await page.goto('/');

    await expect(page.getByRole('heading', { level: 2, name: 'Target systems' })).toBeVisible();
    await expect(
        page.getByText(
            'No run in this window names a target system. A run shows here when its experiment names its target.',
        ),
    ).toBeVisible();
    await expect(page.getByText("don't tag target systems")).toHaveCount(0);
});

test('the legend of the fault injections is under the ring and says each share', async ({
    page,
}) => {
    const plugins = [
        'rehearsal',
        'ssh',
        'containers',
        'net',
        'timewarp',
        'agentic',
        'db',
        'stress',
    ];
    const faults = plugins.map((name, i) => ({
        fault_type: 'injection',
        fault_subtype: `tumult-${name}`,
        count: i + 1,
    }));
    await mockApi(page, { '/api/me': me, '/api/overview': { ...overview, faults } });
    await page.goto('/');

    const legend = page.locator('[data-legend="faults"]');
    await expect(legend.locator('.item').first()).toHaveText('injection / tumult-stress: 8 (22 %)');
    await expect(legend.locator('.item')).toHaveCount(8);
    expect(new Set(await swatches(page, 'faults')).size).toBe(8);
    const ring = await page.locator('[data-chart="faults"]').boundingBox();
    const words = await legend.boundingBox();
    expect(words?.y ?? 0).toBeGreaterThanOrEqual((ring?.y ?? 0) + (ring?.height ?? 0));
});
