// The stand-ins for PagerDuty and incident.io of the demo
// (docker/incident-stand-ins/server.py) with a real daemon: it reads their
// incidents and post-mortems, and an incident leads to the test that is
// missing. They are none of the two services, and no test reaches one. No run
// starts here, and the psql that the tool policy names is a stand-in too.
import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import type { Page, TestInfo } from '@playwright/test';

import type { IncidentList } from '../src/lib/types';
import { startAgain, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const SERVER = new URL('../../docker/incident-stand-ins/server.py', import.meta.url).pathname;
/** Start the server on a free port of loopback, and say its port and keys. */
const START = `
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location("stand_ins", sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
server = module.StandIns(("127.0.0.1", 0))
said = [server.server_address[1], module.PAGERDUTY_KEY, module.INCIDENT_IO_KEY]
print(json.dumps(said), flush=True)
server.serve_forever()
`;

/** A host that no name server knows. */
const HOST = 'demo-postgres.invalid';

const EXPERIMENT = `title: The database of the demo takes writes
target:
  system: demo-postgres
  technology: postgresql
  environment: demo
method[1]:
  - name: lock
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: lock-table
      arguments:
        pg_host: ${HOST}
        pg_database: orders
        pg_table: lines
`;

let standIns: ChildProcess;
let daemon: Daemon;
let connectorsFile: string;

test.beforeAll(async () => {
    standIns = spawn('python3', ['-B', '-c', START, SERVER], {
        stdio: ['ignore', 'pipe', 'inherit'],
    });
    const said = await new Promise<string>((ready, failed) => {
        standIns.stdout?.once('data', (line: Buffer) => ready(line.toString()));
        standIns.once('exit', () => failed(new Error('the stand-ins did not start')));
    });
    const [port, ...keys] = JSON.parse(said) as [number, string, string];
    const folder = mkdtempSync(join(tmpdir(), 'tumult-stand-ins-'));
    const tools = [
        ['pagerduty-stand-in', 'pagerduty'],
        ['incident-io-stand-in', 'incident_io'],
    ];
    const entries = tools.map(([name, kind], n) => {
        const key = join(folder, name);
        writeFileSync(key, keys[n], { mode: 0o600 });
        return [
            '[[connector]]',
            `name = "${name}"`,
            `kind = "${kind}"`,
            `url = "http://127.0.0.1:${port}"`,
            'private_address = true',
            'environment = "demo"',
            `key_file = "${key}"`,
            'read = ["incidents"]',
            'every_minutes = 1',
        ].join('\n');
    });
    connectorsFile = join(folder, 'connectors.toml');
    writeFileSync(connectorsFile, `${entries.join('\n\n')}\n`, { mode: 0o600 });
    daemon = await startDaemon(undefined, {
        TUMULT_CONNECTORS_FILE: connectorsFile,
        TUMULT_ENVIRONMENT: 'dev',
    });
    const bin = join(daemon.home, 'bin');
    mkdirSync(bin, { mode: 0o755 });
    writeFileSync(join(bin, 'psql'), '#!/bin/sh\nexit 1\n', { mode: 0o755 });
    // The admin lists the function that the missing test uses, too.
    const policy = `targets[1]: ${HOST}
service_functions[1]: tumult-db-postgres/exhaust-connections
step_path[3]: "${bin}",/usr/bin,/bin
`;
    writeFileSync(join(daemon.home, '.tumult', 'tools.toon'), policy, { mode: 0o600 });
});

test.afterAll(() => {
    daemon?.stop();
    standIns?.kill();
});

/** The page as it is on a desk and on a phone. */
async function shots(page: Page, info: TestInfo, name: string): Promise<void> {
    for (const width of [390, 1440]) {
        await page.setViewportSize({ width, height: 900 });
        await page.screenshot({ path: info.outputPath(`${name}-${width}.png`), fullPage: true });
    }
}

test('an incident of a stand-in leads to the missing test, with its post-mortem', async ({
    page,
}, info) => {
    test.setTimeout(150_000);
    const registered = await page.request.post(`${daemon.base}/api/runs/validate`, {
        data: { toon: EXPERIMENT },
        headers: { origin: daemon.base },
    });
    expect(await registered.json()).toMatchObject({ valid: true });

    const panel = page.getByTestId('tool-incidents');
    await expect(async () => {
        await page.goto(`${daemon.base}/incidents`);
        await expect(panel.getByRole('row')).toHaveCount(4, { timeout: 2_000 });
    }).toPass();
    // Each row says that a stand-in made it up, and which connector read it.
    for (const row of await panel.locator('tbody tr').all()) {
        await expect(row).toContainText(/made up by (pagerduty|incident-io)-stand-in/);
    }
    const incident = panel.getByRole('row', { name: /INC-1/ });
    await expect(incident).toContainText('incident-io-stand-in incident.io');
    await expect(incident).toContainText('demo-postgres');
    await page.screenshot({ path: info.outputPath('incidents.png'), fullPage: true });

    const listed = await page.request.get(`${daemon.base}/api/incidents`);
    const { from_tools } = (await listed.json()) as IncidentList;
    const one = from_tools.incidents.find(({ reference }) => reference === 'INC-1');
    expect(one?.test, JSON.stringify(one?.test)).toMatchObject({ can_make: true });
    await expect(incident.getByRole('link', { name: 'See the test' })).toHaveAttribute(
        'href',
        /\/drafts\/cand-/,
    );
    await page.goto(`${daemon.base}/resilience`);
    const suggestion = page.getByTestId('alert-suggestions').getByRole('listitem');
    await expect(suggestion).toContainText('connections to demo-postgres');
    await expect(suggestion).toContainText('1 incident in demo, ');
    await page.screenshot({ path: info.outputPath('resilience.png'), fullPage: true });

    // The next read, a minute later, asks for the post-mortem.
    await suggestion.getByRole('link', { name: 'INC-1' }).click();
    await expect(page.getByRole('heading', { name: 'INC-1' })).toBeVisible();
    const text = page.getByTestId('post-mortem');
    await expect(async () => {
        await page.reload();
        await expect(text).toContainText('A batch job opened a connection', { timeout: 2_000 });
    }).toPass({ timeout: 90_000 });
    await expect(text).toContainText('(a person) stopped the job');
    await expect(page.getByRole('main')).not.toContainText('Sam');
    await expect(page.getByTestId('incident-test')).toContainText('connections to demo-postgres');
    await shots(page, info, 'incident');

    // One click reads that post-mortem, and one confirmation offers the test.
    const causes = page.getByTestId('causes');
    await causes.getByRole('button', { name: 'Read the post-mortem' }).click();
    const proposal = causes.getByTestId('proposal');
    await expect(proposal).toHaveCount(1);
    await expect(proposal.locator('blockquote')).toContainText('too many connections');
    await shots(page, info, 'proposals');
    await proposal.getByRole('button', { name: /^Confirm/ }).click();
    await expect(causes.getByTestId('cause')).toContainText('it has too many connections');
    const missing = causes.getByTestId('cause-test');
    await expect(missing).toContainText('connections to demo-postgres');
    await expect(missing.getByRole('link', { name: 'See the test' })).toHaveAttribute(
        'href',
        /\/drafts\/cand-/,
    );
    await shots(page, info, 'confirmed');

    await page.goto(`${daemon.base}/alerts`);
    for (const name of ['pagerduty-stand-in', 'incident-io-stand-in']) {
        const line = page.getByTestId('connector').filter({ hasText: name });
        await expect(line).toContainText('up');
        await expect(line).toContainText('incidents');
    }
});

test('an incident is not called open while its connector is out of the file', async ({
    page,
}, info) => {
    test.setTimeout(120_000);
    const row = page.getByRole('row', { name: /demo-postgres is down, made up by pagerduty/ });

    daemon = await startAgain(daemon, { TUMULT_ENVIRONMENT: 'dev' });
    await page.goto(`${daemon.base}/incidents`);
    await expect(row).toContainText('open when last read, ');
    await expect(row).not.toContainText('still open');
    await row.getByRole('link').first().click();
    await expect(page.getByTestId('not-read')).toContainText('can not tell if it ended');
    await expect(page.getByTestId('no-test')).toContainText('No connector reads this incident');
    await page.screenshot({ path: info.outputPath('incident-not-read.png'), fullPage: true });

    daemon = await startAgain(daemon, {
        TUMULT_CONNECTORS_FILE: connectorsFile,
        TUMULT_ENVIRONMENT: 'dev',
    });
    await page.goto(`${daemon.base}/incidents`);
    await expect(row).toContainText('still open');
});
