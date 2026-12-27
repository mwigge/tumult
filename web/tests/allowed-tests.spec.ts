import { expect, test } from '@playwright/test';

// An admin allows a test where a person needs it: on New run, on the page of
// a GameDay and before a schedule is made. Each page says what the daemon
// says of this plan, and promises no more. The API is mocked; the live tests
// do the same with a real daemon.

type Json = Record<string, unknown>;

const scope = {
    blast_radius: 'one cache',
    actions: [],
    guards: [],
    max_concurrent_faults: null,
    only_measures: true,
    target: null,
    affects: { targets: [], steps_without_target: 0 },
};
const plan = {
    title: 'a test',
    tags: [],
    hypothesis: null,
    guards: [],
    method: [],
    rollbacks: [],
    scope,
};
const definition = {
    id: 'reg-a',
    name: 'a test',
    definition_toon: 'title: a test',
    content_hash: 'abc',
    registered_at_ns: 1,
    registered_by: null,
};
const day = {
    id: 'gd-1',
    title: 'a day',
    description: null,
    tags: [],
    regulatory: null,
    scoring: { pass_threshold: 0.75, mttr_target_s: 30, recovery_required: true },
    experiments: [
        { path: 'a.toon', compliance_maps: [], registry_id: 'reg-a', name: 'step A' },
        { path: 'b.toon', compliance_maps: [], registry_id: 'reg-b', name: 'step B' },
        { path: 'c.toon', compliance_maps: [], registry_id: 'reg-c', name: 'step C' },
        { path: 'a.toon', compliance_maps: [], registry_id: 'reg-a', name: 'step A' },
    ],
    registered_at_ns: 1,
    registered_by: null,
};

interface Mock {
    /** What the daemon says of each test once it is allowed. */
    then: Record<string, Json>;
    admin?: boolean;
    /** A test that would not start, whatever an admin does. */
    refused?: string;
}

/** Mocks a daemon that keeps a list, and returns what it was sent. */
async function daemon(page: import('@playwright/test').Page, mock: Mock) {
    const seen = { allowed: [] as Json[], schedules: [] as Json[], removed: [] as string[] };
    const list: Json[] = [];
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        const posts = route.request().method() === 'POST';
        const sent = (posts ? route.request().postDataJSON() : {}) as Json;
        let body: Json = {};
        let status = 200;
        if (path === '/api/me')
            body = {
                auth_required: true,
                authenticated: true,
                username: 'sam',
                role: mock.admin === false ? 'operator' : 'admin',
                env_scopes: [],
            };
        if (path === '/api/registry') body = { count: 1, definitions: [definition] };
        if (path === '/api/registry/reg-a') body = { definition, suggested_environment: 'dev' };
        if (path === '/api/gamedays/gd-1') body = day;
        if (path === '/api/runs') body = { count: 0, runs: [] };
        if (path === '/api/approvals') body = { count: 0, queue: [], daemon_environment: 'dev' };
        if (path === '/api/schedules') {
            if (posts) seen.schedules.push(sent);
            body = { count: 0, schedules: [] };
        }
        if (path === '/api/runs/dry-run') {
            const id = String(sent.registry_id);
            const allowedHere = list.some((one) => one.registry_id === id && one.env === sent.env);
            const then = mock.then[id] ?? {};
            const refused = mock.refused === id;
            const tier = allowedHere ? then.tier : 'T3';
            const waits = !allowedHere || then.needs_approval;
            body = {
                valid: true,
                registry_id: id,
                plan,
                allowed: !refused,
                refusals: refused
                    ? [{ rule: 'tool.not_ready', reason: 'k6 is missing', stops: 'run' }]
                    : [],
                tier,
                needs_approval: waits,
                execution_hash: `seen-${id}`,
                execution_context: {
                    env: sent.env,
                    tier,
                    needs_another_person: null,
                    binding: {
                        allowed_here: allowedHere,
                        kept_by_operator: false,
                        you_may_change: mock.admin !== false,
                        needs_another_person: null,
                        how_to_start_alone: null,
                        stops: [],
                        ends: 'the test undoes its fault',
                        changed: null,
                        ...then,
                    },
                },
            };
        }
        if (path === '/api/bindings') {
            if (posts) {
                seen.allowed.push(sent);
                const id = `b-${list.length}`;
                list.push({ ...sent, id, name: 'a test', bound_by: 'sam', bound_at_ns: 1 });
                status = 201;
                body = { binding: list.at(-1) };
            } else
                body = {
                    count: list.length,
                    bindings: list,
                    kept_by_operator: false,
                    you_may_change: true,
                    daemon_environment: 'dev',
                };
        }
        const removes = /^\/api\/bindings\/([^/]+)\/delete$/.exec(path);
        if (removes) {
            seen.removed.push(removes[1]);
            list.splice(
                list.findIndex((one) => one.id === removes[1]),
                1,
            );
        }
        await route.fulfill({ status, json: body });
    });
    return seen;
}

const MEASURES = { tier: 'T0', needs_approval: false, approver_role: null };
const FAULT = { tier: 'T1', needs_approval: false, approver_role: null };
const STAYS = { tier: 'T3', needs_approval: true, approver_role: 'admin' };

async function dryRun(page: import('@playwright/test').Page) {
    await page.goto('/runs/new?registry_id=reg-a');
    await page.getByLabel('Environment', { exact: true }).fill('dev');
    await page.getByRole('button', { name: 'Dry run', exact: true }).click();
    return page.getByTestId('allow-test');
}

test('an admin allows a test after its dry run, and the page shows the new state', async ({
    page,
}) => {
    const seen = await daemon(page, { then: { 'reg-a': FAULT } });
    const box = await dryRun(page);

    await expect(box).toContainText('an admin has to approve each run of it');
    await expect(box).toContainText('Each run starts at once. This is not production');
    await box.getByRole('button', { name: 'Allow this test in dev' }).click();

    await expect(box).toContainText('This test is allowed in dev.');
    await expect(box).toBeFocused();
    await expect(box.getByRole('button')).toHaveCount(0);
    expect(seen.allowed).toEqual([
        { registry_id: 'reg-a', vars: {}, env: 'dev', execution_hash: 'seen-reg-a' },
    ]);
});

test('the page says that a test starts at once only when the daemon says so', async ({ page }) => {
    await daemon(page, { then: { 'reg-a': MEASURES } });
    await expect(await dryRun(page)).toContainText('Each run starts at once');
});

test('a test that may not start alone says what stops it and what to change', async ({ page }) => {
    const stops = ['no rollback undoes its fault. Add the action that does under rollbacks'];
    await daemon(page, {
        then: { 'reg-a': { ...FAULT, needs_approval: true, approver_role: 'approver', stops } },
    });
    const box = await dryRun(page);
    await expect(box).toContainText('Each run still waits for an approver. What stops it:');
    await expect(box.getByRole('listitem')).toHaveText(`N${stops[0].slice(1)}.`);
    await expect(box).not.toContainText('at once');
});

test('a test that would not start for another reason is not offered', async ({ page }) => {
    await daemon(page, { then: { 'reg-a': FAULT }, refused: 'reg-a' });
    await expect(await dryRun(page)).toHaveCount(0);
    await expect(page.getByText('k6 is missing')).toBeVisible();
});

test('a test that still waits for another admin gets no promise', async ({ page }) => {
    const production = { ...STAYS, needs_another_person: 'production' };
    await daemon(page, { then: { 'reg-a': production } });
    const box = await dryRun(page);
    await expect(box).toContainText('Each run still waits for an admin, who is another person');
    await expect(box).not.toContainText('at once');
});

test('on a server that nobody said anything of, the page gives the one setting', async ({
    page,
}) => {
    const how = 'The admin adds TUMULT_ENVIRONMENT=dev to the settings of tumultd.';
    const unsaid = { ...STAYS, needs_another_person: 'unsaid', how_to_start_alone: how };
    await daemon(page, { then: { 'reg-a': unsaid } });
    const box = await dryRun(page);
    await expect(box).toContainText(how);
    await expect(box).not.toContainText('at once');
});

test('an operator reads whom to ask, and gets no button', async ({ page }) => {
    await daemon(page, { then: { 'reg-a': FAULT }, admin: false });
    const box = await dryRun(page);
    await expect(box).toContainText('Ask an admin who may use every environment');
    await expect(
        box.getByRole('link', { name: /runs\/new\?registry_id=reg-a&env=dev/ }),
    ).toBeVisible();
    await expect(box.getByRole('button')).toHaveCount(0);
});

test('the page of a GameDay allows the steps that can start, and says what stops one', async ({
    page,
}) => {
    const seen = await daemon(page, {
        then: { 'reg-a': MEASURES, 'reg-b': FAULT, 'reg-c': FAULT },
        refused: 'reg-c',
    });
    await page.goto('/gamedays/gd-1');
    await page.getByLabel('Environment').fill('dev');
    const box = page.getByTestId('allow-gameday');
    await box.getByRole('button', { name: 'Look at the steps in dev' }).click();

    // A step that is there twice is one test.
    await expect(box.getByText('step A', { exact: true })).toHaveCount(1);
    await expect(box).toContainText('k6 is missing');
    await box.getByRole('button', { name: 'Allow 2 steps in dev' }).click();

    await expect(box.getByText('Allowed in dev.')).toHaveCount(2);
    await expect(box.getByRole('button', { name: /^Allow/ })).toHaveCount(0);
    expect(seen.allowed.map((one) => one.registry_id)).toEqual(['reg-a', 'reg-b']);
    // The looks are of one environment.
    await page.getByLabel('Environment').fill('staging');
    await expect(box).not.toContainText('Allowed in dev.');
});

async function schedule(page: import('@playwright/test').Page) {
    await page.goto('/schedules');
    await page.getByLabel('Name').fill('nightly');
    await page.getByLabel('Definition').selectOption('reg-a');
}

test('the form says what each run of a schedule does before it is saved', async ({ page }) => {
    const seen = await daemon(page, { then: { 'reg-a': STAYS } });
    await schedule(page);
    const box = page.getByTestId('schedule-runs');
    await expect(box).toContainText('Each run would wait until a person approves it');
    await expect(box).toContainText('While one waits, the schedule asks for no other one.');
    expect(seen.schedules).toEqual([]);

    await page.getByRole('button', { name: 'Create it, its runs may wait' }).click();
    await expect.poll(() => seen.schedules.length).toBe(1);
});

test('a test that can start alone is allowed on the form of the schedule', async ({ page }) => {
    const seen = await daemon(page, { then: { 'reg-a': FAULT } });
    await schedule(page);
    await page.getByRole('button', { name: 'Allow this test in dev' }).click();
    await expect(page.getByTestId('schedule-runs')).toContainText('Each run would start at once.');
    await page.getByRole('button', { name: 'Create schedule' }).click();
    await expect.poll(() => seen.schedules.length).toBe(1);
});

test('the form of a schedule fills in the environment of this server, and keeps a typed one', async ({
    page,
}) => {
    await daemon(page, { then: { 'reg-a': FAULT, 'reg-b': FAULT } });
    const both = ['reg-a', 'reg-b'].map((id) => ({ id, name: id, content_hash: id }));
    await page.route('**/api/registry', (route) =>
        route.fulfill({ json: { count: 2, definitions: both } }),
    );
    await page.route('**/api/registry/*', (route) =>
        route.fulfill({
            json: {
                definition: { title: 'a test', method: [] },
                suggested_environment: route.request().url().endsWith('reg-b') ? 'staging' : 'demo',
            },
        }),
    );
    await schedule(page);
    const environment = page.getByLabel('Environment');
    await expect(environment).toHaveValue('demo');
    await expect(page.getByRole('button', { name: 'Allow this test in demo' })).toBeVisible();
    await page.getByLabel('Definition').selectOption('reg-b');
    await expect(environment).toHaveValue('staging');

    await environment.fill('lab');
    await page.getByLabel('Definition').selectOption('reg-a');
    await expect(page.getByRole('button', { name: 'Allow this test in lab' })).toBeVisible();
    await expect(environment).toHaveValue('lab');
});

test('the list of schedules says that the last run waits, and links it', async ({ page }) => {
    await daemon(page, { then: {} });
    const nightly = {
        id: 's-1',
        name: 'nightly',
        registry_id: 'reg-a',
        definition_name: 'a test',
        interval_s: 60,
        env: 'dev',
        enabled: true,
        next_run_at_ns: 1,
        last_run_at_ns: 1,
        last_run_id: 'run-7',
        last_run_state: 'pending_approval',
        created_by: null,
    };
    await page.route('**/api/schedules', (route) =>
        route.fulfill({ json: { count: 1, schedules: [nightly] } }),
    );
    await page.goto('/schedules');
    await expect(page.getByRole('link', { name: 'waits for approval' })).toHaveAttribute(
        'href',
        '/runs/run-7',
    );
});

test('an approver reads why there is no Approve for a run, and which schedule asked', async ({
    page,
}) => {
    await daemon(page, { then: {} });
    await page.route('**/api/me', (route) =>
        route.fulfill({
            json: { auth_required: true, authenticated: true, username: 'vera', role: 'approver' },
        }),
    );
    const row = {
        run_id: 'run-7',
        definition_name: 'a test',
        schedule_name: 'nightly',
        tier: 'T3',
        approver_role: 'admin',
        env: 'dev',
        binding: 1,
        requested_by: 'olle',
        requested_at_ns: 1,
        expires_at_ns: 4e18,
        cannot_approve: null,
    };
    await page.route('**/api/approvals', (route) =>
        route.fulfill({ json: { count: 1, queue: [row], daemon_environment: 'dev' } }),
    );
    await page.goto('/approvals');
    await expect(page.getByRole('link', { name: 'schedule nightly' })).toBeVisible();
    await expect(page.getByText('needs an administrator to approve it')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Approve' })).toHaveCount(0);
});

test('New run and a GameDay fill in the environment, and keep what a person typed', async ({
    page,
}) => {
    await daemon(page, { then: {} });
    await page.route('**/api/registry/reg-a', (route) =>
        route.fulfill({ json: { definition, suggested_environment: 'lab' } }),
    );
    await page.goto('/runs/new?registry_id=reg-a');
    await expect(page.getByLabel('Environment', { exact: true })).toHaveValue('lab');
    await page.goto('/runs/new?registry_id=reg-a&env=staging');
    await expect(page.getByLabel('Environment', { exact: true })).toHaveValue('staging');

    await page.route('**/api/gamedays/gd-1', (route) =>
        route.fulfill({ json: { ...day, suggested_environment: 'demo' } }),
    );
    await page.goto('/gamedays/gd-1');
    await expect(page.getByLabel('Environment')).toHaveValue('demo');
    // Where the last campaign ran says more than the files.
    const last = { id: 'c-1', state: 'passed', gameday_id: null, queued_at_ns: 1 };
    await page.route('**/api/runs?*', (route) =>
        route.fulfill({ json: { count: 1, runs: [{ ...last, params_json: { env: 'dev' } }] } }),
    );
    await page.goto('/gamedays/gd-1');
    await expect(page.getByLabel('Environment')).toHaveValue('dev');
});

test('the page Approvals lists the allowed tests, and Remove asks first', async ({ page }) => {
    const seen = await daemon(page, { then: { 'reg-a': FAULT } });
    const box = await dryRun(page);
    await box.getByRole('button', { name: 'Allow this test in dev' }).click();
    await box.getByRole('link', { name: 'See all allowed tests' }).click();

    const panel = page.getByTestId('allowed-tests');
    await expect(panel.getByRole('row', { name: /a test/ })).toContainText('sam');
    await panel.getByRole('button', { name: 'Remove a test in dev' }).click();
    expect(seen.removed).toEqual([]);
    await panel.getByRole('button', { name: 'Confirm: remove a test in dev' }).click();
    await expect(panel).toContainText('No test is allowed yet.');
    expect(seen.removed).toEqual(['b-0']);
});

test('one test with two values is two lines that tell which is which', async ({ page }) => {
    const line = (id: string, vars: Json) => ({
        id,
        name: 'a test',
        registry_id: 'reg-a',
        env: 'dev',
        target: null,
        bound_by: 'sam',
        bound_at_ns: 1,
        vars,
    });
    const bindings = [line('b-1', { for_s: '3', host: 'db' }), line('b-2', { for_s: '30' })];
    await daemon(page, { then: {} });
    await page.route('**/api/bindings', (route) =>
        route.fulfill({ json: { count: 2, bindings, you_may_change: true } }),
    );
    await page.goto('/approvals#allowed-tests');

    const panel = page.getByTestId('allowed-tests');
    await expect(panel.getByRole('row').nth(1)).toContainText('with for_s=3, host=db');
    await expect(panel.getByRole('row').nth(2)).toContainText('with for_s=30');
    await expect(
        panel.getByRole('button', { name: 'Remove a test in dev with for_s=30' }),
    ).toBeVisible();
});
