import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';

import { PAGES } from './style-snapshot-pages';

// The API sends times in nanoseconds as JSON numbers. Above 2^53 the
// browser rounds them, so two rows 20 ns apart read as one time. tumultd
// writes "shutdown signal received" twice at shutdown, 20 ns apart. A list
// keyed by the time and the body then had one key twice, and the page
// failed with each_key_duplicate. The API is mocked with the raw JSON text,
// so the numbers reach the page as the daemon writes them.

const me = {
    auth_required: false,
    authenticated: true,
    username: null,
    role: null,
    env_scopes: [],
};

/** Two times above 2^53 that are 20 ns apart; the browser reads them as one. */
const FIRST_NS = '1796581218799569251';
const SECOND_NS = '1796581218799569231';

const logRow = (ts: string) =>
    `{"ts_ns": ${ts}, "severity_text": "INFO", "body": "shutdown signal received", ` +
    `"trace_id": null, "span_id": null, "service_name": "tumultd", "experiment_id": null, ` +
    `"log_attrs": {}, "resource_attrs": {}}`;

const eventRow = (at: string, event: string) =>
    `{"run_id": "run-1", "at_ns": ${at}, "event": "${event}", "detail": null, ` +
    `"actor": null, "prev_hash": null, "new_hash": null, "definition_name": "smoke"}`;

/** Answers each path of `api` with its raw JSON text; every other path is a 404. */
async function serveRaw(page: Page, api: Record<string, string>): Promise<string[]> {
    const missing: string[] = [];
    const table: Record<string, string> = { '/api/me': JSON.stringify(me), ...api };
    await page.route('**/api/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        const body = table[path];
        if (body === undefined) {
            missing.push(path);
            await route.fulfill({ status: 404, json: { error: 'no mock' } });
            return;
        }
        await route.fulfill({ contentType: 'application/json', body });
    });
    return missing;
}

/** The mocks of a page of the style snapshots, as raw JSON text. */
function snapshotApi(name: string): Record<string, string> {
    const target = PAGES.find((candidate) => candidate.name === name);
    const url = new URL(`http://127.0.0.1/?page=${name}`);
    return Object.fromEntries(
        Object.entries(target?.api ?? {}).map(([path, answer]) => [
            path,
            JSON.stringify(typeof answer === 'function' ? answer(url, 'GET') : answer),
        ]),
    );
}

/** The errors the page throws or logs from now on. */
function errorsOf(page: Page): string[] {
    const errors: string[] = [];
    page.on('console', (message) => {
        if (message.type() === 'error') errors.push(message.text());
    });
    page.on('pageerror', (error) => errors.push(error.message));
    return errors;
}

test('the Logs page shows two rows of one body that are 20 ns apart, with no error', async ({
    page,
}) => {
    const errors = errorsOf(page);
    const missing = await serveRaw(page, {
        '/api/logs': `{"count": 2, "logs": [${logRow(FIRST_NS)}, ${logRow(SECOND_NS)}]}`,
        '/api/logs/volume': '{"interval": "1h", "bucket_s": 3600, "rows": []}',
    });

    await page.goto('/logs?range=24h');

    await expect(page.getByRole('heading', { level: 1, name: 'Logs' })).toBeVisible();
    await expect(page.locator('td.body-cell', { hasText: 'shutdown signal received' })).toHaveCount(
        2,
    );
    expect(missing).toEqual([]);
    expect(errors).toEqual([]);
});

test('the Events page shows two events of one run that are 20 ns apart, with no error', async ({
    page,
}) => {
    const errors = errorsOf(page);
    const missing = await serveRaw(page, {
        '/api/events': `{"count": 2, "events": [${eventRow(FIRST_NS, 'passed')}, ${eventRow(SECOND_NS, 'finished')}]}`,
    });

    await page.goto('/events');

    await expect(page.getByRole('heading', { level: 1, name: 'Events' })).toBeVisible();
    await expect(page.locator('a[href="/runs/run-1"]')).toHaveCount(2);
    expect(missing).toEqual([]);
    expect(errors).toEqual([]);
});

test('two malformed ids whose service and id run together into one text are both listed', async ({
    page,
}) => {
    const errors = errorsOf(page);
    const bad = (service: string, id: string) =>
        `{"service": "${service}", "entity_id": "${id}", "truncated": false, "spans": 1, ` +
        `"last_seen_ns": 1, "flagged_at_ingest": true, "reason": "must start with a lower-case letter"}`;
    const conformance =
        `{"as_of_ns": 1, "range": "24h", "contract": {"target": [], "spine": [], "recommended": []}, ` +
        `"summary": {"services": 2, "spine": 0, "target": 0, "none": 2, "malformed_entity_ids": 2}, ` +
        `"entity_id_pattern": "^[a-z]+$", ` +
        `"malformed_entity_ids": [${bad('batch', 'X-1')}, ${bad('batchX', '-1')}], ` +
        `"services": [{"service": "batch", "spans": 1, "last_seen_ns": 1, "level": "none", "missing": [], "keys": []}]}`;
    await serveRaw(page, { ...snapshotApi('resilience'), '/api/otel/conformance': conformance });

    await page.goto('/resilience');

    await expect(page.getByTestId('malformed-ids').locator('li')).toHaveCount(2);
    expect(errors.filter((e) => e.includes('each_key_duplicate'))).toEqual([]);
});

test('a GameDay that runs one experiment twice shows both steps, with no error', async ({
    page,
}) => {
    const errors = errorsOf(page);
    const step =
        '{"path": "a.toon", "compliance_maps": [], "registry_id": "reg-a", "name": "step A"}';
    const day =
        `{"id": "gd-1", "title": "twice", "description": null, "tags": [], "regulatory": null, ` +
        `"scoring": {"pass_threshold": 0.75, "mttr_target_s": 30, "recovery_required": true}, ` +
        `"experiments": [${step}, ${step}], "registered_at_ns": 1, "registered_by": null}`;
    const missing = await serveRaw(page, {
        '/api/gamedays/gd-1': day,
        '/api/gamedays/gd-1/scoreboard':
            '{"bar": 0.9, "tiers": [], "campaigns": [], "best_run_id": null, "achievements": []}',
        '/api/runs': '{"count": 0, "runs": []}',
    });

    await page.goto('/gamedays/gd-1');

    await expect(page.getByRole('cell', { name: 'step A', exact: true })).toHaveCount(2);
    expect(missing).toEqual([]);
    expect(errors).toEqual([]);
});

test('the drawer of a system with no environment lists one objective of two environments twice', async ({
    page,
}) => {
    const errors = errorsOf(page);
    // A system that names no environment reads the verdicts of every one.
    const map = JSON.parse(snapshotApi('starmap')['/api/starmap']);
    const system = map.nodes.find((node: { id: string }) => node.id === 'sys:demo/message-queue');
    map.nodes.push({ ...system, id: 'sys:-/message-queue', env: null });
    const verdict = (environment: string) => ({
        target: 'message-queue',
        environment,
        experiment: 'queue-dependency-loss',
        nfr_id: 'rto',
        kind: 'rto',
        state: 'met',
        criticality: 'blocking',
        threshold: 5,
        observed: 2,
        margin: 3,
    });
    const posture = {
        as_of_ns: 1,
        posture: { score: 41.5, band: 'poor', targets: [] },
        summary: { total: 0, critical: 0, high: 0, medium: 0, low: 0, suppressed: 0 },
        coverage: { kinds: [], targets: [], portfolio: [] },
        top_risks: [],
        nfrs: [verdict('demo'), verdict('staging')],
    };
    await serveRaw(page, {
        '/api/starmap': JSON.stringify(map),
        '/api/posture': JSON.stringify(posture),
    });

    await page.goto('/starmap?sel=sys%3A-%2Fmessage-queue');

    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByText('rto', { exact: true })).toHaveCount(2);
    expect(errors.filter((e) => e.includes('each_key_duplicate'))).toEqual([]);
});
