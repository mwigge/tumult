// The first hour of a new user on a server of their own, on a real daemon:
// the file they ran with the CLI gets into Krönika and runs once an admin
// approves it, a finding leads to a test of its target, and a reviewer
// reads a manual record before they sign it.
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { binary, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const ONE_TIME = 'bootstrap-password-1';
const PASSWORD = 'the-chosen-password-2';
const DEMO = readFileSync(
    new URL('../../demo/experiments/demo-container.toon', import.meta.url),
    'utf8',
).replace('environment: demo', 'environment: dev');

/** A program of its own, and a host that no admin listed. */
const REFUSED = `title: Mine
method[2]:
  - name: stop the shop
    activity_type: action
    provider:
      type: process
      path: sh
  - name: orders is up
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://orders:8080/health"
`;

let daemon: Daemon;

/** The `tumult` of the user, in the home of the daemon. */
function tumult(...args: string[]): string {
    const done = spawnSync(binary('TUMULT_BIN'), args, {
        cwd: daemon.home,
        env: daemon.env(),
        encoding: 'utf8',
    });
    expect(done.status, `tumult ${args.join(' ')}: ${done.stderr}`).toBe(0);
    return done.stdout;
}

/** POST with the session of `page`. */
async function post(page: Page, path: string, data: unknown): Promise<{ id?: string }> {
    const answer = await page.request.post(`${daemon.base}${path}`, {
        data,
        headers: { origin: daemon.base },
    });
    const text = await answer.text();
    expect(answer.status(), `${path}: ${text}`).toBeLessThan(300);
    return text ? (JSON.parse(text) as { id?: string }) : {};
}

async function signIn(page: Page, username: string) {
    await post(page, '/api/auth/login', { username, password: PASSWORD });
}

/** The first sign in of a user, with a new password in place of the one-time one. */
async function firstSignIn(page: Page, username: string) {
    await post(page, '/api/auth/login', { username, password: ONE_TIME });
    const change = { current_password: ONE_TIME, new_password: PASSWORD };
    await post(page, '/api/auth/change-password', change);
}

test.describe.configure({ mode: 'serial' });

test.beforeAll(async ({ browser }) => {
    daemon = await startDaemon(undefined, {
        TUMULT_ENVIRONMENT: 'dev',
        KRONIKA_BOOTSTRAP_ADMIN_PASSWORD: ONE_TIME,
    });
    tumult('init');
    const page = await browser.newPage();
    await firstSignIn(page, 'admin');
    for (const [username, role] of [
        ['olle', 'operator'],
        ['vera', 'approver'],
    ]) {
        await signIn(page, 'admin');
        await post(page, '/api/users', { username, role, password: ONE_TIME });
        await firstSignIn(page, username);
    }
    await page.close();
});

test.afterAll(() => {
    daemon?.stop();
});

test('the file I ran with the CLI gets into Krönika and runs', async ({ page }, info) => {
    test.setTimeout(180_000);
    const file = join(daemon.home, 'experiment.toon');
    await signIn(page, 'olle');

    await test.step('a new user finds the way from an empty New run', async () => {
        await page.goto(`${daemon.base}/runs/new`);
        await page.getByRole('main').getByRole('link', { name: 'Author' }).click();
        await page.getByRole('link', { name: 'Open or paste your experiment file' }).click();
        await expect(page.getByRole('heading', { level: 1 })).toHaveText(
            'Your own experiment file',
        );
    });

    await test.step('a file the server does not take has one line for each reason', async () => {
        const text = readFileSync(file, 'utf8');
        await page.getByLabel('Experiment TOON').fill(REFUSED);
        await page.getByRole('button', { name: 'Validate & register' }).click();
        const why = page.getByTestId('plan-refusals');
        await expect(why).toContainText('The file is not saved yet. This stops it:');
        await expect(why.getByRole('listitem')).toHaveCount(2);
        await expect(why).toContainText("Step 'orders is up' calls a host");
        await page.screenshot({ path: info.outputPath('refused.png'), fullPage: true });

        await page.getByLabel('Open a file').setInputFiles(file);
        await expect(page.getByLabel('Experiment TOON')).toHaveValue(text);
        await expect(why).toHaveCount(0);
    });

    await test.step('the file is saved, and the page ends on the dry run', async () => {
        await page.getByRole('button', { name: 'Validate & register' }).click();
        await expect(page.getByText('A lost file is noticed and put back is saved.')).toBeVisible();
        await page.screenshot({ path: info.outputPath('saved.png'), fullPage: true });
        await page.getByRole('link', { name: 'Dry run it now' }).click();
        await expect(
            page.getByRole('button', { name: 'A lost file is noticed and put back' }),
        ).toHaveAttribute('aria-pressed', 'true');
        await page.getByLabel('Environment', { exact: true }).fill('dev');
        await page.getByRole('button', { name: 'Dry run', exact: true }).click();
        await expect(page.getByText('take-the-file-away').first()).toBeVisible();
        await page.screenshot({ path: info.outputPath('dry.png'), fullPage: true });
    });

    await test.step('the one who asked reads who approves it', async () => {
        await page.getByRole('button', { name: 'Start run' }).click();
        const notice = page.getByText('Awaiting approval (tier');
        await expect(notice).toContainText('the run starts once an admin approves it.');
        await expect(notice).toContainText('Send them the link to this page.');
        await page.screenshot({ path: info.outputPath('asked.png'), fullPage: true });
    });

    await test.step('the admin opens that link, and approves', async () => {
        await signIn(page, 'admin');
        await page.reload();
        await expect(page.getByText('You may approve it on this page.')).toBeVisible();
        await page.getByRole('button', { name: 'Approve', exact: true }).click();
        await expect(page.getByRole('main').locator('.badge').first()).toHaveText('passed', {
            timeout: 60_000,
        });
        const rows = page.locator('.wf .row');
        await expect(rows.filter({ hasText: 'take-the-file-away' })).not.toHaveCount(0);
        await page.screenshot({ path: info.outputPath('run.png'), fullPage: true });
    });
});

test('a reviewer reads the whole record before they sign it', async ({ page }, info) => {
    await signIn(page, 'olle');
    await page.goto(`${daemon.base}/manual`);
    const outcome = page.getByLabel('Outcome');
    await expect(outcome).toHaveValue('');
    await page.getByRole('button', { name: 'Save & submit' }).click();
    const problems = page.getByRole('alert').getByRole('listitem');
    await expect(problems).toHaveCount(6);
    await page.screenshot({ path: info.outputPath('entry.png'), fullPage: true });

    await page.getByLabel('Experiment name').fill('Payments outage tabletop');
    await page.getByLabel('Exercise type').selectOption('tabletop');
    await page.getByLabel('Executed at').fill('2026-12-01T10:00');
    await page.getByLabel('Target system').fill('orders');
    await page.getByLabel('Target environment').fill('dev');
    await page.getByLabel('Hypothesis', { exact: true }).fill('We switch within 15 minutes');
    await page.getByLabel('Method', { exact: true }).fill('Read the runbook aloud\nAct on it');
    await page.getByLabel('Findings', { exact: true }).fill('Nobody had the phone number');
    await page.getByLabel('Attestation text').fill('I ran it as written');
    await page.getByRole('button', { name: 'Save & submit' }).click();
    await expect(problems).toHaveText(['Choose the outcome.']);
    await outcome.selectOption('partial');
    await page.getByRole('button', { name: 'Save & submit' }).click();
    await expect(page.getByText(/submitted for verification/)).toBeVisible();

    await signIn(page, 'vera');
    await page.goto(`${daemon.base}/manual?tab=verify`);
    await page.getByRole('tab', { name: 'Verification queue' }).click();
    await page.getByRole('button', { name: 'Payments outage tabletop' }).click();
    const entered = page.getByTestId('manual-entered');
    for (const text of [
        'We switch within 15 minutes',
        'Read the runbook aloud',
        'partial',
        'Nobody had the phone number',
        'I ran it as written',
        'olle',
    ])
        await expect(entered).toContainText(text);
    const approve = page.getByRole('button', { name: 'Approve' });
    const top = async (at: typeof approve) => (await at.boundingBox())?.y ?? 0;
    expect(await top(entered)).toBeLessThan(await top(approve));
    await page.screenshot({ path: info.outputPath('review.png'), fullPage: true });
    await approve.click();
    await expect(page.getByText('Approved. Verified with 1 approval.')).toBeVisible();
});

// The tabletop is all that is known of orders, so the scan asks for more.
test('a finding leads to a test of its target', async ({ page }, info) => {
    await signIn(page, 'olle');
    await page.goto(`${daemon.base}/resilience`);
    const finding = page
        .getByTestId('risks')
        .getByRole('listitem')
        .filter({ hasText: 'orders' })
        .filter({ hasText: 'next: run a chaos test' })
        .first();
    // Nothing is known of this target, so Tumult can not choose a fault.
    await expect(finding.getByRole('button', { name: 'make this test' })).toHaveCount(0);
    const no = finding.getByTestId('no-test');
    await expect(no).toContainText('Tumult does not know orders yet.');
    await no.getByText('why', { exact: true }).click();
    await expect(no).toContainText('no chaos test fits orders');
    await page.screenshot({ path: info.outputPath('risk.png'), fullPage: true });
    await finding.getByRole('link', { name: 'pick the fault yourself' }).click();
    await expect(page.getByTestId('author-aim')).toContainText('For a test of orders');
    await page.screenshot({ path: info.outputPath('author.png') });
    await page.getByRole('link', { name: 'kill-container', exact: true }).first().click();
    await expect(page.getByLabel('Target *')).toHaveValue('orders');
});

test('a finding of a target that Tumult knows leads to a draft of its test', async ({
    page,
}, info) => {
    tumult('tools', 'allow-target', 'demo-postgres');
    tumult('tools', 'allow-host', 'demo-app:8080');
    await signIn(page, 'olle');
    await post(page, '/api/runs/validate', { toon: DEMO });
    const { id } = await post(page, '/api/manual/experiments', {
        experiment_name: 'Restore by hand',
        exercise_type: 'restore',
        executed_at_ns: Date.now() * 1e6,
        hypothesis: 'h',
        method: 'm',
        outcome_status: 'passed',
        target_system: 'demo-postgres',
        target_environment: 'dev',
        entered_by: 'olle',
        attestation: 'a',
    });
    await post(page, `/api/manual/experiments/${id}/submit`, { by: 'olle' });
    await signIn(page, 'vera');
    await post(page, `/api/manual/experiments/${id}/verify`, { reviewer: 'vera' });
    await signIn(page, 'olle');
    await page.goto(`${daemon.base}/resilience`);
    await page
        .getByTestId('risks')
        .getByRole('listitem')
        .filter({ hasText: 'demo-postgres has no chaos evidence' })
        .getByRole('button', { name: 'make this test' })
        .click();
    await expect(page).toHaveURL(/\/drafts\//);
    await page.screenshot({ path: info.outputPath('draft.png'), fullPage: true });
    await page.getByTestId('for-a-reviewer').locator('summary').click();
    await page.getByRole('link', { name: 'open it in New run' }).click();
    await expect(page.getByLabel('Target', { exact: true })).toHaveValue('demo-postgres');
    await expect(page.getByLabel('Environment', { exact: true })).toHaveValue('dev');
});

test('a GameDay does not ask every step for a recovery', async ({ page }, info) => {
    await signIn(page, 'olle');
    const toon =
        'title: Look at the shop\nmethod[1]:\n  - name: wait\n    activity_type: probe\n    provider:\n      type: native\n      plugin: tumult-hold\n      function: hold\n      arguments:\n        seconds: 1\n';
    await post(page, '/api/runs/validate', { toon });
    await page.goto(`${daemon.base}/gamedays`);
    await expect(page.getByLabel('Every step must show a recovery')).not.toBeChecked();
    for (const name of ['Look at the shop', 'A lost file is noticed and put back']) {
        await page.getByRole('combobox', { name: 'Experiment' }).selectOption({ label: name });
        await page.getByRole('button', { name: 'Add step' }).click();
    }
    const steps = page.getByTestId('plan-steps').getByRole('listitem');
    await expect(steps.nth(0)).toContainText('It has no steady state');
    await expect(steps.nth(1)).not.toContainText('It has no steady state');
    await page.screenshot({ path: info.outputPath('gameday.png'), fullPage: true });
});
