import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { installChartHooks } from './charts';
import { dora, maturity, tree } from './dora-data';

// The panel of the twelve test types of DORA Art. 25(1) on the DORA view,
// on a wide screen and on a phone. The API is mocked.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const TYPES: [string, string, string][] = [
    ['vulnerability_scans', 'Vulnerability assessments and scans', 'security runs'],
    ['open_source_analysis', 'Open source analyses', 'left to other tools'],
    ['network_security', 'Network security assessments', 'left to other tools'],
    ['gap_analysis', 'Gap analyses', 'left to other tools'],
    ['physical_security', 'Physical security reviews', 'left to other tools'],
    [
        'questionnaires_scanning',
        'Questionnaires and scanning software solutions',
        'left to other tools',
    ],
    ['source_code_review', 'Source code reviews where feasible', 'left to other tools'],
    [
        'scenario_based',
        'Scenario-based tests',
        'chaos and dr runs; failover, drill, restore, backup, gameday and tabletop records',
    ],
    ['compatibility', 'Compatibility testing', 'left to other tools'],
    ['performance', 'Performance testing', 'performance and robustness runs'],
    ['end_to_end', 'End-to-end testing', 'left to other tools'],
    ['penetration', 'Penetration testing', 'pentest and tlpt records'],
];

const held: Record<string, [number, number]> = {
    scenario_based: [1, 0],
    performance: [1, 0],
    penetration: [0, 1],
};

const sourceOf = (runs: number, records: number) => {
    if (runs && records) return 'runs and records';
    if (runs) return 'runs';
    if (records) return 'records';
    return 'none';
};

const testTypes = {
    row: 'dora.art25.1',
    cite: 'Art. 25(1)',
    source_url: 'https://eur-lex.europa.eu/eli/reg/2022/2554/oj',
    window_days: 365,
    note: 'This view shows which test types of Art. 25(1) hold Tumult evidence. It is not a score: row dora.art25.1 still counts test disciplines.',
    catalogue: TYPES.map(([id, title, evidenced_by]) => ({
        id,
        title,
        run_kinds: [],
        exercise_types: [],
        evidenced_by,
    })),
    entity: TYPES.map(([id]) => {
        const [runs, records] = held[id] ?? [0, 0];
        return { id, runs, records, count: runs + records, source: sourceOf(runs, records) };
    }),
    functions: [],
};

async function mockApi(page: Page, withTypes = true) {
    await installChartHooks(page);
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        let body: unknown = {};
        if (url.pathname === '/api/me') body = me;
        else if (url.pathname === '/api/dora')
            body = {
                ...dora(url.searchParams.get('lei')),
                ...(withTypes ? { test_types: testTypes } : {}),
            };
        else if (url.pathname === '/api/maturity') body = maturity;
        else if (url.pathname === '/api/scores/tree') body = tree;
        await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify(body),
        });
    });
}

for (const width of [1440, 390]) {
    test(`the twelve test types show their count and source at ${width} px`, async ({ page }) => {
        await page.setViewportSize({ width, height: 900 });
        await mockApi(page);
        await page.goto('/scores?view=dora');
        const panel = page.getByTestId('dora-test-types');
        await expect(panel.getByRole('table', { name: 'Art. 25(1) test types' })).toBeVisible();
        await expect(panel.locator('tbody tr')).toHaveCount(12);
        await expect(panel).toContainText('3 of 12 types hold evidence in the last 365 days');
        const scenario = panel.locator('tr[data-test-type="scenario_based"]');
        await expect(scenario.locator('td').first()).toHaveText('1');
        await expect(scenario.locator('.badge.ok')).toHaveText('runs');
        const pentest = panel.locator('tr[data-test-type="penetration"]');
        await expect(pentest.locator('.badge.ok')).toHaveText('records');
        const open = panel.locator('tr[data-test-type="open_source_analysis"]');
        await expect(open).toContainText('left to other tools');
        await expect(open.locator('.badge.neutral')).toHaveText('none');
        await expect(panel).toContainText('It is not a score');

        const fit = await panel.evaluate((box) => ({
            page: document.documentElement.scrollWidth - window.innerWidth,
            panel: box.scrollWidth - box.clientWidth,
        }));
        expect(fit.page, 'the page scrolls sideways by this many pixels').toBeLessThanOrEqual(0);
        expect(
            fit.panel,
            'the table scrolls inside the panel by this many pixels',
        ).toBeLessThanOrEqual(0);
    });
}

test('a daemon that sends no test types shows no test type panel', async ({ page }) => {
    await mockApi(page, false);
    await page.goto('/scores?view=dora');
    await expect(page.getByTestId('dora-readiness')).toBeVisible();
    await expect(page.getByTestId('dora-test-types')).toHaveCount(0);
});
