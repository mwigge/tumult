---
title: 3. Test it
parent: From SLI to DORA
nav_order: 3
summary: "Read the test advice of the SLO, pick a test the band allows, name the SLO in an objective and run it"
---

# 3. Test it with an experiment or a lab

## What you get

A run that names the SLO. The run keeps the band of the SLO at its start,
and says what it cost the error budget.

```mermaid
flowchart LR
  accTitle: Step 3 of 6: test it
  accDescr: Step 3 takes the SLO of step 2 with its test advice, and an experiment that names the SLO in an objective. It gives a run that keeps the band of the SLO at its start and what it cost the error budget. Step 4 reads that evidence.
  slo["The SLO of step 2,<br/>with its test advice"] --> step["Step 3: test it<br/>run the experiment"]
  exp["An experiment that names<br/>the SLO in an objective"] --> step
  step --> out["A run that names the SLO:<br/>band at start, budget burned"]
  out --> next["Step 4: read the evidence"]
  classDef here stroke-width:3px,font-weight:bold
  class step here
```

## Before you start

- The SLO is a draft or active, as in [2. Set an SLO and its budget](2-set-an-slo.md).
- In the demo: **Jobs are accepted** (`api-worker-jobs-availability`) and
  **Jobs are accepted within 300 ms** (`api-worker-jobs-latency`) are
  active.

## The test advice

Tumult reads the budget left of the window of the SLO and the burn rate of
its last whole day. It gives one band, with a reason in plain words.

| Band | When, by default | What to do |
|---|---|---|
| room | 50 % or more of the budget is left, and the last day burns at 1 or less | Chaos and load tests on this SLI are fine |
| care | Under 50 % is left, or the last day burns at over 1 | Test with care: a small blast radius, off peak |
| protect | Under 20 % is left | Run only safe tests, and fix reliability first |
| freeze | The budget is spent, or the last day burns at 14.4 or more | Inject no fault in this environment, and only verify fixes |

- Freeze wins over protect, and protect wins over care.
- A bad last day freezes the SLO, even when most of its budget is left.
- A window with no event has no band. A retired SLO has no band.
- An SLO file may move the edges of the bands, under `policy:`. See
  [Set your own thresholds](../guides/slo-test-advice.md#set-your-own-thresholds).

## The steps

1. Open **SLOs** in Krönika. The column **Test advice** shows the band of
   each SLO. Point at a band to read its reason.

   ![The list of SLOs with the column Test advice](../images/3.0/screenshots/slos-advice.png)

2. Read the advice of the two SLOs of api-worker. **Jobs are accepted**
   reads care: about a quarter of its budget is left. **Jobs are accepted
   within 300 ms** reads protect: almost no budget is left.
3. Pick a test the band allows. Care allows a small fault, so test
   availability now. Protect allows only safe tests, so leave latency
   until its budget comes back.
4. Name the SLO in an objective of the experiment, with `slo: <id>`:

   ```toon
   nfr[1]:
     - id: jobs-accepted
       kind: error_rate
       metric: probe.jobs.error_rate
       operator: lte
       threshold: 0.005
       slo: api-worker-jobs-availability
   ```

   Each probe sample of the run is then one event of the SLI. This is
   `demo/kronika/experiments/api-worker-jobs-slo.toon` of the demo.
5. Run it. In the demo, the tour does it for you: open
   <http://localhost:8088/tour/> and select **From SLO to DORA**. Under
   **Read the test advice**, the tour shows the same two bands.

   ![The two SLOs with care and protect, each with its reason](../images/3.0/screenshots/tour-slo-advice.png)

6. Tick **I understand this breaks a part of the demo app of this stack**
   and select **Run the lesson**. The tour asks for the run. Approve it in
   Krönika as `admin`. The experiment freezes a simulated api-worker for 3
   seconds. The run takes about 10 seconds.

   ![The three calls of the lesson, each with Pass](../images/3.0/screenshots/tour-slo-run.png)

The step by step lesson is
[From SLO to DORA in the tour](../get-started/tour-slo-to-dora.md).

## What you see

Below the calls, one line for each SLO says the band at the start of the
run and what the run cost, such as `Band at start: care. Bad events: 2.
Budget burned: 0.01 %.`

The freeze breaks the promise of the SLO on purpose. So the verdict of the
objective is breached, and the run is completed.

## Other ways to run a test that names an SLO

| Run | Where its SLOs come from |
|---|---|
| Krönika, the API or a schedule | The SLOs the lake keeps, a draft or active |
| `tumult run` | `--slo <file>`, once for each SLO |
| `tumult gameday run` | `--slo <file>`, for every experiment of the GameDay |
| An agent over HTTP, `tumult_submit_run` | The SLOs the lake keeps, as for Krönika |
| An agent on your machine, `tumult_run_experiment` | `slo_paths`, a list of SLO files in the workspace |

A run that names an SLO it does not have stops before its first step. To
use an SLO saved in Krönika in `tumult run`, copy its file from the page
of the SLO. More in
[Which runs take an SLO](../guides/slo-in-a-run.md#which-runs-take-an-slo).

## What freeze holds

The advice never stops a person. A run you start from the CLI, Krönika,
the API or MCP warns in freeze, and runs.

Tumult holds a scheduled run, an autopilot run and the approval of a tier
T3 run in freeze. It does so only when the SLO is active and its policy
sets `freeze_holds: true`. See [A run in freeze](../guides/slo-test-advice.md#a-run-in-freeze).

## In the lab

Lesson 6 of the resilience lab,
[From budget to evidence](../get-started/resilience-lesson-budget-to-evidence.md),
has two tests: a heavy one for room only, and a small one for every band.
The SLO of the shop reads care, so the lab does not start the heavy test.

![The page of the SLO lab-checkout-availability with its test advice](../images/3.0/screenshots/kronika-budget-slo.png)

![The lab says why it does not start the heavy test: the band is care, and the test runs only in room](../images/3.0/screenshots/resilience-budget-refused.png)

![The run with the test advice at its start](../images/3.0/screenshots/resilience-budget-run.png)

## On your system

```sh
tumult run orders-down.toon --slo orders.slo.yaml
```

With `TUMULT_DAEMON_URL` set, `tumult run` asks that daemon for the band
before its first step. Without a daemon, it reads the lake at
`TUMULT_LAKE_PATH`. More in
[Name the SLO in an objective](../guides/slo-in-a-run.md#name-the-slo-in-an-objective).

## What next

[4. Read the evidence](4-read-the-evidence.md).
