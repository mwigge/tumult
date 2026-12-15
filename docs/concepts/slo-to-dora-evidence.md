---
title: From SLO to DORA evidence
parent: Concepts
nav_order: 5.5
summary: "Why and when to test by the error budget of an SLO, what the test watches, and how the DORA rows, OSCAL and the testing report cite the run"
---

# From SLO to DORA evidence

An SLO says how good a service must be for its users. Its error budget
says how hard you may test it now. The SLI says what the test watches. The
run keeps both, and the DORA evidence cites them. So a supervisor sees not
only that you tested, but why you tested then and what it cost.

```mermaid
flowchart LR
  accTitle: The path from an SLO to the DORA evidence
  accDescr: An SLO has an error budget. The budget left and the burn rate give the test advice, one of four bands. You pick a test the band allows. Its objective names the SLO, so the run reads its probe samples as the events of the SLI. The run keeps the band at its start and the share of the budget it burned. The rows of DORA Art. 24 and 25, the OSCAL results and the testing year report cite the run with both facts.
  slo["SLO<br/>and its error budget"] --> advice["Test advice<br/>room, care, protect, freeze"]
  advice --> pick["Pick a test<br/>the band allows"]
  pick --> run["Run, with<br/>slo: id in an objective"]
  run --> kept["The run keeps<br/>band at start, budget burned"]
  kept --> dora["DORA Art. 24 and 25"]
  kept --> oscal["OSCAL results"]
  kept --> year["Testing year report"]
```

| Step | The question | Where you see it |
|---|---|---|
| SLO and budget | Why test now, and how hard? | The SLOs page and the page of one SLO: budget left, burn rate and test advice |
| SLI | What does the test watch? | The objective `slo: <id>` of the experiment, and **Test this SLI** on the page of the SLO |
| Run | Did the SLI hold, and what did it cost? | The panel **SLO budget** of the run page, with **Band at start** |
| DORA | What does the supervisor see? | The rows of Art. 24 and 25, the OSCAL results and the testing year report |

## Why test now: the error budget

The error budget is the share of events an SLO may lose: 1 minus the
target. A test that breaks something spends some of it. So Tumult reads
the budget left and the burn rate of the window of the SLO, and gives
test advice: a band and a reason in plain words.

| Band | When, by default | What to do |
|---|---|---|
| room | 50 % or more of the budget is left, and the burn rate is 1 or less | Chaos and load tests on this SLI are affordable |
| care | Under 50 % is left, or the burn rate is over 1 | Test with care: a small blast radius, off peak |
| protect | Under 20 % is left | Run only safe tests, and fix reliability first |
| freeze | The budget is spent, or the burn rate is 14.4 or more | Inject no fault in this environment, and only verify fixes |

Freeze wins over protect, and protect wins over care. A window with no
event has no budget to read, so it has no band.

An SLO file may move the edges of the bands under `policy:`. Each key is
optional:

```yaml
policy:
  room_budget_left: 0.5     # room from this budget left
  protect_budget_left: 0.2  # protect under this budget left
  care_burn_rate: 1         # care over this burn rate
  freeze_burn_rate: 14.4    # freeze from this burn rate
  freeze_holds: false       # hold a scheduled or autopilot run in freeze
```

The advice never stops a person. A run you start from the CLI, Krönika,
the API or MCP warns in freeze, and runs. The daemon holds a scheduled run
only when an active SLO it names is in freeze and that SLO sets
`freeze_holds: true`. It then moves the schedule to its next time. The
autopilot gate refuses a tier T3 approval the same way, with the rule
`slo.no_freeze_hold`.

![The SLOs page in Krönika: each SLO with its error budget left, its burn rate and its test advice](../images/3.0/screenshots/slos.png)

More in [Test advice](../guides/slis-and-slos.md#test-advice).

## What to test: the SLI

The SLI is what the users feel, such as the share of jobs accepted. A test
watches that SLI when an objective of the experiment names the SLO:

```toon
nfr[1]:
  - id: jobs-accepted
    kind: error_rate
    metric: probe.jobs.error_rate
    operator: lte
    threshold: 0.005
    slo: api-worker-jobs-availability
```

Each probe sample of the run is then one event of the SLI. The run says
what the fault cost the budget, by the same rule as `tumult slo check`.
**Test this SLI** on the page of an SLO opens the runs of the last 30 days
that named it, or how to name an SLO when no run did yet. See [Use an SLO in a run](../guides/slis-and-slos.md#use-an-slo-in-a-run).

## What the run keeps

A run that names an SLO keeps two facts of it:

- **Band at start**: the band of the test advice when the run started. It
  says why the test ran then. The journal keeps it as `advice_at_start` in
  `slo_impacts`, and the lake as `run_slo_impacts.band_at_start`. A run
  that cannot read the budget at its start keeps no band, says why, and
  runs.
- **Budget burned**: the share of the error budget of one window the run
  spent.

The page of the SLO lists the run under **Tests of this SLO**. The run
page shows both facts in its panel **SLO budget**.

<!-- Screenshot to come: docs/images/3.0/screenshots/run-slo-band.png, the
panel SLO budget of a run page with the column Band at start. -->

## How DORA cites the run

The testing rows of DORA Art. 24 and Art. 25 cite each run that named an
active SLO, with the band at its start and the budget it burned. A draft
or a retired SLO is not cited. The citation is evidence: it does not
change the value of a row.

| Where | What it shows |
|---|---|
| The DORA view, evidence drawer of a row of Art. 24 or 25 | A line under the run: `SLO <name> · band at start <band> · budget burned <share>` |
| `GET /api/dora/24`, `GET /api/dora/25` | `slos` in the evidence row of the run: `slo_id`, `name`, `band_at_start`, `budget_burned` |
| The OSCAL results | The run that sets the value of a cell cites each SLO it named, with the props `slo-id`, `band-at-start` and `budget-burned` |
| The testing year report (R6) | A section for each active SLO of the function: its attainment, budget left and test advice, and each test of the year that named it |

More in [What a test cost an SLO](../guides/dora-score.md#what-a-test-cost-an-slo)
and [The OSCAL results](../guides/dora-exports.md#the-oscal-results).

## Example in the demo

The tour lesson **From SLO to DORA** walks this path on the demo data of
Demo Firm. The step-by-step how-to is
[From SLO to DORA in the tour](../get-started/tour-slo-to-dora.md).

1. Start the demo stack from the root of the clone:

   ```bash
   make demo
   ```

   The seed saves three SLOs of api-worker, with 14 days of requests and
   one bad day. Two of them are active.
2. Open <http://localhost:14318/slos> and sign in as `admin` with the
   password `make demo` printed. Read the test advice: **Jobs are
   accepted** (`api-worker-jobs-availability`) reads care, and **Jobs are
   accepted within 300 ms** (`api-worker-jobs-latency`) reads protect.
3. So test availability now, with a small fault, and leave latency until
   its budget recovers.
4. Open <http://localhost:8088/tour/> and select **From SLO to DORA**.
   Tick **I understand this breaks a part of the demo app of this stack**
   and select **Run the lesson**. tumult-mcp runs
   `demo/kronika/experiments/api-worker-jobs-slo.toon`: it freezes the
   job worker for 3 seconds. Its objective names
   `slo: api-worker-jobs-availability`.
5. Under the calls, read the band at the start of the run, care, and the
   budget the run burned.
6. Open <http://localhost:14318/slos/api-worker-jobs-availability>. Under
   **Tests of this SLO**, your run is at the top, with its band at start
   and the budget it burned. Select its date to open the run and its panel
   **SLO budget**.

   <!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-page.png,
   the page of the SLO with the run of the lesson. -->

7. Open
   <http://localhost:14318/scores?view=dora&lei=529900T8BM49AURSDO55>, the
   DORA view of Demo Firm. In the row Art. 25(1) (`dora.art25.1`), open the
   evidence. Under Order processing (`cif-0001`), your run has the line of
   its SLO.

   <!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-dora.png,
   the evidence of Art. 25(1) with the run of the lesson. -->

8. Under **Reporting readiness**, download the OSCAL results of Demo Firm.
   When your run sets the value of the cell of Art. 25(1) and
   `cif-0001`, its observation cites the SLO.
9. For the testing year of Order processing, make the testing year report
   with `POST /api/reports/v2/generate` and the body
   `{"type": "testing-year", "function": "cif-0001"}`. Its section on the
   SLO lists your run.

`make demo-check` walks the same path on the live stack and checks each
step: see `scripts/slo-dora-check.py`.

## Example in the lab

Lesson 6 of the resilience lab, **From budget to evidence**, walks the
path on the shop of the lab, for Tumult Learning Lab. The step-by-step
how-to is [From budget to evidence](../get-started/resilience-lesson-budget-to-evidence.md).

1. Start the demo stack with `make demo`. At its start, the stack sends 14
   days of made-up shop traffic, saves the SLO `lab-checkout-availability`
   in the environment `lab`, and `reviewer` activates it.
2. Do lessons 1 to 5 of the [resilience lab](../get-started/resilience-lab.md):
   lesson 5 opens lesson 6.
3. Open <http://localhost:8088/resilience/> and select **From budget to
   evidence**. The panel **Read the test advice first** lists two tests:
   the heavy test, allowed in room only, and the small test, allowed in
   every band.
4. Select **Open the SLO in Krönika** and sign in as `learner`. The
   password is in `.env`:

   ```bash
   grep LAB_LEARNER_PASSWORD .env
   ```

   The page of `lab-checkout-availability` reads care: about 40 % of the
   budget is left, under 50 %.

   <!-- Screenshot to come: docs/images/3.0/screenshots/kronika-budget-slo.png,
   the page of the SLO lab-checkout-availability with its test advice. -->

5. Pick the heavy test and select **Run the lesson**. The lab reads the
   same advice and does not start it: the heavy test runs only in room.
6. Pick **The small test: 1 user for 20 seconds, with no fault** and run
   it. **The test advice when the run started** says care.
7. When the run ends, read **The SLO lab-checkout-availability**: met,
   with the advice of this run alone.
8. Under **Saved in Krönika**, select **Open the DORA view**. It opens the
   DORA view of Tumult Learning Lab. Open the evidence of `dora.art25.1`:
   under Checkout, `lab-0001`, your run has the SLO, band at start care,
   and the budget it burned. Demo Firm does not list it.

   <!-- Screenshot to come: docs/images/3.0/screenshots/kronika-budget-art25.png,
   the evidence of Art. 25 with the run of the small test. -->

## Next

- [SLIs and SLOs](../guides/slis-and-slos.md): define an SLO, read its
  budget and name it in a run.
- [DORA score](../guides/dora-score.md): what each row reads.
- [Kinds of testing](kinds-of-testing.md) and
  [regulations and standards](regulations.md): which test counts for which
  article.
