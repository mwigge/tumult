---
title: SLO rows
parent: Read the evidence
grand_parent: Guides
nav_order: 2.3
summary: "How SLOs feed two DORA rows and pillar S, and what a test cost an SLO"
---

# SLO rows

The SLOs of a legal entity feed the DORA score in three places: two rows,
pillar S of the maturity, and the evidence of the testing rows. This page
shows what each one reads. To set up an SLO, follow
[From SLI to DORA](../sli-to-dora/index.md).

![What the DORA score reads from an SLO: slo_definitions and slo_daily feed the SLO rows and pillar S; run_slo_impacts feeds the citation in the testing rows](../images/3.0/diagrams/model-dora-slo.svg)

| Table | One row is | Fields the score reads |
|---|---|---|
| `slo_definitions` | One version of an SLO | `slo_id`, `version`, `status` (draft, active, retired), `spec_json` |
| `slo_daily` | The events of one SLO on one UTC day | `slo_id`, `slo_version`, `as_of`, `good`, `valid` |
| `run_slo_impacts` | What one run cost one SLO | `experiment_id`, `slo_id`, `budget_burned`, `band_at_start` |

The demo has three SLOs of the service `api-worker`, all for `cif-0001`
Order processing, a critical function of Demo Firm:

| SLO | Criticality | Target | Window | Alerts | State |
|---|---|---|---|---|---|
| `api-worker-jobs-availability` | major | 99.5 % | 28 days | `page`, `ticket` | active, met, about a quarter of the budget left |
| `api-worker-jobs-latency` | major | 95 % | 28 days | `page`, `ticket` | active, met, budget nearly spent |
| `api-worker-job-status-availability` | minor | 99.9 % | 28 days | yes | draft: does not count |

## SLO rows and pillar S

| Row | Profile | Counts a function when |
|---|---|---|
| `dora.art10.2` | full | An active SLO serves it, has a burn-rate alert, and counted events in its window |
| `dora.art17.3.a` | every | The same |

```mermaid
flowchart LR
  accTitle: How an SLO row reads a function
  accDescr: The row is unknown when no active SLO of the entity has a counted day. It is 0 when no active SLO serves the function, or none of them has a burn-rate alert. It reads no events when those SLOs counted no event in their window. Otherwise it is 1.
  feed{"An active SLO of the<br/>entity has a counted day?"} -->|no| unknown["Unknown"]
  feed -->|yes| serves{"An active SLO<br/>serves the function?"}
  serves -->|no| zero["0"]
  serves -->|yes| alert{"It has a<br/>burn-rate alert?"}
  alert -->|no| zero
  alert -->|yes| events{"It counted events<br/>in its window?"}
  events -->|no| none["No events"]
  events -->|yes| one["1"]
```

For Demo Firm, the row `dora.art17.3.a` reads:

| Function | Active SLO that serves it | Alert | Events | Value |
|---|---|---|---|---|
| `cif-0001` Order processing | `api-worker-jobs-availability` | yes | yes | 1 |
| `cif-0002` Messaging | none | | | 0 |
| `cif-0003` Batch settlement | none | | | 0 |

- An SLO serves the function it names. With none named, it serves the
  functions its service supports in the register.
- Only an active SLO counts. A past view reads each SLO in the version it
  had then.
- The window is that of the SLO, 1 to 90 days. A day with no event is kept
  as 0 of 0.
- Whether the SLO met its target does not change these rows. Pillar S
  reads that.
- The evidence drawer of the row lists each SLO it read, with `alerting`,
  `no alert` or `no events`, and links its page.

**Pillar S** is the attainment of the active SLOs. Each SLO weighs its
criticality (blocking 3, major 2, minor 1) times the tier of its function
(critical 3, important 2, other 1.5).

| An SLO over its window | Credit |
|---|---|
| Met, with a quarter or more of the budget left | 1 |
| Met, with less than a quarter left | 0.75 |
| Missed | 0 |
| No valid event | Left out |

For the two active SLOs of the demo, each of weight 2 × 3 = 6:

```text
S = 100 × (6 × 1 + 6 × 0.75) / (6 + 6) = 87.5
```

That is when `api-worker-jobs-availability` has a quarter or more of its
budget left. With less, both credits are 0.75 and S is 75. The numbers are
in the `score.slo` section of the org file. Level 3 under `full` also needs
180 days of SLO history (`score.gates.l3_slo_history_days`): days on which
an active SLO counted a valid event.

## What a test cost an SLO

A run can name an SLO in its objectives, with `slo: <id>`. The run then
keeps two facts in `run_slo_impacts`, and the testing rows of Art. 24 and
25 cite them with the run:

| Cited with the run | Where it comes from | Example |
|---|---|---|
| The SLO | The active SLO the run named | `api-worker-jobs-availability`, Jobs are accepted |
| Band at start | The band of the [test advice](slo-test-advice.md) when the run started: `room`, `care`, `protect` or `freeze` | `care` |
| Budget burned | The share of one window of error budget the run burned, two decimals | `0.02 %` |

In the evidence drawer the run has one more line:

```text
SLO Jobs are accepted · band at start care · budget burned 0.02 %
```

`GET /api/dora/24` and `GET /api/dora/25` give the same facts in `slos` of
the evidence row of the run: `slo_id`, `name`, `band_at_start` and
`budget_burned`.

| Case | What the drawer shows |
|---|---|
| A draft or retired SLO | Not cited |
| The run could not read the budget at its start, or ran before 3.1.1 | Band `not kept` |
| The run read no event of the SLO | Budget burned `no events` |

The citation is evidence, not a rule: it changes no value and no status.
Step by step, with screenshots, this is
[5. See the budget and the score move](../sli-to-dora/5-see-budget-and-score-move.md).
The OSCAL results and the testing year report cite the same facts.
