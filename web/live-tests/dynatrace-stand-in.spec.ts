// The stand-in for Dynatrace of the demo (docker/dynatrace-stand-in/server.py)
// with a real daemon: the daemon reads it, and the pages show what came with
// the name of the stand-in. It is not Dynatrace, and no test reaches one.
import { spawn, spawnSync } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { binary, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const SERVER = new URL('../../docker/dynatrace-stand-in/server.py', import.meta.url).pathname;
/** Start the server on a free port of loopback, and say its address and tokens. */
const START = `
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location("stand_in", sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
server = module.StandIn(("127.0.0.1", 0))
print(json.dumps([server.server_address[1], module.READ_TOKEN, module.EVENTS_TOKEN]), flush=True)
server.serve_forever()
`;

/** A run on the service of the stand-in that waits a second and breaks nothing. */
const RUN = `title: Look at the demo app
target:
  system: demo-app
  environment: demo
method[1]:
  - name: wait
    activity_type: probe
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 1
`;

let standIn: ChildProcess;
let standInPage: string;
let daemon: Daemon;
let connectorsFile: string;

test.beforeAll(async () => {
    standIn = spawn('python3', ['-B', '-c', START, SERVER], {
        stdio: ['ignore', 'pipe', 'inherit'],
    });
    const said = await new Promise<string>((ready, failed) => {
        standIn.stdout?.once('data', (line: Buffer) => ready(line.toString()));
        standIn.once('exit', () => failed(new Error('the stand-in did not start')));
    });
    const [port, readToken, eventsToken] = JSON.parse(said) as [number, string, string];
    standInPage = `http://127.0.0.1:${port}/`;
    const folder = mkdtempSync(join(tmpdir(), 'tumult-stand-in-'));
    const [key, eventsKey] = [join(folder, 'key'), join(folder, 'events-key')];
    connectorsFile = join(folder, 'connectors.toml');
    writeFileSync(key, readToken, { mode: 0o600 });
    writeFileSync(eventsKey, eventsToken, { mode: 0o600 });
    const lines = [
        '[[connector]]',
        'name = "dynatrace-stand-in"',
        'kind = "dynatrace"',
        `url = "${standInPage}"`,
        'private_address = true',
        'environment = "demo"',
        `key_file = "${key}"`,
        'read = ["services", "calls", "alerts"]',
        'write_back = true',
        `write_key_file = "${eventsKey}"`,
    ];
    writeFileSync(connectorsFile, `${lines.join('\n')}\n`, { mode: 0o600 });
    daemon = await startDaemon(undefined, { TUMULT_CONNECTORS_FILE: connectorsFile });
});

test.afterAll(() => {
    daemon?.stop();
    standIn?.kill();
});

test('each thing that came from the stand-in has its name beside it', async ({ page }, info) => {
    const line = page.getByTestId('connector');
    await expect(async () => {
        await page.goto(`${daemon.base}/alerts`);
        await expect(line).toContainText('up', { timeout: 2_000 });
    }).toPass();
    await expect(line).toContainText('dynatrace-stand-in');
    await expect(line).toContainText('Dynatrace stand-in, demo:');
    await expect(line).toContainText('services, calls, alerts, runs sent back');
    const alert = page.getByRole('row', { name: /made up by dynatrace-stand-in/ });
    await expect(alert).toContainText('Its source names demo-app as the root cause');
    await expect(
        alert.getByRole('cell', { name: 'Dynatrace dynatrace-stand-in', exact: true }),
    ).toBeVisible();
    await page.screenshot({ path: info.outputPath('alerts-stand-in.png') });

    await page.goto(`${daemon.base}/starmap?sel=svc%3Ademo-app`);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByRole('listitem').filter({ hasText: 'last seen' })).toHaveText(
        /^dynatrace-stand-in, last seen /,
    );
    await drawer.screenshot({ path: info.outputPath('seen-by-stand-in.png') });
});

test('a finished run is an event on the page of the stand-in', async ({ page }, info) => {
    test.setTimeout(90_000);
    writeFileSync(join(daemon.home, 'look.toon'), RUN);
    const run = spawnSync(binary('TUMULT_BIN'), ['run', 'look.toon'], {
        cwd: daemon.home,
        env: daemon.env({ TUMULT_DAEMON_URL: daemon.base }),
        encoding: 'utf8',
    });
    expect(run.status, run.stderr).toBe(0);

    // The daemon looks for finished runs every half minute.
    const event = page.getByRole('row', { name: /^Tumult: Look at the demo app, / });
    await expect(async () => {
        await page.goto(standInPage);
        await expect(event).toHaveCount(1, { timeout: 1_000 });
    }).toPass({ timeout: 60_000 });
    await expect(event).toContainText('entityName.equals("demo-app")');
    await expect(page.getByText('This is not Dynatrace.')).toBeVisible();
    await page.screenshot({ path: info.outputPath('stand-in.png') });
});

/** Stop the daemon, and start one on its lake once it let go of it. */
async function startAgain(settings: Record<string, string>): Promise<void> {
    const lake = { TUMULT_LAKE_PATH: join(daemon.home, 'lake.duckdb') };
    const home = daemon.home;
    daemon.stop();
    await expect(async () => {
        daemon = { ...(await startDaemon(undefined, { ...lake, ...settings })), home };
    }).toPass({ timeout: 60_000 });
}

test('an alert is not called open while its connector is out of the file', async ({
    page,
}, info) => {
    test.setTimeout(120_000);
    const row = page.getByRole('row', { name: /made up by dynatrace-stand-in/ });

    await startAgain({});
    await page.goto(`${daemon.base}/alerts`);
    await expect(row).toContainText('open when last read, ');
    await expect(row).not.toContainText('still open');
    await expect(page.getByTestId('connector')).toHaveCount(0);
    await row.getByRole('button').first().click();
    await expect(page.getByTestId('not-read')).toContainText('can not tell if it ended');
    await page.screenshot({ path: info.outputPath('alert-not-read.png') });
    await page.goto(`${daemon.base}/alerts?state=open`);
    await expect(page.getByText('none of them is open')).toBeVisible();

    await startAgain({ TUMULT_CONNECTORS_FILE: connectorsFile });
    await page.goto(`${daemon.base}/alerts?state=open`);
    await expect(row).toContainText('still open');
});
