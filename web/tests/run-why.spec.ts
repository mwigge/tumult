import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { experiment, FULL, step } from './run-evidence-data';

// The page of a run that did not pass says which step failed, why, and what
// to do next, from the evidence of the run. The API gives such a run no
// `error` of its own.

const ME = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const RUN = {
    id: 'run-1',
    registry_id: 'reg-1',
    state: 'failed',
    params_json: null,
    experiment_id: 'exp-1',
    rollback_status: null,
    error: null,
    queued_at_ns: 1,
    started_at_ns: 2,
    ended_at_ns: 3,
    definition_name: 'cache drill',
    draft: null,
};

const failed = (phase: string, name: string, more: Record<string, unknown> = {}) =>
    step(phase, name, 1, { status: 'failed', error: 'login failed', ...more });

async function open(
    page: Page,
    run: Record<string, unknown>,
    status: string,
    evidence: Record<string, unknown> | null,
) {
    await page.route('**/api/**', (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path === '/api/me') return route.fulfill({ json: ME });
        if (path === '/api/runs/run-1') {
            return route.fulfill({
                json: {
                    run: { ...RUN, ...run },
                    operator_steps: [],
                    audit: [],
                    approval: { request: null, decisions: [], cannot_approve: null },
                },
            });
        }
        if (path === '/api/experiments/exp-1') {
            return route.fulfill({
                json: {
                    experiment: { ...experiment, id: 'exp-1', status },
                    spans: [],
                    logs: [],
                    metrics: [],
                    evidence: evidence && { ...FULL, ...evidence },
                },
            });
        }
        return route.fulfill({ status: 404, json: { error: 'not found' } });
    });
    await page.goto('/runs/run-1');
}

test('a failed run names the step that failed, its reason and the next step', async ({ page }) => {
    await open(page, {}, 'failed', {
        steps: [step('method', 'look', 0), failed('method', 'hang')],
    });

    const why = page.getByTestId('run-why');
    await expect(why).toContainText('1 step did not go as the experiment expects.');
    await expect(why.getByRole('listitem')).toHaveText("step 'hang': login failed");
    await expect(why.getByRole('link', { name: 'see each step of the run' })).toHaveAttribute(
        'href',
        '/experiments/exp-1',
    );
});

test('a run on a system that was down before says so', async ({ page }) => {
    await open(page, { state: 'aborted' }, 'aborted', {
        hypothesis: { before_met: false, after_met: null },
        steps: [failed('hypothesis_before', 'answers')],
    });

    const why = page.getByTestId('run-why');
    await expect(why).toContainText('Your system was not healthy before the test');
    await expect(why).toContainText("check 'answers': login failed");
    await expect(why).toContainText('Start your system, or correct the check, then run it again.');
});

test('a run that passed, and one with an error of its own, say no more', async ({ page }) => {
    await open(page, { state: 'passed' }, 'completed', { steps: [step('method', 'look', 0)] });
    await expect(page.getByText('cache drill')).toBeVisible();
    await page.waitForLoadState('networkidle');
    await expect(page.getByTestId('run-why')).toHaveCount(0);

    await open(page, { error: 'the queue was full' }, 'failed', {
        steps: [failed('method', 'hang')],
    });
    await expect(page.getByText('the queue was full')).toBeVisible();
    await page.waitForLoadState('networkidle');
    await expect(page.getByTestId('run-why')).toHaveCount(0);
});
