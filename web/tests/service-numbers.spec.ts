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
            runs: (series.find((s) => s.markLine)?.markLine?.data ?? []).map((m) => m.runId),
        };
    });
}

const panel = (page: Page) => page.getByTestId('service-numbers');

test('a new user sees how fast a service answers, where it is heading and which test hurt it', async ({
    page,
}) => {
    const asked = await open(page);

    await expect(panel(page).getByLabel('Service', { exact: true })).toHaveValue('demo-app');
    // 360 readings, 90 steps ahead, and the band of two runs of 11 steps.
    await expect
        .poll(() => drawn(page))
        .toEqual({
            measured: 360,
            expected: 112,
            band: 112,
            line: 'dashed',
            runs: ['run-slow', 'run-calm'],
        });
    await expect(page.getByTestId('service-left')).toHaveText(
        'demo-app left the expected band while the test Slow the database<b> ran: 180 ms, where 37 ms to 49 ms was expected.',
    );
    await expect(page.getByTestId('service-heading')).toContainText(
        'It stays about the same: in 15 minutes about 43 ms is expected, and 8 of 10 readings from',
    );
    await expect(page.getByTestId('service-model')).toHaveText('Forecast by the built-in model.');
    const legend = page.locator('[data-legend="service"]');
    await expect(legend).toContainText('measured');
    await expect(legend).toContainText('expected band: 8 of 10 readings are in it (80 %)');
    await expect(page.locator('[data-legend="service-runs"]')).toContainText('completed');

    // The table has the same facts for a reader who does not see the chart.
    const rows = page.getByRole('table', { name: 'What the service did while a test ran' });
    const slowed = rows.getByRole('row', { name: /Slow the database/ });
    await expect(slowed).toContainText('slower than expected');
    await expect(slowed).toContainText('180 ms');
    await expect(slowed).toContainText('37 ms to 49 ms');
    await expect(slowed).toContainText('6 of 6');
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

test('without the forecast there are the readings and the runs, and no model is asked', async ({
    page,
}) => {
    const asked = await open(page, '/metrics?forecast=off');

    await expect.poll(async () => (await drawn(page)).measured).toBe(360);
    expect(await drawn(page)).toMatchObject({
        expected: 0,
        band: 0,
        runs: ['run-slow', 'run-calm'],
    });
    await expect(page.locator('[data-legend="service"]')).toHaveText('measured');
    await expect(page.getByTestId('service-heading')).toHaveText(
        /^The last reading is [\d.]+ ms\.$/,
    );
    await expect(page.getByTestId('service-model')).toHaveCount(0);
    const horizons = asked
        .filter((url) => url.pathname.startsWith('/api/forecast'))
        .map((url) => url.searchParams.get('horizon'));
    expect(horizons).toEqual(['0']);

    const show = page.getByRole('switch', { name: 'Show forecast' });
    await expect(show).not.toBeChecked();
    await show.press('Space');
    await expect.poll(async () => (await drawn(page)).expected).toBe(112);
});

test('one sentence says who made the forecast, and never a code', async ({ page }) => {
    await open(page, '/metrics', {
        '/api/forecast': withForecast(NOW_MS, made('timestral')),
        '/api/forecast/runs': runBands(NOW_MS, made('timestral')),
    });
    const model = page.getByTestId('service-model');
    await expect(model).toHaveText('Forecast by Timestral, the forecast service.');

    await page.unrouteAll();
    const fallback = made('holt-winters', 'circuit_open');
    await open(page, '/metrics', {
        '/api/forecast': withForecast(NOW_MS, fallback),
        '/api/forecast/runs': runBands(NOW_MS, fallback),
    });
    await expect(model).toHaveText(
        'The forecast service did not answer, so the built-in model made this forecast.',
    );
    await expect(page.locator('main')).not.toContainText('circuit_open');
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
    await expect(page.getByTestId('service-model')).toHaveCount(0);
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
    await expect.poll(async () => (await drawn(page)).measured).toBe(360);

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
    expect((await drawn(page)).measured).toBe(360);

    await page.unrouteAll();
    await open(page, '/metrics', { '/api/metrics/services': refusal(500) });
    await expect(panel(page).getByRole('alert')).toContainText('Failed to read the services');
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
});

test('the Overview has one line when something needs attention, and none when not', async ({
    page,
}) => {
    await open(page, '/', { '/api/odd-behaviour': ODD });
    const line = page.getByTestId('attention');
    await expect(line).toContainText('orders is expected to reach its limit of 475 ms around');
    await expect(line).toContainText(', and 1 more.');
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
