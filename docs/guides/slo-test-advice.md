---
title: Read the test advice
parent: SLIs and SLOs
grand_parent: Run experiments
nav_order: 4
summary: "Room, care, protect or freeze: how hard you may test an SLO now, and when a run is held"
---

# Read the test advice

The error budget is there to be spent: on releases, maintenance and
tests. The test advice reads the budget left of the window and the burn
rate of the last day, and gives a band with a reason in plain words. What
each band allows, and how to pick a test, is in
[3. Test it](../sli-to-dora/3-test-it.md#the-test-advice).

![The data of an SLO: the test advice is read from the window sums, and a run keeps the band it started with](../images/3.0/diagrams/model-slo.svg)

## The bands

The first row that holds wins. The numbers are the defaults.

| Order | Band | When | Reason starts with |
|---|---|---|---|
| 1 | `freeze` | No budget is left | The error budget is spent |
| 2 | `freeze` | The burn rate of the last day is at least 14.4 | The burn rate of the last day is ..., at least 14.4 |
| 3 | `protect` | Under 20 % of the budget is left | ... of the error budget is left, under 20 % |
| 4 | `care` | Under 50 % of the budget is left | ... of the error budget is left, under 50 % |
| 5 | `care` | The burn rate of the last day is over 1 | The burn rate of the last day is ..., over 1 |
| 6 | `room` | Anything else | ... of the error budget is left and the burn rate of the last day is ... |

- The burn rate is that of the last whole UTC day, as the lake counts by
  the day. So a bad day freezes the SLO even with most of the budget left.
  A last day with no event burns nothing.
- A window with no event has no budget to read, so it has no band.
- A retired SLO has no band, and the reason says it is retired.

## The fields of the advice

| Field | Type | What it means | Example |
|---|---|---|---|
| `band` | text | `room`, `care`, `protect` or `freeze` | `care` |
| `reason` | text | One sentence with the numbers that chose the band | `23.81 % of the error budget is left, under 50 %: test with care, with a small blast radius and off peak.` |
| `budget_left` | number | Share of the budget left, 0 to 1 | `0.2381` |
| `burn_rate` | number | Burn rate of the last day | `0.6667` |

## Worked examples from the demo

| SLO | Budget left | Last day | First rule that holds | Band |
|---|---|---|---|---|
| `api-worker-jobs-availability` | 23.81 % | 0.67 | 4: under 50 % | `care` |
| `api-worker-jobs-latency` | 5.71 % | 0.40 | 3: under 20 % | `protect` |
| `api-worker-job-status-availability` | 0 % | 3.33 | 1: spent | `freeze` |

The numbers are worked out in
[How an SLO is counted](slo-counting.md#worked-example-the-demo-slo).

## Where you find it

| Where | What it shows |
|---|---|
| The SLOs page and the page of one SLO | The band, and the reason on the page of one SLO |
| `GET /api/slos`, `GET /api/slos/{id}` | `test_advice` of each SLO |
| `tumult slo check` | A line `Test advice:`; with `--json`, `test_advice`. It reads one run only |
| The journal of a run | `advice_at_start` in each entry of `slo_impacts` |
| The lake | `run_slo_impacts.band_at_start` |
| The run page | The column **Band at start** of the panel SLO budget |

![The panel SLO budget of a run page with the column Band at start](../images/3.0/screenshots/run-slo-band.png)

## How a run reads the band at its start

| The run | Where it asks | When it cannot read the band |
|---|---|---|
| `tumult run`, with `TUMULT_DAEMON_URL` set | `GET /api/slos/{id}` with the token of `TUMULT_DAEMON_TOKEN` | Keeps no band, says why in a notice, and runs |
| `tumult run`, no daemon | The lake at `TUMULT_LAKE_PATH` | The same |
| MCP `tumult_run_experiment`, over stdio | The daemon of `TUMULT_DAEMON_URL`, else the lake of its store path | Logs why, and runs |
| `tumult gameday run`, MCP `tumult_gameday_run` | The same, for each SLO a run of the day names, before the first step of the day | The same |

When the daemon refuses the token, the notice names
`TUMULT_DAEMON_TOKEN`. When it has no such SLO, the SLO is missing, or it
is outside the scopes of the token.

## Set your own thresholds

Each key of the `policy` block of the SLO file is optional:

```yaml
policy:
  room_budget_left: 0.5     # room from this budget left
  protect_budget_left: 0.2  # protect under this budget left
  care_burn_rate: 1         # care over this burn rate
  freeze_burn_rate: 14.4    # freeze from this burn rate
  freeze_holds: false       # hold a scheduled or autopilot run in freeze
```

| Key | Default | Rule |
|---|---|---|
| `room_budget_left` | `0.5` | Above 0, at most 1 |
| `protect_budget_left` | `0.2` | Above 0, below `room_budget_left` |
| `care_burn_rate` | `1` | Above 0, below `freeze_burn_rate` |
| `freeze_burn_rate` | `14.4` | Above 0 |
| `freeze_holds` | `false` | Hold a scheduled or autopilot run while in freeze |

An export to OpenSLO keeps the block in the annotation `tumult.rs/policy`.

## A run in freeze

| Who starts the run | In freeze |
|---|---|
| A person: CLI, Krönika, API or MCP | Never held. `tumult run` warns, then runs |
| A schedule | Held when the SLO is active, in freeze, and sets `freeze_holds: true`. The schedule moves to its next time and keeps its last run, and the daemon logs `schedule.run.held` |
| The autopilot gate, or the approval of a tier T3 run | Held the same way. The approval is refused with the rule `slo.no_freeze_hold`, the run keeps waiting, and the daemon logs `approval.run.held`. Only break-glass starts it |
| An MCP autopilot playbook | Takes no SLO: one that names an SLO is refused before its first step |

A draft SLO holds no run. The warning of `tumult run`:

```text
warning: the SLO orders-availability is in freeze: The error budget is spent: inject no fault in this environment and only verify fixes. The run starts: a run you start is never held.
```

## Next

- [Use an SLO in a run](slo-in-a-run.md)
- [From SLI to DORA](../sli-to-dora/index.md): follow the advice step by
  step in the demo.
