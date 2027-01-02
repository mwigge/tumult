import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';

import { EVIL, expectShownAsText } from './charts';
import { experiment, FULL } from './run-evidence-data';

// What a run looked at and what it acted on, on the page of the experiment
// and on the page of the run. The API is mocked here.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

const SIGNALS = { target: 'orders', environment: 'staging', spans: 0, logs: 0, metrics: 1204 };

const LOOKS = {
    checks: [
        { step: 'checkout answers', layer: 'black' },
        { step: 'run my script' },
        { step: 'wait', layer: 'none' },
    ],
    load: true,
    signals: SIGNALS,
    gaps: [],
    acts_on: [
        { step: 'pause db', function: 'pause-container', place: 'container' },
        { step: 'my own fault', function: null, place: null },
    ],
};

/** What a run of an earlier Tumult has. */
const OLD = {
    checks: null,
    load: false,
    signals: { ...SIGNALS, metrics: 0 },
    gaps: [],
    acts_on: [],
};

const run = {
    run: {
        id: 'r-1',
        registry_id: 'reg-1',
        state: 'completed',
        params_json: null,
        experiment_id: 'run-1',
        rollback_status: null,
        error: null,
        queued_at_ns: 1,
        started_at_ns: 1,
        ended_at_ns: 2,
        definition_name: 'checkout',
    },
    audit: [],
    approval: { request: null, decisions: [] },
};

async function open(page: Page, path: string, looks: unknown, evidence: unknown = FULL) {
    await page.route('**/api/**', async (route) => {
        const at = new URL(route.request().url()).pathname;
        if (at === '/api/me') await route.fulfill({ json: me });
        else if (at === '/api/runs/r-1') await route.fulfill({ json: run });
        else if (at === '/api/experiments/run-1')
            await route.fulfill({
                json: { experiment, spans: [], logs: [], metrics: [], evidence, looks },
            });
        else await route.fulfill({ status: 404, json: { error: 'not found' } });
    });
    await page.goto(path);
    return page.getByTestId('run-looks');
}

for (const path of ['/experiments/run-1', '/runs/r-1']) {
    test(`GIVEN a run that looked from outside WHEN ${path} is open THEN it says what was checked, what only recorded, and what was faulted`, async ({
        page,
    }) => {
        const panel = await open(page, path, LOOKS);

        await expect(panel.locator('h2')).toHaveText('What this test looked at');
        await expect(panel.getByRole('row', { name: /^Outside/ })).toContainText(
            'checkout answers · load test',
        );
        await expect(panel.getByRole('row', { name: /^Outside/ })).toContainText('checked');
        await expect(panel.getByRole('row', { name: /^Told/ })).toContainText(
            '1,204 metric points, no check read them',
        );
        await expect(panel.getByRole('row', { name: /^Told/ })).toContainText('recorded');
        await expect(panel.getByRole('row', { name: /^Inside/ })).toContainText('not said');
        await expect(panel.getByTestId('looks-not-said')).toContainText('"run my script"');
        await expect(panel.getByRole('link', { name: 'How to say it' })).toHaveAttribute(
            'href',
            'https://tumult.rs/guides/experiment-format.html#where-a-probe-looks-from',
        );
        await expect(panel.getByTestId('looks-acts-on')).toHaveText(
            'Acts on: container (pause-container) · not known (my own fault)',
        );
        await expect(panel).toContainText('Outside (black box)');
    });
}

test('GIVEN a run with a gap WHEN its page is open THEN it says what to do, between the table and what it acted on', async ({
    page,
}) => {
    const gap = {
        rule: 'never_from_outside',
        text: 'In the last 30 days, no test of orders used it as a user does.',
        what_to_do: 'Add a check of a page or a request.',
        guide: 'https://tumult.rs/guides/add-an-outside-check.html',
    };
    const checks = [{ step: 'healthy', layer: 'grey' }];
    const panel = await open(page, '/experiments/run-1', {
        ...LOOKS,
        checks,
        load: false,
        gaps: [gap],
    });

    await expect(panel.getByRole('row', { name: /^Outside/ })).toContainText('× gap');
    await expect(panel).toContainText('something to do, see below the table.');
    const told = panel.getByTestId('layer-gaps').getByRole('listitem');
    await expect(told).toContainText(`${gap.text} ${gap.what_to_do}`);
    await expect(told.getByRole('link', { name: 'Show me how' })).toHaveAttribute(
        'href',
        gap.guide,
    );
    const top = async (at: Locator) => (await at.boundingBox())?.y ?? NaN;
    expect(await top(panel.getByRole('table'))).toBeLessThan(await top(told));
    expect(await top(told)).toBeLessThan(await top(panel.getByTestId('looks-acts-on')));
});

test('GIVEN a run of an earlier release WHEN its page is open THEN it says not recorded and asks for nothing', async ({
    page,
}) => {
    const panel = await open(page, '/experiments/run-1', OLD);

    await expect(panel.getByRole('row', { name: /not recorded/ })).toHaveCount(3);
    await expect(panel).toContainText('this run is older than 3.2.0');
    await expect(panel.getByTestId('looks-not-said')).toHaveCount(0);
    await expect(panel.getByTestId('layer-gaps')).toHaveCount(0);
    await expect(panel.getByTestId('looks-acts-on')).toHaveText(
        'Acts on: nothing, no step of this run changed the system',
    );
});

test('GIVEN a run without a journal WHEN its page is open THEN it does not say what it acted on', async ({
    page,
}) => {
    const panel = await open(page, '/experiments/run-1', OLD, null);

    await expect(panel).toContainText('the lake has no journal of this run');
    await expect(panel.getByTestId('looks-acts-on')).toHaveCount(0);
});

test('GIVEN a daemon that does not know it WHEN the page is open THEN there is no panel', async ({
    page,
}) => {
    const panel = await open(page, '/experiments/run-1', undefined);

    await expect(page.getByTestId('evidence-steady')).toBeVisible();
    await expect(panel).toHaveCount(0);
});

test('GIVEN a check with markup in its name WHEN the page is open THEN it is text', async ({
    page,
}) => {
    const panel = await open(page, '/experiments/run-1', {
        ...LOOKS,
        checks: [{ step: EVIL, layer: 'black' }, { step: EVIL }],
    });

    await expectShownAsText(page, panel);
});

test('GIVEN a phone WHEN the page is open THEN the panel does not push the page sideways', async ({
    page,
}) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const panel = await open(page, '/experiments/run-1', LOOKS);

    await expect(panel).toBeVisible();
    const wider = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(wider).toBe(0);
});
