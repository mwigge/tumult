import { expect, test, type Page } from '@playwright/test';

import { installChartHooks } from './charts';
import { NOTHING_ODD, ODD } from './odd-data';
import { made, readings, runBands, runWindows, SERVICES, withForecast } from './service-data';

// The numbers of a service on the page Metrics: which service, how fast it
// answers, where that is heading, and what a test did to it. The API is
// mocked. The tests of the daemon prove what it answers.

const NOW_MS = Date.now();

type Bodies = Record<string, unknown>;
interface Refusal {
    status: number;
}
const refusal = (status: number): Refusal => ({ status });
const isRefusal = (body: unknown): body is Refusal =>
    typeof body === 'object' && body !== null && Object.keys(body).join() === 'status';

/** Open `path` with the answers `over`. Returns what was asked of the API. */
async function open(page: Page, path = '/metrics', over: Bodies = {}): Promise<URL[]> {
    const asked: URL[] = [];
    const bodies: Bodies = {
        '/api/me': {
            auth_required: false,
            authenticated: true,
            username: null,
            role: null,
            env_scopes: [],
        },
        '/api/odd-behaviour': NOTHING_ODD,
        '/api/metrics/catalog': { metrics: [] },
        '/api/metrics/services': SERVICES,
        '/api/experiments/windows': runWindows(NOW_MS),
        '/api/forecast/runs': runBands(NOW_MS),
        readings: readings(NOW_MS),
        '/api/forecast': withForecast(NOW_MS),
        ...over,
    };
    await installChartHooks(page);
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        asked.push(url);
        const alone = url.pathname === '/api/forecast' && url.searchParams.get('horizon') === '0';
        const body = bodies[alone ? 'readings' : url.pathname] ?? refusal(404);
        if (isRefusal(body)) {
            await route.fulfill({ status: body.status, json: { error: 'the lake said no' } });
        } else await route.fulfill({ json: body });
    });
    await page.goto(path);
    return asked;
}

interface DrawnSeries {
    name?: string;
    data?: unknown[];
    lineStyle?: { type?: string };
    markLine?: { data?: { runId?: string }[] };
}

/** The series of the chart, by name; the runs are under `runs`. */
async function drawn(page: Page) {
    return page.evaluate(() => {
        const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
            .__tumultCharts;
        const option = charts?.['service'] as { series?: DrawnSeries[] } | undefined;
        const series = option?.series ?? [];
        const values = (name: string) =>
            (series.find((s) => s.name === name)?.data ?? []).filter(
                (point) => Array.isArray(point) && point[1] !== null,
            ).length;
        return {
            measured: values('measured'),
            expected: values('forecast'),
            band: values('80 % band'),
            line: series.find((s) => s.name === 'forecast')?.lineStyle?.type,
            runs: (series.findLast((s) => s.markLine)?.markLine?.data ?? []).map((m) => m.runId),
        };
    });
}

/** The marks of the runs in the chart: their names, and whether they are shown. */
const marks = (page: Page) =>
    page.evaluate(() => {
        const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
            .__tumultCharts;
        interface Marked {
            markLine?: { data?: { name: string; label: { show: boolean } }[] };
        }
        const option = charts?.['service'] as { series?: Marked[] } | undefined;
        const data = option?.series?.findLast((s) => s.markLine)?.markLine?.data ?? [];
        return data.map(({ name, label }) => ({ name, shown: label.show }));
    });

/** The line where the measured part ends, and the time after it by its name. */
const future = (page: Page) =>
    page.evaluate(() => {
        const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
            .__tumultCharts;
        interface Observed {
            id?: string;
            markLine?: { data?: { name: string; xAxis: number }[] };
            markArea?: { data?: { name: string; xAxis: number }[][] };
        }
        const option = charts?.['service'] as { series?: Observed[] } | undefined;
        const observed = option?.series?.find((s) => s.id === 'observed');
        return {
            now: (observed?.markLine?.data ?? [])
                .filter(({ name }) => name === 'now')
                .map(({ xAxis }) => xAxis),
            areas: (observed?.markArea?.data ?? []).map(([from, to]) => ({
                name: from?.name,
                from: from?.xAxis,
                to: to?.xAxis,
            })),
        };
    });

const panel = (page: Page) => page.getByTestId('service-numbers');

test('a new user sees how fast a service answers, where it is heading and which test hurt it', async ({
    page,
}) => {
    const asked = await open(page);

    await expect(panel(page).getByLabel('Service', { exact: true })).toHaveValue('demo-app');
    // 360 readings, 90 steps ahead, and the band of two runs of 11 steps. Each
    // of these four pieces has one more point: the end of its last step.
    await expect
        .poll(() => drawn(page))
        .toEqual({
            measured: 361,
            expected: 115,
            band: 115,
            line: 'dashed',
            runs: ['run-calm', 'run-slow'],
        });
    const left = page.getByTestId('service-left');
    await expect(left).toHaveText(
        'demo-app answered in 180 ms during the test “Slow the database<b>”. 37 to 49 ms was expected.',
    );
    await expect(left.getByRole('link')).toHaveAttribute('href', '/experiments/run-slow');
    // First what was measured, then what is predicted, and never both in one.
    const measured = page.getByTestId('service-measured');
    await expect(measured).toHaveText(
        /^\s*measured\s+95 of 100 requests were answered within this time\.\s+The last reading is [\d.]+ ms\.\s*$/,
    );
    const predicted = page.getByTestId('service-predicted');
    await expect(predicted.getByTestId('source')).toHaveText('predicted by the built-in model');
    await expect(predicted).toContainText(
        'It stays about the same: in 15 minutes about 43 ms is expected, and 8 of 10 readings from',
    );
    await expect(predicted.getByRole('link')).toHaveAttribute('href', /guides\/forecasting/);
    await expect(panel(page).getByRole('heading', { name: 'Measured', exact: true })).toBeVisible();
    await expect(
        panel(page).getByRole('heading', { name: 'Predicted by the built-in model', exact: true }),
    ).toBeVisible();
    await expect(page.locator('[data-legend="service-predicted"]')).toContainText(
        'expected band: 8 of 10 readings are in it (80 %)',
    );
    await expect(page.locator('[data-legend="service-runs"]')).toContainText('completed');

    // The table has the same facts for a reader who does not see the chart.
    const rows = page.getByRole('table', { name: 'What the service did while a test ran' });
    const slowed = rows.getByRole('row', { name: /Slow the database/ });
    await expect(slowed).toContainText('slower than expected');
    await expect(slowed).toContainText('180 ms');
    await expect(slowed).toContainText('37 to 49 ms');
    await expect(slowed).toContainText('6 of 6');
    await expect(slowed.getByTestId('source')).toHaveText('predicted by the built-in model');
    await expect(slowed.getByRole('link')).toHaveAttribute('href', '/experiments/run-slow');
    await expect(rows.getByRole('row', { name: /Stop the cache/ })).toContainText('as expected');

    // The service is in one environment: its runs and its numbers are of that.
    const reads = asked.filter((url) => url.pathname.startsWith('/api/forecast'));
    expect(reads.length).toBe(3);
    for (const { searchParams } of reads) {
        expect(searchParams.get('env')).toBe('demo');
        expect(searchParams.get('service')).toBe('demo-app');
        expect(searchParams.get('metric')).toBe('service_answer_time_p95');
    }
});

test('the reader chooses a service, a route, a number and a time, and the address keeps it', async ({
    page,
}) => {
    const asked = await open(page);
    const last = () => asked.findLast((url) => url.pathname === '/api/forecast')?.searchParams;

    await panel(page).getByLabel('Route').selectOption('GET /orders');
    await expect.poll(() => last()?.get('route')).toBe('GET /orders');
    await panel(page).getByRole('button', { name: 'Errors' }).click();
    await expect.poll(() => last()?.get('metric')).toBe('service_error_share');
    await panel(page).getByRole('button', { name: '24h' }).click();
    await expect.poll(() => last()?.get('range')).toBe('24h');
    await expect(page).toHaveURL(/route=GET\+%2Forders&number=errors&time=24h/);

    // Another service has other routes, and two environments to choose from.
    await panel(page).getByLabel('Service', { exact: true }).selectOption('mail');
    await expect.poll(() => last()?.get('service')).toBe('mail');
    expect(last()?.get('route')).toBeNull();
    expect(last()?.get('env')).toBeNull();
    await panel(page).getByLabel('Environment').selectOption('staging');
    await expect.poll(() => last()?.get('env')).toBe('staging');
});

test('a reading is level over the ten seconds it covers, and the forecast begins where it ends', async ({
    page,
}) => {
    await open(page);
    await expect.poll(async () => (await drawn(page)).expected).toBe(115);
    const { to_ms, series } = readings(NOW_MS);
    const last = series.ts.at(-1) ?? 0;

    const chart = await page.evaluate(() => {
        const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
            .__tumultCharts;
        interface Stepped {
            name?: string;
            step?: string;
            data?: [number, number | null][];
        }
        const option = charts?.['service'] as
            { series: Stepped[]; xAxis: { max: number }[] } | undefined;
        const lines = (option?.series ?? []).filter(({ data }) => (data?.length ?? 0) > 0);
        const read = (name: string) =>
            (lines.find((line) => line.name === name)?.data ?? []).filter(([, y]) => y !== null);
        return {
            steps: lines.map(({ step }) => step),
            measured: read('measured').slice(-2),
            ahead: read('forecast').at(-1)?.[0],
            firstAhead: read('forecast').find(
                ([at]) => at > 0 && at === read('measured').at(-1)?.[0],
            ),
            end: option?.xAxis[0]?.max,
        };
    });

    // The two edges of the band, the line and the forecast.
    expect(chart.steps).toEqual(['end', 'end', 'end', 'end']);
    expect(chart.measured.map(([at]) => at)).toEqual([last, to_ms]);
    expect(chart.measured[0]?.[1]).toBe(chart.measured[1]?.[1]);
    expect(chart.firstAhead).toEqual([to_ms, 43]);
    expect(chart.ahead).toBe(to_ms + 90 * 10_000);
    expect(chart.end).toBe(chart.ahead);
    await expect(page.getByTestId('service-step')).toHaveText(
        'Each level piece of the line is one reading: the requests of 10 seconds. ' +
            'A test that begins within a piece changes the whole piece.',
    );

    // The pointer on a piece says which time it covers.
    const canvas = panel(page).locator('canvas').first();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('no chart');
    await canvas.hover({ position: { x: box.width / 2, y: box.height / 2 } });
    const tooltip = panel(page).getByText('measured: ');
    await expect(tooltip).toContainText(' to ');
    const times = (await tooltip.innerText()).match(/\d+:\d\d:\d\d( [AP]M)?/g) ?? [];
    expect(times).toHaveLength(2);
    const seconds = times.map((time) => Number(/:(\d\d)(?: |$)/.exec(time)?.[1]));
    expect(((seconds[1] ?? 0) - (seconds[0] ?? 0) + 60) % 60).toBe(10);
});

test('without the forecast there are the readings and the runs, and no model is asked', async ({
    page,
}) => {
    const asked = await open(page, '/metrics?forecast=off');

    await expect.poll(async () => (await drawn(page)).measured).toBe(361);
    expect(await drawn(page)).toMatchObject({
        expected: 0,
        band: 0,
        runs: ['run-calm', 'run-slow'],
    });
    await expect(page.getByTestId('service-measured')).toContainText('The last reading is');
    // Nothing that is predicted is left, in the chart or under it.
    await expect(page.locator('[data-legend="service-predicted"]')).toHaveCount(0);
    await expect(panel(page)).not.toContainText(/predicted by|expected/i);
    expect(await future(page)).toEqual({ now: [], areas: [] });
    const horizons = asked
        .filter((url) => url.pathname.startsWith('/api/forecast'))
        .map((url) => url.searchParams.get('horizon'));
    expect(horizons).toEqual(['0']);

    const show = page.getByRole('switch', { name: 'Show forecast' });
    await expect(show).not.toBeChecked();
    await show.press('Space');
    await expect.poll(async () => (await drawn(page)).expected).toBe(115);
});

test('the chart says where the measured part ends and who predicted the rest', async ({ page }) => {
    const { to_ms } = readings(NOW_MS);
    await open(page, '/metrics', {
        '/api/forecast': withForecast(NOW_MS, made('timestral')),
        '/api/forecast/runs': runBands(NOW_MS, made('timestral')),
    });

    await expect
        .poll(() => future(page))
        .toEqual({
            now: [to_ms],
            areas: [{ name: 'Forecast by Timestral', from: to_ms, to: to_ms + 900_000 }],
        });
    const headings = panel(page).getByRole('heading', { name: /^Predicted by/ });
    await expect(headings).toHaveText(['Predicted by Timestral']);
    await expect(page.getByTestId('service-numbers')).not.toContainText('built-in');
});

test('a model is named only for the numbers it made', async ({ page }) => {
    const fallback = made('holt-winters', 'circuit_open');
    await open(page, '/metrics', {
        '/api/forecast': withForecast(NOW_MS, made('timestral')),
        '/api/forecast/runs': runBands(NOW_MS, fallback),
    });
    const headings = panel(page).getByRole('heading', { name: /^Predicted by/ });
    await expect(headings).toHaveText([
        'Predicted by Timestral: the forecast',
        'Predicted by the built-in model: the bands of 2 tests',
    ]);
    await expect(page.getByTestId('service-predicted').getByTestId('source')).toHaveText(
        'predicted by Timestral',
    );
    const table = panel(page).getByRole('table');
    await expect(table.getByTestId('source')).toHaveText([
        'predicted by the built-in model',
        'predicted by the built-in model',
    ]);
    await expect(panel(page)).toContainText(
        'The forecast service did not answer, so the built-in model made what was expected in some of these tests.',
    );

    await page.unrouteAll();
    await open(page, '/metrics', {
        '/api/forecast': withForecast(NOW_MS, fallback),
        '/api/forecast/runs': runBands(NOW_MS, fallback),
    });
    const predicted = page.getByTestId('service-predicted');
    await expect(predicted).toContainText('predicted by the built-in model');
    await expect(predicted).toContainText(
        'The forecast service did not answer, so the built-in model made this forecast.',
    );
    await expect(page.locator('main')).not.toContainText(/circuit_open|Timestral/);
});

test('too little history, no service and an unknown one each say what to do', async ({ page }) => {
    const early = withForecast(NOW_MS);
    await open(page, '/metrics', {
        '/api/forecast': {
            ...early,
            forecast: { context_points: 3, insufficient_history: true },
        },
        '/api/forecast/runs': { step_ns: 10e9, runs: [], more_runs: 0 },
    });
    await expect(page.getByTestId('service-too-little')).toContainText(
        'it needs 8 readings, and there are 3.',
    );
    await expect(page.getByTestId('service-predicted')).toHaveCount(0);
    expect(await future(page)).toEqual({ now: [], areas: [] });
    expect((await drawn(page)).band).toBe(0);

    await page.unrouteAll();
    await open(page, '/metrics', { '/api/metrics/services': { ...SERVICES, services: [] } });
    await expect(panel(page)).toContainText('No service answered a request in the last hour.');
    await expect(panel(page).getByRole('link')).toHaveAttribute('href', /send-telemetry/);

    await page.unrouteAll();
    const asked = await open(page, '/metrics?service=nobody<b>');
    await expect(panel(page)).toContainText('Tumult saw no request to nobody<b> in the last hour.');
    expect(asked.filter((url) => url.pathname.startsWith('/api/forecast'))).toEqual([]);
    // The way out is there: the services that Tumult knows.
    await panel(page).getByLabel('Service', { exact: true }).selectOption('demo-app');
    await expect.poll(async () => (await drawn(page)).measured).toBe(361);

    await page.unrouteAll();
    await open(page, '/metrics', { readings: refusal(404), '/api/forecast': refusal(404) });
    await expect(panel(page)).toContainText('Tumult saw no request to demo-app in the last hour.');

    await page.unrouteAll();
    const notice = 'This server has no definition of the numbers of a service.';
    await open(page, '/metrics', {
        '/api/metrics/services': { range: '1h', services: [], notice },
    });
    await expect(panel(page)).toContainText(notice);
});

test('a forecast that fails leaves the readings on the page and says so', async ({ page }) => {
    await open(page, '/metrics', { '/api/forecast': refusal(500) });

    await expect(panel(page).getByRole('alert')).toContainText('There is no forecast now.');
    expect((await drawn(page)).measured).toBe(361);

    await page.unrouteAll();
    await open(page, '/metrics', { '/api/metrics/services': refusal(500) });
    await expect(panel(page).getByRole('alert')).toContainText('Failed to read the services');
});

test('a wall of tests is counted, and only the one that hurt has a name', async ({ page }) => {
    const { runs } = runWindows(NOW_MS);
    const [slowed] = runs;
    if (!slowed) throw new Error('no run');
    const crowd = Array.from({ length: 14 }, (_, i) => ({
        ...slowed,
        id: `crowd-${i}`,
        name: `harmless ${i}`,
        start_ns: slowed.start_ns - (15 - i) * 12e9,
        end_ns: slowed.start_ns - (15 - i) * 12e9 + 5e9,
        outcome: 'completed',
    }));
    await open(page, '/metrics', {
        '/api/experiments/windows': { count: 15, runs: [...crowd, slowed] },
    });

    await expect
        .poll(() => marks(page))
        .toEqual([
            { name: '14 tests', shown: true },
            { name: 'Slow the database<b>', shown: true },
        ]);
});

test('a test that shares the reading with another one says so', async ({ page }) => {
    const both = runBands(NOW_MS);
    const [slowed] = both.runs;
    if (!slowed?.farthest) throw new Error('no run');
    const farthest = { ...slowed.farthest, other_runs: 1 };
    // It began in the last seconds of the one that did the harm.
    const next = {
        ...slowed,
        id: 'run-next',
        name: 'Harmless',
        start_ms: slowed.end_ms - 1_000,
        readings: 1,
        outside: 1,
        farthest,
    };
    await open(page, '/metrics', {
        '/api/forecast/runs': { ...both, runs: [next, { ...slowed, farthest }] },
    });

    const left = page.getByTestId('service-left');
    await expect(left).toContainText('during the test “Slow the database<b>”.');
    await expect(left).toContainText('1 other test ran at that time and can be the cause.');
    const harmless = panel(page).getByRole('row', { name: /Harmless/ });
    await expect(harmless).toContainText('1 other test ran at that time');
});

test('a closer look shows the time of the test, with the band to be seen', async ({ page }) => {
    const spike = readings(NOW_MS);
    const observed = spike.series.observed.map((value) => (value === 180e6 ? 2_000e6 : value));
    const series = { ...spike.series, observed };
    const ahead = withForecast(NOW_MS);
    await open(page, '/metrics', {
        readings: { ...spike, series },
        '/api/forecast': {
            ...ahead,
            series: {
                ...ahead.series,
                observed: [...observed, ...ahead.series.observed.slice(observed.length)],
            },
        },
    });
    const axes = () =>
        page.evaluate(() => {
            const charts = (window as Window & { __tumultCharts?: Record<string, unknown> })
                .__tumultCharts;
            const option = charts?.['service'] as
                { xAxis: { min: number; max: number }[]; yAxis: { max?: number }[] } | undefined;
            const [x, y] = [option?.xAxis[0], option?.yAxis[0]];
            return { minutes: ((x?.max ?? 0) - (x?.min ?? 0)) / 60_000, top: y?.max ?? null };
        });
    await expect.poll(async () => (await axes()).top).toBeNull();

    await panel(page).getByRole('button', { name: 'Look closer' }).click();

    await expect.poll(async () => (await axes()).top).toBe(80);
    // Five minutes before the test, its minute, and two and a half after it.
    expect((await axes()).minutes).toBeCloseTo(8.5, 1);
    await expect(page.getByTestId('service-cut')).toHaveText(
        'Readings above 80 ms are cut off here, so that the band is seen.',
    );
    await expect(page).toHaveURL(/look=closer/);

    await panel(page).getByRole('button', { name: 'Show the last hour' }).click();
    await expect.poll(async () => (await axes()).top).toBeNull();
    // Another number has another test to look at.
    await panel(page).getByRole('button', { name: 'Look closer' }).click();
    await panel(page).getByRole('button', { name: 'Errors' }).click();
    await expect(page).not.toHaveURL(/look=/);
});

test('on a phone, in the dark, nothing is wider than the page', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.emulateMedia({ colorScheme: 'dark' });
    await open(page);
    await expect(page.getByTestId('service-left')).toBeVisible();

    const [scroll, client] = await page.evaluate(() => {
        const root = document.scrollingElement ?? document.documentElement;
        return [root.scrollWidth, root.clientWidth];
    });
    expect(scroll).toBeLessThanOrEqual(client);

    // Each value of a test stands beside its name, and none is cut off.
    const table = page.getByRole('table', { name: 'What the service did while a test ran' });
    await expect(table.getByText('slower than expected')).toBeVisible();
    const cutOff = await table.evaluate((el) => {
        const frame = el.parentElement ?? el;
        return frame.scrollWidth - frame.clientWidth;
    });
    expect(cutOff).toBeLessThanOrEqual(0);
    const label = await table
        .locator('td')
        .first()
        .evaluate((cell) => getComputedStyle(cell, '::before').content);
    expect(label).toBe('"Start"');
});

test('the Overview has one line when something needs attention, and none when not', async ({
    page,
}) => {
    await open(page, '/', { '/api/odd-behaviour': ODD });
    const line = page.getByTestId('attention');
    await expect(line).toContainText('orders is expected to reach its limit of 475 ms around');
    await expect(line).toContainText(', and 1 more.');
    await expect(line.getByTestId('source')).toHaveText('predicted by the built-in model');
    await expect(line.getByRole('link', { name: 'See Metrics' })).toHaveAttribute(
        'href',
        '/metrics',
    );

    await page.unrouteAll();
    const asked = await open(page, '/');
    await expect.poll(() => asked.some((url) => url.pathname === '/api/odd-behaviour')).toBe(true);
    await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible();
    await expect(line).toHaveCount(0);
});

test('Performance has one line that leads to the odd behaviour on Metrics', async ({ page }) => {
    await open(page, '/performance', {
        '/api/odd-behaviour': ODD,
        '/api/perf': { targets: [], range: '30d', as_of_ns: 1 },
    });
    await expect(page.getByTestId('odd')).toHaveCount(0);

    await page.locator('main').getByRole('link', { name: 'Metrics' }).click();

    await expect(page).toHaveURL(/\/metrics/);
    await expect(page.getByTestId('odd')).toBeVisible();
});
