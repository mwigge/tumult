// The pictures of the DORA data exchange of 3.0.10 in the README, the
// landing page and the guides: the Incidents page and one incident, the
// reporting readiness panel of the DORA view with its downloads, and the
// due register of the DR page with a re-test after a change. On the mocked
// pages of the style snapshot, light theme, 1440 px wide. Run with
// `npm run shots:dora-exchange` in web/.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { answerOf, DAY_MS, fullLake } from '../tests/dr-data';
import { NOW_MS, PAGES, serve } from '../tests/style-snapshot-pages';
import type { SnapshotPage } from '../tests/style-snapshot-pages';

const OUT =
    process.env.SHOTS_OUT ??
    fileURLToPath(new URL('../../docs/images/3.0/screenshots/', import.meta.url));
const PAD = 12;
const ns = (ms: number) => ms * 1_000_000;

test.use({ viewport: { width: 1440, height: 1000 }, deviceScaleFactor: 2 });

function named(name: string): SnapshotPage {
    const found = PAGES.find((p) => p.name === name);
    if (!found) throw new Error(`no mocked page ${name}`);
    return found;
}

/** Open a mocked page in the light theme, with some answers laid over its own. */
async function open(page: Page, target: SnapshotPage, api: SnapshotPage['api'] = {}) {
    await page.addInitScript(() => localStorage.setItem('tumult.theme', 'light'));
    await page.clock.setFixedTime(NOW_MS);
    const missing = await serve(page, { ...target, api: { ...target.api, ...api } });
    await page.goto(target.path);
    if (target.heading) await expect(page.locator('h1').first()).toContainText(target.heading);
    return missing;
}

/** A picture of the main part of the page, as long as its content. */
async function shoot(page: Page, file: string) {
    await page.locator('main').screenshot({ path: join(OUT, file), animations: 'disabled' });
}

/** A picture of `part`, with a margin. */
async function crop(page: Page, file: string, part: Locator) {
    await part.scrollIntoViewIfNeeded();
    const box = await part.boundingBox();
    if (!box) throw new Error(`${file}: the part has no box`);
    await page.screenshot({
        path: join(OUT, file),
        clip: {
            x: box.x - PAD,
            y: box.y - PAD,
            width: box.width + 2 * PAD,
            height: box.height + 2 * PAD,
        },
        animations: 'disabled',
    });
}

test('the Incidents page lists the incidents of a legal entity', async ({ page }) => {
    // The list is short: a low window keeps the picture to its content.
    await page.setViewportSize({ width: 1440, height: 360 });
    const missing = await open(page, named('incidents'));
    await expect(page.locator('tbody tr').first()).toBeVisible();
    await shoot(page, 'incidents.png');
    expect(missing).toEqual([]);
});

test('the page of one incident shows its loop, links, reports and dates', async ({ page }) => {
    const missing = await open(page, named('incident'));
    await shoot(page, 'incident-detail.png');
    expect(missing).toEqual([]);
});

test('reporting readiness holds the RoI codes and every DORA export', async ({ page }) => {
    const missing = await open(page, named('dora'));
    const panel = page.getByTestId('dora-readiness');
    await expect(panel.getByRole('button', { name: 'Download B_06.01' })).toBeVisible();
    await expect(panel.getByTestId('dora-exports')).toBeVisible();
    await crop(page, 'dora-exports.png', panel);
    expect(missing).toEqual([]);
});

/** The DR answer of the mocked lake, with ledger due for a re-test after a change. */
function drWithRetest(url: URL) {
    const lake = fullLake(NOW_MS);
    const asked = NOW_MS - 2 * DAY_MS;
    const due = asked + 30 * DAY_MS;
    const targets = lake.targets.map((t) =>
        t.system !== 'ledger'
            ? t
            : {
                  ...t,
                  state: 'due' as const,
                  next_due_at_ns: ns(due),
                  cause: 'change' as const,
                  retest: {
                      function: 'cif-0002',
                      tier: 'critical',
                      requirement: 'dora.art11.6.a.change',
                      cite: 'DORA Art. 11(6)(a)',
                      environment: 'prod',
                      kinds: ['dr', 'chaos'],
                      changes: [
                          {
                              id: 'chg-ledger-2.4.0',
                              service: 'ledger-api',
                              version: '2.4.0',
                              previous: '2.3.1',
                              at_ns: ns(asked),
                              origin: 'declared' as const,
                              reference: 'a1b2c3d',
                          },
                      ],
                      asked_at_ns: ns(asked),
                      due_at_ns: ns(due),
                      state: 'asked' as const,
                  },
              },
    );
    // The summary of the answer counts the states of these targets.
    return answerOf({ ...lake, targets }, url, NOW_MS);
}

test('the due register names the change a DR test must answer', async ({ page }) => {
    // Wide enough for every column of the register.
    await page.setViewportSize({ width: 1760, height: 1000 });
    const missing = await open(page, named('dr'), { '/api/dr': drWithRetest });
    const register = page.locator('section.panel', { has: page.locator('#dr-register') });
    await expect(register.getByText('re-test after ledger-api 2.4.0')).toBeVisible();
    await expect(register.getByText(/1 ok, 2 due/)).toBeVisible();
    await crop(page, 'dr-retest.png', register);
    expect(missing).toEqual([]);
});
