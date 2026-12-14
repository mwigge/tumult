import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

// A learn lab opens the page of its run with its own address as `lab`.
// The page of the run then links back to the lab, and the link to the
// list of experiments stays.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const T0 = Date.UTC(2026, 11, 14, 9, 0, 0) * 1_000_000;

const run = {
    id: 'lab-run-1',
    name: 'lab chaos latency on the teaching API',
    started_ns: T0,
    duration_ns: 30_000_000_000,
    trace_id: null,
    target_system: 'teaching-api',
    target_technology: 'http',
    target_environment: 'lab',
    status: 'deviated',
    deviations: null,
    duration_ms: null,
    journal_only: true,
    faults: null,
    origin: 'automated',
    review_status: null,
};

async function mock(page: Page) {
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path === '/api/me') await route.fulfill({ json: me });
        else if (path === '/api/experiments/lab-run-1')
            await route.fulfill({ json: { experiment: run, spans: [], logs: [], metrics: [] } });
        else await route.fulfill({ status: 404, json: { error: 'not found' } });
    });
}

const lab = 'http://localhost:8088/chaos/';

test('the run of a lab links back to the lab', async ({ page }) => {
    await mock(page);
    await page.goto(`/experiments/lab-run-1?lab=${encodeURIComponent(lab)}`);

    await expect(page.locator('.page-head')).toContainText(run.name);
    const back = page.getByRole('link', { name: 'Back to the lab', exact: true });
    await expect(back).toHaveAttribute('href', lab);
    await expect(page.getByRole('link', { name: '← experiments' })).toHaveAttribute(
        'href',
        '/experiments',
    );
    // On a phone the link fits: the page does not scroll sideways.
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(back).toBeVisible();
    await expect
        .poll(() => page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth))
        .toBeLessThanOrEqual(0);
});

test('a run page with no lab, or with another site as lab, has no link back', async ({ page }) => {
    await mock(page);
    for (const query of ['', `?lab=${encodeURIComponent('https://example.com/chaos/')}`]) {
        await page.goto(`/experiments/lab-run-1${query}`);
        await expect(page.locator('.page-head')).toContainText(run.name);
        await expect(page.getByRole('link', { name: 'Back to the lab' })).toHaveCount(0);
    }
});
