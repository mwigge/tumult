// The pictures of the GameDays of 3.1.0 in the README, the landing page
// and docs/reference/kronika-pages.md: the GameDays list with each score
// and the team leaderboard, Plan a GameDay filled in, and the page of one
// GameDay with the plan of its day and its scoreboard. One campaign ran
// from the command line and stopped after two of its three steps. On the
// mocked pages of the style snapshot, light theme, 1440 px wide. Run with
// `npm run shots:gamedays` in web/.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { NOW_MS, PAGES, serve } from '../tests/style-snapshot-pages';
import type { SnapshotPage } from '../tests/style-snapshot-pages';

const OUT =
    process.env.SHOTS_OUT ??
    fileURLToPath(new URL('../../docs/images/3.0/screenshots/', import.meta.url));
const PAD = 12;
const MINUTE_NS = 60_000_000_000;
const HOUR_NS = 60 * MINUTE_NS;
const DAY_NS = 24 * HOUR_NS;
const NOW_NS = NOW_MS * 1_000_000;

// A tall window, so that every part of a picture is on the screen at once.
test.use({
    viewport: { width: 1440, height: 2400 },
    deviceScaleFactor: 2,
    locale: 'en-GB',
    timezoneId: 'Europe/Stockholm',
});

function named(name: string): SnapshotPage {
    const found = PAGES.find((p) => p.name === name);
    if (!found) throw new Error(`no mocked page ${name}`);
    return found;
}

/** Open a mocked page in the light theme, with some answers laid over its own. */
async function open(page: Page, target: SnapshotPage, api: SnapshotPage['api'] = {}) {
    await page.addInitScript(() => localStorage.setItem('tumult.theme', 'light'));
    await page.clock.setFixedTime(NOW_MS);
    const missing = await serve(page, { ...target, api: { ...target.api, ...api } });
    await page.goto(target.path);
    if (target.heading) await expect(page.locator('h1').first()).toContainText(target.heading);
    return missing;
}

/** The panel whose title is `title`. */
function panel(page: Page, title: string): Locator {
    return page.locator('.panel').filter({ has: page.locator('h2', { hasText: title }) });
}

/** A picture of the box around `parts`, with a margin. */
async function crop(page: Page, file: string, parts: Locator[]) {
    const boxes = [];
    for (const part of parts) {
        await expect(part).toBeVisible();
        const box = await part.boundingBox();
        if (!box) throw new Error(`${file}: a part has no box`);
        boxes.push(box);
    }
    const x = Math.max(0, Math.min(...boxes.map((b) => b.x)) - PAD);
    const y = Math.max(0, Math.min(...boxes.map((b) => b.y)) - PAD);
    const right = Math.max(...boxes.map((b) => b.x + b.width)) + PAD;
    const bottom = Math.max(...boxes.map((b) => b.y + b.height)) + PAD;
    await page.screenshot({
        path: join(OUT, file),
        clip: { x, y, width: right - x, height: bottom - y },
        animations: 'disabled',
    });
}

const TIERS = [
    { tier: 'gold', from: 0.9 },
    { tier: 'silver', from: 0.75 },
    { tier: 'bronze', from: 0.5 },
];

const registry = {
    count: 3,
    definitions: [
        ['reg-a', 'api-worker freeze'],
        ['reg-b', 'message-queue loss'],
        ['reg-c', 'payments-db failover'],
    ].map(([id, name]) => ({
        id,
        name,
        content_hash: id,
        registered_at_ns: NOW_NS - 7 * DAY_NS,
        registered_by: 'operator',
    })),
};

const entries = [
    ['gd-1', 'Q4 checkout drill', 6],
    ['gd-2', 'Payments failover', 3],
    ['gd-3', 'Kafka broker loss', 1],
].map(([id, name, days]) => ({
    id,
    name,
    content_hash: id,
    registered_at_ns: NOW_NS - Number(days) * DAY_NS,
    registered_by: 'operator',
}));

// The scores of the list: one GameDay gold and its best, one that stopped
// after two of its three steps, and one that is planned and not run yet.
const board = {
    bar: 0.9,
    tiers: TIERS,
    points: { played: 1, passed: 2, recovered_in_time: 1 },
    gamedays: [
        {
            id: 'gd-1',
            name: 'Q4 checkout drill',
            starts_at: '2026-11-19T09:00:00+01:00',
            aim: 'gold',
            campaigns: 3,
            sources: ['cli', 'daemon'],
            active: false,
            latest: {
                run_id: 'camp-3',
                overall: 0.9167,
                tier: 'gold',
                ended_at_ns: NOW_NS - HOUR_NS,
            },
            best: {
                run_id: 'camp-3',
                overall: 0.9167,
                tier: 'gold',
                ended_at_ns: NOW_NS - HOUR_NS,
            },
            delta: 0.9167 - 0.5833,
            achievements: 7,
            achievements_total: 8,
        },
        {
            // Two steps of payments-team ran, one back in time and one
            // late: 0.875 for its steps, times 2/3.
            id: 'gd-2',
            name: 'Payments failover',
            campaigns: 1,
            sources: ['cli'],
            active: false,
            latest: {
                run_id: 'pay-1',
                overall: 0.5833,
                tier: 'bronze',
                stopped: 'stopped after 2 of 3 steps',
                ended_at_ns: NOW_NS - DAY_NS,
            },
            best: {
                run_id: 'pay-1',
                overall: 0.5833,
                tier: 'bronze',
                stopped: 'stopped after 2 of 3 steps',
                ended_at_ns: NOW_NS - DAY_NS,
            },
            delta: null,
            achievements: 1,
            achievements_total: 8,
        },
        {
            id: 'gd-3',
            name: 'Kafka broker loss',
            starts_at: '2026-11-17T13:00:00+01:00',
            aim: 'silver',
            campaigns: 0,
            sources: [],
            active: false,
            latest: null,
            best: null,
            delta: null,
            achievements: 0,
            achievements_total: 8,
        },
    ],
    // The points of the steps below and of Payments failover: 1 for a
    // verdict, 1 for a recovery in time, and 2 for a pass, times 2/3 and
    // rounded down in a campaign that stopped after 2 of 3 steps.
    // data-team: 5 + 2 + 7, runtime-team: 4 + 3 + 4, payments-team: 2 + 1 + 2.
    teams: [
        ['data-team', 1, 5, 4, 1, 2, 14],
        ['runtime-team', 1, 3, 3, 0, 3, 11],
        ['payments-team', 1, 2, 2, 0, 1, 5],
    ].map(([team, gamedays, steps, passed, failed, recovered, points], i) => ({
        rank: i + 1,
        team,
        gamedays,
        steps,
        passed,
        failed,
        recovered_in_time: recovered,
        points,
    })),
};

const plan = {
    starts_at: '2026-11-19T09:00:00+01:00',
    duration_min: 120,
    location: 'Room 4 and the team call',
    aim: 'gold',
    teams: ['runtime-team', 'data-team'],
    roles: [
        { role: 'facilitator', who: 'Alex' },
        { role: 'observer', who: 'Sam' },
        { role: 'scribe', who: 'Kim' },
    ],
    agenda: [
        { at_min: 0, title: 'Briefing: the goal, the targets and how to stop' },
        { at_min: 15, title: 'api-worker freeze' },
        { at_min: 45, title: 'message-queue loss' },
        { at_min: 75, title: 'payments-db failover' },
        { at_min: 100, title: 'Debrief: what we learned, what to fix' },
    ],
};

const day = {
    id: 'gd-1',
    title: 'Q4 checkout drill',
    description: 'Can checkout take orders while the queue or the database is down?',
    tags: ['gameday', 'checkout'],
    regulatory: null,
    scoring: { pass_threshold: 0.9, mttr_target_s: 30, recovery_required: true },
    plan,
    experiments: [
        ['reg-a', '1-api-worker-freeze.toon', 'api-worker freeze', 'Art. 25'],
        ['reg-b', '2-message-queue-loss.toon', 'message-queue loss', 'Art. 11'],
        ['reg-c', '3-payments-db-failover.toon', 'payments-db failover', 'Art. 12'],
    ].map(([registry_id, path, name, map]) => ({
        path,
        compliance_maps: [map],
        registry_id,
        name,
    })),
    registered_at_ns: NOW_NS - 6 * DAY_NS,
    registered_by: 'operator',
};

function step(
    run_id: string,
    experiment: string,
    team: string,
    verdict: 'pass' | 'fail',
    recovery: 'within' | 'late' | 'not_back',
    recovery_s: number | null,
) {
    return {
        run_id,
        experiment,
        state: verdict === 'pass' ? 'passed' : 'failed',
        verdict,
        recovery,
        recovery_s,
        target_s: 30,
        team,
    };
}

function score(overall: number, pass_rate: number, recovery: number) {
    return {
        overall,
        pass_rate,
        recovery_compliance: recovery,
        load_impact_tolerance: 1,
        compliance_coverage: 1,
    };
}

// When each campaign ended.
const ENDED: Record<string, number> = {
    'camp-1': NOW_NS - 5 * DAY_NS + HOUR_NS,
    'camp-3': NOW_NS - HOUR_NS,
};

function achievement(id: string, title: string, how: string, first: string | null) {
    return {
        id,
        title,
        how,
        earned: first !== null,
        times: first ? 1 : 0,
        first_run_id: first,
        first_at_ns: first ? ENDED[first] : null,
    };
}

// Three campaigns, newest first: gold and the best yet; one from the
// command line that stopped after two of three steps, one of them late,
// scored 0.875 times 2/3; and the first, silver, which found a weakness.
// The parts weigh 30, 25, 25 and 20 percent, and no load was declared.
const scoreboard = {
    bar: 0.9,
    tiers: TIERS,
    best_run_id: 'camp-3',
    campaigns: [
        {
            run_id: 'camp-3',
            state: 'passed',
            queued_at_ns: NOW_NS - 2 * HOUR_NS,
            ended_at_ns: NOW_NS - HOUR_NS,
            env: 'staging',
            source: 'daemon',
            score: score(0.9167, 1, 2 / 3),
            tier: 'gold',
            reached: 1,
            stopped: null,
            to_bar: 0,
            delta: 0.9167 - 0.5833,
            best: true,
            earned: ['clean-sweep', 'over-the-bar', 'comeback', 'personal-best', 'regular'],
            steps: [
                step('c3-1', 'api-worker freeze', 'runtime-team', 'pass', 'within', 12),
                step('c3-2', 'message-queue loss', 'data-team', 'pass', 'within', 21),
                step('c3-3', 'payments-db failover', 'data-team', 'pass', 'late', 41),
            ],
        },
        {
            run_id: 'camp-2',
            state: 'aborted',
            queued_at_ns: NOW_NS - 2 * DAY_NS,
            ended_at_ns: NOW_NS - 2 * DAY_NS + HOUR_NS,
            env: null,
            source: 'cli',
            score: score(0.5833, 1, 0.5),
            tier: 'bronze',
            reached: 2 / 3,
            stopped: 'stopped after 2 of 3 steps',
            to_bar: 0.9 - 0.5833,
            delta: 0.5833 - 0.8167,
            best: false,
            earned: [],
            steps: [
                step('c2-1', 'api-worker freeze', 'runtime-team', 'pass', 'within', 14),
                step('c2-2', 'message-queue loss', 'data-team', 'pass', 'late', 38),
            ],
        },
        {
            run_id: 'camp-1',
            state: 'failed',
            queued_at_ns: NOW_NS - 5 * DAY_NS,
            ended_at_ns: NOW_NS - 5 * DAY_NS + HOUR_NS,
            env: 'staging',
            source: 'daemon',
            score: score(0.8167, 2 / 3, 2 / 3),
            tier: 'silver',
            reached: 1,
            stopped: null,
            to_bar: 0.0833,
            delta: null,
            best: false,
            earned: ['first-gameday', 'weakness-found'],
            steps: [
                step('c1-1', 'api-worker freeze', 'runtime-team', 'pass', 'within', 18),
                step('c1-2', 'message-queue loss', 'data-team', 'fail', 'not_back', null),
                step('c1-3', 'payments-db failover', 'data-team', 'pass', 'within', 27),
            ],
        },
    ],
    achievements: [
        achievement(
            'first-gameday',
            'First GameDay',
            'Run at least half of the steps of a campaign of this GameDay.',
            'camp-1',
        ),
        achievement(
            'weakness-found',
            'Weakness found',
            'A step fails: the GameDay found something to fix.',
            'camp-1',
        ),
        achievement('clean-sweep', 'Clean sweep', 'Every step of a campaign passes.', 'camp-3'),
        achievement(
            'back-in-time',
            'Back in time',
            'Every recovery of a campaign is within its target.',
            null,
        ),
        achievement('over-the-bar', 'Over the bar', 'A campaign scores 0.90 or more.', 'camp-3'),
        achievement(
            'comeback',
            'Comeback',
            'A campaign scores more than the one before it.',
            'camp-3',
        ),
        achievement(
            'personal-best',
            'Personal best',
            'A campaign beats every earlier score.',
            'camp-3',
        ),
        achievement(
            'regular',
            'Regular',
            'Run at least half of the steps of three campaigns of this GameDay.',
            'camp-3',
        ),
    ],
};

function runRow(id: string, fields: Record<string, unknown>) {
    return {
        id,
        registry_id: 'reg-other',
        state: 'passed',
        gameday_id: null,
        params_json: null,
        experiment_id: null,
        rollback_status: null,
        error: null,
        queued_at_ns: NOW_NS - 2 * HOUR_NS,
        started_at_ns: NOW_NS - 2 * HOUR_NS,
        ended_at_ns: NOW_NS - HOUR_NS,
        definition_name: null,
        ...fields,
    };
}

const campaign = runRow('camp-3', { registry_id: 'gd-1', params_json: { env: 'staging' } });
const children = day.experiments.map((e, i) =>
    runRow(`c3-${i + 1}`, {
        registry_id: e.registry_id,
        gameday_id: 'camp-3',
        definition_name: e.name,
        queued_at_ns: NOW_NS - 2 * HOUR_NS + i * MINUTE_NS,
    }),
);

const gamedayPage: SnapshotPage = { ...named('gameday'), heading: 'Q4 checkout drill' };
const gamedayAnswers = {
    '/api/gamedays/gd-1': day,
    '/api/gamedays/gd-1/scoreboard': scoreboard,
    '/api/runs': (url: URL) => {
        const runs = url.searchParams.get('gameday_id') ? children : [campaign];
        return { count: runs.length, runs };
    },
};
// The planner reads each experiment that is picked: whether it shows a recovery.
const definitions = Object.fromEntries(
    ['reg-a', 'reg-b', 'reg-c'].map((id) => [
        `/api/registry/${id}`,
        { definition: { id, definition_toon: 'title: a step\nsteady_state_hypothesis:\n' } },
    ]),
);
const listAnswers = {
    ...definitions,
    '/api/gamedays': { count: entries.length, gamedays: entries },
    '/api/gamedays/board': board,
    '/api/registry': registry,
};

test('the GameDays list shows each score and the team leaderboard', async ({ page }) => {
    const missing = await open(page, named('gamedays'), listAnswers);
    const list = page.locator('table.data').first();
    await expect(list.locator('tbody tr')).toHaveCount(3);
    await expect(list).toContainText('stopped after 2 of 3 steps');
    await expect(page.getByTestId('leaderboard').locator('tbody tr')).toHaveCount(3);
    await crop(page, 'gamedays-board.png', [
        page.locator('.page-head').first(),
        panel(page, 'Team leaderboard'),
    ]);
    expect(missing).toEqual([]);
});

test('Plan a GameDay takes the day, the steps, the targets and the frame', async ({ page }) => {
    const missing = await open(page, named('gamedays'), listAnswers);
    await page.getByLabel('Title').fill('Q4 checkout drill');
    await page
        .getByLabel('Goal of the day')
        .fill('Can checkout take orders while the queue or the database is down?');
    for (const id of ['reg-a', 'reg-b', 'reg-c']) {
        await page.getByRole('combobox', { name: 'Experiment', exact: true }).selectOption(id);
        await page.getByRole('button', { name: 'Add step' }).click();
    }
    await page.getByLabel('Pass threshold (share of steps that must pass)').fill('0.9');
    await page.getByLabel('Starts').fill('2026-11-19T09:00');
    await page.getByLabel('Where').fill('Room 4 and the team call');
    await page.getByRole('combobox', { name: 'Medal to aim for' }).selectOption('gold');
    await page.getByLabel('Teams that play, comma separated').fill('runtime-team, data-team');
    await page.getByLabel('Who is facilitator').fill('Alex');
    await expect(page.getByTestId('plan-steps').locator('li')).toHaveCount(3);
    // No focus ring on the last field in the picture.
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await crop(page, 'gameday-plan.png', [panel(page, 'Plan a GameDay')]);
    expect(missing).toEqual([]);
});

test('the page of a GameDay opens on the plan of its day', async ({ page }) => {
    const missing = await open(page, gamedayPage, gamedayAnswers);
    const plan = page.getByTestId('gameday-day');
    await expect(plan).toContainText('in 5 days');
    await expect(plan).toContainText('runtime-team vs data-team');
    await crop(page, 'gameday-day.png', [panel(page, 'The day')]);
    expect(missing).toEqual([]);
});

test('the scoreboard shows the score, the achievements and every campaign', async ({ page }) => {
    const missing = await open(page, gamedayPage, gamedayAnswers);
    await expect(page.getByTestId('gameday-score')).toContainText('0.92');
    await expect(page.getByTestId('campaign-row')).toHaveCount(3);
    await expect(page.getByTestId('campaign-row').nth(1)).toContainText(
        'stopped after 2 of 3 steps',
    );
    await crop(page, 'gameday-scoreboard.png', [
        panel(page, 'Scoreboard'),
        panel(page, 'Campaign history'),
    ]);
    expect(missing).toEqual([]);
});
