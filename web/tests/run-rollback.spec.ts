import { expect, test, type Page, type Route } from '@playwright/test';

import { show, tabTo, targetOf } from './keyboard';

// A run whose rollback failed waits for an administrator. The page of the
// run retries the rollback or closes the run, asks before both, and shows
// where the run stands after it.

const ROUTE = '**/api/runs/run-1/retry-rollback';
const ERROR = 'a fault may still be active: the step unpause failed';
const NOTE = 'closed by alice with its rollback not complete: a fault may still be active';

const base = targetOf('run').api['/api/runs/run-1'] as { run: Record<string, unknown> };
const inState = (state: string, error: string | null) => ({
    ...base,
    // With no evidence to wait for, the page has stopped polling.
    run: { ...base.run, state, rollback_status: 'failed', error, experiment_id: null },
});

/** Show the run with its failed rollback to an admin, or to `role`. */
async function open(page: Page, role = 'admin') {
    const api = {
        '/api/runs/run-1': inState('rollback_pending', ERROR),
        '/api/me': { auth_required: true, authenticated: true, username: 'alice', role },
    };
    await show(page, targetOf('run', { api }));
}

/** Answer the request, and show the run in `state` from then on. */
async function answers(page: Page, status: number, body: unknown, state: string) {
    const sent: unknown[] = [];
    await page.route(ROUTE, async (route: Route) => {
        sent.push(route.request().postDataJSON());
        const error = state === 'aborted' ? NOTE : ERROR;
        await page.route('**/api/runs/run-1', (r) => r.fulfill({ json: inState(state, error) }));
        await route.fulfill({ status, json: body });
    });
    return sent;
}

const panel = (page: Page) => page.getByTestId('rollback-actions');
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
const state = (page: Page, name: string) =>
    page.locator('.page-head').getByText(name, { exact: true });

test('an admin retries the rollback with the keyboard, and the page shows the new state', async ({
    page,
}) => {
    await open(page);
    const sent = await answers(page, 200, { run_id: 'run-1', rollback: 'completed' }, 'aborted');

    await tabTo(page, button(page, 'Retry the rollback'));
    await page.keyboard.press('Enter');
    await expect(button(page, 'Retry the rollback')).toHaveAttribute('aria-expanded', 'true');
    const confirm = button(page, 'Confirm retry');
    await expect(confirm).toHaveAccessibleDescription(
        /runs the rollback steps of the run once more/,
    );
    expect(sent).toEqual([]);
    await tabTo(page, confirm);
    await page.keyboard.press('Enter');

    const said = panel(page).getByRole('status');
    await expect(said).toHaveText('The rollback is complete. The run ended as aborted.');
    await expect(said).toBeFocused();
    await expect(state(page, 'aborted')).toBeVisible();
    await expect(panel(page).getByRole('button')).toHaveCount(0);
    expect(sent).toEqual([{}]);
});

test('closing the run warns first, and Cancel sends nothing', async ({ page }) => {
    await open(page);
    const closed = { run_id: 'run-1', rollback: 'closed', note: NOTE };
    const sent = await answers(page, 200, closed, 'aborted');

    await button(page, 'Close the run').click();
    const confirm = button(page, 'Confirm close');
    await expect(confirm).toHaveAccessibleDescription(/The fault may still be active/);
    await button(page, 'Cancel').click();
    await expect(confirm).toHaveCount(0);
    await expect(button(page, 'Close the run')).toBeFocused();
    expect(sent).toEqual([]);

    await button(page, 'Close the run').click();
    await confirm.click();
    await expect(panel(page).getByRole('status')).toHaveText(`The run ended as aborted: ${NOTE}.`);
    await expect(state(page, 'aborted')).toBeVisible();
    expect(sent).toEqual([{ close: true }]);
});

test('a rollback that fails again leaves the run as it was, with both ways on', async ({
    page,
}) => {
    await open(page);
    await answers(page, 200, { run_id: 'run-1', rollback: 'still pending' }, 'rollback_pending');
    await button(page, 'Retry the rollback').click();
    await button(page, 'Confirm retry').click();
    await expect(panel(page).getByRole('status')).toContainText('still did not complete');
    await expect(button(page, 'Retry the rollback')).toBeEnabled();
    await expect(button(page, 'Close the run')).toBeEnabled();
});

test('an error of the daemon is an alert in plain words', async ({ page }) => {
    await open(page);
    await answers(page, 500, { error: 'the store is busy' }, 'rollback_pending');
    await button(page, 'Retry the rollback').click();
    await button(page, 'Confirm retry').click();
    await expect(panel(page).getByRole('alert')).toHaveText(
        'The daemon could not do it: the store is busy.',
    );
    await expect(button(page, 'Confirm retry')).toBeEnabled();
});

test('a run that someone settled before shows its new state', async ({ page }) => {
    await open(page);
    await answers(page, 409, { error: 'the run has no pending rollback' }, 'aborted');
    await button(page, 'Retry the rollback').click();
    await button(page, 'Confirm retry').click();
    await expect(panel(page).getByRole('alert')).toContainText('Someone settled it before you.');
    await expect(state(page, 'aborted')).toBeVisible();
    await expect(panel(page).getByRole('button')).toHaveCount(0);
});

test('one click sends one request while the rollback runs', async ({ page }) => {
    await open(page);
    let asked = 0;
    let finish = () => {};
    const over = new Promise<void>((done) => (finish = done));
    await page.route(ROUTE, async (route) => {
        asked += 1;
        await over;
        await route.fulfill({ json: { run_id: 'run-1', rollback: 'still pending' } });
    });
    await button(page, 'Retry the rollback').click();
    await button(page, 'Confirm retry').click();
    const busy = button(page, 'Rolling back…');
    await expect(busy).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(button(page, 'Close the run')).toBeDisabled();
    finish();
    await expect(panel(page).getByRole('status')).toContainText('still did not complete');
    expect(asked).toBe(1);
});

for (const role of ['operator', 'approver', 'viewer'])
    test(`the role ${role} sees the state and who can act`, async ({ page }) => {
        await open(page, role);
        await expect(panel(page)).toContainText(
            'An administrator can retry the rollback or close the run here.',
        );
        await expect(panel(page).getByRole('button')).toHaveCount(0);
    });

for (const theme of ['light', 'dark'] as const)
    for (const width of [390, 1440])
        test(`the panel fits, ${theme} at ${width}`, async ({ page }, info) => {
            await page.setViewportSize({ width, height: 900 });
            await page.addInitScript((saved) => localStorage.setItem('tumult.theme', saved), theme);
            await open(page);
            await button(page, 'Close the run').click();
            await expect(button(page, 'Confirm close')).toBeVisible();
            const wider = await page.evaluate(
                () => document.documentElement.scrollWidth - window.innerWidth,
            );
            expect(wider).toBeLessThanOrEqual(0);
            await page.screenshot({ path: info.outputPath(`rollback-${theme}-${width}.png`) });
        });
