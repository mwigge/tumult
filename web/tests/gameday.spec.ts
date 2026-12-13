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

test('the scoreboard says which campaign ran from the command line', async ({ page }) => {
    const [newer, older] = scoreboard.campaigns;
    await mockApi(page, {
        campaigns: [],
        scoreboard: {
            ...scoreboard,
            campaigns: [
                { ...newer, env: null, source: 'cli' },
                { ...older, source: 'daemon' },
            ],
        },
    });
    await page.goto('/gamedays/gd-1');

    await expect(page.getByTestId('gameday-score')).toContainText('· CLI ·');
    // The columns: campaign, ended, environment, source.
    const rows = page.getByTestId('campaign-row');
    await expect(rows.nth(0).locator('td').nth(2)).toHaveText('—');
    await expect(rows.nth(0).locator('td').nth(3)).toHaveText('CLI');
    await expect(rows.nth(1).locator('td').nth(2)).toHaveText('staging');
    await expect(rows.nth(1).locator('td').nth(3)).toHaveText('daemon');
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

test('a campaign that stopped shows its scaled score and medal with where it stopped', async ({
    page,
}) => {
    const [gold, bronze] = scoreboard.campaigns;
    // Two of three steps ran, each in full: 1.0 times 2/3.
    const stopped = {
        ...bronze,
        run_id: 'camp-2',
        state: 'aborted',
        ended_at_ns: 30_000_000,
        score: { ...gold.score, overall: 2 / 3, load_impact_tolerance: null },
        reached: 2 / 3,
        tier: 'bronze',
        stopped: 'stopped after 2 of 3 steps',
        to_bar: 0.9 - 2 / 3,
        delta: 2 / 3 - 1,
        earned: [],
    };
    await mockApi(page, {
        campaigns: [],
        scoreboard: { ...scoreboard, campaigns: [stopped, gold, bronze] },
    });
    await page.goto('/gamedays/gd-1');

    const score = page.getByTestId('gameday-score');
    await expect(score).toContainText('0.67');
    await expect(score).toContainText('bronze');
    await expect(score).toContainText('stopped after 2 of 3 steps');
    await expect(score).toContainText('0.08 to silver');
    const rows = page.getByTestId('campaign-row');
    await expect(rows.nth(0)).toContainText('bronze');
    await expect(rows.nth(0)).toContainText('stopped after 2 of 3 steps');
    await expect(rows.nth(1)).not.toContainText('stopped');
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
                                  sources: ['cli', 'daemon'],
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
    // Its campaigns ran from the command line and in the daemon.
    await expect(row).toContainText('CLI, daemon');

    const board = page.getByTestId('leaderboard');
    await expect(board.locator('tbody tr')).toHaveCount(2);
    await expect(board.locator('tbody tr').nth(0)).toContainText('🥇');
    await expect(board.locator('tbody tr').nth(0)).toContainText('a-team');
    await expect(board.locator('tbody tr').nth(0)).toContainText('8');
    await expect(board.locator('tbody tr').nth(1)).toContainText('🥈');
    await expect(page.getByText('A step that comes to a verdict scores 1')).toBeVisible();
});

test('the GameDays list shows the scaled score of a campaign that stopped and where', async ({
    page,
}) => {
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        // 0.90 for its steps, times the 2 of 3 steps that ran.
        const latest = {
            run_id: 'day-1',
            overall: 0.6,
            tier: 'bronze',
            stopped: 'stopped after 2 of 3 steps',
            ended_at_ns: 2,
        };
        const body =
            path === '/api/me'
                ? me
                : path === '/api/gamedays'
                  ? {
                        count: 1,
                        gamedays: [{ id: 'gd-1', name: 'smoke campaign', registered_at_ns: 1 }],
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
                                  campaigns: 1,
                                  sources: ['cli'],
                                  active: false,
                                  latest,
                                  best: null,
                                  delta: null,
                                  achievements: 0,
                                  achievements_total: 8,
                              },
                          ],
                          teams: [],
                      }
                    : {};
        await route.fulfill({ contentType: 'application/json', body: JSON.stringify(body) });
    });
    await page.goto('/gamedays');

    const row = page.locator('tr', { hasText: 'smoke campaign' });
    await expect(row).toContainText('0.60');
    await expect(row).toContainText('bronze');
    await expect(row).toContainText('stopped after 2 of 3 steps');
    await expect(row).toContainText('CLI');
});

// Planning a GameDay: the form writes the GameDay with its targets and the
// plan of its day, and registers it with the TOON of each experiment.

test('the planner registers the GameDay with its targets and the plan of its day', async ({
    page,
}) => {
    let registered: { toon: string; experiments: Record<string, string> } | null = null;
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        let body: unknown = {};
        if (path === '/api/me') body = me;
        else if (path === '/api/gamedays') body = { count: 0, gamedays: [] };
        else if (path === '/api/registry')
            body = {
                count: 2,
                definitions: [
                    {
                        id: 'reg-a',
                        name: 'queue loss',
                        content_hash: 'a',
                        registered_at_ns: 1,
                        registered_by: null,
                    },
                    {
                        id: 'reg-b',
                        name: 'cache stampede',
                        content_hash: 'b',
                        registered_at_ns: 1,
                        registered_by: null,
                    },
                ],
            };
        else if (path.startsWith('/api/registry/'))
            body = { definition: { id: path.split('/').pop(), definition_toon: `title: ${path}` } };
        else if (path === '/api/gamedays/validate') {
            registered = route.request().postDataJSON();
            body = { valid: true, gameday_registry_id: 'gd-new', experiments: [] };
        } else if (path === '/api/gamedays/gd-new') body = { ...day, id: 'gd-new' };
        await route.fulfill({ contentType: 'application/json', body: JSON.stringify(body) });
    });
    await page.goto('/gamedays');

    const submit = page.getByRole('button', { name: 'Register the GameDay' });
    await expect(submit).toBeDisabled();
    await expect(page.getByText('Pick at least one experiment.')).toBeVisible();
    await expect(page.getByTestId('plan-medals')).toContainText('gold from 0.90');
    await expect(page.getByTestId('run-sheet')).toContainText('Before the day');

    await page.getByLabel('Title').fill('Q1 drill');
    await page.getByLabel('Goal of the day').fill('Can checkout take orders?');
    await page.getByRole('combobox', { name: 'Experiment', exact: true }).selectOption('reg-b');
    await page.getByRole('button', { name: 'Add step' }).click();
    await page.getByRole('combobox', { name: 'Experiment', exact: true }).selectOption('reg-a');
    await page.getByRole('button', { name: 'Add step' }).click();
    await page.getByRole('button', { name: 'Move queue loss up' }).click();
    await page.getByLabel('Pass threshold (share of steps that must pass)').fill('0.8');
    await page.getByLabel('Starts').fill('2026-12-17T09:00');
    await page.getByLabel('Where').fill('Room 4');
    await page.getByRole('combobox', { name: 'Medal to aim for' }).selectOption('silver');
    await page.getByLabel('Teams that play, comma separated').fill('runtime-team, data-team');
    await page.getByLabel('Who is facilitator').fill('Morgan');

    await expect(page.getByTestId('plan-toon')).toContainText('aim: "silver"', {
        useInnerText: false,
    });
    await submit.click();
    await expect(page).toHaveURL(/\/gamedays\/gd-new$/);

    expect(registered).not.toBeNull();
    const sent = registered as unknown as { toon: string; experiments: Record<string, string> };
    expect(Object.keys(sent.experiments)).toEqual(['1-queue-loss.toon', '2-cache-stampede.toon']);
    expect(sent.experiments['1-queue-loss.toon']).toBe('title: /api/registry/reg-a');
    expect(sent.toon).toContain('title: "Q1 drill"');
    expect(sent.toon).toContain('  - path: "1-queue-loss.toon"');
    expect(sent.toon).toContain('  pass_threshold: 0.8');
    expect(sent.toon).toMatch(/starts_at: "2026-12-17T09:00:00[+-]\d\d:\d\d"/);
    expect(sent.toon).toContain('  duration_min: 120');
    expect(sent.toon).toContain('  location: "Room 4"');
    expect(sent.toon).toContain('  teams[2]: "runtime-team", "data-team"');
    // Only the role with someone in it.
    expect(sent.toon).toContain('  roles[1]:\n    - role: "facilitator"\n      who: "Morgan"');
    expect(sent.toon).toContain('  agenda[4]:');
});

test('the GameDay page shows the plan of its day', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-12-10T12:00:00+01:00'));
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        const body =
            path === '/api/me'
                ? me
                : path === '/api/gamedays/gd-1'
                  ? {
                        ...day,
                        plan: {
                            starts_at: '2026-12-17T09:00:00+01:00',
                            duration_min: 120,
                            location: 'Room 4',
                            aim: 'gold',
                            teams: ['runtime-team', 'data-team'],
                            roles: [{ role: 'facilitator', who: 'Morgan' }],
                            agenda: [
                                { at_min: 0, title: 'Briefing' },
                                { at_min: 100, title: 'Debrief' },
                            ],
                        },
                    }
                  : path === '/api/runs'
                    ? { count: 0, runs: [] }
                    : {};
        await route.fulfill({ contentType: 'application/json', body: JSON.stringify(body) });
    });
    await page.goto('/gamedays/gd-1');

    const plan = page.getByTestId('gameday-day');
    await expect(plan).toContainText('in 7 days');
    await expect(plan).toContainText('Room 4');
    await expect(plan).toContainText('gold');
    await expect(plan).toContainText('runtime-team vs data-team');
    await expect(plan).toContainText('facilitator Morgan');
    await expect(plan.getByRole('list', { name: 'Agenda' }).getByRole('listitem')).toHaveCount(2);
    await expect(plan).toContainText('Debrief');
});
