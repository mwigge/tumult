// The Incidents pages of a real daemon: `tumultd` reads the org file of the
// Krönika demo, and the demo incident is filled in as its seed fills it and
// imported through the API. The incident is open until a run of its linked
// test passes: `tumult run` hands the daemon one, and the incident closes.
// What the pages show is compared with what the API says.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from '@playwright/test';

import type { Incident, IncidentList } from '../src/lib/types';
import { allowSteps, binary, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const DEMO = fileURLToPath(new URL('../../demo/kronika/', import.meta.url));
const LEI = '529900T8BM49AURSDO55';
const REFERENCE = 'DEMO-INC-1';
const TEST = 'api-worker freeze — heartbeat recovers after SIGSTOP injection';

// A run of the linked test of the demo incident on api-worker, a service of
// cif-0001, that holds its steady state.
const linkedTest = `title: ${TEST}
description: A probe reads a file that no step changes

target:
  system: api-worker
  environment: live

steady_state_hypothesis:
  title: The worker is ok
  probes[1]:
    - name: state
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "cat state"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "^ok$"

method[1]:
  - name: look
    activity_type: probe
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "cat state"
      timeout_s: 5.0
`;

/** It tells Tumult the container of api-worker. No test here starts it. */
const container = `title: The worker freezes
target:
  system: api-worker
  environment: live
method[1]:
  - name: freeze
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: api-worker
`;

let daemon: Daemon;

test.describe.configure({ mode: 'serial' });

test.beforeAll(async () => {
    daemon = await startDaemon(readFileSync(join(DEMO, 'org.yaml'), 'utf8'));
    writeFileSync(join(daemon.home, 'state'), 'ok\n');
});

test.afterAll(() => {
    daemon?.stop();
});

/** The demo incident file as the seed of the demo fills it in today. */
function demoFile(): string {
    const filled = spawnSync('sh', [join(DEMO, 'incidents', 'seed-incidents.sh'), '--print'], {
        encoding: 'utf8',
    });
    expect(filled.status, filled.stderr).toBe(0);
    return filled.stdout;
}

/** The demo incident as the API lists it. */
async function listed(): Promise<{ list: IncidentList; incident: Incident }> {
    const list = (await (await fetch(`${daemon.base}/api/incidents`)).json()) as IncidentList;
    const incident = list.incidents.find((i) => i.reference === REFERENCE);
    if (!incident) throw new Error(`no ${REFERENCE} in ${JSON.stringify(list)}`);
    return { list, incident };
}

test('the demo incident imports, and its page shows its late report and its text', async ({
    page,
}) => {
    const body = demoFile();
    // The daemon writes the register of the org file to the lake after it
    // starts; an import waits for it.
    await expect
        .poll(
            async () => {
                const answer = await fetch(`${daemon.base}/api/incidents/import?format=tumult`, {
                    method: 'POST',
                    headers: { 'content-type': 'application/octet-stream' },
                    body,
                });
                return answer.status;
            },
            { message: 'the import is taken', timeout: 30_000 },
        )
        .toBe(200);
    const { list, incident } = await listed();
    expect(list.feed?.connected).toBe(true);
    expect(incident.state?.closed).toBe(false);
    expect(incident.state?.late).toHaveLength(1);

    await page.goto(`${daemon.base}/incidents`);
    await expect(page.getByTestId('incident-feed')).toContainText('connected');
    const row = page.getByRole('row', { name: new RegExp(REFERENCE) });
    await expect(row).toContainText('open');
    await row.getByRole('link', { name: REFERENCE }).click();
    await expect(page).toHaveURL(`${daemon.base}/incidents/${LEI}/${REFERENCE}`);
    await expect(page.getByTestId('late-reports')).toHaveText(incident.state?.late[0] ?? '');
    await expect(page.getByTestId('incident-text')).toContainText(
        'Demo: the order API stopped taking payments.',
    );
    await expect(page.getByTestId('loop-text')).toContainText(
        'A linked test has not passed since the incident was over.',
    );
});

test('a passing run of the linked test closes the incident', async ({ page }) => {
    writeFileSync(join(daemon.home, 'linked.toon'), linkedTest);
    allowSteps(daemon, 'linked.toon', ['state', 'look']);
    const run = spawnSync(binary('TUMULT_BIN'), ['run', 'linked.toon'], {
        cwd: daemon.home,
        env: daemon.env({ TUMULT_DAEMON_URL: daemon.base }),
        encoding: 'utf8',
    });
    expect(run.status, run.stderr).toBe(0);
    await expect
        .poll(async () => (await listed()).incident.state?.closed, {
            message: 'the incident closes',
            timeout: 30_000,
        })
        .toBe(true);

    await page.goto(`${daemon.base}/incidents/${LEI}/${REFERENCE}`);
    await expect(page.getByTestId('incident-loop')).toHaveText('closed');
});

test('a post-mortem leads to the missing test once a person confirms, and is not kept', async ({
    page,
}) => {
    await page.goto(`${daemon.base}/incidents/${LEI}/${REFERENCE}`);
    const causes = page.getByTestId('causes');
    await expect(causes).toContainText('Nobody confirmed a cause yet.');

    await causes
        .getByLabel('Post-mortem')
        .fill('Kim was on call.\n\nRoot cause: the worker was killed.\n');
    await causes.getByRole('button', { name: 'Read the text' }).click();
    const proposal = page.getByTestId('proposal');
    await expect(proposal.locator('blockquote')).toHaveText('Root cause: the worker was killed.');
    await expect(page.getByTestId('cause')).toHaveCount(0);

    await proposal.getByRole('button', { name: /^Confirm/ }).click();
    await expect(page.getByTestId('cause')).toContainText('it went down');

    // The demo incident is linked to this service.
    await expect(page.getByTestId('cause-test').first()).toContainText('api-worker');

    const kept = await fetch(`${daemon.base}/api/incidents/${LEI}/${REFERENCE}/causes`);
    expect(await kept.text()).not.toContain('Kim');
});

test('the missing test opens its draft in one click, and says why there is none before that', async ({
    page,
}, info) => {
    await page.setViewportSize({ width: 1440, height: 1000 });
    await page.goto(`${daemon.base}/incidents/${LEI}/${REFERENCE}`);
    const missing = page.getByTestId('cause-test').first();
    await expect(missing).toContainText('Tumult does not know this service');
    await expect(page.getByRole('button', { name: 'Make this test' })).toHaveCount(0);

    // The admin lists the container, and somebody registers an experiment.
    const listed = spawnSync(binary('TUMULT_BIN'), ['tools', 'allow-target', 'api-worker'], {
        cwd: daemon.home,
        env: daemon.env(),
        encoding: 'utf8',
    });
    expect(listed.status, listed.stderr).toBe(0);
    const kept = await fetch(`${daemon.base}/api/runs/validate`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ toon: container }),
    });
    const said = await kept.text();
    expect(JSON.parse(said), said).toMatchObject({ valid: true });

    await page.reload();
    await expect(missing).toContainText('In live: the test stops the container at once');
    await page.screenshot({ path: info.outputPath('incident-1440.png'), fullPage: true });
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({ path: info.outputPath('incident-390.png'), fullPage: true });

    await page.getByRole('button', { name: 'Make this test' }).click();
    await expect(page).toHaveURL(/\/drafts\//);
    await expect(page.getByTestId('draft-why')).toContainText('api-worker');
});

test('the DORA page shows the incident feed connected and links the incidents', async ({
    page,
}) => {
    await page.goto(`${daemon.base}/scores?view=dora`);
    const feed = page.getByTestId('score-feeds').locator('.feed', { hasText: 'incident' });
    await expect(feed).toContainText('connected');
    await feed.getByRole('link', { name: 'incidents' }).click();
    await expect(page).toHaveURL(`${daemon.base}/incidents?lei=${LEI}`);
    await expect(page.getByRole('row', { name: new RegExp(REFERENCE) })).toBeVisible();
});
