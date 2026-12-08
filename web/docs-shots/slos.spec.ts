// The pictures of the SLO pages in docs/guides/slis-and-slos.md and
// docs/reference/kronika-pages.md: the list, the page of one SLO and the
// guided flow with a proposal in use and its file checked, on the mocked
// pages of the style snapshot, light theme, 1440 px wide. Run with
// `npm run shots:slos` in web/.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { NOW_MS, PAGES, serve } from '../tests/style-snapshot-pages';
import type { SnapshotPage } from '../tests/style-snapshot-pages';

const OUT =
    process.env.SHOTS_OUT ??
    fileURLToPath(new URL('../../docs/images/3.0/screenshots/', import.meta.url));

test.use({ viewport: { width: 1440, height: 1000 }, deviceScaleFactor: 2 });

function named(name: string): SnapshotPage {
    const found = PAGES.find((p) => p.name === name);
    if (!found) throw new Error(`no mocked page ${name}`);
    return found;
}

/** Open the mocked page `name` in the light theme. */
async function open(page: Page, name: string) {
    const target = named(name);
    await page.addInitScript(() => localStorage.setItem('tumult.theme', 'light'));
    await page.clock.setFixedTime(NOW_MS);
    const missing = await serve(page, target);
    await page.goto(target.path);
    if (target.heading) await expect(page.locator('h1').first()).toContainText(target.heading);
    return missing;
}

/** A picture of the main part of the page, as long as its content. */
async function shoot(page: Page, file: string) {
    await page.locator('main').screenshot({ path: join(OUT, file), animations: 'disabled' });
}

test('the SLOs page lists each SLO with how it stands', async ({ page }) => {
    const missing = await open(page, 'slos');
    await expect(page.locator('tbody tr')).toHaveCount(2);
    await shoot(page, 'slos.png');
    expect(missing).toEqual([]);
});

test('the page of one SLO shows its numbers, days, alerts and versions', async ({ page }) => {
    const missing = await open(page, 'slo');
    await expect(page.getByText('id: orders-availability')).toBeVisible();
    await shoot(page, 'slo-detail.png');
    expect(missing).toEqual([]);
});

test('the guided flow with a proposal in use and its file checked', async ({ page }) => {
    const missing = await open(page, 'slos-new');
    await page.getByRole('button', { name: 'Propose SLIs' }).click();
    await page.getByRole('button', { name: /^Use / }).first().click();
    await page.getByRole('button', { name: 'Check the SLO' }).click();
    await expect(page.getByTestId('slo-file')).toBeVisible();
    await shoot(page, 'slos-new.png');
    expect(missing).toEqual([]);
});
