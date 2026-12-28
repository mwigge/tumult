import { expect, test, type Page } from '@playwright/test';

import type { IncidentCauses, OddBehaviour } from '../src/lib/types';
import { LEI, REFERENCE, detail } from './incidents-data';
import { CAUSES, NOTHING_ODD, NO_CAUSES, ODD } from './odd-data';

// The API is mocked. The tests of the daemon prove what it answers.

const me = (role: string) => ({
    auth_required: true,
    authenticated: true,
    username: role,
    role,
    env_scopes: [],
});

async function openPerformance(page: Page, answer: OddBehaviour | null) {
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path === '/api/odd-behaviour' && answer === null) {
            await route.fulfill({ status: 500, json: { error: 'the lake can not be read' } });
            return;
        }
        const bodies: Record<string, unknown> = {
            '/api/me': me('viewer'),
            '/api/odd-behaviour': answer,
            '/api/perf': { targets: [], range: '30d', as_of_ns: 1 },
        };
        await route.fulfill({ json: bodies[path] ?? {} });
    });
    await page.goto('/performance');
    await expect(page.getByTestId('empty')).toBeVisible();
}

test('something odd is said in plain words, then in numbers, with the runs beside it', async ({
    page,
}) => {
    await openPerformance(page, ODD);

    const odd = page.getByTestId('odd-time');
    // The name of a service is text, whatever it holds.
    await expect(odd.locator('strong')).toHaveText('checkout<b> answered slower than usual');
    await expect(odd).toContainText('340 ms, where 120 ms is usual at this hour of the week.');
    await expect(odd).toContainText('staging, from signoz-team');
    const runs = page.getByTestId('odd-runs');
    await expect(runs).toHaveText(
        'Tumult ran in the same time, which does not say that it was the cause: Stop the cache on cache and 2 more.',
    );
    await expect(runs.getByRole('link')).toHaveAttribute('href', '/runs/run-1');
    await expect(page.getByTestId('odd-compared')).toContainText('660 hours of 4 series');
});

test('a service on its way to a limit has a day, a range and its SLO', async ({ page }) => {
    await openPerformance(page, ODD);

    const limit = page.getByTestId('odd-limit');
    await expect(limit).toHaveCount(1);
    await expect(limit).toContainText('orders is expected to reach its limit of 475 ms around');
    await expect(limit).toContainText('480 ms expected, from 450 ms to 510 ms');
    await expect(limit.getByRole('link')).toHaveAttribute('href', '/slos/orders-fast');

    await page.getByText('The next 7 days of 2 series').click();
    await expect(page.getByRole('row', { name: /mail/ })).toContainText(
        '12 a second expected, from 9 a second to 15 a second',
    );
    await expect(page.getByRole('row', { name: /mail/ })).toContainText('no SLO sets one');
});

test('a series with too little history says how many days are missing and no more', async ({
    page,
}) => {
    await openPerformance(page, { ...NOTHING_ODD, too_little: ODD.too_little });

    await page.getByText('1 series has too little history: 3 weeks are needed').click();
    await expect(page.getByTestId('odd-missing')).toContainText(
        'new, slowest answers: 17 more days',
    );
    await expect(page.getByTestId('odd')).not.toContainText('Nothing odd');
});

test('with no connected tool there is no panel, and a failure is said', async ({ page }) => {
    await openPerformance(page, NOTHING_ODD);
    await expect(page.getByTestId('odd')).toHaveCount(0);

    await page.unrouteAll();
    await openPerformance(page, null);
    await expect(page.getByRole('alert')).toContainText('Failed to look for odd behaviour');
});

/** The page of the incident, whose causes are `before` until a change is
    sent, and `after` from then on. Returns the changes. */
async function openIncident(
    page: Page,
    role: string,
    before: IncidentCauses,
    after: IncidentCauses = before,
): Promise<string[]> {
    const sent: string[] = [];
    let known = before;
    await page.route('**/api/**', async (route) => {
        const request = route.request();
        const url = new URL(request.url());
        const [method, path] = [request.method(), url.pathname];
        if (path.endsWith('/causes/read')) {
            sent.push(`read ${request.postDataJSON().text}`);
            const proposal = {
                symptom: 'connections-full',
                says: 'it has too many connections',
                words: ['too many connections'],
                sentence: 'The <img src=x> database had too many connections.',
                under_a_cause: true,
                sentences: 1,
            };
            await route.fulfill({ json: { text_sha256: 'abc', proposals: [proposal] } });
            return;
        }
        if (path.endsWith('/causes') && method !== 'GET') {
            sent.push(`${method} ${url.search}${request.postData() ?? ''}`);
            known = after;
            await route.fulfill({ json: { confirmed: true, withdrawn: true } });
            return;
        }
        if (path.endsWith('/causes')) await route.fulfill({ json: known });
        else if (path === '/api/me') await route.fulfill({ json: me(role) });
        else await route.fulfill({ json: detail('full') });
    });
    await page.goto(`/incidents/${LEI}/${REFERENCE}`);
    await expect(page.getByTestId('causes')).toBeVisible();
    return sent;
}

test('a person reads a post-mortem in, confirms what is true, and sees the missing test', async ({
    page,
}) => {
    const sent = await openIncident(page, 'operator', NO_CAUSES, CAUSES);
    await expect(page.getByTestId('causes')).toContainText('Nobody confirmed a cause yet.');

    await page.getByLabel('Post-mortem').fill('The text');
    await page.getByRole('button', { name: 'Read the text' }).click();

    const proposal = page.getByTestId('proposal');
    // The sentence is text, whatever it holds.
    await expect(proposal.locator('blockquote')).toHaveText(
        'The <img src=x> database had too many connections.',
    );
    await expect(proposal).toContainText('in the part on the cause');
    await expect(page.getByTestId('cause')).toHaveCount(0);
    expect(sent).toEqual(['read The text']);

    await page.getByRole('button', { name: 'Confirm: it has too many connections' }).click();
    await expect(page.getByTestId('cause').first()).toContainText('confirmed by olga');
    expect(sent[1]).toBe(
        'POST {"symptom":"connections-full","words":["too many connections"],"text_sha256":"abc"}',
    );
    await expect(proposal).toHaveCount(0);

    const tests = page.getByTestId('cause-test');
    await expect(tests.first()).toContainText('No test shows how orders-db copes when');
    await expect(tests.first()).toContainText('In staging: the test opens many connections');
    await expect(tests.first()).toContainText('It repeats the symptom, not the cause.');
    await expect(tests.first()).toContainText('What it shows when it passes: orders-db still');
    await expect(tests.last()).toContainText('Practise the runbook');
});

test('a person names a symptom by hand and takes one back', async ({ page }) => {
    const sent = await openIncident(page, 'operator', NO_CAUSES, CAUSES);

    await page.getByLabel('Or name it yourself').selectOption('its disk is full or slow');
    await page.getByRole('button', { name: 'Confirm', exact: true }).click();
    await page.getByRole('button', { name: 'Take back: its disk is full or slow' }).click();

    await expect.poll(() => sent).toEqual(['POST {"symptom":"disk"}', 'DELETE ?symptom=disk']);
});

test('the missing test opens its draft, and a refusal is said', async ({ page }) => {
    await openIncident(page, 'operator', CAUSES);
    const asked: unknown[] = [];
    let answer: object = { valid: false, error: 'no entry of an admin allows it' };
    await page.route('**/api/drafts', async (route) => {
        asked.push(route.request().postDataJSON());
        await route.fulfill({ json: answer });
    });
    const make = page.getByRole('button', { name: 'Make this test' });

    await make.click();
    await expect(page.getByRole('alert')).toContainText(
        'The daemon would not run it: no entry of an admin allows it',
    );
    expect(asked).toEqual([{ candidate: 'cand-0123456789abcdef' }]);

    answer = { valid: true, id: 'draft-1', version: 2 };
    await make.click();
    await expect(page).toHaveURL(/\/drafts\/draft-1/);
});

test('a test that ran before the incident is there to run again', async ({ page }) => {
    const [test] = CAUSES.tests;
    const { service, symptom, says } = test;
    const again: IncidentCauses = {
        ...CAUSES,
        tests: [
            { service, symptom, says, state: 'run_again' },
            { service, symptom: 'locks', says, state: 'tested', at_ns: 1_796_000_000 * 1e9 },
        ],
    };
    await openIncident(page, 'operator', again);

    const tests = page.getByTestId('cause-test');
    await expect(tests.first()).toContainText('was there before the incident was over');
    await expect(tests.first().getByRole('link')).toHaveAttribute(
        'href',
        '/experiments?target=orders-db',
    );
    await expect(tests.last()).toContainText('a run did a test of this since the incident');
    await expect(page.getByRole('button', { name: 'Make this test' })).toHaveCount(0);
});

test('made-up numbers of a demo are called so', async ({ page }) => {
    await openPerformance(page, ODD);
    await expect(page.getByTestId('odd-made-up')).toHaveCount(0);

    await page.unrouteAll();
    const odd = ODD.odd.map((one) => ({ ...one, made_up: true }));
    await openPerformance(page, { ...ODD, odd });
    await expect(page.getByTestId('odd-made-up')).toContainText(
        'The numbers of the services that begin with made-up are made up for this demo.',
    );
});

test('a Viewer reads the causes and changes none', async ({ page }) => {
    await openIncident(page, 'viewer', CAUSES);
    await expect(page.getByTestId('cause-test')).toHaveCount(2);
    await expect(page.getByRole('button', { name: 'Make this test' })).toHaveCount(0);

    await page.unrouteAll();
    await openIncident(page, 'viewer', { ...CAUSES, services: [], tests: [] });

    await expect(page.getByTestId('cause')).toHaveCount(2);
    await expect(page.getByTestId('no-service')).toContainText('Link the service');
    await expect(page.getByLabel('Post-mortem')).toHaveCount(0);
    await expect(page.getByRole('button', { name: /Take back/ })).toHaveCount(0);
});
