import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import {
    COMPLIANCE_SCORE,
    COMPLIANCE_SCORE_LINE,
    RESILIENCE_SCORE,
    RESILIENCE_SCORE_LINE,
} from '../src/lib/score-names';
import { suggestionList } from './alerts-data';
import { installChartHooks } from './charts';
import { tabTo } from './keyboard';

// The API is mocked. The coverage and the objectives are tables, read as a
// person reads them; the trend renders to canvas, so it is asserted through
// the option mirrored at window.__tumultCharts.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const risk = (id: string, rank: number, severity: string, title: string, rule: string) => ({
    id,
    rule,
    severity,
    rank,
    title,
    detail: `${title} detail`,
    target: 'database',
    environment: 'demo',
    subject: 'database',
    recommended_kind: rule === 'discipline_gap' ? 'robustness' : null,
    evidence: [],
    suppression: null,
});

const KINDS = ['chaos', 'performance', 'robustness', 'security'];

const LAST_RUN_NS = (Date.now() - 3 * 86_400_000) * 1e6;

// The same target tested in two environments is two rows.
const coverageRow = (environment: string, covered: string | null) => ({
    target: 'database',
    environment,
    criticality: null,
    cells: KINDS.map((kind) => ({
        kind,
        status: kind === covered ? 'covered' : 'missing',
        runs: kind === covered ? 2 : 0,
        last_run_ns: kind === covered ? LAST_RUN_NS : null,
    })),
});

const coverage = {
    kinds: KINDS,
    targets: [coverageRow('demo', 'chaos'), coverageRow('staging', null)],
    portfolio: KINDS.map((kind) => ({
        kind,
        covered: kind === 'chaos' ? 1 : 0,
        stale: 0,
        missing: kind === 'chaos' ? 0 : 1,
        ratio: kind === 'chaos' ? 1 : 0,
    })),
};

const risks = [
    risk('r_1', 80, 'high', 'Latest chaos run failed', 'latest_run_failed'),
    risk('r_2', 60, 'high', 'No disaster recovery evidence', 'discipline_gap'),
    risk('r_3', 20, 'low', 'Definition never ran', 'never_run_definition'),
];

test.beforeEach(async ({ page }) => {
    // Charts mirror their option only where a test installed the registry.
    await installChartHooks(page);
});

test('resilience opens with ranked risks, coverage gaps and the score', async ({ page }) => {
    const posted: unknown[] = [];
    let suppressed = false;
    await page.route('**/api/**', async (route) => {
        const req = route.request();
        const path = new URL(req.url()).pathname;
        let body: unknown = {};
        let status = 200;
        if (path === '/api/me') body = me;
        else if (path === '/api/posture')
            body = {
                as_of_ns: 1,
                posture: {
                    score: 62.5,
                    band: 'fair',
                    targets: [
                        {
                            target: 'database',
                            environment: 'demo',
                            criticality: null,
                            score: 62.5,
                            band: 'fair',
                            components: {
                                nfr: null,
                                coverage: 14.3,
                                freshness: 98,
                                recovery: null,
                            },
                        },
                    ],
                },
                summary: { total: 3, critical: 0, high: 2, medium: 0, low: 1, suppressed: 0 },
                coverage,
                top_risks: risks,
                nfrs: [
                    {
                        target: 'database',
                        environment: 'demo',
                        experiment: 'pg-failover',
                        nfr_id: 'p99_latency',
                        kind: 'latency',
                        state: 'met',
                        criticality: 'major',
                        threshold: 250,
                        observed: 180,
                        margin: 70,
                    },
                    {
                        target: 'database',
                        environment: 'demo',
                        experiment: 'pg-failover',
                        nfr_id: 'availability',
                        kind: 'availability',
                        state: 'breached',
                        criticality: 'blocking',
                        threshold: 99.9,
                        observed: 99.1,
                        margin: -0.8,
                    },
                ],
            };
        else if (path === '/api/otel/conformance')
            body = {
                as_of_ns: 1,
                range: '24h',
                contract: {
                    target: [
                        'resilience.target.system',
                        'resilience.target.technology',
                        'resilience.target.environment',
                    ],
                    spine: [
                        'ict.schema.version',
                        'ict.entity.id',
                        'ict.entity.tier',
                        'ict.entity.owner',
                    ],
                    recommended: ['resilience.target.component', 'service.version'],
                },
                summary: { services: 2, spine: 1, target: 0, none: 1, malformed_entity_ids: 1 },
                entity_id_pattern: '^[a-z][a-z0-9]*(-[a-z0-9]+)+$',
                malformed_entity_ids: [
                    {
                        service: 'legacy-batch',
                        entity_id: 'CF-0042',
                        spans: 12,
                        last_seen_ns: 1,
                        flagged_at_ingest: true,
                        reason: 'must start with a lower-case letter',
                    },
                ],
                services: [
                    {
                        service: 'checkout',
                        spans: 40,
                        last_seen_ns: 1,
                        level: 'spine',
                        missing: [],
                        keys: [],
                    },
                    {
                        service: 'legacy-batch',
                        spans: 12,
                        last_seen_ns: 1,
                        level: 'none',
                        missing: ['resilience.target.system', 'ict.entity.id'],
                        keys: [],
                    },
                ],
            };
        else if (path === '/api/scores/tree')
            body = {
                name: 'company',
                path: '',
                score: 62.5,
                band: 'fair',
                weight: 1,
                scored: 1,
                expected: 1,
                children: [],
                delta: 1.5,
                sparkline: [
                    [1, 58],
                    [2, 60],
                    [3, 62.5],
                ],
            };
        else if (path === '/api/alerts/suggestions') body = suggestionList([]);
        else if (path === '/api/risks')
            body = suppressed
                ? {
                      as_of_ns: 1,
                      risks: risks.slice(1),
                      suppressed: [
                          {
                              ...risks[0],
                              suppression: {
                                  risk_id: 'r_1',
                                  reason: 'known flake',
                                  actor: 'ops',
                                  at_ns: 1,
                                  expires_at_ns: null,
                              },
                          },
                      ],
                      summary: { total: 2, critical: 0, high: 1, medium: 0, low: 1, suppressed: 1 },
                      coverage,
                  }
                : {
                      as_of_ns: 1,
                      risks,
                      suppressed: [],
                      summary: { total: 3, critical: 0, high: 2, medium: 0, low: 1, suppressed: 0 },
                      coverage,
                  };
        else if (path === '/api/risks/r_1/suppress' && req.method() === 'POST') {
            posted.push(req.postDataJSON());
            suppressed = true;
            status = 201;
            body = {
                id: 's1',
                risk_id: 'r_1',
                reason: 'known flake',
                actor: 'ops',
                at_ns: 1,
                expires_at_ns: null,
                prev_hash: null,
                new_hash: 'h',
            };
        }
        await route.fulfill({
            status,
            contentType: 'application/json',
            body: JSON.stringify(body),
        });
    });

    await page.goto('/resilience');
    await expect(page.getByRole('heading', { level: 1, name: 'Resilience' })).toBeVisible();
    await expect(
        page.getByTestId('posture').getByRole('heading', { name: RESILIENCE_SCORE }),
    ).toBeVisible();
    // Each of the two scores says in one line what it measures.
    await expect(page.getByTestId('posture')).toContainText(RESILIENCE_SCORE_LINE);
    await expect(
        page.getByTestId('trend').getByRole('heading', { name: `${COMPLIANCE_SCORE}, 14d` }),
    ).toBeVisible();
    await expect(page.getByTestId('trend')).toContainText(COMPLIANCE_SCORE_LINE);
    const list = page.getByTestId('risks').locator('ol.risks > li');
    await expect(list).toHaveCount(3);
    await expect(list.nth(0)).toContainText('Latest chaos run failed');
    await expect(list.nth(1)).toContainText('next: run a robustness / dr test');
    await expect(
        list.nth(1).getByRole('link', { name: 'pick the fault yourself' }),
    ).toHaveAttribute('href', /^\/author\?target=/);
    await expect(page.getByTestId('posture')).toContainText('62.5');
    await expect(page.getByTestId('posture')).toContainText('fair');

    // The table of scores is in a frame: a border around it, a line between
    // its columns, a row header that names the target, and figures that
    // end on one edge.
    const frame = page.getByTestId('posture').locator('.table-frame');
    await expect(frame).toHaveCSS('border-top-style', 'solid');
    const scores = frame.getByRole('table', { name: `${RESILIENCE_SCORE} by target` });
    await expect(scores.getByRole('rowheader', { name: 'database' })).toBeVisible();
    const coverageCell = scores.getByRole('cell', { name: '14', exact: true });
    await expect(coverageCell).toHaveCSS('text-align', 'right');
    await expect(coverageCell).toHaveCSS('border-left-style', 'solid');
    await expect(
        page.getByTestId('conformance').locator('.table-frame').getByRole('table'),
    ).toHaveAccessibleName('Telemetry contract by service');

    // Every chart is an image with a name a screen reader can say.
    const named = page.locator('[data-chart]');
    expect(await named.count()).toBeGreaterThanOrEqual(1);
    for (const chart of await named.all()) {
        await expect(chart).toHaveAttribute('role', 'img');
        await expect(chart).toHaveAttribute('aria-label', /\S/);
    }

    // The trend carries the sparkline, under the name of the score it draws.
    const trendPoints = await page.evaluate((name) => {
        const w = window as Window & { __tumultCharts?: Record<string, unknown> };
        const trend = w.__tumultCharts?.trend as
            { series?: { name?: string; data?: unknown[] }[] } | undefined;
        return trend?.series?.find((s) => s.name === name)?.data?.length ?? -1;
    }, COMPLIANCE_SCORE);
    expect(trendPoints).toBe(3);

    // The telemetry contract panel lists each service with its level and gaps.
    const contract = page.getByTestId('conformance');
    await expect(contract.locator('tbody tr')).toHaveCount(2);
    await expect(contract).toContainText('legacy-batch');
    await expect(contract).toContainText('resilience.target.system, ict.entity.id');
    await expect(contract.locator('tbody tr').nth(0)).toContainText('spine');
    // A malformed ict.entity.id is listed as received, never repaired.
    const malformed = page.getByTestId('malformed-ids');
    await expect(malformed).toContainText('1 malformed ict.entity.id');
    await expect(malformed).toContainText('CF-0042');
    await expect(malformed).toContainText('must start with a lower-case letter');

    // Accepting a finding posts the reason and the list refreshes.
    await list.nth(0).getByRole('button', { name: 'accept' }).click();
    await list.nth(0).getByPlaceholder('reason (why this is accepted)').fill('known flake');
    await list.nth(0).getByPlaceholder('your name').fill('ops');
    await list.nth(0).getByRole('button', { name: 'Accept', exact: true }).click();
    await expect(page.getByTestId('risks').locator('ol.risks > li')).toHaveCount(2);
    expect(posted).toEqual([{ reason: 'known flake', expires_in_days: 30, actor: 'ops' }]);
    await page.getByRole('button', { name: '1 suppressed' }).click();
    await expect(page.getByTestId('risks')).toContainText('known flake');
});

/** The Resilience page with the findings `findings`, for `who`. */
async function openWithFindings(page: Page, findings: unknown[], who: unknown = me) {
    const summary = { total: 4, critical: 0, high: 0, medium: 4, low: 0, suppressed: 0 };
    const posture = { score: 50, band: 'fair', targets: [] };
    const bodies: Record<string, unknown> = {
        '/api/me': who,
        '/api/posture': { as_of_ns: 1, posture, summary, coverage, top_risks: [], nfrs: [] },
        '/api/risks': { as_of_ns: 1, risks: findings, suppressed: [], summary, coverage },
    };
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path.endsWith('/recommend'))
            await route.fulfill({ status: 422, json: { error: 'tc is missing' } });
        else if (bodies[path] === undefined)
            await route.fulfill({ status: 404, json: { error: 'not found' } });
        else await route.fulfill({ json: bodies[path] });
    });
    await page.goto('/resilience');
    return page.getByTestId('risks').locator('ol.risks > li');
}

const WHY = 'no robustness test fits ledger: no registered experiment names it as its target';
const TO_DO = 'Tumult does not know ledger yet.';
const noTest = { can_make: false, why_not: WHY, what_to_do: TO_DO };
const MIXED = [
    { ...risk('r_1', 80, 'high', 'ledger has a gap', 'discipline_gap'), test: noTest },
    {
        ...risk('r_2', 60, 'high', 'database has a gap', 'discipline_gap'),
        test: { can_make: true },
    },
    {
        ...risk('r_3', 20, 'low', 'drill has never run', 'never_run_definition'),
        target: null,
        test: { can_make: true },
    },
    { ...risk('r_4', 10, 'low', 'a tabletop is late', 'manual_exercise_overdue'), test: noTest },
];

test('of a long list of risks the page shows the first 15, and all of them on request', async ({
    page,
}) => {
    const many = Array.from({ length: 40 }, (_, i) =>
        risk(`r_${i}`, 90 - i, 'medium', `gap ${i}`, 'discipline_gap'),
    );
    const list = await openWithFindings(page, many);
    await expect(list).toHaveCount(15);
    await expect(list.first()).toContainText('gap 0');
    await page.getByRole('button', { name: 'Show all 40 risks' }).click();
    await expect(list).toHaveCount(40);
    await page.getByRole('button', { name: 'Show the first 15 risks' }).click();
    await expect(list).toHaveCount(15);
});

test('make this test is offered only where Tumult can make one, and else one line says what to do', async ({
    page,
}) => {
    const list = await openWithFindings(page, MIXED);
    await expect(list).toHaveCount(4);
    await expect(list.locator('.title')).toHaveText(MIXED.map((r) => r.title));
    const make = (at: number) => list.nth(at).getByRole('button', { name: 'make this test' });
    const pick = (at: number) =>
        list.nth(at).getByRole('link', { name: 'pick the fault yourself' });

    // Tumult can not make it: one short line, and the whole reason on request.
    await expect(make(0)).toHaveCount(0);
    await expect(pick(0)).toBeVisible();
    await expect(list.nth(0)).toContainText(TO_DO);
    await expect(page.getByText(WHY)).toBeHidden();
    await list.nth(0).getByText('why', { exact: true }).click();
    await expect(page.getByText(WHY)).toBeVisible();

    await expect(make(1)).toBeVisible();
    await expect(pick(1)).toBeVisible();
    await expect(list.nth(1)).not.toContainText('why');

    // A registered experiment that never ran has no target to pick a fault for.
    await expect(make(2)).toBeVisible();
    await expect(pick(2)).toHaveCount(0);

    // A finding that asks for no test says nothing of one.
    await expect(make(3)).toHaveCount(0);
    await expect(list.nth(3)).not.toContainText(TO_DO);

    // What only the press finds out is still said.
    await make(2).click();
    await expect(list.nth(2).getByTestId('test-not-made')).toContainText('tc is missing');
});

test('a viewer reads the findings and is offered no test', async ({ page }) => {
    const viewer = { ...me, auth_required: true, username: 'vera', role: 'viewer' };
    const list = await openWithFindings(
        page,
        MIXED.map((r) => ({ ...r, test: undefined })),
        viewer,
    );
    await expect(list.nth(1)).toContainText('next: run a robustness / dr test');
    await expect(list.getByRole('button', { name: 'make this test' })).toHaveCount(0);
    await expect(list.getByRole('link', { name: 'pick the fault yourself' })).toHaveCount(0);
});

type Cell = { status: string; runs: number; last_run_ns: number | null };

/** The Resilience page with the coverage `targets` and the objectives `nfrs`. */
async function openWithTables(
    page: Page,
    targets: { target: string; cells: Cell[] }[],
    nfrs: unknown[] = [],
) {
    const summary = { total: 0, critical: 0, high: 0, medium: 0, low: 0, suppressed: 0 };
    const rows = targets.map(({ target, cells }) => ({
        target,
        environment: 'demo',
        criticality: null,
        cells: cells.map((cell, i) => ({ kind: KINDS[i], ...cell })),
    }));
    const portfolio = KINDS.map((kind, i) => {
        const covered = rows.filter((row) => row.cells[i].status === 'covered').length;
        return { kind, covered, stale: 0, missing: 0, ratio: covered / rows.length };
    });
    const matrix = { kinds: KINDS, targets: rows, portfolio };
    const posture = { score: 50, band: 'fair', targets: [] };
    const bodies: Record<string, unknown> = {
        '/api/me': me,
        '/api/posture': { as_of_ns: 1, posture, summary, coverage: matrix, top_risks: [], nfrs },
        '/api/risks': { as_of_ns: 1, risks: [], suppressed: [], summary, coverage: matrix },
    };
    await page.route('**/api/**', async (route) => {
        const body = bodies[new URL(route.request().url()).pathname];
        if (body === undefined) await route.fulfill({ status: 404, json: { error: 'not found' } });
        else await route.fulfill({ json: body });
    });
    await page.goto('/resilience');
}

const COVERED: Cell = { status: 'covered', runs: 2, last_run_ns: LAST_RUN_NS };
const STALE: Cell = {
    status: 'stale',
    runs: 1,
    last_run_ns: (Date.now() - 45 * 86_400_000) * 1e6,
};
const MISSING: Cell = { status: 'missing', runs: 0, last_run_ns: null };
const coverageTable = (page: Page) =>
    page.getByRole('table', { name: 'Test coverage by target and kind of test' });

test('the coverage is a table that says each state in a word and a sign, with the last run', async ({
    page,
}) => {
    await openWithTables(page, [
        { target: 'database', cells: [COVERED, STALE, COVERED, MISSING] },
        { target: 'queue', cells: [COVERED, MISSING, MISSING, MISSING] },
    ]);
    const table = coverageTable(page);
    await expect(table.getByRole('columnheader')).toHaveText([
        'Target',
        'chaos',
        'load / performance',
        'robustness / dr',
        'security',
    ]);
    await expect(table.getByTestId('coverage-share').getByRole('cell')).toHaveText([
        '2 of 2',
        '0 of 2',
        '1 of 2',
        '0 of 2',
    ]);
    // The target with most gaps is first.
    const rows = table.locator('tbody tr');
    await expect(rows.getByRole('rowheader')).toHaveText(['queue', 'database']);
    const cells = rows.nth(1).getByRole('cell');
    await expect(cells).toHaveText([
        /^✓\s*covered\s*3d ago, 2\s+runs$/,
        /^▲\s*stale\s*45d ago, 1\s+run$/,
        /^✓\s*covered\s*3d ago, 2\s+runs$/,
        /^×\s*missing\s*$/,
    ]);
    // A screen reader hears the word and not the sign.
    await expect(cells.nth(3)).toMatchAriaSnapshot('- cell "missing"');
    await expect(page.getByText('stale: the last run is older than 30 days.')).toBeVisible();
    // The old pictures are gone.
    await expect(page.locator('[data-chart^="coverage"]')).toHaveCount(0);

    // A line stands on every side of every cell.
    for (const cell of [cells.nth(0), cells.nth(3), rows.nth(0).getByRole('cell').nth(1)]) {
        await expect(cell).toHaveCSS('border-top-style', 'solid');
    }
    await expect(cells.nth(1)).toHaveCSS('border-left-style', 'solid');
});

test('a coverage of 20 targets shows all of them, so no button hides a few rows', async ({
    page,
}) => {
    const targets = Array.from({ length: 20 }, (_, i) => ({
        target: `target-${i}`,
        cells: [COVERED, MISSING, MISSING, COVERED],
    }));
    await openWithTables(page, targets);
    await expect(coverageTable(page).locator('tbody tr')).toHaveCount(20);
    await expect(page.getByRole('button', { name: /targets$/ })).toHaveCount(0);
});

test('a coverage of 100 targets shows the 15 with most gaps, and all of them on request', async ({
    page,
}) => {
    const targets = Array.from({ length: 100 }, (_, i) => ({
        target: `target-${String(i).padStart(3, '0')}`,
        cells: [COVERED, MISSING, MISSING, i === 99 ? MISSING : COVERED],
    }));
    await openWithTables(page, targets);
    const rows = coverageTable(page).locator('tbody tr');
    await expect(rows).toHaveCount(15);
    await expect(rows.first().getByRole('rowheader')).toHaveText('target-099');
    const all = page.getByRole('button', { name: 'Show all 100 targets' });
    await expect(all).toHaveAttribute('aria-expanded', 'false');
    await all.press('Enter');
    await expect(rows).toHaveCount(100);
    await page.getByRole('button', { name: 'Show the first 15 targets' }).click();
    await expect(rows).toHaveCount(15);
});

test('on a phone the coverage table scrolls in its frame and keeps the target in view', async ({
    page,
}) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await openWithTables(page, [{ target: 'database', cells: [COVERED, STALE, COVERED, MISSING] }]);
    const table = coverageTable(page);
    const name = table.getByRole('rowheader', { name: 'database' });
    const before = await name.boundingBox();
    // The keyboard reaches the frame, so the arrow keys scroll it.
    await tabTo(page, table.locator('..'));
    await table.locator('..').evaluate((frame) => frame.scrollTo({ left: 1000 }));
    await expect(table.getByRole('cell', { name: 'missing' })).toBeInViewport({ ratio: 1 });
    expect((await name.boundingBox())?.x).toBe(before?.x);
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(390);
});

test('the objectives are a table with the verdict in words and the margin as a number', async ({
    page,
}) => {
    const objective = (nfr_id: string, state: string, change: object = {}) => ({
        target: 'ledger',
        environment: 'prod',
        experiment: 'failover',
        nfr_id,
        kind: 'rto',
        state,
        criticality: 'blocking',
        threshold: 0.1 + 0.2,
        observed: 2.5174061799999996,
        margin: 0.30000000000000004 - 2.5174061799999996,
        ...change,
    });
    await openWithTables(
        page,
        [],
        [
            objective('p99', 'met', { threshold: 250, observed: 180, margin: 70 }),
            objective('errors', 'inconclusive', { observed: null, margin: null }),
            objective('rto', 'breached'),
        ],
    );
    const rows = page.getByRole('table', { name: 'Objectives by target' }).locator('tbody tr');
    await expect(rows.nth(0).getByRole('cell')).toHaveText([
        /^rto\s*failover$/,
        /^×\s*breached$/,
        '-2.217',
        '2.517',
        '0.3',
    ]);
    await expect(rows.nth(1).getByRole('cell').nth(1)).toHaveText(/^\?\s*no verdict$/);
    await expect(rows.nth(1).getByRole('cell').nth(2)).toHaveText('—');
    await expect(rows.nth(2).getByRole('cell').nth(1)).toHaveText(/^✓\s*met$/);
    await expect(rows.nth(2).getByRole('cell').nth(2)).toHaveText('+70');
    await expect(page.locator('[data-chart="nfr"]')).toHaveCount(0);
});

test('GIVEN an old /posture link WHEN it opens THEN it lands on /resilience with the query kept', async ({
    page,
}) => {
    // Only the session answers; the page shows its error for the rest.
    await page.route('**/api/**', (route) =>
        new URL(route.request().url()).pathname === '/api/me'
            ? route.fulfill({
                  status: 200,
                  contentType: 'application/json',
                  body: JSON.stringify(me),
              })
            : route.fulfill({ status: 503, contentType: 'application/json', body: '{}' }),
    );
    await page.goto('/posture?env=x');
    await expect(page).toHaveURL(/\/resilience\?env=x$/);
    await expect(page.getByRole('heading', { level: 1, name: 'Resilience' })).toBeVisible();
});
