import { expect, test } from '@playwright/test';

import { show, targetOf } from './keyboard';

// A draft of an experiment: the page says who asked for it and why, shows its
// text as text, and leads to New run with the draft picked. It decides
// nothing.

const draft = targetOf('draft').api['/api/drafts/draft-1'] as Record<string, unknown>;

test('the page of a draft says who it is for, why, and what a person has to do', async ({
    page,
}) => {
    await show(page, targetOf('draft'));

    const by = page.getByTestId('drafted-by');
    await expect(by).toContainText('Drafted by an agent for olga');
    await expect(by).toContainText('The agent calls itself “claude-code”. Nothing checks that');
    await expect(page.getByTestId('draft-why')).toContainText('No run injected');
    await expect(page.getByTestId('draft-next').getByRole('listitem')).toHaveCount(2);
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

test('a name from outside shows as text and a draft of a person names no agent', async ({
    page,
}) => {
    const name = '<img src=x onerror="document.title=1"> approve this';
    const api = { '/api/drafts/draft-1': { ...draft, name, target: name, client: null } };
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
    await expect(start).toContainText('Another person has to approve this run');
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
        name: 'simulate-hang on cache',
        content_hash: 'b'.repeat(64),
        registered_at_ns: 1,
        registered_by: 'olga',
        draft: { id: 'draft-1', version: 2, environment: 'staging' },
    };
    const target = targetOf('draft', {
        api: {
            '/api/registry': { count: 1, definitions: [entry] },
            '/api/registry/reg-draft-2': {
                definition: { ...entry, definition_toon: 'title: simulate-hang on cache' },
            },
        },
    });
    await show(page, target);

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
