import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import type { IncidentDetail, Risk, RiskReport } from '../src/lib/types';
import { holds, NOW_MS, PAGES, serve, STATES } from './style-snapshot-pages';
import type { SnapshotPage } from './style-snapshot-pages';

// Krönika works on a phone, 390 x 844: no page scrolls sideways, the
// side bar folds behind a menu button in a top bar, and a wide table
// scrolls inside its panel.

const PHONE = { width: 390, height: 844 };

test.use({ viewport: PHONE, locale: 'en-US', timezoneId: 'UTC' });

const pageOf = (name: string) => PAGES.find((target) => target.name === name) as SnapshotPage;

/** Open `target` as the style snapshot does: with its answers, its heading and its clicks. */
async function open(page: Page, target: SnapshotPage) {
    await page.clock.setFixedTime(NOW_MS);
    await serve(page, target);
    await page.goto(target.path);
    if (target.heading)
        await expect(
            page.getByRole('heading', { level: 1, name: target.heading, exact: true }),
        ).toBeVisible();
    // A page that waits for an answer never goes idle.
    if (!holds(target)) await page.waitForLoadState('networkidle');
    if (target.open) {
        await target.open(page);
        await page.waitForLoadState('networkidle');
    }
}

/** How far the page reaches past the right edge of the window, once it holds still. */
async function overflow(page: Page): Promise<number> {
    const read = () =>
        page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    let last = await read();
    await expect
        .poll(
            async () => {
                const now = await read();
                const same = now === last;
                last = now;
                return same;
            },
            { message: 'the width of the page holds still', intervals: [250], timeout: 10_000 },
        )
        .toBe(true);
    return last;
}

/** The elements that reach past the right edge of the window further than their parent does. */
const outside = (page: Page) =>
    page.evaluate(() => {
        const edge = window.innerWidth;
        return [...document.querySelectorAll('body *')]
            .filter((el) => {
                const right = el.getBoundingClientRect().right;
                const parent = el.parentElement?.getBoundingClientRect().right ?? 0;
                return right > edge && right > parent && el.checkVisibility();
            })
            .map((el) => `${el.localName}.${[...el.classList].join('.')}`)
            .slice(0, 10);
    });

/** The colour of each pixel of row `y` of a picture, as `rgb(r, g, b)`. The browser reads the PNG. */
const pixelRow = (page: Page, png: Buffer, y: number) =>
    page.evaluate(
        async ({ bytes, y }) => {
            const blob = new Blob([new Uint8Array(bytes)], { type: 'image/png' });
            const bitmap = await createImageBitmap(blob);
            const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
            const context = canvas.getContext('2d') as OffscreenCanvasRenderingContext2D;
            context.drawImage(bitmap, 0, 0);
            const { data } = context.getImageData(0, y, bitmap.width, 1);
            return Array.from(
                { length: bitmap.width },
                (_, x) => `rgb(${data[4 * x]}, ${data[4 * x + 1]}, ${data[4 * x + 2]})`,
            );
        },
        { bytes: [...png], y },
    );

for (const target of [...PAGES, ...STATES]) {
    const title = target.shows ? `${target.path} with ${target.shows}` : target.path;
    test(`${title} does not scroll sideways on a phone`, async ({ page }) => {
        await open(page, target);

        const past = await overflow(page);
        expect(past, `past the edge: ${(await outside(page)).join(', ')}`).toBeLessThanOrEqual(0);
    });
}

test('the menu button opens the side bar and closes it again', async ({ page }) => {
    await open(page, pageOf('overview'));
    const menu = page.getByRole('button', { name: 'Menu' });
    const nav = page.getByRole('navigation');

    await expect(menu).toHaveAttribute('aria-expanded', 'false');
    await expect(nav).toBeHidden();
    const controls = await menu.getAttribute('aria-controls');
    expect(controls, 'the button names what it opens').toBeTruthy();

    await menu.click();
    await expect(menu).toHaveAttribute('aria-expanded', 'true');
    await expect(nav).toBeVisible();
    await expect(page.locator(`[id="${controls}"]`)).toBeVisible();
    await expect(page.locator(`[id="${controls}"]`).getByRole('navigation')).toBeVisible();

    await menu.click();
    await expect(menu).toHaveAttribute('aria-expanded', 'false');
    await expect(nav).toBeHidden();
});

test('Escape closes the menu and gives the focus back to its button', async ({ page }) => {
    await open(page, pageOf('overview'));
    const menu = page.getByRole('button', { name: 'Menu' });
    const nav = page.getByRole('navigation');

    await menu.click();
    await nav.getByRole('link', { name: /Runs/ }).focus();
    await page.keyboard.press('Escape');

    await expect(nav).toBeHidden();
    await expect(menu).toHaveAttribute('aria-expanded', 'false');
    await expect(menu).toBeFocused();
});

test('choosing an entry of the menu opens its page and closes the menu', async ({ page }) => {
    const overview = pageOf('overview');
    await open(page, { ...overview, api: { ...overview.api, ...pageOf('runs').api } });
    const menu = page.getByRole('button', { name: 'Menu' });
    const nav = page.getByRole('navigation');

    await menu.click();
    await nav.getByRole('link', { name: /Runs/ }).click();

    await expect(page).toHaveURL(/\/runs$/);
    await expect(page.getByRole('heading', { level: 1, name: 'Runs', exact: true })).toBeVisible();
    await expect(nav).toBeHidden();
    await expect(menu).toHaveAttribute('aria-expanded', 'false');
});

test.describe('on a touch screen', () => {
    test.use({ hasTouch: true });

    test('a tap outside the open menu closes it, and a tap in it does not', async ({ page }) => {
        await open(page, pageOf('overview'));
        const menu = page.getByRole('button', { name: 'Menu' });
        const nav = page.getByRole('navigation');
        const side = page.locator('#side');
        const focusIn = (selector: string) =>
            page.evaluate(
                (s) => document.querySelector(s)?.contains(document.activeElement) ?? false,
                selector,
            );

        await menu.tap();
        await expect(nav).toBeVisible();
        await side.tap({ position: { x: 4, y: 4 } });
        await expect(nav).toBeVisible();
        await expect(menu).toHaveAttribute('aria-expanded', 'true');

        await nav.getByRole('link', { name: /Runs/ }).focus();
        await page.getByRole('heading', { level: 1, name: 'Overview', exact: true }).tap();
        await expect(nav).toBeHidden();
        await expect(menu).toHaveAttribute('aria-expanded', 'false');
        // The focus goes where the tap went: not into the hidden menu, and
        // not back up to the menu button.
        expect(await focusIn('#side')).toBe(false);
        await expect(menu).not.toBeFocused();

        // The menu button is not outside the menu: it still opens and closes it.
        await menu.tap();
        await expect(nav).toBeVisible();
        await menu.tap();
        await expect(nav).toBeHidden();
    });
});

test('on a wide screen the side bar shows and the menu button does not', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(page, pageOf('overview'));

    await expect(page.getByRole('navigation')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Menu' })).toBeHidden();
});

for (const name of ['runs', 'schedules']) {
    const target = pageOf(name);
    test(`the wide table of ${target.path} scrolls inside its panel`, async ({ page }) => {
        await open(page, target);
        const table = page.locator('table.data').first();

        // A box between the table and the edge of its panel scrolls sideways.
        const scrolls = await table.evaluate((el) => {
            const panel = el.closest('.panel');
            for (let box = el.parentElement; box && panel?.contains(box); box = box.parentElement) {
                const { overflowX } = getComputedStyle(box);
                const scroller = overflowX === 'auto' || overflowX === 'scroll';
                if (scroller && box.scrollWidth > box.clientWidth) return true;
            }
            return false;
        });
        expect(scrolls, 'the table is wider than its panel, and the panel scrolls').toBe(true);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
    });
}

/** A finding as the scan of a real lake gives it: a long title, a long target and a long detail. */
const finding = (id: string, title: string): Risk => ({
    id,
    rule: 'objective_breached',
    severity: 'high',
    rank: 90,
    title,
    detail:
        `The latest run of ${title} was not recovered when its watch ended, at least 2.517s ` +
        'after the outage, against a threshold of 5 (blocking objective).',
    target: 'payments-ledger-primary',
    environment: 'prod',
    subject: `${title}/rto`,
    recommended_kind: 'dr',
    evidence: ['run-1'],
    suppression: null,
    test: {
        can_make: false,
        why_not: 'no dr test fits ledger: no registered experiment names it as its target',
        what_to_do:
            'Tumult does not know ledger yet. Register an experiment that has it as target.',
    },
});

/** The Resilience page with findings whose titles are longer than a phone is wide. */
function resilienceWithFindings(posted: string[]): SnapshotPage {
    const resilience = pageOf('resilience');
    const scan = resilience.api['/api/risks'] as RiskReport;
    const accepted: Risk = {
        ...finding('r_accepted', 'ledger fails over and does not come back breached objective rto'),
        suppression: {
            risk_id: 'r_accepted',
            reason: 'the replacement ledger ships next week',
            actor: 'alice',
            at_ns: NOW_MS * 1e6,
            expires_at_ns: null,
        },
    };
    return {
        ...resilience,
        api: {
            ...resilience.api,
            '/api/risks': {
                ...scan,
                risks: [
                    finding(
                        'r_1',
                        'ledger fails over and does not come back breached objective rto',
                    ),
                    // A name with no space in it, as an experiment slug has.
                    finding('r_2', 'ledger-fails-over-and-does-not-come-back-within-its-rto'),
                ],
                suppressed: [accepted],
                summary: { ...scan.summary, high: 2, suppressed: 1 },
            },
            '/api/risks/r_1/suppress': (url: URL, method: string) => {
                posted.push(`${method} ${url.pathname}`);
                return {
                    id: 's-1',
                    risk_id: 'r_1',
                    reason: 'known',
                    actor: 'dave',
                    at_ns: NOW_MS * 1e6,
                    expires_at_ns: null,
                    prev_hash: null,
                    new_hash: 'h1',
                };
            },
        },
    };
}

/** Whether the whole of `box` is inside the width of the phone. */
const across = (box: { x: number; width: number } | null) =>
    box !== null && box.x >= 0 && box.x + box.width <= PHONE.width;

test('long findings on /resilience fit a phone, in full, with each accept on screen', async ({
    page,
}) => {
    await open(page, resilienceWithFindings([]));

    expect(
        await overflow(page),
        `past the edge: ${(await outside(page)).join(', ')}`,
    ).toBeLessThanOrEqual(0);
    // A title has a line of its own on the narrow screen, and wraps there:
    // none is cut.
    const titles = page.locator('[data-testid="risks"] .title');
    const cut = await titles.evaluateAll(
        (all) => all.filter((t) => t.scrollWidth > t.clientWidth).length,
    );
    expect(cut, 'risk titles cut short').toBe(0);
    const squeezed = await titles.evaluateAll(
        (all) =>
            all.filter((t) => t.clientWidth < (t.parentElement as HTMLElement).clientWidth).length,
    );
    expect(squeezed, 'risk titles without a line of their own').toBe(0);
    const accepts = page.getByRole('button', { name: 'accept', exact: true });
    await expect(accepts).toHaveCount(2);
    for (const accept of await accepts.all()) {
        expect(across(await accept.boundingBox()), 'accept is inside the screen').toBe(true);
    }
});

test('the accept form of a long finding fits a phone, and Accept sends it', async ({ page }) => {
    const posted: string[] = [];
    await open(page, resilienceWithFindings(posted));

    await page.getByRole('button', { name: 'accept', exact: true }).first().click();
    const form = page.locator('form.suppress');
    await expect(form).toBeVisible();
    expect(
        await overflow(page),
        `past the edge: ${(await outside(page)).join(', ')}`,
    ).toBeLessThanOrEqual(0);
    const submit = form.getByRole('button', { name: 'Accept', exact: true });
    for (const part of [form.getByRole('textbox', { name: 'Reason' }), submit]) {
        expect(across(await part.boundingBox()), 'the form is inside the screen').toBe(true);
    }

    await form.getByRole('textbox', { name: 'Reason' }).fill('known');
    await form.getByRole('textbox', { name: 'Your name' }).fill('dave');
    await submit.click();
    await expect.poll(() => posted).toEqual(['POST /api/risks/r_1/suppress']);
});

test('an incident with long names in its reports fits a phone', async ({ page }) => {
    const incident = pageOf('incident');
    const [path] = Object.keys(incident.api);
    const detail = incident.api[path] as IncidentDetail;
    const fields = {
        ...detail.incident?.fields,
        '2.5': ['critical_services_affected', 'duration_and_service_downtime'],
        '3.33': true,
    };
    const long = { ...detail, incident: { ...detail.incident, fields } };
    await open(page, { ...incident, api: { ...incident.api, [path]: long } });

    await expect(page.getByTestId('incident-text')).toContainText('Temporary actions taken');
    expect(
        await overflow(page),
        `past the edge: ${(await outside(page)).join(', ')}`,
    ).toBeLessThanOrEqual(0);
});

test('the accepted findings of /resilience fit a phone', async ({ page }) => {
    await open(page, resilienceWithFindings([]));

    await page.getByRole('button', { name: '1 suppressed' }).click();
    await expect(page.getByRole('heading', { name: 'Accepted for now' })).toBeVisible();
    expect(
        await overflow(page),
        `past the edge: ${(await outside(page)).join(', ')}`,
    ).toBeLessThanOrEqual(0);
});

for (const name of ['runs', 'events', 'manual']) {
    const target = pageOf(name);
    test(`each row of the wrapped group of ${target.path} starts with one line`, async ({
        page,
    }) => {
        await open(page, target);
        const group = page.locator('.seg').first();
        // Each row of buttons: the middle of its height, and where its first
        // and second buttons start, from the left edge of the group.
        const { line, rows } = await group.evaluate((el) => {
            const box = el.getBoundingClientRect();
            const byRow = new Map<number, number[]>();
            for (const button of el.querySelectorAll('button')) {
                const at = button.getBoundingClientRect();
                const top = Math.round(at.top - box.top);
                byRow.set(top, [...(byRow.get(top) ?? []), at.left - box.left]);
            }
            const height = (el.querySelector('button') as Element).getBoundingClientRect().height;
            return {
                line: getComputedStyle(el).borderLeftColor,
                rows: [...byRow].map(([top, lefts]) => ({
                    y: Math.round(top + height / 2),
                    second: lefts.length > 1 ? Math.round(lefts[1]) : null,
                })),
            };
        });
        expect(rows.length, 'the group wraps at phone width').toBeGreaterThan(1);

        const png = await group.screenshot();
        for (const [index, row] of rows.entries()) {
            const pixels = await pixelRow(page, png, row.y);
            const lines = (from: number, to: number) =>
                pixels.slice(Math.max(0, from), to).filter((pixel) => pixel === line).length;
            expect(lines(0, 4), `the left edge of row ${index + 1} is one line`).toBe(1);
            if (row.second === null) continue;
            expect(
                lines(row.second - 3, row.second + 3),
                `the line between the first two buttons of row ${index + 1} is one line`,
            ).toBe(1);
        }
    });
}
