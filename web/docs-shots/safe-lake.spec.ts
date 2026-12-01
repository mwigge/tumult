// The pictures of the safe lake section of the README and the landing
// page, light theme, 900 px wide: there the DORA history and the targets of
// the Overview take the whole width of their panel. Run with
// `npm run shots:safe-lake` in web/.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { overview } from '../tests/chart-theme-data';
import { maturity } from '../tests/dora-data';
import { NOW_MS, PAGES, serve } from '../tests/style-snapshot-pages';
import type { SnapshotPage } from '../tests/style-snapshot-pages';

const OUT =
    process.env.SHOTS_OUT ??
    fileURLToPath(new URL('../../docs/images/3.0/screenshots/', import.meta.url));
const PAD = 12;

test.use({ viewport: { width: 900, height: 1000 }, deviceScaleFactor: 2 });

function named(name: string): SnapshotPage {
    const found = PAGES.find((p) => p.name === name);
    if (!found) throw new Error(`no mocked page ${name}`);
    return found;
}

/** Open a mocked page with some answers laid over its own. */
async function open(page: Page, target: SnapshotPage, api: SnapshotPage['api']) {
    await page.addInitScript(() => localStorage.setItem('tumult.theme', 'light'));
    await page.clock.setFixedTime(NOW_MS);
    const missing = await serve(page, { ...target, api: { ...target.api, ...api } });
    await page.goto(target.path);
    if (target.heading) await expect(page.locator('h1').first()).toContainText(target.heading);
    // The charts draw after their data comes.
    await page.waitForTimeout(800);
    expect(missing).toEqual([]);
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

/** A quarter of the history; a day stored before the register was kept names none. */
const quarter = (
    name: string,
    state: 'stored' | 'today',
    asOf: string,
    level: number,
    index: number,
    unknown: number,
    register: number | null,
) => ({
    quarter: name,
    state,
    as_of: asOf,
    as_of_ns: Date.parse(asOf) * 1_000_000,
    level,
    index,
    unknown_share: unknown,
    reason: null,
    register_version: register,
    params_hash: register === null ? null : '5f1d0c2a9b7e',
    registry_version: register === null ? null : '2026.11.2',
});

test('the DORA history names the register version of each quarter', async ({ page }) => {
    const history = [
        quarter('2026-Q1', 'stored', '2026-03-31', 1, 1.9, 0.6, null),
        quarter('2026-Q2', 'stored', '2026-06-30', 1, 2.1, 0.5, 3),
        quarter('2026-Q3', 'stored', '2026-09-30', 2, 2.8, 0.4, 3),
        quarter('2026-Q4', 'today', '2026-11-14', 2, 3.6, 0.25, 4),
    ];
    await open(page, named('dora'), { '/api/maturity': { ...maturity, history } });
    const part = page.getByTestId('dora-history');
    await expect(part.locator('tbody tr td:last-child')).toHaveText([
        'not recorded',
        'v3',
        'v3',
        'v4',
    ]);
    await crop(page, 'dora-history.png', part);
});

test('only aborted runs give no pass rate, a failed run gives 0%', async ({ page }) => {
    const targets = [
        { target: 'payments-api', experiments: 6, pass_rate: 0.75 },
        { target: 'checkout', experiments: 4, pass_rate: 1 },
        { target: 'ledger', experiments: 3, pass_rate: 2 / 3 },
        { target: 'message-queue', experiments: 2, pass_rate: null },
        { target: 'batch-worker', experiments: 1, pass_rate: 0 },
    ];
    await open(page, named('overview'), { '/api/overview': { ...overview, targets } });
    const part = page.locator('.panel', { hasText: 'Target systems' }).first();
    await expect(part.locator('tbody tr td:last-child')).toHaveText([
        '75%',
        '100%',
        '67%',
        '—',
        '0%',
    ]);
    await crop(page, 'pass-rate.png', part);
});
