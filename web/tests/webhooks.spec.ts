import { expect, test } from '@playwright/test';

import { NOW_MS, PAGES, serve } from './style-snapshot-pages';
import type { SnapshotPage } from './style-snapshot-pages';

// The Webhooks page names the events a webhook can take, as the daemon
// lists them, next to the field. A stored webhook with a name that is no
// event still shows, marked.

const webhooks = PAGES.find((target) => target.name === 'webhooks') as SnapshotPage;

test('the webhooks page lists the event names and marks a name that is no event', async ({
    page,
}) => {
    await page.clock.setFixedTime(NOW_MS);
    await serve(page, webhooks);
    await page.goto(webhooks.path);

    await expect(page.getByTestId('webhook-event-names')).toHaveText(
        'Event names: enqueued, started, passed, failed',
    );
    await expect(page.getByRole('cell', { name: 'run.failed (no such event)' })).toBeVisible();
});
