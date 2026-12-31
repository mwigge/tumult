import { expect, test } from '@playwright/test';

import { installChartHooks } from './charts';

// The Metrics chart shows the selected range up to now, and counts the runs
// that began close together as one line.

const NOW_MS = Date.now();
const NOW_NS = NOW_MS * 1_000_000;
const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const runs = ['first', 'second', 'third'].map((name, i) => ({
    id: `run-${i}`,
    name,
    start_ns: NOW_NS - (30 - 2 * i) * MINUTE_MS * 1_000_000,
    end_ns: NOW_NS - (29 - 2 * i) * MINUTE_MS * 1_000_000,
    outcome: 'completed',
}));

const bodies: Record<string, unknown> = {
    '/api/me': me,
    '/api/metrics/catalog': { metrics: [{ name: 'requests', types: ['sum'], dimensions: [] }] },
    // One bucket: all the 24 hours hold is the last hour.
    '/api/metrics/query': {
        name: 'requests',
        type: 'sum',
        interval: '1h',
        range: '24h',
        group_by: null,
        series: [{ group: null, points: [{ ts: Math.floor((NOW_MS - HOUR_MS) / 1000), v: 7 }] }],
    },
    '/api/experiments/windows': { count: runs.length, runs },
};

interface Chart {
    min: number | undefined;
    max: number | undefined;
    named: string[];
    aligned: (string | undefined)[];
    lines: number;
    shaded: number;
}

test('metrics: a phone has fewer lines of tests, under a legend of one line', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await installChartHooks(page);
    // Four hours between runs is room for a line each on a desktop, and not on a phone.
    const apart = runs.map((run, i) => ({
        ...run,
        start_ns: NOW_NS - (20 - 4 * i) * HOUR_MS * 1_000_000,
        end_ns: NOW_NS - (19 - 4 * i) * HOUR_MS * 1_000_000,
    }));
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        const windows = { count: apart.length, runs: apart };
        const body = path === '/api/experiments/windows' ? windows : bodies[path];
        await route.fulfill(body ? { json: body } : { status: 404, json: { error: 'no' } });
    });
    await page.goto('/metrics?name=requests');
    const drawn = () =>
        page.evaluate(() => {
            const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
                .__tumultCharts;
            const option = charts?.['metric'] as
                | {
                      legend?: { type?: string }[];
                      series?: { markLine?: { data?: { name: string }[] } }[];
                  }
                | undefined;
            const lines = option?.series?.find((s) => s.markLine)?.markLine?.data ?? [];
            return {
                lines: lines.map(({ name }) => name),
                legend: option?.legend?.[0]?.type,
            };
        });
    await expect.poll(drawn).toEqual({ lines: ['2 tests', 'third — completed'], legend: 'scroll' });

    await page.setViewportSize({ width: 1440, height: 844 });
    await expect.poll(async () => (await drawn()).lines.length).toBe(3);
});

test('metrics: one bucket still shows the whole range, and tests close together are one line', async ({
    page,
}) => {
    await installChartHooks(page);
    await page.route('**/api/**', async (route) => {
        const body = bodies[new URL(route.request().url()).pathname];
        if (body === undefined) await route.fulfill({ status: 404, json: { error: 'not found' } });
        else await route.fulfill({ json: body });
    });
    await page.goto('/metrics?name=requests');
    const chart = () =>
        page.evaluate((): Chart | null => {
            const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
                .__tumultCharts;
            const option = charts?.['metric'] as
                | {
                      xAxis?: { min?: number; max?: number }[];
                      series?: {
                          markArea?: { data?: unknown[] };
                          markLine?: {
                              data?: { name: string; label?: { show?: boolean; align?: string } }[];
                          };
                      }[];
                  }
                | undefined;
            const marked = option?.series?.find((s) => s.markLine);
            const data = marked?.markLine?.data;
            if (!data) return null;
            return {
                min: option?.xAxis?.[0]?.min,
                max: option?.xAxis?.[0]?.max,
                named: data.filter((d) => d.label?.show !== false).map((d) => d.name),
                aligned: data.filter((d) => d.label?.show !== false).map((d) => d.label?.align),
                lines: data.length,
                shaded: marked?.markArea?.data?.length ?? 0,
            };
        });
    await expect.poll(chart, { message: 'the run overlay is drawn' }).not.toBeNull();
    const seen = await chart();
    // A legend says what the line at the start of a run means.
    await expect(page.locator('[data-legend="metric"]')).toContainText('completed');
    await expect(page.locator('[data-legend="metric"]')).toContainText('several tests');
    // Two minutes apart they are one thin line with a count, and no thick bar.
    expect(seen?.lines).toBe(1);
    expect(seen?.shaded).toBe(0);
    expect(seen?.named).toEqual(['3 tests']);
    // Half an hour before the end of 24 hours: the count ends at its line,
    // so the edge of the chart does not cut it off.
    expect(seen?.aligned).toEqual(['right']);
    // The axis is the selected 24 hours and ends at now, not past it.
    const end = Date.now();
    expect(seen?.max).toBeGreaterThanOrEqual(NOW_MS);
    expect(seen?.max).toBeLessThanOrEqual(end);
    expect((seen?.max ?? 0) - (seen?.min ?? 0)).toBe(DAY_MS);
});
