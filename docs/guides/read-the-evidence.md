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
| Did the test look from outside, or only at what the service says about itself? | [Where did the test look from?](../concepts/where-the-test-looked-from.md) |
| Which services did we only ever ask how they feel? | [From where each service was looked at](#from-where-each-service-was-looked-at) |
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

## What the test looked at

A test can pass while your users see an error: it asked `/health`, and the
shop page was down. The panel **What this test looked at**, on the page of a
run and of an experiment, shows that at once.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/run-looked-at.png, the panel What this test looked at on the page of a run: Outside and Told are checked, and what the test acted on. -->

[Where did the test look from?](../concepts/where-the-test-looked-from.md)
explains the three places and each sign.

**Recorded** counts the spans, log lines and metric points from the start to the
end of the run. They must carry the name of the target of the test, as
`service.name` or `resilience.target.system`. What Tumult itself sends does not
count.

| It says "none", and you do send telemetry | Do this |
|---|---|
| The service has another name or environment than the target of the test | Use the same name in both |
| The run took some seconds, and the service sends metrics once a minute | Nothing. The table [By layer](#from-where-each-service-was-looked-at) counts 30 days |

`tumult run` and the [HTML report](cli-reference.md#tumult-report) know the
checks only, and not what was recorded.

## From where each service was looked at

Open **Resilience** and press **By layer** in the panel **Coverage gaps**. The
switch counts the gaps. The table has a row for each service a run tested, and
counts the last 30 days.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/resilience-by-layer.png, the table By layer on Resilience: a row for each service with Outside, Told and Inside, and below it what to do about each gap. -->

| Gap | What to do |
|---|---|
| Nobody looked from outside | [Add a check from outside](#add-a-check-from-outside) |
| It failed and nothing says why | [Send telemetry, or add a check](#when-nothing-says-why) |

- All else is [no gap](../concepts/where-the-test-looked-from.md#the-two-gaps),
  and a gap changes no score.
- "Not said" and "not recorded" come from the last run of each test. Run the test
  again and they go away. A test with a new title is another test.
- A manual exercise has no check, so it is not in this table.
- The page of a run shows the gaps its service has today.

### Add a check from outside

Add a probe that asks for what a user asks for, such as `/orders`, and not
`/health`. [Add an outside check](add-an-outside-check.md) does it in the demo,
with the whole file.

### When nothing says why

The test shows *that* the service broke. To see *why*, do one of these:

- [Send telemetry](send-telemetry.md) with the name that the test calls its
  target, as `service.name`. Tumult found nothing under that name.
- Or add a check of its status, such as its `/health` page or the state of its
  container.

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
