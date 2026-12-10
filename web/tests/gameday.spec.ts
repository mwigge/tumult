import { expect, test } from '@playwright/test';

// The GameDay page launches its campaign into the environment the operator
// types, and finds the campaign by asking the run list for the runs of its
// GameDay, however many other runs came after it. The API is mocked.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const day = {
    id: 'gd-1',
    title: 'smoke campaign',
    description: null,
    tags: [],
    regulatory: null,
    scoring: { pass_threshold: 0.75, mttr_target_s: 30, recovery_required: true },
    experiments: [
        { path: 'a.toon', compliance_maps: [], registry_id: 'reg-a', name: 'step A' },
        { path: 'b.toon', compliance_maps: [], registry_id: 'reg-b', name: 'step B' },
    ],
    registered_at_ns: 1,
    registered_by: null,
};

function run(id: string, fields: Record<string, unknown>) {
    return {
        id,
        registry_id: 'reg-other',
        state: 'passed',
        gameday_id: null,
        params_json: null,
        experiment_id: null,
        rollback_status: null,
        error: null,
        queued_at_ns: 1,
        started_at_ns: null,
        ended_at_ns: null,
        definition_name: null,
        ...fields,
    };
}

const parent = run('camp-1', {
    registry_id: 'gd-1',
    state: 'running',
    params_json: { env: 'staging' },
    queued_at_ns: 10,
});
const child = run('child-1', { registry_id: 'reg-a', gameday_id: 'camp-1', queued_at_ns: 11 });
// The newest runs of the daemon: 50 runs of another experiment, none of
// them the campaign.
const newest = Array.from({ length: 50 }, (_, i) => run(`other-${i}`, { queued_at_ns: 100 + i }));

type Launch = { status: number; body: unknown };

/** Mocks `/api` and returns the run list queries and the launch bodies it saw. */
async function mockApi(
    page: import('@playwright/test').Page,
    opts: { campaigns: unknown[]; launch?: Launch; scoreboard?: unknown },
) {
    const seen = { lists: [] as URLSearchParams[], launches: [] as unknown[] };
    let campaigns = opts.campaigns;
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        const path = url.pathname;
        let status = 200;
        let body: unknown = {};
        if (path === '/api/me') body = me;
        else if (path === '/api/gamedays/gd-1') body = day;
        else if (path === '/api/gamedays/gd-1/scoreboard' && opts.scoreboard)
            body = opts.scoreboard;
        else if (path === '/api/gamedays/gd-1/runs' && route.request().method() === 'POST') {
            seen.launches.push(route.request().postDataJSON());
            const answer = opts.launch ?? {
                status: 202,
                body: { run_id: 'camp-1', state: 'queued', steps: 2 },
            };
            if (answer.status === 202) campaigns = [parent];
            ({ status, body } = answer);
        } else if (path === '/api/runs/camp-1')
            body = { run: parent, audit: [], approval: { request: null, decisions: [] } };
        else if (path === '/api/runs') {
            seen.lists.push(url.searchParams);
            const runs = url.searchParams.get('gameday_id')
                ? [child]
                : url.searchParams.get('registry_id') === 'gd-1'
                  ? campaigns
                  : newest;
            body = { count: runs.length, runs };
        }
        await route.fulfill({
            status,
            contentType: 'application/json',
            body: JSON.stringify(body),
        });
    });
    return seen;
}

test('the launch runs the campaign in the environment typed into the field', async ({ page }) => {
    const seen = await mockApi(page, { campaigns: [] });
    await page.goto('/gamedays/gd-1');

    const launch = page.getByRole('button', { name: 'Run GameDay' });
    await expect(launch).toBeDisabled();
    await page.getByLabel('Environment').fill('staging');
    await expect(page.getByText('The campaign runs in staging.')).toBeVisible();
    await launch.click();

    // The page follows the campaign of the answer to the runs of its steps.
    await expect(page.locator('.campaign')).toContainText('camp-1');
    await expect(page.locator('a[href="/runs/child-1"]')).toBeVisible();
    expect(seen.launches).toEqual([{ env: 'staging' }]);
    // It never looks for the campaign among the newest runs.
    for (const query of seen.lists) {
        expect(query.has('registry_id') || query.has('gameday_id'), String(query)).toBe(true);
    }
});

test('the head says that the MTTR target holds for a run with no RTO target', async ({ page }) => {
    await mockApi(page, { campaigns: [] });
    await page.goto('/gamedays/gd-1');

    // A run that sets its own rto_target_s is judged against that.
    await expect(page.locator('.page-head .sub')).toHaveText(
        '2 experiments · pass threshold 0.75 · MTTR target 30s for a run with no RTO target',
    );
});

test('the page finds its campaign by asking for the runs of its GameDay', async ({ page }) => {
    const seen = await mockApi(page, { campaigns: [parent] });
    await page.goto('/gamedays/gd-1');

    await expect(page.locator('.campaign')).toContainText('camp-1');
    await expect(page.locator('a[href="/runs/child-1"]')).toBeVisible();
    expect(seen.lists.some((query) => query.get('registry_id') === 'gd-1')).toBe(true);
});

test('a launch the server refuses shows the error with the environment', async ({ page }) => {
    await mockApi(page, {
        campaigns: [],
        launch: {
            status: 403,
            body: { error: 'execution is not bound to this environment and target' },
        },
    });
    await page.goto('/gamedays/gd-1');

    await page.getByLabel('Environment').fill('prod');
    await page.getByRole('button', { name: 'Run GameDay' }).click();

    await expect(page.locator('.state.error')).toHaveText(
        'Not allowed to run in prod: execution is not bound to this environment and target',
    );
});

// The scoreboard: what the daemon answers for two finished campaigns of the
// GameDay, the newer one gold and the best yet.

const TIERS = [
    { tier: 'gold', from: 0.9 },
    { tier: 'silver', from: 0.75 },
    { tier: 'bronze', from: 0.5 },
];

function achievement(id: string, title: string, earned: boolean) {
    return {
        id,
        title,
        how: `How to earn ${title}.`,
        earned,
        times: earned ? 1 : 0,
        first_run_id: earned ? 'camp-0' : null,
        first_at_ns: earned ? 5_000_000 : null,
    };
}

const scoreboard = {
    bar: 0.9,
    tiers: TIERS,
    best_run_id: 'camp-1',
    campaigns: [
        {
            run_id: 'camp-1',
            state: 'passed',
            queued_at_ns: 10,
            ended_at_ns: 20_000_000,
            env: 'staging',
            score: {
                overall: 1,
                pass_rate: 1,
                recovery_compliance: 1,
                load_impact_tolerance: 1,
                compliance_coverage: 1,
            },
            tier: 'gold',
            to_bar: 0,
            delta: 0.275,
            best: true,
            earned: ['clean-sweep', 'personal-best'],
            steps: [
                {
                    run_id: 'child-1',
                    experiment: 'step A',
                    state: 'passed',
                    verdict: 'pass',
                    recovery: 'within',
                    recovery_s: 4,
                    target_s: 30,
                    team: 'a-team',
                },
            ],
        },
        {
            run_id: 'camp-0',
            state: 'failed',
            queued_at_ns: 5,
            ended_at_ns: 5_000_000,
            env: 'staging',
            score: {
                overall: 0.725,
                pass_rate: 0.5,
                recovery_compliance: 0.5,
                load_impact_tolerance: 1,
                compliance_coverage: 1,
            },
            tier: 'bronze',
            to_bar: 0.175,
            delta: null,
            best: false,
            earned: ['first-gameday'],
            steps: [],
        },
    ],
    achievements: [
        achievement('first-gameday', 'First GameDay', true),
        achievement('clean-sweep', 'Clean sweep', true),
        achievement('personal-best', 'Personal best', true),
        achievement('regular', 'Regular', false),
    ],
};

test('the scoreboard shows the latest score, its medal, the change and the achievements', async ({
    page,
}) => {
    await mockApi(page, { campaigns: [], scoreboard });
    await page.goto('/gamedays/gd-1');

    const score = page.getByTestId('gameday-score');
    await expect(score).toContainText('1.00');
    await expect(score).toContainText('gold');
    await expect(score).toContainText('Best yet');
    await expect(score).toContainText('+0.28');
    await expect(score).toContainText('Over the bar: gold');
    await expect(score).toContainText('Recovery in time');
    await expect(page.getByText('Achievements — 3 of 4')).toBeVisible();
    await expect(page.getByTestId('achievement').filter({ hasText: 'Regular' })).toContainText(
        'How to earn Regular.',
    );
    // The history, newest first, with the medal and the achievements of each.
    const rows = page.getByTestId('campaign-row');
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText('Clean sweep, Personal best');
    await expect(rows.nth(1)).toContainText('0.72');
    await expect(rows.nth(1)).toContainText('bronze');
    await expect(rows.nth(1)).toContainText('First GameDay');
});

test('a GameDay with no finished campaign asks for the first score', async ({ page }) => {
    await mockApi(page, {
        campaigns: [],
        scoreboard: { ...scoreboard, campaigns: [], best_run_id: null },
    });
    await page.goto('/gamedays/gd-1');

    await expect(
        page.getByText('No score yet. Run the GameDay to set the first one'),
    ).toBeVisible();
    await expect(page.getByTestId('gameday-score')).toHaveCount(0);
});

test('the GameDays list shows each score and the team leaderboard', async ({ page }) => {
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        const body =
            path === '/api/me'
                ? me
                : path === '/api/gamedays'
                  ? {
                        count: 1,
                        gamedays: [
                            {
                                id: 'gd-1',
                                name: 'smoke campaign',
                                registered_at_ns: 1,
                                registered_by: null,
                            },
                        ],
                    }
                  : path === '/api/gamedays/board'
                    ? {
                          bar: 0.9,
                          tiers: TIERS,
                          points: { played: 1, passed: 2, recovered_in_time: 1 },
                          gamedays: [
                              {
                                  id: 'gd-1',
                                  name: 'smoke campaign',
                                  campaigns: 2,
                                  active: false,
                                  latest: {
                                      run_id: 'camp-1',
                                      overall: 0.8625,
                                      tier: 'silver',
                                      ended_at_ns: 2,
                                  },
                                  best: {
                                      run_id: 'camp-0',
                                      overall: 0.95,
                                      tier: 'gold',
                                      ended_at_ns: 1,
                                  },
                                  delta: -0.0875,
                                  achievements: 5,
                                  achievements_total: 8,
                              },
                          ],
                          teams: [
                              {
                                  rank: 1,
                                  team: 'a-team',
                                  gamedays: 1,
                                  steps: 2,
                                  passed: 2,
                                  failed: 0,
                                  recovered_in_time: 2,
                                  points: 8,
                              },
                              {
                                  rank: 2,
                                  team: 'b-team',
                                  gamedays: 1,
                                  steps: 2,
                                  passed: 1,
                                  failed: 1,
                                  recovered_in_time: 1,
                                  points: 5,
                              },
                          ],
                      }
                    : {};
        await route.fulfill({ contentType: 'application/json', body: JSON.stringify(body) });
    });
    await page.goto('/gamedays');

    const row = page.locator('tr', { hasText: 'smoke campaign' });
    await expect(row).toContainText('0.86');
    await expect(row).toContainText('silver');
    await expect(row).toContainText('0.95');
    await expect(row).toContainText('−0.09');
    await expect(row).toContainText('5/8');

    const board = page.getByTestId('leaderboard');
    await expect(board.locator('tbody tr')).toHaveCount(2);
    await expect(board.locator('tbody tr').nth(0)).toContainText('🥇');
    await expect(board.locator('tbody tr').nth(0)).toContainText('a-team');
    await expect(board.locator('tbody tr').nth(0)).toContainText('8');
    await expect(board.locator('tbody tr').nth(1)).toContainText('🥈');
    await expect(page.getByText('A step that comes to a verdict scores 1')).toBeVisible();
});
