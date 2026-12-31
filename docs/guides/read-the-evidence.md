---
title: Read the evidence
parent: Guides
nav_order: 3
has_children: true
summary: "Scores, verdicts, forecasts, the Star Map and SQL over your results"
---

# Read the evidence

Every run, load test and manual record lands in one lake. These pages show
how to read what it says: which question each reading answers, and where
its data comes from.

![From the lake to the answers: runs, records, telemetry and the register feed the scores, the Star Map, the DR register, the performance verdicts, the forecasts and SQL](../images/3.0/diagrams/model-read-the-evidence.svg)

| Your question | Page |
|---|---|
| Where are the untested parts of my organisation? | [Star Map](star-map.md) |
| Where does the Star Map get its data, and how do I update it? | [Star Map data](star-map-data.md) |
| How much DORA evidence do we have, and what holds the level down? | [DORA score](dora-score.md) |
| How did a test move my SLO and my DORA score? | [5. See the budget and the score move](../sli-to-dora/5-see-budget-and-score-move.md) |
| Which change asks for a test, and how does CI hold a release until it runs? | [Re-test after a change](retest-after-change.md) |
| Was each target tested for DR in time, and when is the next test due? | [Disaster recovery](disaster-recovery.md#the-dr-page) |
| Is the new build slower than the last one? | [Performance verdicts](performance-regression.md) |
| How far did a run push the system, and how fast did it recover? | [The impact of a run](run-impact.md) |
| Where is my service heading, and did a test push it out of what was expected? | [Forecasting](forecasting.md), or [seven steps in the demo](see-where-a-service-is-heading.md) |
| Anything else about my runs, in SQL | [SQL analytics](analytics-guide.md) |
| What did my experiments touch, and where do I inject next? | [ChaosGraph and topology](chaosgraph.md) |

## Where each reading comes from

| Reading | Lake tables it reads | Krönika page | API |
|---|---|---|---|
| Compliance score | `run_roots`, `run_completions`, `manual_experiments` | [Scores](../reference/kronika-evidence.md#scores) | `GET /api/scores/tree` |
| DORA coverage and level | Runs, `manual_experiments`, `slo_daily`, `incident_versions`, `ict_functions`, `maturity_daily` | [DORA](../reference/kronika-evidence.md#dora) | `GET /api/dora`, `GET /api/maturity` |
| Star Map | `spans`, `run_roots`, `graph_nodes`, `entities_current`, `org.yaml` | [Star Map](../reference/kronika-evidence.md#star-map) | `GET /api/starmap` |
| DR register | The view `dr_tests`, `manual_exercise_plans` | [Disaster recovery](../reference/kronika-recovery.md#disaster-recovery) | `GET /api/dr` |
| Performance verdict | `load_results`, `probe_samples`, `service_version_sightings`, `perf_verdicts` | [Performance](../reference/kronika-evidence.md#performance) | `GET /api/perf/{target}` |
| Forecast | `spans`, `forecasts` | [Metrics](../reference/kronika-telemetry.md#metrics) | `GET /api/forecast` |
| Run impact | `probe_samples`, and a [forecast](forecasting.md#the-two-models) | [Run detail](../reference/kronika-runs.md#run-detail) | `GET /api/runs/{id}/impact` |
| Your own question | The tables of runs and telemetry | [Ask](../reference/kronika-telemetry.md#ask) | `POST /api/ask` |

Each table is described in [What the lake holds](../operate/lake-tables.md).

![A test that pushed the shop out of the expected band, on the page Metrics](../images/3.2.0/screenshots/metrics-left-the-band.png)

## Try it on the demo

Open Krönika on the demo stack, and follow one question from the page to
the lake:

![The Krönika overview: runs, pass rate, recovery time and target systems](../images/3.0/screenshots/overview.png)

1. Open the **Overview**. The run pass rate counts the runs that completed,
   of the runs that passed or failed in the range.
2. On the **Ask** page, press the example question "What is the pass
   rate?". It has SQL of its own and needs no language model. You see the
   SQL and the rows.
3. Open **Scores** to see the same runs as a compliance score per unit of
   `org.yaml`.

The colours, the scores and the time ranges are the same on every page:
see [What every page shares](../reference/kronika-shared.md).
