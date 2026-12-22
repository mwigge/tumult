// The content security policy of Krönika, in the browser against a real
// daemon: the daemon sends the pages with their headers, and the API
// answers are the mocks of the style snapshot, so every page is full of
// charts, tables and maps. A page that breaks the policy fails, and so
// does a page whose own start script has another hash than its header.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { NOW_MS, PAGES, serve } from '../tests/style-snapshot-pages';
import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

let daemon: Daemon;

test.beforeAll(async () => {
    daemon = await startDaemon();
});

test.afterAll(() => {
    daemon?.stop();
});

/** Each break of a policy that the console of `page` names. */
function breaksOf(page: Page): string[] {
    const breaks: string[] = [];
    page.on('console', (message) => {
        if (/content security policy/i.test(message.text())) breaks.push(message.text());
    });
    return breaks;
}

for (const target of PAGES) {
    test(`${target.name} keeps to the policy the daemon sends`, async ({ page }) => {
        const breaks = breaksOf(page);
        await page.clock.setFixedTime(NOW_MS);
        await serve(page, target);

        const answer = await page.goto(`${daemon.base}${target.path}`);
        expect(answer?.headers()['content-security-policy']).toContain("frame-ancestors 'none'");
        // The app runs: it puts its layout, or the sign-in, on the page.
        await expect(page.locator('main, h1').first()).toBeVisible();
        if (target.heading !== null) {
            await expect(
                page.getByRole('heading', { level: 1, name: target.heading, exact: true }),
            ).toBeVisible();
        }
        await target.open?.(page);
        await page.waitForLoadState('networkidle');

        // Chart tips are markup of their own: point at each chart.
        for (const chart of await page.locator('canvas, svg[role="img"]').all()) {
            if (await chart.isVisible()) await chart.hover({ force: true, timeout: 2_000 });
        }
        expect(breaks).toEqual([]);
    });
}

test('a script that a text puts into a page does not run', async ({ page }) => {
    const breaks = breaksOf(page);
    await page.goto(daemon.base);
    await expect(page.locator('button.theme')).toBeVisible();

    await page.evaluate(() => {
        const script = document.createElement('script');
        script.textContent = 'document.title = "ran"';
        document.body.append(script);
    });

    await expect(page).not.toHaveTitle('ran');
    expect(breaks).toHaveLength(1);
});

test('no page shows in a frame', async ({ page }) => {
    // The answer of the API has no policy, so a frame may be put into it
    // and it may be framed itself. Not even this daemon frames a page, so
    // no other site does.
    await page.goto(`${daemon.base}/api/me`);
    await page.evaluate(() => {
        for (const path of ['/runs', '/api/me']) {
            const frame = document.createElement('iframe');
            frame.src = path;
            document.body.append(frame);
        }
    });

    await expect
        .poll(() => page.frames().map((frame) => frame.url()))
        .toEqual([
            `${daemon.base}/api/me`,
            'chrome-error://chromewebdata/',
            `${daemon.base}/api/me`,
        ]);
});

test('a file the page makes itself is saved, as the RoI export is', async ({ page }) => {
    const breaks = breaksOf(page);
    await page.goto(daemon.base);
    await expect(page.locator('button.theme')).toBeVisible();

    const saved = page.waitForEvent('download');
    await page.evaluate(() => {
        const link = document.createElement('a');
        link.href = URL.createObjectURL(new Blob(['a,b'], { type: 'text/csv' }));
        link.download = 'b_06.01.csv';
        link.click();
    });

    expect((await saved).suggestedFilename()).toBe('b_06.01.csv');
    expect(breaks).toEqual([]);
});

test('a report shows in the page with its styles, and no script of it runs', async ({ page }) => {
    // A digest a daemon wrote before this policy, with a script in it.
    const reports = join(daemon.home, 'reports');
    mkdirSync(reports, { recursive: true });
    const digest =
        '<!DOCTYPE html><style>h1 { color: rgb(1, 2, 3) }</style><h1>kept digest</h1>' +
        '<script>document.querySelector("h1").textContent = "ran"</script>';
    writeFileSync(join(reports, 'kept.html'), digest);
    await page.goto(daemon.base);
    await expect(page.locator('button.theme')).toBeVisible();

    // The frame of the Reports page, but without its sandbox attribute: the
    // answer itself must stop the script.
    await page.evaluate(() => {
        const frame = document.createElement('iframe');
        frame.src = '/api/reports/kept.html';
        document.body.append(frame);
    });
    const framed = page.frameLocator('iframe').getByRole('heading');
    await expect(framed).toHaveText('kept digest');
    await expect(framed).toHaveCSS('color', 'rgb(1, 2, 3)');

    await page.goto(`${daemon.base}/api/reports/kept.html`);
    await expect(page.getByRole('heading')).toHaveText('kept digest');
});
