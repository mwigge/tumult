// The incidents of the incident tools on the page Incidents, against a
// mocked API: the list, one incident, its links, and text that tries to be
// more than text.
import { expect, test } from '@playwright/test';

import { EVIL, FEED, list, serveIncidents, toolDetail, toolIncident } from './incidents-data';
import type { ToolIncident } from '../src/lib/types';

const PATH = '/incidents/tool%3Apagerduty-team/PT4KHLK';

const withTools = (view: 'full' | 'outline', ...tools: ToolIncident[]) => ({
    list: { ...list(view, [], FEED, tools) },
});

test('an incident of a tool is in the list with its service and the test it leads to', async ({
    page,
}) => {
    await serveIncidents(page, 'operator', withTools('full', toolIncident()));
    await page.goto('/incidents');
    const panel = page.getByTestId('tool-incidents');
    const row = panel.getByRole('row', { name: /PT4KHLK/ });
    for (const text of ['orders-db is down', 'over', 'P1', 'staging', '42m', 'pagerduty-team'])
        await expect(row).toContainText(text);
    await expect(row.getByRole('link', { name: 'See the test' })).toHaveAttribute(
        'href',
        '/drafts/cand-1',
    );
    await expect(page.getByTestId('connect-note')).toHaveCount(0);
    await row.getByRole('link', { name: 'PT4KHLK' }).click();
    await expect(page).toHaveURL(new RegExp(`${PATH}$`));
});

test('an incident without a test says so and leads to the reason', async ({ page }) => {
    const none = toolIncident({
        status: 'open',
        ended_at: null,
        links: [],
        test: {
            can_make: false,
            why_not: 'The incident is linked to no service.',
            what_to_do: 'Open the incident and add a link to its service.',
        },
    });
    const answers = {
        ...withTools('full', none),
        detail: { ...toolDetail('full'), tool_incident: none },
    };
    await serveIncidents(page, 'operator', answers);
    await page.goto('/incidents');
    const row = page.getByRole('row', { name: /PT4KHLK/ });
    await expect(row).toContainText('not named');
    await expect(row).toContainText('still open');
    await row.getByRole('link', { name: 'none, see why' }).click();
    await expect(page.getByTestId('no-test')).toHaveText('The incident is linked to no service.');
    await expect(page.getByText('What to do: Open the incident and add a link')).toBeVisible();
    await expect(page.getByText('Tumult asks for it when it is over')).toBeVisible();
});

test('without a tool the page says how to connect one', async ({ page }) => {
    await serveIncidents(page, 'operator');
    await page.goto('/incidents');
    const note = page.getByTestId('connect-note');
    await expect(note).toContainText('PagerDuty or incident.io');
    await expect(note.getByRole('link')).toHaveAttribute('href', /connect-your-tools/);
    await expect(page.getByTestId('tool-incidents')).toHaveCount(0);
});

test('an Operator reads the post-mortem and links the incident to a service', async ({ page }) => {
    const detail = toolDetail('full', { post_mortem: '## Cause\n\nA lock on orders.' });
    const asked = await serveIncidents(page, 'operator', { detail });
    await page.goto(PATH);
    await expect(page.getByRole('heading', { name: 'PT4KHLK' })).toBeVisible();
    await expect(page.getByTestId('post-mortem')).toHaveText('## Cause\n\nA lock on orders.');
    await expect(page.getByTestId('incident-test')).toContainText(
        'Stop orders-db for 2 seconds and start it again. It must be back within 10 seconds.',
    );
    const facts = page.getByTestId('tool-incident');
    await expect(facts).toContainText('pagerduty-team, PagerDuty');
    await expect(facts.getByRole('link')).toHaveAttribute(
        'href',
        'https://team.pagerduty.example/incidents/PT4KHLK',
    );
    const form = page.getByTestId('link-form');
    await expect(form.getByLabel('Kind')).toHaveValue('service');
    await form.getByLabel('Target').fill('orders');
    await form.getByRole('button', { name: 'Add link' }).click();
    await expect(page.getByTestId('link-said')).toHaveText('Linked.');
    expect(asked).toContain(`POST /api${PATH}/links`);
});

test('a Viewer reads no text of the incident and is told so', async ({ page }) => {
    const over = { title: null };
    const answers = {
        ...withTools('outline', toolIncident(over)),
        detail: toolDetail('outline', over),
    };
    await serveIncidents(page, 'viewer', answers);
    await page.goto('/incidents');
    await expect(page.getByTestId('tool-incidents')).toContainText('An Operator also reads');
    await page.goto(PATH);
    await expect(page.getByTestId('outline-note')).toContainText('An Operator also reads');
    await expect(page.getByTestId('post-mortem')).toHaveCount(0);
    await expect(page.getByTestId('link-form')).toHaveCount(0);
});

test('an incident whose connector is gone is not called open, and nobody says that it ended', async ({
    page,
}) => {
    const gone = toolIncident({
        status: 'unknown',
        is_read: false,
        ended_at: null,
        test: {
            can_make: false,
            why_not:
                'No connector reads this incident any more, so Tumult can not tell if this incident ended.',
            what_to_do: 'Look for it in its tool.',
        },
    });
    await serveIncidents(page, 'operator', {
        ...withTools('full', gone),
        detail: { ...toolDetail('full'), tool_incident: gone },
    });
    await page.goto('/incidents');
    const row = page.getByRole('row', { name: /PT4KHLK/ });
    await expect(row).toContainText('unknown');
    await expect(row).toContainText('open when last read, ');
    for (const claim of ['still open', 'over', '42m']) await expect(row).not.toContainText(claim);
    await row.getByRole('link', { name: 'PT4KHLK' }).click();
    await expect(page.getByTestId('not-read')).toHaveText(
        'It was open when Tumult last read it, 2026-12-01 12:05 UTC. The connector pagerduty-team does not read the incidents of staging any more, so Tumult can not tell if it ended.',
    );
    await expect(page.getByText('What to do: Look for it in its tool.')).toBeVisible();
    await expect(page.getByText('Tumult asks for it when it is over')).toHaveCount(0);
});

test('an incident that its tool took back has no text, and the page says why', async ({ page }) => {
    const back = { status: 'withdrawn' as const, title: null, post_mortem: null, links: [] };
    await serveIncidents(page, 'operator', { detail: toolDetail('full', back) });
    await page.goto(PATH);
    await expect(page.getByTestId('tool-incident')).toContainText('taken back');
    await expect(page.getByText('so Tumult keeps no text of it')).toBeVisible();
    await expect(page.getByTestId('post-mortem')).toHaveCount(0);
});

test('the text of a tool stays text, and a link of another kind is none', async ({ page }) => {
    const hostile = { title: EVIL, post_mortem: EVIL, severity: EVIL, link: 'javascript:alert(1)' };
    const answers = {
        ...withTools('full', toolIncident(hostile)),
        detail: toolDetail('full', hostile),
    };
    await serveIncidents(page, 'operator', answers);
    for (const [path, id] of [
        ['/incidents', 'tool-incidents'],
        [PATH, 'post-mortem'],
    ]) {
        await page.goto(path);
        await expect(page.getByTestId(id)).toContainText(EVIL);
        await expect(page.locator('main img')).toHaveCount(0);
        await expect(page.locator('a[href^="javascript"]')).toHaveCount(0);
        expect(await page.evaluate(() => 'owned' in window)).toBe(false);
    }
});

for (const width of [390, 1024, 1440]) {
    test(`a long text of a tool stays on the screen at ${width} px`, async ({ page }) => {
        const long = 'x'.repeat(200);
        const over = { title: long, post_mortem: long, reference: 'P'.repeat(64) };
        await page.setViewportSize({ width, height: 900 });
        await serveIncidents(page, 'operator', { detail: toolDetail('full', over) });
        await page.goto(PATH);
        await expect(page.getByTestId('post-mortem')).toBeVisible();
        const tooWide = await page.evaluate(
            () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
        );
        expect(tooWide).toBeLessThanOrEqual(0);
    });
}
