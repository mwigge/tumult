import { expect, test, type Page } from '@playwright/test';

import { show, targetOf } from './keyboard';
import type { SnapshotPage } from './style-snapshot-pages';

// The pages of a waiting run poll, so its request can change under the
// reader. Approve then waits until the reader says they read the change, and
// sends the pin and the binding of what the page shows.

const NEW_PIN = 'c'.repeat(64);

/** Serve `body` at `path` from the next poll on, and keep what Approve sends. */
async function change(page: Page, path: string, body: unknown, run: string) {
    const sent: unknown[] = [];
    await page.route(`**${path}`, (route) => route.fulfill({ json: body }));
    await page.route(`**/api/runs/${run}/approve`, (route) => {
        sent.push(route.request().postDataJSON());
        return route.fulfill({ json: { run_id: run, state: 'queued' } });
    });
    return sent;
}

async function readsTheChangeAndApproves(page: Page, sent: unknown[]) {
    const approve = page.getByRole('button', { name: 'Approve', exact: true });
    await expect(approve).toBeDisabled({ timeout: 10_000 });
    await expect(page.getByText('This request changed after the run was asked for')).toBeVisible();
    expect(sent).toEqual([]);

    await page.getByRole('button', { name: 'I read the change' }).click();
    await approve.click();

    await expect.poll(() => sent).toMatchObject([{ pin: NEW_PIN, binding: 2 }]);
}

const bindAgain = (request: Record<string, unknown>) =>
    Object.assign(request, { pin_hash: NEW_PIN, binding: 2 });

test('the page of a run holds Approve until its reader read a change', async ({ page }) => {
    const target: SnapshotPage = targetOf('run-approval');
    const body = structuredClone(target.api['/api/runs/run-1']) as {
        approval: { request: Record<string, unknown> };
        audit: unknown[];
    };
    await show(page, target);
    await expect(page.getByRole('button', { name: 'Approve', exact: true })).toBeEnabled();

    bindAgain(body.approval.request);
    body.audit.push({
        run_id: 'run-1',
        event: 'request_changed',
        detail: 'the tool tumult-process changed since the request: pin a is void',
        actor: 'anna',
        at_ns: 1,
    });
    const sent = await change(page, '/api/runs/run-1', body, 'run-1');

    await expect(page.getByTestId('request-changed')).toContainText(
        'the tool tumult-process changed',
        { timeout: 10_000 },
    );
    await readsTheChangeAndApproves(page, sent);
});

test('an opened request says first what its test does', async ({ page }) => {
    const states = targetOf('approvals-open');
    const dry = structuredClone(states.api['/api/runs/dry-run']) as {
        plan: { scope: { blast_radius: string } };
    };
    const words = 'One container, shop, in demo. Freeze shop for 4 seconds.';
    dry.plan.scope.blast_radius = words;
    await show(page, { ...states, api: { ...states.api, '/api/runs/dry-run': dry } });

    const row = page.locator('tr.detail-row');
    await expect(row.locator('p').first()).toHaveText(words);
});

test('the approval queue holds Approve until its reader read a change', async ({ page }) => {
    const target = targetOf('approvals');
    const body = structuredClone(target.api['/api/approvals']) as {
        queue: Record<string, unknown>[];
    };
    body.queue = body.queue.slice(0, 1);
    await show(page, {
        ...target,
        api: { ...target.api, '/api/approvals': structuredClone(body) },
    });
    await expect(page.getByRole('button', { name: 'Approve', exact: true })).toBeEnabled();

    bindAgain(body.queue[0]!);
    const sent = await change(page, '/api/approvals', body, String(body.queue[0]!.run_id));

    await readsTheChangeAndApproves(page, sent);
});
