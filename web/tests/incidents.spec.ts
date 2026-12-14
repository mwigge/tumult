import { expect, test } from '@playwright/test';

import { INCIDENTS_GUIDE_URL, LINK_NOTE, OUTLINE_NOTE } from '../src/lib/incidents';
import { dora, maturity, tree } from './dora-data';
import {
    DESCRIPTION,
    FEED,
    LATE,
    LEI,
    RECORD,
    REFERENCE,
    TEST,
    detail,
    fullIncident,
    list,
    serveIncidents,
    version,
} from './incidents-data';

// The incident routes are mocked as the API gives them: the outline view
// to a Viewer, the full view to an Operator. The API tests of the daemon
// prove which role gets which view.

const DETAIL = `/incidents/${LEI}/${REFERENCE}`;

test('the page is in the navigation after Disaster recovery and opens from it', async ({
    page,
}) => {
    await serveIncidents(page, 'viewer');
    await page.goto('/');
    await expect(page.getByRole('link', { name: 'Incidents' })).toBeVisible();
    const names = await page
        .locator('nav.nav a')
        .evaluateAll((links) => links.map((a) => (a.lastChild?.textContent ?? '').trim()));
    expect(names.indexOf('Incidents')).toBe(names.indexOf('Disaster recovery') + 1);

    await page.getByRole('link', { name: 'Incidents' }).click();
    await expect(page).toHaveURL(/\/incidents$/);
    await expect(page.locator('.page-head h1')).toHaveText('Incidents');
    await expect(page.getByRole('link', { name: 'Incidents' })).toHaveClass(/active/);
});

test('a Viewer reads the ids, stages, dates and links of an incident, and no text', async ({
    page,
}) => {
    await serveIncidents(page, 'viewer');
    await page.goto('/incidents');

    const row = page.getByRole('row', { name: new RegExp(REFERENCE) });
    await expect(row).toContainText('final report');
    await expect(row).toContainText('2026-11-07 07:55 UTC');
    await expect(row).toContainText('closed');
    await expect(row.getByRole('link', { name: /cif-0001/ })).toHaveAttribute(
        'href',
        `/scores?view=dora&lei=${LEI}`,
    );
    await expect(page.getByTestId('outline-note')).toHaveText(OUTLINE_NOTE);

    await row.getByRole('link', { name: REFERENCE }).click();
    await expect(page).toHaveURL(DETAIL);
    await expect(page.locator('.page-head h1')).toHaveText(REFERENCE);
    await expect(page.getByTestId('incident-dates')).toContainText('Occurred');
    await expect(page.getByTestId('incident-dates')).toContainText('2026-11-27 12:00 UTC');
    await expect(page.getByTestId('incident-reports')).toContainText('intermediate report');
    await expect(page.getByRole('link', { name: new RegExp(TEST) })).toHaveAttribute(
        'href',
        `/experiments?q=${encodeURIComponent(TEST)}`,
    );
    await expect(page.getByTestId('outline-note')).toHaveText(OUTLINE_NOTE);
    await expect(page.getByTestId('incident-text')).toHaveCount(0);
    await expect(page.getByText(DESCRIPTION)).toHaveCount(0);
    await expect(page.getByText(RECORD)).toHaveCount(0);
});

test('an Operator also reads the text of each report and its records', async ({ page }) => {
    await serveIncidents(page, 'operator');
    await page.goto(DETAIL);

    const text = page.getByTestId('incident-text');
    await expect(text).toContainText('Description');
    await expect(text).toContainText(DESCRIPTION);
    await expect(text).toContainText('critical_services_affected, duration_and_service_downtime');
    await expect(page.getByTestId('incident-records')).toContainText(RECORD);
    await expect(page.getByTestId('incident-records')).toContainText('2026-11-07 08:20 UTC');
    await expect(page.getByTestId('outline-note')).toHaveCount(0);
});

test('a late report shows how late it was, and the loop says why it is closed', async ({
    page,
}) => {
    await serveIncidents(page, 'viewer');
    await page.goto(DETAIL);

    await expect(page.getByTestId('late-reports')).toHaveText(LATE);
    await expect(page.getByTestId('incident-loop')).toHaveText('closed');
    await expect(page.getByTestId('loop-text')).toContainText(
        'Every linked test passed after the incident was over.',
    );
    await expect(page.getByTestId('loop-text')).toContainText(
        'No linked test ran before it occurred.',
    );
});

test('an incident with no test linked says that it never closes', async ({ page }) => {
    const open = { closed: false, tested_before: false, late: [], time_not_given: [] };
    await serveIncidents(page, 'operator', {
        detail: detail('full', { links: [], state: open }),
    });
    await page.goto(DETAIL);

    await expect(page.getByTestId('incident-loop')).toHaveText('open');
    await expect(page.getByTestId('loop-text')).toContainText('No test is linked');
    await expect(page.getByTestId('late-reports')).toHaveText('No report was late.');
});

test('an Operator links a test, is told no run names it yet, and removes a link', async ({
    page,
}) => {
    const warning = "test 'db-failover' matches no run or manual record yet";
    const asked = await serveIncidents(page, 'operator', {
        added: { added: true, warnings: [warning] },
    });
    await page.goto(DETAIL);

    const form = page.getByTestId('link-form');
    await form.getByLabel('Kind').selectOption('test');
    await expect(form.getByLabel('Target')).toHaveAttribute(
        'placeholder',
        'the title of the experiment',
    );
    await form.getByLabel('Target').fill('db-failover');
    await form.getByRole('button', { name: 'Add link' }).click();
    await expect(page.getByTestId('link-said')).toHaveText(`Linked. ${warning}`);
    expect(asked).toContain(`POST /api/incidents/${LEI}/${REFERENCE}/links`);

    await page.getByRole('button', { name: 'Remove the service link api-worker' }).click();
    await expect(page.getByTestId('link-said')).toHaveText('Removed the service link api-worker.');
    expect(asked).toContain(
        `DELETE /api/incidents/${LEI}/${REFERENCE}/links?kind=service&target=api-worker`,
    );
    await expect(page.getByTestId('link-note')).toHaveCount(0);
});

test('a Viewer reads the links and is told who changes them', async ({ page }) => {
    await serveIncidents(page, 'viewer');
    await page.goto(DETAIL);

    await expect(page.getByTestId('link-note')).toHaveText(LINK_NOTE);
    await expect(page.getByTestId('link-form')).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^Remove the/ })).toHaveCount(0);
});

test('a report sent by a time its file does not give reads by that time and is not late', async ({
    page,
}) => {
    const notGiven =
        'DEMO-INC-1: initial notification sent by 2026-11-07 23:59 UTC, time not given ' +
        '(deadline 2026-11-07 13:00 UTC)';
    const state = { closed: false, tested_before: false, late: [], time_not_given: [notGiven] };
    await serveIncidents(page, 'operator', {
        detail: detail('full', { state }, [version('initial', '2026-11-07T23:59:59Z', false)]),
    });
    await page.goto(DETAIL);

    const reports = page.getByTestId('incident-reports');
    await expect(reports.getByRole('row', { name: /initial notification/ })).toContainText(
        'by 2026-11-07 23:59 UTC',
    );
    await expect(page.getByTestId('late-reports')).toHaveText(notGiven);
});

test('an incident the score does not read says why', async ({ page }) => {
    const why = 'its first report counts as sent at 2026-12-09 23:59 UTC, after now';
    await serveIncidents(page, 'operator', {
        detail: detail('full', { state: null, not_scored: why }),
    });
    await page.goto(DETAIL);

    await expect(page.getByTestId('incident-loop')).toHaveText('not scored');
    await expect(page.getByTestId('loop-text')).toHaveText(`Not scored: ${why}.`);
});

test('an empty list says that nothing was imported yet and links the guide', async ({ page }) => {
    const none = { connected: false, reason: 'no file in the year before', last_import: null };
    await serveIncidents(page, 'viewer', { list: list('outline', [], none) });
    await page.goto('/incidents');

    await expect(page.getByText('No incident imported yet.')).toBeVisible();
    await expect(page.getByRole('link', { name: 'How to import incidents' })).toHaveAttribute(
        'href',
        INCIDENTS_GUIDE_URL,
    );
    const feed = page.getByTestId('incident-feed');
    await expect(feed).toContainText('not connected');
    await expect(feed).toContainText('no file in the year before');
});

test('an import that said there was no incident says so, with the feed connected', async ({
    page,
}) => {
    const empty = { ...FEED, last_import: { ...FEED.last_import!, incidents: 0 } };
    await serveIncidents(page, 'operator', { list: list('full', [], empty) });
    await page.goto('/incidents');

    await expect(
        page.getByText('The last import said there was no incident in its period.'),
    ).toBeVisible();
    await expect(page.getByTestId('incident-feed')).toContainText(
        'last import 2026-12-07 09:00 UTC: no incident for 2026-11-07 to 2026-12-07',
    );
});

test('the list asks for the legal entity of the URL and counts the late reports', async ({
    page,
}) => {
    const asked = await serveIncidents(page, 'viewer', {
        list: list('outline', [fullIncident({ reference: 'INC-2', state: null })]),
    });
    await page.goto(`/incidents?lei=${LEI}`);

    const row = page.getByRole('row', { name: /INC-2/ });
    await expect(row).toContainText('not scored');
    await expect(row.getByRole('link', { name: 'INC-2' })).toHaveAttribute(
        'href',
        `/incidents/${LEI}/INC-2`,
    );
    expect(asked).toContain(`/api/incidents?lei=${LEI}`);
});

test('the DORA feeds panel shows the incident feed connected and links the incidents', async ({
    page,
}) => {
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        let body: unknown = {};
        if (url.pathname === '/api/me') body = { auth_required: false, authenticated: true };
        else if (url.pathname === '/api/dora')
            body = {
                ...dora(null),
                feeds: [
                    { name: 'incident', declared: false, connected: true, reason: null },
                    {
                        name: 'slo',
                        declared: false,
                        connected: false,
                        reason: 'the lake has no ingest path for this feed',
                    },
                ],
            };
        else if (url.pathname === '/api/maturity') body = maturity;
        else if (url.pathname === '/api/scores/tree') body = tree;
        await route.fulfill({ status: 200, json: body });
    });
    await page.goto('/scores?view=dora');

    const feeds = page.getByTestId('score-feeds');
    const incident = feeds.locator('.feed', { hasText: 'incident' });
    await expect(incident).toContainText('connected');
    await expect(incident.getByRole('link', { name: 'incidents' })).toHaveAttribute(
        'href',
        `/incidents?lei=${LEI}`,
    );
    // The SLO feed links the SLOs page, where the SLOs it reads are kept.
    await expect(
        feeds.locator('.feed', { hasText: 'slo' }).getByRole('link', { name: 'SLOs' }),
    ).toHaveAttribute('href', '/slos');
});
