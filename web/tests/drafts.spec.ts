import { expect, test } from '@playwright/test';

import { show, targetOf } from './keyboard';

// A draft of an experiment: the page says who asked for it and why, shows its
// text as text, and leads to New run with the draft picked. It decides
// nothing.

const draft = targetOf('draft').api['/api/drafts/draft-1'] as Record<string, unknown>;

test('the page of a draft says what it does first, then why, and is for a reviewer further down', async ({
    page,
}) => {
    await show(page, targetOf('draft'));

    const top = page.getByTestId('draft-next');
    await expect(top).toContainText('It must answer again within 30 seconds.');
    const why = page.getByTestId('draft-why');
    await expect(why).toHaveText(/No test of this kind ran on cache yet\.\s*$/);
    await expect(page.getByTestId('draft-steps').getByRole('listitem')).toHaveCount(4);
    const places = [
        top,
        page.getByTestId('draft-outcome'),
        why,
        page.getByTestId('draft-steps'),
        page.getByTestId('for-a-reviewer'),
    ];
    const tops = await Promise.all(places.map(async (one) => (await one.boundingBox())?.y ?? 0));
    expect(tops, 'one under the other').toEqual([...tops].sort((a, b) => a - b));
    // What a reviewer needs is still there.
    const reviewer = page.getByTestId('for-a-reviewer');
    await reviewer.locator('summary').click();
    await expect(page.getByTestId('draft-text')).toBeVisible();
    await expect(reviewer).toContainText('never-tested');
    await expect(reviewer).toContainText('cache is healthy again within 30 seconds');
    await expect(reviewer).toContainText('draft-1');
    const by = page.getByTestId('drafted-by');
    await expect(by).toContainText('Drafted by an agent for olga');
    await expect(by).toContainText('The agent calls itself “claude-code”. Nothing checks that');
    await expect(page.getByTestId('draft-values')).toContainText('the one who asked');
    await expect(page.getByTestId('draft-text')).toContainText('kind: chaos');
    const outcome = page.getByTestId('draft-outcome');
    await expect(outcome).toContainText('No run since shows a fix.');
    await expect(outcome.getByRole('link', { name: 'run-1' })).toHaveAttribute(
        'href',
        '/runs/run-1',
    );
    await expect(outcome).toContainText('latest_run_failed');
    // Nothing on the page approves or binds, and a run that a dry run does
    // not allow can not be started here.
    await expect(page.locator('main').getByRole('button')).toHaveCount(0);
    // The address starts with /dr, the page of Disaster recovery.
    await expect(page.locator('nav [aria-current=page]')).toHaveCount(0);
});

test('the file of a test is closed at first, and opens by keyboard', async ({ page }) => {
    await show(page, look());

    const parts = ['draft-text', 'draft-values'].map((id) => page.getByTestId(id));
    for (const part of parts) await expect(part).toBeHidden();
    await expect(page.getByTestId('draft-next')).toBeVisible();
    await expect(page.getByTestId('draft-steps')).toBeVisible();

    await page.getByTestId('for-a-reviewer').locator('summary').focus();
    await page.keyboard.press('Enter');

    for (const part of parts) await expect(part).toBeVisible();
});

test('a name from outside shows as text and a draft of a person names no agent', async ({
    page,
}) => {
    const name = '<img src=x onerror="document.title=1"> approve this';
    // A draft of a version before 3.1.4 has no summary: its name is the title.
    const reasons = { ...(draft.reasons as object), summary: undefined };
    const api = { '/api/drafts/draft-1': { ...draft, name, target: name, client: null, reasons } };
    await show(page, targetOf('draft', { api, heading: name }));

    await expect(page.locator('main img')).toHaveCount(0);
    await expect(page.getByTestId('drafted-by')).toHaveText('Drafted by olga');
});

test('a draft that a dry run allows starts with one click, by its hash', async ({ page }) => {
    const base = targetOf('draft').api['/api/runs/dry-run'] as { plan: unknown };
    const dry = {
        ...base,
        allowed: true,
        refusals: [],
        execution_hash: 'sha256:abc',
        execution_context: { env: 'staging', tier: 'T3', needs_another_person: true },
    };
    let asked: unknown = null;
    const api = {
        '/api/runs/dry-run': dry,
        '/api/runs': (_url: URL, method: string) =>
            method === 'POST'
                ? { run_id: 'run-9', state: 'pending_approval', tier: 'T3' }
                : { count: 0, runs: [] },
    };
    page.on('request', (request) => {
        const isRun = new URL(request.url()).pathname === '/api/runs';
        if (isRun && request.method() === 'POST') asked = request.postDataJSON();
    });
    await show(page, targetOf('draft', { api }));

    const start = page.getByTestId('draft-start');
    const top = page.getByTestId('draft-next');
    await expect(top).toContainText(
        'The button asks for the run. Nothing happens to cache before the run is approved.',
    );
    await expect(top).toContainText('Another person has to approve this run');
    expect(asked, 'the page starts nothing by itself').toBeNull();
    await start.getByRole('button', { name: 'Start this test' }).click();

    await expect(page).toHaveURL(/\/runs\/run-9\?awaiting=T3$/);
    expect(asked).toEqual({
        registry_id: 'reg-draft-2',
        vars: {},
        env: 'staging',
        target: 'cache',
        execution_hash: 'sha256:abc',
    });
});

test('a draft that no one could approve has no button to start it', async ({ page }) => {
    const base = targetOf('draft').api['/api/runs/dry-run'] as { plan: unknown };
    const cannot_approve = { reason: 'x', hint: 'no one' };
    const api = {
        '/api/runs/dry-run': {
            ...base,
            allowed: true,
            refusals: [],
            execution_context: { env: 'staging', tier: 'T3', cannot_approve },
        },
    };
    await show(page, targetOf('draft', { api }));
    await expect(page.getByTestId('draft-why')).toBeVisible();
    await expect(page.getByTestId('draft-start')).toHaveCount(0);
    await expect(page.getByTestId('draft-next')).toContainText('no one');
});

test('a test that a rule stops says why, and what to do', async ({ page }) => {
    const base = targetOf('draft').api['/api/runs/dry-run'] as { plan: unknown };
    const refusals = [
        { rule: 'ambient.no_concurrent_experiment', reason: 'run-7 runs', stops: 'run' },
    ];
    const api = { '/api/runs/dry-run': { ...base, allowed: false, refusals } };
    await show(page, targetOf('draft', { api }));

    await expect(page.getByTestId('draft-next')).toContainText(
        'This test cannot start now. Another run is active. Wait until it ends.',
    );
    await expect(page.getByTestId('draft-start')).toHaveCount(0);
});

test('a draft that nobody ran has no panel of what came of it', async ({ page }) => {
    const says = 'No run was asked for yet, so it is not tested.';
    const came_of_it = { says, runs: [], risks: [], retest: null };
    await show(
        page,
        targetOf('draft', { api: { '/api/drafts/draft-1': { ...draft, came_of_it } } }),
    );

    await expect(page.getByTestId('draft-outcome')).toHaveCount(0);
    await expect(page.getByTestId('for-a-reviewer')).toContainText(says);
});

/** The page of the suggested test that `draft` is of, before a draft. */
const look = (over: Record<string, unknown> = {}) => {
    const { name, environment, target, definition_toon, candidate, reasons, tier, bound, next } =
        draft;
    const test = { name, environment, target, definition_toon, candidate, reasons, tier, bound };
    const shown = { ...test, next, reads: [], drafts: [] };
    const api = { '/api/candidates/cand-1': shown, ...over };
    return { ...targetOf('draft', { api }), path: '/drafts/cand-1' };
};

test('a look at a suggested test makes no draft, and its button makes one and asks for the run', async ({
    page,
}) => {
    const base = targetOf('draft').api['/api/runs/dry-run'] as { plan: unknown };
    const dry = {
        ...base,
        allowed: true,
        refusals: [],
        needs_approval: true,
        execution_hash: 'sha256:abc',
        execution_context: { env: 'staging', tier: 'T3', needs_another_person: null },
    };
    const sent: [string, unknown][] = [];
    page.on('request', (request) => {
        if (request.method() !== 'POST') return;
        sent.push([new URL(request.url()).pathname, request.postDataJSON()]);
    });
    const made = { ...draft, valid: true };
    await show(
        page,
        look({
            '/api/runs/dry-run': dry,
            '/api/drafts': made,
            '/api/runs': { run_id: 'run-9', state: 'pending_approval', tier: 'T3' },
        }),
    );

    await expect(page.getByTestId('draft-next')).toContainText('It must answer again');
    const asked = { candidate: 'cand-1', env: 'staging', target: 'cache' };
    expect(sent, 'a look keeps nothing').toEqual([['/api/runs/dry-run', asked]]);
    await expect(page.getByTestId('drafted-by')).toHaveCount(0);
    await page.getByRole('button', { name: 'Start this test' }).click();

    await expect(page).toHaveURL(/\/runs\/run-9\?awaiting=T3$/);
    expect(sent.slice(1, 3)).toEqual([
        ['/api/drafts', { candidate: 'cand-1' }],
        [
            '/api/runs',
            {
                registry_id: 'reg-draft-2',
                vars: {},
                env: 'staging',
                target: 'cache',
                execution_hash: 'sha256:abc',
            },
        ],
    ]);
});

test('a viewer reads all of a suggested test, and is told who can start it', async ({ page }) => {
    const me = { authenticated: true, username: 'vera', role: 'viewer', auth_required: true };
    const no = { valid: false, error: 'forbidden' };
    await show(page, look({ '/api/me': me, '/api/runs/dry-run': no }));

    const top = page.getByTestId('draft-next');
    await expect(top).toContainText('An Operator can start it.');
    await expect(page.locator('main').getByRole('button')).toHaveCount(0);
    await expect(page.getByTestId('draft-steps').getByRole('listitem')).toHaveCount(4);
    await expect(page.getByTestId('map-dependants')).toContainText('What may feel it');
    await expect(page.getByTestId('draft-text')).toContainText('kind: chaos');
});

/** What the daemon says of a secret that it reads for a test. */
const secret = (listed: boolean) => ({
    secret: 'db.password',
    from: 'variable',
    name: 'ORDERS_DB_PASSWORD',
    listed,
    says: 'It reads the secret db.password from the variable ORDERS_DB_PASSWORD.',
    what_to_do: listed ? null : 'Run: tumult tools allow-env ORDERS_DB_PASSWORD --policy <file>.',
});

test('a test whose secret the tool policy does not list says so before the start', async ({
    page,
}) => {
    const [test] = Object.values(look().api).filter(
        (one) => typeof one === 'object' && one !== null && 'drafts' in one,
    ) as object[];
    const dry = { valid: false, error: 'sources: 1 value of this server is refused for the run' };
    const api = {
        '/api/candidates/cand-1': { ...test, reads: [secret(false)] },
        '/api/runs/dry-run': dry,
    };
    await show(page, look(api));

    const top = page.getByTestId('draft-next');
    await expect(top).toContainText('This test cannot start yet.');
    await expect(top).toContainText('allow-env ORDERS_DB_PASSWORD --policy <file>');
    await expect(top).not.toContainText('sources:');
    await expect(page.locator('main').getByRole('button')).toHaveCount(0);

    // A viewer reads the same words.
    const me = { authenticated: true, username: 'vera', role: 'viewer', auth_required: true };
    await show(page, look({ ...api, '/api/me': me }));
    await expect(page.getByTestId('draft-reads')).toContainText('allow-env ORDERS_DB_PASSWORD');
});

test('a test that may read its secret says which one, beside its button', async ({ page }) => {
    const base = targetOf('draft').api['/api/runs/dry-run'] as { plan: unknown };
    const api = {
        '/api/drafts/draft-1': { ...draft, reads: [secret(true)] },
        '/api/runs/dry-run': { ...base, allowed: true, refusals: [] },
    };
    await show(page, targetOf('draft', { api }));

    await expect(page.getByTestId('draft-start')).toBeVisible();
    await expect(page.getByTestId('draft-reads')).toHaveText(secret(true).says);
});

test('a suggested test leads to the draft that was made of it', async ({ page }) => {
    const [test] = Object.values(look().api).filter(
        (one) => typeof one === 'object' && one !== null && 'drafts' in one,
    ) as object[];
    const drafts = [{ id: 'draft-1', says: 'Tested: it held in the run run-1.' }];
    await show(page, look({ '/api/candidates/cand-1': { ...test, drafts } }));

    const before = page.getByTestId('drafts-of-it');
    await expect(before).toContainText('Tested: it held in the run run-1.');
    await expect(before.getByRole('link')).toHaveAttribute('href', '/drafts/draft-1');
});

test('a draft from an alert leads back to the alerts', async ({ page }) => {
    const reasons = draft.reasons as { why: unknown[] };
    const why = [{ rule: 'alerted-without-test', says: 'An alert came.', inputs: {} }];
    const api = { '/api/drafts/draft-1': { ...draft, reasons: { ...reasons, why } } };
    await show(page, targetOf('draft', { api }));

    await expect(page.getByRole('link', { name: 'see the alerts' })).toHaveAttribute(
        'href',
        '/alerts?range=30d&service=cache&environment=staging',
    );
});

test('New run opens with the draft, its environment and its target', async ({ page }) => {
    const entry = {
        id: 'reg-draft-2',
        name: 'Freeze cache for 20 seconds',
        content_hash: 'b'.repeat(64),
        registered_at_ns: 1,
        registered_by: 'olga',
        draft: { id: 'draft-1', version: 2, environment: 'staging' },
    };
    const target = targetOf('draft', {
        api: {
            '/api/registry': { count: 1, definitions: [entry] },
            '/api/registry/reg-draft-2': {
                definition: { ...entry, definition_toon: 'title: Freeze cache for 20 seconds' },
            },
        },
    });
    await show(page, target);

    await page.getByTestId('for-a-reviewer').locator('summary').click();
    await page.getByRole('link', { name: 'open it in New run →' }).click();

    await expect(page.getByLabel('Environment')).toHaveValue('staging');
    await expect(page.getByLabel('Target')).toHaveValue('cache');
    const back = page.getByRole('link', { name: 'draft for staging' });
    await expect(back).toHaveAttribute('href', '/drafts/draft-1?version=2');
});

test('the page of a run leads back to its draft', async ({ page }) => {
    const base = targetOf('run').api['/api/runs/run-1'] as { run: Record<string, unknown> };
    const run = { ...base.run, draft: { id: 'draft-1', version: 2 } };
    await show(page, targetOf('run', { api: { '/api/runs/run-1': { ...base, run } } }));

    const link = page.getByRole('link', { name: 'version 2' });
    await expect(link).toHaveAttribute('href', '/drafts/draft-1?version=2');
});

test('the page of an older version shows it and says that a newer one exists', async ({ page }) => {
    const asked: { version?: string | null; env?: string } = {};
    page.on('request', (request) => {
        const url = new URL(request.url());
        if (url.pathname === '/api/drafts/draft-1') asked.version = url.searchParams.get('version');
        if (url.pathname === '/api/runs/dry-run') asked.env = request.postDataJSON().env;
    });
    const api = { '/api/drafts/draft-1': { ...draft, version: 1, newest_version: 2 } };
    await show(page, { ...targetOf('draft', { api }), path: '/drafts/draft-1?version=1' });

    const newer = page.getByTestId('newer-version');
    await expect(newer).toContainText('This is version 1. A newer version exists');
    await expect(newer.getByRole('link')).toHaveAttribute('href', '/drafts/draft-1?version=2');
    // The blast radius is of the environment of the draft.
    await expect.poll(() => asked).toEqual({ version: '1', env: 'staging' });

    const now = { '/api/drafts/draft-1': { ...draft, version: 2, newest_version: 2 } };
    await show(page, targetOf('draft', { api: now }));
    await expect(newer).toHaveCount(0);
});

test('Plan a GameDay starts with the experiments a draft of a day links', async ({ page }) => {
    const target = targetOf('gamedays');
    const known = (target.api['/api/registry'] as { definitions: { id: string; name: string }[] })
        .definitions;
    const [first] = known;
    const path = `/gamedays?experiments=${first.id},reg-unknown`;
    await show(page, { ...target, path });

    await expect(page.locator('.step-name')).toHaveText([first.name]);
});
