// The tests of an SLO in Krönika, read from a real daemon: `tumultd` keeps
// an SLO saved through its API, and a real run of `tumult run` whose
// objective names that SLO hands the daemon its journal. The page of the
// SLO lists the run among its tests, a row opens the run, and "Test this
// SLI" opens the experiments that named the SLO.
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { allowSteps, binary, startDaemon } from './daemon';
import type { Daemon } from './daemon';

const SLO_ID = 'live-state';

// The SLO the objective of the run names: the state file answers ok.
const SLO_FILE = `id: ${SLO_ID}
name: The state file answers ok
service: live-state
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
`;

// A probe reads a file, a step breaks it and a rollback heals it, with an
// objective on the probe that names the SLO.
const EXPERIMENT = `title: The state file breaks under an SLO
description: A run whose objective names the SLO of the state file

steady_state_hypothesis:
  title: The state is ok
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

nfr[1]:
  - id: state-up
    kind: error_rate
    metric: probe.state.error_rate
    operator: lte
    threshold: 0.01
    slo: ${SLO_ID}

method[1]:
  - name: break
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo down > state"
      timeout_s: 5.0

rollbacks[1]:
  - name: heal
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo ok > state"
      timeout_s: 5.0
`;

interface Journal {
    experiment_id: string;
    experiment_title: string;
    status: string;
    slo_impacts?: { slo_id: string; bad_events: number; budget_burned?: number | null }[];
}

interface Tested {
    run_id: string;
    experiment: string | null;
    status: string | null;
    verdict: string | null;
    band_at_start: string | null;
    budget_burned: number | null;
    bad_events: number | null;
}

let daemon: Daemon;
let run: Journal;

// Save the SLO on the daemon, as a draft that a run may name.
async function saveSlo(): Promise<void> {
    const answer = await fetch(`${daemon.base}/api/slos`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
            id: SLO_ID,
            name: 'The state file answers ok',
            service: 'live-state',
            sli: { kind: 'availability', source: 'spans' },
            objective: { target: 0.99, window_days: 28 },
        }),
    });
    expect(answer.status, await answer.clone().text()).toBe(201);
}

// A real run of the experiment with the SLO file. It hands its journal to
// the daemon, and prints it.
function runExperiment(): Journal {
    writeFileSync(join(daemon.home, 'state'), 'ok\n');
    writeFileSync(join(daemon.home, 'experiment.toon'), EXPERIMENT);
    allowSteps(daemon, 'experiment.toon', ['state', 'break', 'heal']);
    writeFileSync(join(daemon.home, 'state.slo.yaml'), SLO_FILE);
    const done = spawnSync(
        binary('TUMULT_BIN'),
        ['run', 'experiment.toon', '--slo', 'state.slo.yaml', '--output-format', 'json'],
        { cwd: daemon.home, env: daemon.env({ TUMULT_DAEMON_URL: daemon.base }), encoding: 'utf8' },
    );
    expect(done.stdout, `the run printed its journal:\n${done.stderr}`).toContain('experiment_id');
    return JSON.parse(done.stdout) as Journal;
}

test.beforeAll(async () => {
    // A run that ends out of its steady state waits for it to come back:
    // about half a minute.
    test.setTimeout(180_000);
    daemon = await startDaemon();
    await saveSlo();
    run = runExperiment();
});

test.afterAll(() => {
    daemon?.stop();
});

test('the tests of the SLO are the real run that named it, with what it cost the SLO', async () => {
    const impact = run.slo_impacts?.find((entry) => entry.slo_id === SLO_ID);
    expect(impact, 'the journal says what the run cost the SLO').toBeDefined();

    const answer = await fetch(`${daemon.base}/api/slos/${SLO_ID}/runs`);
    expect(answer.status).toBe(200);
    const { runs } = (await answer.json()) as { runs: Tested[] };

    expect(runs).toHaveLength(1);
    const [tested] = runs;
    expect(tested.run_id).toBe(run.experiment_id);
    expect(tested.experiment).toBe(run.experiment_title);
    expect(tested.status).toBe(run.status.toLowerCase());
    expect(tested.bad_events).toBe(impact?.bad_events);
    if (impact?.budget_burned === undefined || impact.budget_burned === null) {
        expect(tested.budget_burned).toBeNull();
    } else {
        expect(tested.budget_burned).toBeCloseTo(impact.budget_burned, 12);
    }
});

test('the page of the SLO lists the real run, and its row opens the run', async ({ page }) => {
    await page.goto(`${daemon.base}/slos/${SLO_ID}`);

    const tests = page.getByTestId('slo-tests');
    const row = tests.locator('tbody tr').filter({ hasText: run.experiment_title });
    await expect(row).toHaveCount(1);
    await row.getByRole('link').click();

    await expect(page).toHaveURL(new RegExp(`/experiments/${run.experiment_id}$`));
    await expect(page.getByTestId('evidence-slos')).toContainText(SLO_ID);
});

test('Test this SLI opens the experiments that named the SLO', async ({ page }) => {
    await page.goto(`${daemon.base}/slos/${SLO_ID}`);

    await page.getByTestId('slo-test-advice').getByRole('link', { name: 'Test this SLI' }).click();

    await expect(page).toHaveURL(new RegExp(`/experiments\\?slo=${SLO_ID}`));
    await expect(page.getByTestId('slo-filter')).toContainText(SLO_ID);
    const rows = page.locator('table.data tbody tr');
    await expect(rows).toHaveCount(1);
    await expect(rows).toContainText(run.experiment_title);
});
