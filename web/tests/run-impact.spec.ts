import { expect, test } from '@playwright/test';

import { tokens } from '../src/lib/tokens.gen';
import { installChartHooks } from './charts';

// The API is mocked; the fan chart renders to canvas, so it is asserted
// through the option mirrored at window.__tumultCharts.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const run = {
    run: {
        id: 'run-1',
        registry_id: 'reg-1',
        state: 'deviated',
        params_json: null,
        experiment_id: 'exp-1',
        rollback_status: null,
        error: null,
        queued_at_ns: 1,
        started_at_ns: 1,
        ended_at_ns: 2,
        definition_name: 'pg-failover',
    },
    audit: [],
    approval: { request: null, decisions: [] },
};

const T0 = 1_700_000_000_000;
const ts = Array.from({ length: 8 }, (_, i) => T0 + i * 5_000);
const provenance = {
    model: 'holt-winters',
    version: '2.22.0',
    weights_hash: 'none',
    fallback_reason: null as string | null,
};

// The nanosecond fields are strings here on purpose: the panel must read the
// millisecond ones, which a double holds exactly.
const probe = {
    probe: 'p95-latency',
    values: {
        unit: 'ms',
        before: 10 as number | null,
        highest: 52,
        highest_ts_ms: ts[1] as number | null,
        lowest: 10,
        last: 11,
    },
    checks: { total: 8, failed: 3 } as { total: number; failed: number } | null,
    comparison: 'usable',
    comparison_reason: null as string | null,
    reference: 'post_backcast',
    step_ns: 5_000_000_000,
    degenerate_band: false,
    fault: { start_ns: 'unused', end_ns: 'unused', start_ms: ts[0], end_ms: ts[3] },
    series: {
        ts,
        observed: [40, 52, 47, 14, 11, 10, 10, 11],
        median: [10, 10, 10, 10, 10, 10, 10, 10] as (number | null)[],
        bands: [
            {
                level: 0.8,
                lower: [8, 8, 8, 9, 9, 9, 9, 9] as (number | null)[],
                upper: [12, 12, 12, 11, 11, 11, 11, 11] as (number | null)[],
            },
        ],
    },
    impact: {
        per_sample: [15, 21, 18.5, 4, 1, 0, 0, 1] as (number | null)[],
        during_mean: 3.9 as number | null,
        during_peak: 4.2 as number | null,
        during_peak_ts_ms: ts[1] as number | null,
        during_outside_ratio: 0.75 as number | null,
        post_mean: 0.4 as number | null,
        samples_during: 3,
        samples_post: 5,
    },
    recovery: {
        recovered_at_ns: 'unused' as string | null,
        recovered_at_ms: ts[5] as number | null,
        recovery_time_s: 10 as number | null,
        status: 'recovered',
        stable_steps: 3,
        outside_during_fault: 3,
        outside_after_fault: 1,
    },
    forecast: { context_points: 8, insufficient_history: false, degenerate_band: false },
    provenance,
};

const impact = {
    run_id: 'run-1',
    experiment_id: 'exp-1',
    as_of_ns: 1,
    as_of_ms: 0,
    stable_steps: 3,
    planned_outages: [] as unknown[],
    recovery_from: 'checks',
    recovery_time_s: 12.4 as number | null,
    recovery_status: 'recovered',
    unrecovered_probes: 0,
    evaluated_probes: 1,
    impact_peak: 4.2 as number | null,
    degenerate_band: false,
    provenance,
    probes: [
        probe,
        {
            probe: 'error-rate',
            values: { ...probe.values, unit: 'share', before: null, highest: 0.25, last: 0 },
            checks: null,
            error: 'it has no sample from the time of the fault',
        },
    ] as unknown[],
};

/** The run that the demo showed as "peak impact 6268x" and "recovery undetermined". */
const noRange = {
    ...probe,
    probe: 'query-scalar-is-healthy',
    values: { ...probe.values, before: 84, highest: 3214, last: 82 },
    checks: { total: 12, failed: 1 },
    comparison: 'too_few_samples',
    comparison_reason: 'it has 1 steady reading after the last step, and a usual range takes 8',
    series: {
        ...probe.series,
        median: ts.map(() => null),
        bands: [{ level: 0.8, lower: ts.map(() => null), upper: ts.map(() => null) }],
    },
    impact: { ...probe.impact, during_peak: null, during_peak_ts_ms: null },
    recovery: {
        ...probe.recovery,
        recovered_at_ms: null,
        recovery_time_s: null,
        status: 'undetermined',
    },
};
const passed = {
    ...impact,
    planned_outages: [
        { guard: 'orders-db-guard', allowed_s: 10, down_after_s: 1, back_after_s: 5.14 },
    ],
    recovery_time_s: 4,
    impact_peak: null,
    probes: [noRange],
};

type Answer = { status: number; body: unknown; delayMs?: number };

async function mockApi(page: import('@playwright/test').Page, answer: Answer) {
    // Charts mirror their option only when this registry is already there.
    await installChartHooks(page);
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        let body: unknown = {};
        let status = 200;
        if (path === '/api/me') body = me;
        else if (path === '/api/runs/run-1') body = run;
        else if (path === '/api/runs/run-1/impact') {
            if (answer.delayMs) await new Promise((done) => setTimeout(done, answer.delayMs));
            status = answer.status;
            body = answer.body;
        } else if (path === '/api/experiments/exp-1')
            body = { experiment: null, spans: [], logs: [], metrics: [] };
        else if (path.endsWith('/dry-run')) body = { valid: false, errors: [] };
        await route.fulfill({
            status,
            contentType: 'application/json',
            body: JSON.stringify(body),
        });
    });
}

async function chartOption(page: import('@playwright/test').Page) {
    await expect
        .poll(() =>
            page.evaluate(() => {
                const w = window as Window & { __tumultCharts?: Record<string, unknown> };
                return w.__tumultCharts?.['impact-0'] !== undefined;
            }),
        )
        .toBe(true);
    return page.evaluate(() => {
        type Series = {
            id?: string;
            name?: string;
            data?: [number, number | null][];
            markArea?: { data?: [{ name?: string; xAxis?: number }, { xAxis?: number }][] };
            markLine?: {
                label?: { color?: string };
                data?: { name?: string; xAxis?: number; label?: { distance?: number } }[];
            };
        };
        const w = window as Window & { __tumultCharts?: Record<string, unknown> };
        const opt = w.__tumultCharts?.['impact-0'] as
            | {
                  series?: Series[];
                  xAxis?: { axisLabel?: { hideOverlap?: boolean } }[];
                  yAxis?: { nameGap?: number }[];
              }
            | undefined;
        const series = opt?.series ?? [];
        const observed = series.find((s) => s.id === 'observed');
        const forecast = series.find((s) => s.name === 'forecast');
        const band = series.find((s) => s.name === '80 % band');
        const area = observed?.markArea?.data?.[0];
        return {
            observed: observed?.data?.map((d) => d[1]),
            median: forecast?.data?.map((d) => d[1]),
            bandWidth: band?.data?.map((d) => d[1]),
            shade: area ? [area[0].xAxis, area[1].xAxis] : null,
            markColor: observed?.markLine?.label?.color,
            /** How far above the plot each mark has its name, then the unit. */
            heights: [
                ...(observed?.markLine?.data ?? []).map((m) => m.label?.distance ?? 5),
                opt?.yAxis?.[0]?.nameGap,
            ],
            timesKeptApart: opt?.xAxis?.[0]?.axisLabel?.hideOverlap,
            marks: observed?.markLine?.data?.map((m) => [m.name, m.xAxis]),
        };
    });
}

test('markup in a probe name is shown as text in the chart tooltip', async ({ page }) => {
    const payload = `<img src=x onerror="window.__fired = 1"><b id="planted">p95</b>`;
    await mockApi(page, {
        status: 200,
        body: { ...impact, probes: [{ ...probe, probe: payload }] },
    });
    await page.goto('/runs/run-1');
    await chartOption(page);
    const chart = page.locator('[data-chart="impact-0"]');
    // The pointer reaches only what the window shows.
    await chart.scrollIntoViewIfNeeded();
    const box = await chart.boundingBox();
    if (!box) throw new Error('the chart has no box');
    // The tooltip follows the pointer along the time axis.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 4, box.y + box.height / 2);
    await expect(chart).toContainText(payload);
    await expect(chart.locator('img, #planted')).toHaveCount(0);
    expect(await page.evaluate(() => '__fired' in window)).toBe(false);
});

test('a run that passed reads as one: the guard first, then the values with their unit', async ({
    page,
}) => {
    await mockApi(page, { status: 200, body: passed });
    await page.goto('/runs/run-1');

    const panel = page.getByTestId('impact');
    await expect(page.getByTestId('impact-guard')).toContainText(
        'back in time after 5.1 s, of 10 s allowed',
    );
    await expect(page.getByTestId('impact-guard')).toContainText('orders-db-guard');
    await expect(page.getByTestId('impact-recovery')).toHaveText(
        'The checks failed for 4.0 s, and then passed again.',
    );
    await expect(panel.getByRole('row').nth(1)).toHaveText(
        /query-scalar-is-healthy\s*84 ms\s*3,214 ms\s*82 ms\s*1 of 12/,
    );
    // Nothing of the run is a multiple, and nothing is left undetermined.
    await expect(panel).not.toContainText('×');
    await expect(panel).not.toContainText('band');
    await expect(panel).not.toContainText('undetermined');
    await expect(page.getByTestId('impact-no-range')).toHaveText(
        'No usual range: it has 1 steady reading after the last step, and a usual range takes 8.',
    );
    // No range was made, so no model is named and the legend has none.
    await expect(page.getByTestId('impact-provenance')).toHaveCount(0);
    await expect(panel.locator('[data-legend="impact-0"]')).toHaveText(
        /what the check read\s*the target was away, as the guard saw it/,
    );
    const chart = await chartOption(page);
    expect(chart.marks).toEqual([['highest', ts[1]]]);
    // The shade is the outage that the guard measured, not all the steps.
    expect(chart.shade).toEqual([ts[0] + 1_000, ts[0] + 5_140]);
});

test('a check that hung and then passed does not read as if nothing happened', async ({ page }) => {
    const hung = { ...noRange, checks: { total: 13, failed: 0 } };
    const body = {
        ...passed,
        recovery_status: 'no_outage',
        recovery_time_s: null,
        probes: [hung],
    };
    await mockApi(page, { status: 200, body });
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('impact-recovery')).toHaveText(
        'No check failed while the run watched. The slowest took 3.2 s to answer.',
    );
});

for (const theme of ['dark', 'light'] as const) {
    test(`the words in the chart have a colour of the theme and no outline, ${theme}`, async ({
        page,
    }) => {
        await page.addInitScript((t) => localStorage.setItem('tumult.theme', t), theme);
        await mockApi(page, { status: 200, body: passed });
        await page.goto('/runs/run-1');
        const chart = await chartOption(page);
        // Without a colour of its own, ECharts draws a label with an outline.
        expect(chart.markColor).toBe(tokens[theme]['text-dim']);
        expect(chart.timesKeptApart, 'a time that has no room is left out').toBe(true);
    });
}

test('a target that was not back says so in a word and a sign of its own', async ({ page }) => {
    const down = {
        ...passed,
        planned_outages: [{ ...passed.planned_outages[0], back_after_s: null }],
        recovery_status: 'unrecovered',
        recovery_time_s: null,
    };
    await mockApi(page, { status: 200, body: down });
    await page.goto('/runs/run-1');
    const guard = page.getByTestId('impact-guard');
    await expect(guard).toContainText('not seen back in the 10 s it had');
    await expect(guard).toContainText('×');
    await expect(page.getByTestId('impact-recovery')).toHaveText(
        'The checks did not pass again while the run watched.',
    );
});

test('a check with enough readings is drawn with its usual range, the fault and the model', async ({
    page,
}) => {
    await mockApi(page, { status: 200, body: impact });
    await page.goto('/runs/run-1');

    const panel = page.getByTestId('impact');
    await expect(page.getByTestId('impact-guard')).toHaveCount(0);
    await expect(page.getByTestId('impact-recovery')).toContainText('failed for 12.4 s');
    const facts = page.getByTestId('impact-probe-p95-latency');
    await expect(facts).toContainText('75 % of the readings while the steps ran were outside');
    await expect(facts).toContainText('back in the usual range 10.0 s after the last step');
    await expect(facts).toContainText('made from the readings after the last step');
    await expect(page.getByTestId('impact-provenance')).toContainText('holt-winters');
    await expect(page.getByTestId('impact-provenance')).toContainText('weights none');
    await expect(page.getByTestId('impact-provenance')).not.toContainText('fallback');
    await expect(page.getByTestId('impact-no-range')).toHaveCount(0);
    await expect(panel.locator('[data-legend="impact-0"]')).toContainText('the usual range');
    await expect(page.getByTestId('impact-error')).toHaveCount(0);
    // A check that could not be compared says why instead of drawing a chart,
    // and what it read is in the table all the same.
    await expect(panel).toContainText('it has no sample from the time of the fault');
    await expect(panel.getByRole('row').nth(2)).toHaveText(
        /error-rate\s*not measured\s*25 %\s*0 %\s*–/,
    );
    // The chart is a canvas: its name is what assistive technology gets.
    await expect(panel.getByRole('img', { name: /p95-latency.*usual range/ })).toBeVisible();

    const chart = await chartOption(page);
    expect(chart.observed).toEqual([40, 52, 47, 14, 11, 10, 10, 11]);
    expect(chart.median).toEqual([10, 10, 10, 10, 10, 10, 10, 10]);
    expect(chart.bandWidth).toEqual([4, 4, 4, 2, 2, 2, 2, 2]);
    // Read from the millisecond fields; the nanosecond ones are not numbers here.
    expect(chart.shade).toEqual([ts[0], ts[3]]);
    // No name is on the line of another one, or on that of the unit.
    const [highest, back, unit] = chart.heights as number[];
    expect(back - highest).toBeGreaterThanOrEqual(12);
    expect(unit - back).toBeGreaterThanOrEqual(12);
    await expect(panel.locator('[data-legend="impact-0"]')).toContainText(
        'while the steps of the run ran',
    );
    expect(chart.marks).toEqual([
        ['highest', ts[1]],
        ['back in range', ts[5]],
    ]);
});

test('run without probe samples shows a note instead of a chart', async ({ page }) => {
    await mockApi(page, { status: 404, body: { error: 'run has no probe samples' } });
    await page.goto('/runs/run-1');
    const panel = page.getByTestId('impact');
    await expect(panel).toContainText('No probe samples to compare');
    await expect(panel.getByRole('alert')).toHaveCount(0);
});

for (const failure of [
    { status: 500, error: 'lake query failed' },
    { status: 403, error: 'forbidden' },
]) {
    test(`a ${failure.status} from the impact endpoint is an error, not "no data"`, async ({
        page,
    }) => {
        await mockApi(page, { status: failure.status, body: { error: failure.error } });
        await page.goto('/runs/run-1');
        const panel = page.getByTestId('impact');
        const alert = panel.getByRole('alert');
        await expect(alert).toContainText('could not be loaded');
        await expect(alert).toContainText(failure.error);
        await expect(panel).not.toContainText('No probe samples to compare');
    });
}

test('the panel announces that it is loading', async ({ page }) => {
    await mockApi(page, { status: 200, body: impact, delayMs: 1_500 });
    await page.goto('/runs/run-1');
    const loading = page.getByTestId('impact').getByRole('status');
    await expect(loading).toHaveAttribute('aria-busy', 'true');
    await expect(loading).toHaveAccessibleName(/loading/i);
    await expect(page.getByTestId('impact-recovery')).toContainText('12.4 s');
    await expect(loading).toHaveCount(0);
});

// A run stored before 3.0.4 did not keep what its checks saw: its recovery is
// read from the usual range, and says so.
for (const { status, time, says } of [
    { status: 'recovered', time: 10, says: 'back in their usual range 10.0 s after the last step' },
    { status: 'unrecovered', time: null, says: 'Not all readings were back' },
    { status: 'undetermined', time: null, says: 'there are too few readings' },
    { status: 'not_measurable', time: null, says: 'no check could be compared' },
]) {
    test(`an older run whose recovery is ${status} says it in a sentence`, async ({ page }) => {
        const older = {
            ...impact,
            recovery_from: 'usual_range',
            recovery_status: status,
            recovery_time_s: time,
        };
        await mockApi(page, { status: 200, body: older });
        await page.goto('/runs/run-1');
        await expect(page.getByTestId('impact-recovery')).toContainText(says);
    });
}

test('a check that never settled says so and has no mark of a return', async ({ page }) => {
    const recovery = {
        ...probe.recovery,
        status: 'unrecovered',
        recovered_at_ns: null,
        recovered_at_ms: null,
        recovery_time_s: null,
    };
    const body = { ...impact, probes: [{ ...probe, recovery }] };
    await mockApi(page, { status: 200, body });
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('impact-probe-p95-latency')).toContainText(
        'not back in the usual range while the run watched',
    );
    expect((await chartOption(page)).marks).toEqual([['highest', ts[1]]]);
});

test('a fallback names its reason next to the model', async ({ page }) => {
    const fallen = { ...provenance, fallback_reason: 'circuit_open' };
    const body = { ...impact, provenance: fallen, probes: [{ ...probe, provenance: fallen }] };
    await mockApi(page, { status: 200, body });
    await page.goto('/runs/run-1');
    const line = page.getByTestId('impact-provenance');
    await expect(line).toContainText('holt-winters');
    await expect(page.getByTestId('impact-fallback')).toContainText('circuit open');

    // A code this build does not know is shown as it is.
    const odd = { ...provenance, fallback_reason: 'quota_exhausted' };
    await page.unroute('**/api/**');
    await mockApi(page, { status: 200, body: { ...impact, provenance: odd } });
    await page.reload();
    await expect(page.getByTestId('impact-fallback')).toContainText('quota_exhausted');
});

test('readings that hardly differ have no usual range, and the panel says why', async ({
    page,
}) => {
    const why = 'its readings after the last step give a range of next to nothing';
    const flat = { ...noRange, comparison: 'flat', comparison_reason: why };
    await mockApi(page, { status: 200, body: { ...impact, impact_peak: null, probes: [flat] } });
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('impact-no-range')).toHaveText(`No usual range: ${why}.`);
    await expect(page.getByTestId('impact')).not.toContainText('×');
});

test('a range that was made from before the fault says so', async ({ page }) => {
    const body = { ...impact, probes: [{ ...probe, reference: 'baseline' }] };
    await mockApi(page, { status: 200, body });
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('impact')).toContainText(
        'made from the readings before the first step',
    );
});
