import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

// A step under an entry of the tool policy runs only because an admin allowed it.
// The page of a run and the approvals say which steps are, before the run
// (from the dry run) and after it (from the run). The API is mocked.

const LINE = "step 'check the ledger' runs under an allow_steps entry of the tool policy";
const AFTER = "step 'count the rows' runs under an allow_steps entry of the tool policy";

const me = { auth_required: false, authenticated: true, username: null, role: null };

const run = (ended: boolean) => ({
    id: 'run-1',
    registry_id: 'reg-1',
    state: ended ? 'passed' : 'pending_approval',
    params_json: { region: 'eu' },
    experiment_id: ended ? 'exp-1' : null,
    rollback_status: null,
    error: null,
    queued_at_ns: 1,
    started_at_ns: ended ? 1 : null,
    ended_at_ns: ended ? 2 : null,
    definition_name: 'ledger check',
});

const scope = {
    blast_radius: null,
    actions: [],
    guards: [],
    max_concurrent_faults: null,
    only_measures: true,
    target: null,
    affects: { targets: [], steps_without_target: 0 },
};

const waiting = {
    run_id: 'run-1',
    state: 'pending_approval',
    queued_at_ns: 1,
    params_json: { region: 'eu' },
    definition_name: 'ledger check',
    tier: 'T3',
    pin_hash: 'a'.repeat(64),
    env: 'staging',
    target: 'ledger',
    quorum_required: 1,
    approver_role: 'admin',
    binding: 1,
    tools: {},
    requested_by: 'olga',
    requested_at_ns: 1,
    expires_at_ns: 9e18,
    consumed_at_ns: null,
    break_glass: false,
    approved_count: 0,
};

const plan = { title: 'ledger check', hypothesis: null, method: [], rollbacks: [], scope };
const seen = { valid: true, registry_id: 'reg-1', allowed: true, refusals: [], plan };

const refused = { valid: false, error: 'no', refusals: [] };

/** Mock the API: the run ended or waits, and the dry run says `dry`. */
async function mock(page: Page, ended: boolean, dry: unknown, kept: string[] | null = [AFTER]) {
    const asked: unknown[] = [];
    const answers: Record<string, unknown> = {
        '/api/me': me,
        '/api/approvals': { count: 1, queue: [waiting] },
        '/api/runs/run-1': {
            run: run(ended),
            operator_steps: ended ? kept : null,
            audit: [],
            approval: { request: null, decisions: [] },
        },
        '/api/runs/dry-run': dry,
    };
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path === '/api/runs/dry-run') asked.push(route.request().postDataJSON());
        const json = answers[path];
        await route.fulfill(json ? { json } : { status: 404, json: { error: 'not found' } });
    });
    return asked;
}

test('a run that waits names the steps the operator allowed, from the dry run', async ({
    page,
}) => {
    await mock(page, false, { ...seen, operator_steps: [LINE], warnings: [] });
    await page.goto('/runs/run-1');
    const note = page.getByTestId('operator-steps');
    await expect(note).toContainText(
        '1 step of this plan runs only because an admin allowed it in the tool policy.',
    );
    await expect(note.getByRole('listitem')).toHaveText([LINE]);
});

test('a run that ended names the steps its journal recorded, not those of now', async ({
    page,
}) => {
    await mock(page, true, { ...seen, operator_steps: [LINE], warnings: [] });
    await page.goto('/runs/run-1');
    const note = page.getByTestId('operator-steps');
    await expect(note).toContainText(
        '1 step of this run ran only because an admin allowed it in the tool policy.',
    );
    await expect(note.getByRole('listitem')).toHaveText([AFTER]);
});

test('an opened request names the steps the operator allowed', async ({ page }) => {
    const asked = await mock(page, false, { ...seen, operator_steps: [LINE], warnings: [] });
    await page.goto('/approvals');
    await page.getByRole('button', { name: 'ledger check' }).click();
    await expect(page.getByTestId('operator-steps').getByRole('listitem')).toHaveText([LINE]);
    expect(asked).toEqual([
        { registry_id: 'reg-1', vars: { region: 'eu' }, env: 'staging', target: 'ledger' },
    ]);
});

test('an opened request whose plan can not be read says so', async ({ page }) => {
    await mock(page, false, refused);
    await page.goto('/approvals');
    await page.getByRole('button', { name: 'ledger check' }).click();
    await expect(page.getByText('The plan could not be read')).toBeVisible();
});

test('a plan of the tools Tumult provides has no note', async ({ page }) => {
    await mock(page, false, { ...seen, operator_steps: [], warnings: [] });
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('run-scope')).toBeVisible();
    await expect(page.getByTestId('operator-steps')).toHaveCount(0);
});

test('the page of a waiting run whose plan can not be read says so', async ({ page }) => {
    await mock(page, false, refused);
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('operator-steps-unknown')).toContainText(
        'The plan could not be read',
    );
});

test('a run that keeps no record says so, and not that it had none', async ({ page }) => {
    await mock(page, true, { ...seen, operator_steps: [LINE], warnings: [] }, null);
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('operator-steps-unknown')).toContainText(
        'This run keeps no record of the steps the operator allowed.',
    );
    await expect(page.getByTestId('operator-steps')).toHaveCount(0);
});

test('a run that kept that it had none has no note', async ({ page }) => {
    await mock(page, true, refused, []);
    await page.goto('/runs/run-1');
    await expect(page.getByText('ledger check').first()).toBeVisible();
    await expect(page.getByTestId('operator-steps-unknown')).toHaveCount(0);
    await expect(page.getByTestId('operator-steps')).toHaveCount(0);
});
