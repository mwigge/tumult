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
| Did the test look from outside, or only at what the service says about itself? | [What the test looked at](#what-the-test-looked-at) |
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

| Looked from | State | What |
|---|---|---|
| Outside | ✓ checked | checkout-answers · load test |
| Told | ● recorded | 1,204 metric points and 30 log lines, no check read them |
| Inside | none | no traces of "orders" in staging in the time of the run |

**Acts on:** container (pause-container)

- **Outside** (black box): a check used the service as a user does.
- **Told** (grey box): what the service, or the platform below it, says about
  itself: health, status, metrics, logs.
- **Inside** (white box): the work inside its code, through its traces.
- **Acts on**: where the faults of the run were. A fault does not look.

| Sign | Means | What to do |
|---|---|---|
| ✓ checked | A check read it, so it could fail the test | Nothing |
| ● recorded | The lake has it from the time of the run, and no check read it | Add a check, if it should fail the test |
| none | There is nothing | Often fine: a bought database shows no traces. For **Outside**, add a check of a page or a request |
| ? not said | Tumult can not know what a check looks at, such as your own script | Add [`layer:`](experiment-format.md#where-a-probe-looks-from) to the step |
| ? not recorded | The run is older than 3.2.0 | Run the test again |

Tumult counts what it recorded when you open the page: spans, log lines and
metric points that carry the name of the target of the test, as
`service.name` or `resilience.target.system`, from the start to the end of the
run. What Tumult itself sends does not count. Nothing found, and you do send
telemetry? The target in the test may have another name or another environment
than the service. And many services send metrics once a minute, so a run of some
seconds can have none.

`tumult run` and the [HTML report](cli-reference.md#tumult-report) say where
the checks looked from too. They do not read the lake, so they do not know
what it recorded.

## From where each service was looked at

Open **Resilience** and press **By layer** in the panel **Coverage gaps**. The
switch counts the gaps. The table has a row for each service a run tested:

| Target | Outside | Told | Inside |
|---|---|---|---|
| orders | × gap | ✓ checked 2d ago | ● recorded 1d ago |
| payments | ✓ checked 5d ago | none | none |
| legacy | ? not recorded | ? not recorded | ● recorded 1d ago |

It counts the checks and the signals of the last 30 days. Most empty cells are
fine, so there are two gaps only:

| Gap | When | What to do |
|---|---|---|
| Nobody looked from outside | The service was tested, and none of its checks used it as a user does | [Add a check from outside](#add-a-check-from-outside) |
| It failed and nothing says why | A test of it failed, and Tumult has no metrics, logs or traces of it, and no check of its status | [Send telemetry, or add a check](#when-nothing-says-why) |

- A gap changes no score.
- "Not said" and "not recorded" are never a gap: nobody knows what was looked at.
  They come from the last run of each test. "Not recorded" is a run older than
  3.2.0: run the test again, and it goes away. A test with a new title is
  another test.
- A service without traces is no gap. A bought database never sends any.
- **▲ stale**: the last check is older than 30 days. Run the test again.
- A manual exercise has no check, so it is not in this table.
- The page of a run shows the gaps its service has today.
- The [Star Map](star-map.md#from-where-a-service-was-seen) says the same of each
  service, with the lens **Layers** and in the drawer.

### Add a check from outside

Add a probe that asks for what a user asks for: a page, or a request of the
API. Not `/health`, which only says how the service feels.

```toon
  - name: checkout-answers
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://127.0.0.1:8080/checkout/1"
        timeout_s: 5
```

Put it in `method`, after the fault, or in the steady state. Then run the test:
the gap is gone when the run is stored. `tumult validate` says it before the
run: `Looks from: Outside (1 check)`. A [load test](load-testing-guide.md) looks from
outside too.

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
