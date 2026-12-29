import { expect, test } from '@playwright/test';
import type { Page, Route } from '@playwright/test';

import { tabTo } from './keyboard';

// The blast radius of a run: the target its steps name, and what the Star
// Map knows to depend on it, on the page of the run and on New run. The API
// is mocked here with the answers that the `blast_radius` tests of
// tumult-api pin.

const person = (env_scopes: string[]) => ({
    auth_required: true,
    authenticated: true,
    username: 'olga',
    role: 'operator',
    env_scopes,
});

const step = (verb: string) => ({
    step: `${verb}-postgres`,
    provider: 'tumult-containers',
    action: `${verb}-container`,
    targets: { container_id: 'demo-postgres' },
});

const scope = {
    blast_radius: null,
    actions: [step('pause'), step('unpause')],
    guards: [],
    max_concurrent_faults: null,
    only_measures: false,
    target: { system: 'demo-postgres', environment: 'demo' },
    affects: { targets: [{ name: 'demo-postgres', namespace: null }], steps_without_target: 0 },
};

const plan = {
    title: 'Demo pause',
    description: '',
    tags: [],
    estimate: null,
    baseline: null,
    hypothesis: null,
    guards: [],
    method: [],
    rollbacks: [],
    rollbacks_only_after_method: false,
    controls: [],
    regulatory: null,
    blast_radius: null,
    scope,
};

const service = (label: string, through: string | null = null) => ({
    id: `svc:${label}`,
    kind: 'service',
    label,
    hops: through ? 2 : 1,
    through,
});

const SYSTEM = {
    id: 'sys:demo/demo-postgres',
    kind: 'system',
    label: 'demo-postgres',
    total: 0,
    direct: 0,
    depth: 1,
    map_env: 'demo',
    dependants: [],
};

const SERVICE = {
    ...SYSTEM,
    id: 'svc:demo-postgres',
    kind: 'service',
    total: 3,
    direct: 2,
    depth: 2,
    map_env: null,
    dependants: [
        service('demo-app'),
        service('order-archive'),
        service('demo-traffic', 'demo-app'),
    ],
};

const answer = (nodes: unknown[]) => ({
    as_of_ns: 1_700_000_000e9,
    range: '7d',
    env: 'demo',
    truncated: false,
    targets: [{ target: 'demo-postgres', nodes }],
});

const run = {
    id: 'run-1',
    registry_id: 'reg-1',
    state: 'pending_approval',
    params_json: null,
    experiment_id: null,
    rollback_status: null,
    error: null,
    queued_at_ns: 1_700_000_000e9,
    started_at_ns: null,
    ended_at_ns: null,
    definition_name: 'Demo pause',
};

const audit = [
    {
        run_id: 'run-1',
        at_ns: 1_700_000_000e9,
        event: 'requested_context',
        detail: '{"env":"demo","target":null}',
        actor: 'olga',
    },
];

const definition = {
    id: 'reg-1',
    name: 'Demo pause',
    content_hash: 'ab'.repeat(32),
    registered_by: 'olga',
    registered_at_ns: 1_700_000_000e9,
    definition_toon: 'title: x',
};

interface Asked {
    dryRuns: { env?: string }[];
    maps: string[];
}

/** Mock the API: `map` answers the question for the dependants. */
async function mock(
    page: Page,
    map: (route: Route) => Promise<void>,
    scopes: string[] = [],
): Promise<Asked> {
    const asked: Asked = { dryRuns: [], maps: [] };
    const answers: Record<string, unknown> = {
        '/api/me': person(scopes),
        '/api/runs/run-1': { run, audit, approval: { request: null, decisions: [] } },
        '/api/registry': { count: 1, definitions: [definition] },
        '/api/registry/reg-1': { definition },
    };
    await page.route('**/api/**', async (route) => {
        const url = new URL(route.request().url());
        if (url.pathname === '/api/starmap/dependants') {
            asked.maps.push(url.search);
            await map(route);
            return;
        }
        if (url.pathname === '/api/runs/dry-run') {
            const { env } = route.request().postDataJSON() as { env?: string };
            asked.dryRuns.push({ env });
            // As the API does for a user with scopes; it takes `dev` for no environment.
            if (scopes.length > 0 && !scopes.includes(env ?? 'dev')) {
                await route.fulfill({ status: 403, json: { error: 'outside the scopes' } });
                return;
            }
            const execution_context = { env, tier: 'T3', error: null, cannot_approve: null };
            const said = { valid: true, registry_id: 'reg-1', allowed: true, refusals: [] };
            await route.fulfill({ json: { ...said, plan, execution_context } });
            return;
        }
        const json = answers[url.pathname];
        await route.fulfill(json ? { json } : { status: 404, json: { error: 'not found' } });
    });
    return asked;
}

const nodes = (list: unknown[]) => (route: Route) => route.fulfill({ json: answer(list) });

test('the page of a run names its target once and what depends on it', async ({ page }) => {
    const asked = await mock(page, nodes([SERVICE, SYSTEM]));
    await page.goto('/runs/run-1');

    const panel = page.getByTestId('run-scope');
    await expect(panel).toContainText('container_id: demo-postgres');
    await expect(panel).toContainText('Declared target: demo-postgres in demo');
    await expect(panel).toContainText('Affects 1 target: demo-postgres.');
    const map = panel.getByTestId('map-dependants');
    await expect(map).toContainText('3 systems depend on demo-postgres, 2 of them directly.');
    await expect(map.getByRole('listitem')).toHaveText([
        /^demo-app\s+service, directly$/,
        /^order-archive\s+service, directly$/,
        /^demo-traffic\s+service, through demo-app$/,
    ]);
    await expect(map).toContainText('They are possibly the same: nothing joins them.');
    await expect(map).toContainText('From the Star Map of the last 7 days');
    const link = map.getByRole('link', { name: 'Open the blast radius on the Star Map' });
    await expect(link).toHaveAttribute(
        'href',
        '/starmap?view=blast&focus=svc%3Ademo-postgres&env=demo',
    );
    expect(asked.maps).toEqual(['?target=demo-postgres&env=demo']);
});

test('the map is asked once while the page reads the run again', async ({ page }) => {
    const asked = await mock(page, nodes([SERVICE, SYSTEM]));
    let reads = 0;
    page.on('request', (r) => {
        if (new URL(r.url()).pathname === '/api/runs/run-1') reads += 1;
    });
    await page.goto('/runs/run-1');
    await expect.poll(() => reads, { timeout: 15_000 }).toBeGreaterThan(2);
    expect(asked.maps).toHaveLength(1);
    expect(asked.dryRuns).toHaveLength(1);
});

test('a long answer says how many it leaves out', async ({ page }) => {
    await mock(page, nodes([{ ...SERVICE, total: 13 }]));
    await page.goto('/runs/run-1');
    const map = page.getByTestId('map-dependants');
    await expect(map).toContainText('13 systems depend on demo-postgres, 2 of them directly.');
    await expect(map).toContainText('And 10 more.');
});

test('two nodes of one name are one list, with the note once', async ({ page }) => {
    const outside = {
        ...SERVICE,
        id: 'ext:demo-postgres',
        kind: 'ext',
        total: 2,
        direct: 1,
        dependants: [service('demo-app'), service('demo-traffic', 'demo-app')],
    };
    await mock(page, nodes([SERVICE, outside, SYSTEM]));
    await page.goto('/runs/run-1');
    const map = page.getByTestId('map-dependants');
    await expect(map.getByText('systems depend on')).toHaveText(
        '3 systems depend on demo-postgres, 2 of them directly.',
    );
    await expect(map.getByRole('listitem')).toHaveCount(3);
    await expect(map.getByText('possibly the same')).toHaveCount(1);
    // Each node keeps its link: the map shows the way to one at a time.
    await expect(map.getByRole('link')).toHaveText([
        'Open the blast radius of svc:demo-postgres on the Star Map',
        'Open the blast radius of ext:demo-postgres on the Star Map',
    ]);
});

test('a target with no known dependant says so and promises nothing', async ({ page }) => {
    await mock(page, nodes([SYSTEM]));
    await page.goto('/runs/run-1');
    const map = page.getByTestId('map-dependants');
    await expect(map).toContainText(
        'The Star Map shows nothing that depends on demo-postgres. That does not mean that nothing does.',
    );
    await expect(map.getByRole('listitem')).toHaveCount(0);
    await expect(map.getByRole('link')).toHaveAttribute(
        'href',
        '/starmap?view=blast&focus=sys%3Ademo%2Fdemo-postgres&env=demo',
    );
});

test('a target that is not on the map gets no word and no link', async ({ page }) => {
    const asked = await mock(page, nodes([]));
    await page.goto('/runs/run-1');
    const panel = page.getByTestId('run-scope');
    await expect(panel).toContainText('Affects 1 target: demo-postgres.');
    await expect.poll(() => asked.maps.length).toBe(1);
    await expect(panel.getByTestId('map-dependants')).toHaveCount(0);
    await expect(panel.getByRole('link')).toHaveCount(0);
    await expect(panel).not.toContainText('Star Map');
});

test('a map that is slow leaves the rest of the page alone', async ({ page }) => {
    let release = () => {};
    const held = new Promise<void>((done) => (release = done));
    await mock(page, async (route) => {
        await held;
        await route.fulfill({ json: answer([SERVICE, SYSTEM]) });
    });
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('run-scope')).toContainText('Affects 1 target');
    await expect(page.getByText('Audit trail (1)')).toBeVisible();
    await expect(page.getByTestId('map-dependants').getByRole('status')).toHaveText(
        'Reading the Star Map…',
    );
    release();
    await expect(page.getByTestId('map-dependants')).toContainText('3 systems depend');
});

test('a map that fails says so and leaves the rest of the page alone', async ({ page }) => {
    await mock(page, (route) => route.fulfill({ status: 503, json: { error: 'busy' } }));
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('map-dependants').getByRole('alert')).toHaveText(
        'The Star Map did not answer, so what depends on the target is not shown.',
    );
    await expect(page.getByTestId('run-scope')).toContainText('Affects 1 target: demo-postgres.');
    await expect(page.getByText('Audit trail (1)')).toBeVisible();
});

test('a user with scopes reads the plan in the environment of the run', async ({ page }) => {
    const asked = await mock(page, nodes([SYSTEM]), ['demo']);
    await page.goto('/runs/run-1');
    await expect(page.getByTestId('run-scope')).toContainText('Affects 1 target: demo-postgres.');
    await expect(page.getByTestId('map-dependants')).toContainText('shows nothing that depends');
    expect(asked.dryRuns).toEqual([{ env: 'demo' }]);
    expect(asked.maps).toEqual(['?target=demo-postgres&env=demo']);
});

test('New run shows the person who asks the same words', async ({ page }) => {
    const asked = await mock(page, nodes([SERVICE, SYSTEM]));
    await page.goto('/runs/new?registry_id=reg-1');
    await page.getByLabel('Environment').fill('demo');
    await page.getByRole('button', { name: 'Dry run' }).click();
    const map = page.getByTestId('map-dependants');
    await expect(map).toContainText('3 systems depend on demo-postgres, 2 of them directly.');
    await expect(page.getByText('Affects 1 target: demo-postgres.')).toBeVisible();
    await expect(page.getByRole('button', { name: /^Start run/ })).toHaveText(
        'Start run — affects 1 target',
    );
    // Another word in the field is no other dry run.
    await page.getByLabel('Environment').fill('demo-2');
    await expect(page.getByText('Parameters changed since the dry run')).toBeVisible();
    expect(asked.maps).toEqual(['?target=demo-postgres&env=demo']);
});

test('the link to the map is reached with the keyboard and opens it', async ({ page }) => {
    await mock(page, nodes([SERVICE, SYSTEM]));
    await page.goto('/runs/run-1');
    const link = page.getByRole('link', { name: 'Open the blast radius on the Star Map' });
    await tabTo(page, link);
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/starmap\?view=blast&focus=svc%3Ademo-postgres&env=demo$/);
});

// The colour of a text against what is behind it, as WCAG measures it.
const contrasts = (root: Element) => {
    const parse = (text: string) => (text.match(/[\d.]+/g) ?? []).map(Number);
    const light = ([r, g, b]: number[]) => {
        const [x, y, z] = [r, g, b].map((v) => {
            const c = v / 255;
            return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * x + 0.7152 * y + 0.0722 * z;
    };
    const behind = (el: Element | null): number[] => {
        if (!el) return [255, 255, 255];
        const [r, g, b, a = 1] = parse(getComputedStyle(el).backgroundColor);
        return a === 1 ? [r, g, b] : behind(el.parentElement);
    };
    return [...root.querySelectorAll('h3, p, li, span, a')].map((el) => {
        const [a, b] = [light(parse(getComputedStyle(el).color)), light(behind(el))];
        return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    });
};

for (const theme of ['light', 'dark']) {
    for (const width of [1440, 390]) {
        test(`the words are readable and fit, ${theme} theme, ${width} px wide`, async ({
            page,
        }, info) => {
            await page.setViewportSize({ width, height: 900 });
            await page.addInitScript((t) => localStorage.setItem('tumult.theme', t), theme);
            await mock(page, nodes([SERVICE, SYSTEM]));
            await page.goto('/runs/run-1');
            const map = page.getByTestId('map-dependants');
            await expect(map.getByRole('link')).toBeVisible();
            expect(Math.min(...(await map.evaluate(contrasts)))).toBeGreaterThanOrEqual(4.5);
            const over = await page.evaluate(
                () => document.documentElement.scrollWidth - window.innerWidth,
            );
            expect(over).toBeLessThanOrEqual(0);
            await page
                .getByTestId('run-scope')
                .screenshot({ path: info.outputPath(`panel-${theme}-${width}.png`) });
        });
    }
}

test('the audit trail and the decisions of a run fit a phone', async ({ page }, info) => {
    await page.setViewportSize({ width: 390, height: 900 });
    await mock(page, nodes([]));
    const detail = 'binds plan 5e2551224ff647e48decb827655574441141c8f76fc5676a673bd2a75804511a';
    const line = (event: string) => ({ ...audit[0], event, detail, actor: 'demo-agent' });
    const decided = { run_id: 'run-1', approver: 'administrator', decision: 'approved' };
    const request = {
        run_id: 'run-1',
        tier: 'T3',
        env: 'demo',
        target: null,
        pin_hash: 'ab'.repeat(32),
        quorum_required: 1,
        approved_count: 1,
        approver_role: 'admin',
        binding: 1,
        tools: null,
        requested_by: 'demo-agent',
        requested_at_ns: 1_700_000_000e9,
        expires_at_ns: 1_700_000_000e9,
        consumed_at_ns: null,
        break_glass: false,
    };
    await page.route('**/api/runs/run-1', (route) =>
        route.fulfill({
            json: {
                run,
                audit: [audit[0], line('dispatch_queued')],
                approval: {
                    request,
                    decisions: [
                        { ...decided, note: `checked: ${detail}`, decided_at_ns: 1_700_000_000e9 },
                    ],
                },
            },
        }),
    );
    await page.goto('/runs/run-1');
    const entries = page.locator('.audit .entry');
    await expect(entries).toHaveCount(3);
    await page.screenshot({ path: info.outputPath('run-390.png'), fullPage: true });
    for (const entry of await entries.all()) {
        const over = await entry.evaluate((row) => {
            const edge = row.parentElement?.getBoundingClientRect().right ?? 0;
            return [...row.children].map((c) => c.getBoundingClientRect().right - edge);
        });
        expect(Math.max(...over)).toBeLessThanOrEqual(0.5);
        // Nothing is cut in a box of its own either.
        const cut = await entry.evaluate((row) =>
            [...row.children].some((c) => c.scrollWidth > c.clientWidth + 1 && c.clientWidth > 0),
        );
        expect(cut).toBe(false);
    }
});
