import { expect, test } from '@playwright/test';

import { show, targetOf } from './keyboard';

// The person who asked for a run may approve it outside production. In
// production the pages say why they may not, and offer no decision.

const PRODUCTION =
    'You asked for this run, and it is for production, so another person has to approve it.';

const asked = (needs: string | null, daemon: string) => ({
    asked_by_you: true,
    needs_another_person: needs,
    daemon_environment: daemon,
});

for (const { name, needs, daemon, offers } of [
    { name: 'outside production', needs: null, daemon: 'demo', offers: 1 },
    { name: 'in production', needs: PRODUCTION, daemon: 'production', offers: 0 },
]) {
    test(`the page of a run ${name} tells its requester what they may do`, async ({ page }) => {
        const target = targetOf('run-approval');
        const api = structuredClone(target.api);
        const body = api['/api/runs/run-1'] as { approval: { request: object } };
        Object.assign(body.approval.request, asked(needs, daemon));
        await show(page, { ...target, api });

        await expect(page.getByText(needs ?? 'you may approve it yourself')).toBeVisible();
        const approve = page.getByRole('button', { name: 'Approve', exact: true });
        await expect(approve).toHaveCount(offers);
        await expect(page.getByRole('button', { name: 'Reject' })).toHaveCount(offers);
    });

    test(`the approval queue ${name} tells the requester what they may do`, async ({ page }) => {
        const target = targetOf('approvals');
        const api = structuredClone(target.api);
        const body = api['/api/approvals'] as {
            queue: object[];
            daemon_environment?: string;
        };
        body.queue = body.queue.slice(0, 1);
        body.daemon_environment = daemon;
        Object.assign(body.queue[0]!, asked(needs, daemon));
        await show(page, { ...target, api });

        await expect(page.getByText(`This daemon runs in ${daemon}.`)).toBeVisible();
        const approve = page.getByRole('button', { name: 'Approve', exact: true });
        await expect(approve).toHaveCount(offers);
        await expect(page.getByText(PRODUCTION)).toHaveCount(1 - offers);
    });
}

test('an approver is not told that they may approve a run of tier T3', async ({ page }) => {
    const target = targetOf('approvals');
    const api = structuredClone(target.api);
    api['/api/me'] = {
        auth_required: true,
        authenticated: true,
        username: 'anna',
        role: 'approver',
    };
    const body = api['/api/approvals'] as { queue: object[] };
    body.queue = body.queue.slice(0, 1);
    Object.assign(body.queue[0]!, asked(null, 'demo'), { tier: 'T3', approver_role: 'admin' });
    await show(page, { ...target, api });

    await page.locator('tr.clickable .row-button').first().click();

    await expect(page.getByRole('heading', { name: 'Pin hash' })).toBeVisible();
    await expect(page.getByText('you may approve it yourself')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Approve', exact: true })).toHaveCount(0);
});

test('an admin reads that the name of an environment is not clear', async ({ page }) => {
    const note = 'The name eu-west-1 does not say whether it is production.';
    const target = targetOf('approvals');
    const api = structuredClone(target.api);
    Object.assign(api['/api/approvals'] as object, { environment_notes: [note] });
    await show(page, { ...target, api });

    await expect(page.getByText(note)).toBeVisible();
});

test('the line under a row of the approval queue is one line in every column', async ({ page }) => {
    await show(page, targetOf('approvals'));
    const cells = page.locator('table.data tbody tr.clickable').first().locator('td');
    const bottoms = await cells.evaluateAll((all) =>
        all.map((cell) => Math.round(cell.getBoundingClientRect().bottom)),
    );
    expect(bottoms.length).toBeGreaterThan(8);
    expect(new Set(bottoms).size).toBe(1);
});
