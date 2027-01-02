---
title: Evidence pages
parent: Krönika pages
grand_parent: Reference
nav_order: 2
summary: "Overview, Resilience, Performance, Scores, DORA and the Star Map: what each answers and where its data comes from"
---

# Evidence pages

These pages turn runs, records and telemetry into answers: how the runs
went, what the risks are, what the score is, and what evidence there is for
DORA. Each one only reads; a few let you act on what you see.

![The data model of the evidence pages: lake tables and files, the score, risk and DORA code that reads them, and the API each page calls](../images/3.0/diagrams/model-kronika-evidence.svg)

The lake tables in the **Data from** columns link to
[What the lake holds](../operate/lake-tables.md). `run_roots` and
`run_completions` are views: one row per run, from its spans or its
journal.

## Pages

### Overview

Route `/`. How did the runs of the last day or weeks go?

![Overview: KPI cards, runs per day with the outcome legend, fault injections](../images/3.0/screenshots/overview.png)

| Part | What it shows | Data from |
|---|---|---|
| Line above the cards | The first service that is not as usual or [will reach a limit](../guides/odd-behaviour.md), and how many more. Not shown when there is none | `GET /api/odd-behaviour` |
| Cards | Five counts of the runs that started in the range, with the change against the range before | `GET /api/overview`; [`run_roots`, `run_completions`](../operate/lake-tables.md#the-views), [`spans`](../operate/lake-tables.md#telemetry) |
| Runs per day | At `24h`, one bar a day split by outcome. The failed part has stripes. At `7d` and `14d`, a calendar coloured by the number of runs a day | `GET /api/overview` |
| Fault injections | A ring of fault steps by kind and plugin, with the count and share of each | `GET /api/overview` |
| Target systems | The ten targets with the most runs, with the run pass rate of each | `GET /api/overview` |

| Card | What it counts |
|---|---|
| Experiments | Every run that started, whatever its outcome |
| Run pass rate | The runs that completed, of the runs that passed or failed |
| Deviation rate | The runs that deviated, of the same runs as the pass rate |
| Mean time to recover | The mean recovery time, in seconds, of the runs that measured one |
| Target coverage | The target systems that the spans of the range name |

- An aborted or interrupted run, or a run that has not ended, is in
  neither rate. A run that sent its trace, a run stored only as a journal
  and an imported journal count alike.
- A failed or halted run is a fail but not a deviation: the hypothesis was
  not checked after the method. So the two rates add up to 100 % when no
  run failed or halted.
- The small number on a card is a count, percentage points (`pp`) for a
  rate, or seconds. The arrow says up or down, and a word says `better`,
  `worse` or `no change`: more deviations are worse, more covered targets are
  better. More or fewer experiments are neither.
- A run is on the target list when its experiment names its target.

- **API:** `GET /api/overview`, `GET /api/odd-behaviour`.

### Resilience

Route `/resilience`; old `/posture` links open it. What are the top risks,
and how resilient is each target?

![Resilience: objectives, telemetry contract and resilience score](../images/3.0/screenshots/posture-score.png)

![The suggested test at the top of Resilience: stop demo-postgres without warning, and start it again after 2 seconds](../images/3.1.4/screenshots/suggested-tests.png)

| Part | What it shows | Data from |
|---|---|---|
| Suggested tests from alerts and incidents | One for each [kind of alert](../guides/alert-to-test.md) on each service: what the test does, when it passes, and how many alerts and incidents came. **See the test** opens [its page](kronika-runs.md#draft), and **Put away** hides it with a reason until it happens again (Operator) | `GET /api/alerts/suggestions`, `POST /api/alerts/suggestions/{id}/put-away`; [`alert_events`](../operate/lake-tables.md#telemetry), writes [`risk_suppressions`](../operate/lake-tables.md#analysis) |
| Top risks | Findings of the passive risk scan, with an inline accept. Of more than 20 it shows the first 15, and **Show all** the rest. **make this test** drafts a test that fits the target, or opens the registered experiment to run again (Operator). It shows only where Tumult can make one: else one line says what to do, and **why** gives the whole reason. **pick the fault yourself** opens Author with the target filled in | `GET /api/risks`, `POST /api/risks/{id}/recommend`; runs, [`nfr_verdicts`](../operate/lake-tables.md#a-run-and-its-evidence), [`manual_experiments`, `manual_exercise_plans`](../operate/lake-tables.md#manual-records), `org.yaml` |
| Accept a risk | Hides a finding for a while, with a reason (Operator) | `POST /api/risks/{id}/suppress`; writes [`risk_suppressions`](../operate/lake-tables.md#analysis) |
| Coverage gaps | A table: [which kind of test ran on which target, and when](#read-the-coverage-gaps). **By layer** shows [from where each service was looked at](../guides/read-the-evidence.md#from-where-each-service-was-looked-at), and what to add | `GET /api/risks`, `GET /api/coverage/layers`; [`experiments`](../operate/lake-tables.md#a-run-and-its-evidence), [`spans`, `logs`, `metric_*`](../operate/lake-tables.md#telemetry) |
| Objectives | A table: the verdict of each objective in the last run of its experiment, its margin, what was observed and the limit. What is breached comes first | `GET /api/posture`; [`nfr_verdicts`](../operate/lake-tables.md#a-run-and-its-evidence) |
| Compliance trend | The [compliance score](kronika-shared.md#the-scores) over 14 days | `GET /api/scores/tree`; [`run_roots`](../operate/lake-tables.md#the-views), `manual_experiments` |
| Telemetry contract | Which services follow the OpenTelemetry naming contract | `GET /api/otel/conformance`; [`spans`](../operate/lake-tables.md#telemetry) |
| Resilience score | The score per target | `GET /api/posture` |

![Resilience: accepted risks](../images/3.0/screenshots/posture-suppressed.png)

- **API:** `GET /api/risks`, `GET /api/posture`, `GET /api/scores/tree`,
  `GET /api/coverage/layers`,
  `GET /api/otel/conformance`, `POST /api/risks/{id}/suppress`,
  `POST /api/risks/{id}/recommend`, `GET /api/alerts/suggestions`,
  `POST /api/alerts/suggestions/{id}/put-away`.

#### Read the coverage gaps

A row is a target. A column is a kind of test. Each cell says its state in a
word and a sign:

| Sign | State | What it means |
|---|---|---|
| ✓ | covered | A test ran in the last 30 days. It may have passed or failed. |
| ▲ | stale | The last run is older than 30 days. Run the test again. |
| × | missing | No test of this kind ever ran on the target. |

- A covered or a stale cell also says when the last run was, and how many
  runs there are.
- The row **Targets covered** counts the covered targets of each kind.
- The target with most gaps comes first. A stale cell is a gap too.
- With more than 20 targets the table shows the first 15. **Show all** shows the rest.
- On a phone the table scrolls sideways, and the name of the target stays in
  view.

To close a gap, look for its target under **Top risks**.

#### Findings about recovery

The risk scan reads the RTO and the RPO of each DR run and of each verified
manual record, and the register of when each target needs its next DR test.
A record is judged against its own targets. A critical target here is one
of criticality `critical` or `high`.

| Rule | It fires when | Severity |
|---|---|---|
| `recovery_target_missed` | The latest run took longer than its RTO, or did not recover at all. A manual record over its RTO fires it too, and the finding says it is a manual record. | High, critical on a critical target |
| `rpo_missed` | The latest run or a manual record lost more data than its RPO allows. The finding gives the RPO measured and the target. | High, critical on a critical target |
| `recovery_not_measured` | The target declares an RTO, and none of its DR runs of the last 30 days measured a recovery: no outage was seen, the method failed or the watch was cut short. A manual record of that time that recovered within its targets proves the RTO. | Low, medium on a critical target |
| `dr_test_overdue` | The next DR test of the target is past due, and no planned DR exercise covers it. See [When a DR test is overdue](kronika-manual.md#when-a-dr-test-is-overdue). | Medium, high after 30 days past due; one step more on a critical target |
| `objective_breached` | The latest run breached an objective. For a run that did not recover, the text says "not recovered" and gives the time it watched. | By the objective: blocking is high |

A finding gives each number with four digits that count, as the run page
does: `at least 2.517s`, and an RTO of `5s`.

- A late DR test is one finding. When the target also has DR runs of the
  last 30 days that measured no recovery, that finding names them, and the
  target gets no `recovery_not_measured`. When a planned DR exercise covers
  the target, the finding is the `manual_exercise_overdue` of the plan.
- A run did not recover when the runner marked the verdict on its RTO so.
  The lake keeps that mark, and the risk scan, the DORA score and the DR
  page read it.

The recovery part of the resilience score reads the same facts:

| Recovery of a run | Its part of the score |
|---|---|
| Within its RTO | 100 |
| Slower than its RTO | Less, down to 0 at twice its RTO |
| Did not recover | 0 |
| No recovery measured | Left out |
| A manual record with a recovery time and an RTO | Counts as a run does |

### Performance

Route `/performance`. Did a new version of a target get slower? Read
[Performance regression](../guides/performance-regression.md) for how a
verdict is made. What is not as usual is on the page
[Metrics](kronika-telemetry.md#metrics).

![Performance: the stored verdicts of one target](../images/3.0/screenshots/performance-verdicts.png)

| Part | What it shows | Data from |
|---|---|---|
| Target picker | The targets with runs | `GET /api/perf`; [`run_roots`](../operate/lake-tables.md#the-views) |
| Verdict | Two versions, the difference at the compared quantile with its confidence interval | `GET /api/perf/{target}`; [`load_results`, `probe_samples`](../operate/lake-tables.md#a-run-and-its-evidence), [`service_version_sightings`](../operate/lake-tables.md#telemetry) |
| Distribution and tables | The latency of each `service.version` of the target in one environment | `GET /api/perf/{target}` |
| Stored verdicts | The verdicts an operator stored | `GET /api/perf/{target}`; [`perf_verdicts`](../operate/lake-tables.md#analysis) |
| Store a verdict | Keeps the verdict on show (Operator) | `POST /api/perf/{target}/verdicts`; writes `perf_verdicts` |

- **API:** `GET /api/perf`, `GET /api/perf/{target}`,
  `POST /api/perf/{target}/verdicts`.

### Scores

Route `/scores`. What is the compliance score of the company, of a unit and
of a member? Two tabs at the top switch between **Org scores** and **DORA
and maturity**.

![Scores: one unit and its members](../images/3.0/screenshots/scores-teams.png)

| Part | What it shows | Data from |
|---|---|---|
| Company score | The [compliance score](kronika-shared.md#the-scores) with a trend | `GET /api/scores/tree`; [`run_roots`, `run_completions`](../operate/lake-tables.md#the-views), [`manual_experiments`](../operate/lake-tables.md#manual-records) |
| Treemap | The domains of `org.yaml`; a click drills down to members | `GET /api/scores/tree`; `org.yaml` |
| Member table | Each member with its score, and its coverage against expected evidence | `GET /api/scores/tree` |

The score of each node is worked out in
[The scores](kronika-shared.md#the-scores).

- **API:** `GET /api/scores/tree`.

### DORA

Route `/scores?view=dora`. What evidence do we hold for each DORA
requirement? The page reports what evidence exists. It does not say that an
entity complies. Read the [DORA score guide](../guides/dora-score.md), which
shows the data model of the score.

![DORA: maturity level, gates and nodes](../images/3.0/screenshots/scores-maturity.png)

| Part | What it shows | Data from |
|---|---|---|
| Heatmap | DORA articles against **Functions** or **Org units**; `/scores?view=dora&by=org` opens it by org unit | `GET /api/dora`; runs, [`manual_experiments`](../operate/lake-tables.md#manual-records), [`ict_functions`, `incident_versions`, `roi_imports`](../operate/lake-tables.md#the-register-the-score-and-dora), [`slo_definitions`](../operate/lake-tables.md#slos) |
| Evidence drawer | Expected against actual evidence of one row, with each incident, SLO or import a feed row read; an SLO links its [SLO detail](kronika-recovery.md#slo-detail) | `GET /api/dora/{article}` |
| Maturity level | The level from 1 to 5 on a ring that names the level and the target, the component that caps it, and four quarters of history | `GET /api/maturity`; [`maturity_daily`](../operate/lake-tables.md#the-register-the-score-and-dora) |
| Plan scenarios | For each critical or important function, which scenarios of RTS 2024/1774 passed, failed, are overdue or were never tested | `GET /api/dora` |
| Feeds | Each feed of the score, connected or not, with the reason; the incident feed links [Incidents](kronika-recovery.md#incidents), the SLO feed [SLOs](kronika-recovery.md#slos) | `GET /api/dora` |
| Downloads | **Download B_06.01**, and links to the DORA exports under `/api/dora/export/` | `GET /api/roi/b_06.01.csv`; `org.yaml`. See [Exports](../guides/dora-exports.md) |

- **API:** `GET /api/dora` (with `by=entity` or `by=org`),
  `GET /api/dora/{article}`, `GET /api/maturity`,
  `GET /api/roi/b_06.01.csv`.

### Star Map

Route `/starmap`. What is there, how does it link, and what evidence does
each part hold? One graph of org units, ICT entities, systems, components,
services, external peers, workloads, hosts, definitions and SLOs, with
four lenses: evidence, risk, conformance and layers. Read the
[Star Map guide](../guides/star-map.md).

![Star Map, risk lens](../images/3.0/screenshots/starmap-risk.png)

| Part | What it shows | Data from |
|---|---|---|
| Graph | Every node and edge of the range | `GET /api/starmap`; [`spans`](../operate/lake-tables.md#telemetry), [`run_roots`](../operate/lake-tables.md#the-views), [`graph_nodes`, `graph_edges`](../operate/lake-tables.md#a-run-and-its-evidence), [`entities_current`](../operate/lake-tables.md#the-views), `org.yaml`, the manifests under `KRONIKA_MANIFESTS_DIR` |
| Lens **Layers**, and **How we see it** in the drawer | [From where each service was seen](../guides/star-map.md#from-where-a-service-was-seen) in the last 30 days, as the table By layer on Resilience has it | `GET /api/starmap`; [`experiments`](../operate/lake-tables.md#a-run-and-its-evidence), [`spans`, `logs`, `metric_*`](../operate/lake-tables.md#telemetry) |
| Drawer of a definition | The runs of that experiment in the range | `GET /api/experiments` |
| Drawer of a system | Its runs, its gate, its objectives, its manual records and its risks, accepted ones too, with links to the Manual and DR pages | `GET /api/experiments`, `GET /api/gate/{target}`, `GET /api/posture`, `GET /api/manual/experiments`, `GET /api/risks` |
| Drawer of an SLO | Its status, its objective, the attainment and error budget left, as on [its page](kronika-recovery.md#slo-detail) | `GET /api/starmap`; [`slo_definitions`](../operate/lake-tables.md#slos) |
| Node list | Every node; two nodes of one kind and name show their environment, such as `system cdn · demo` | `GET /api/starmap` |

- An SLO is saved in Krönika and its numbers come from telemetry, so its
  drawer never says it was not seen in telemetry. The drawer of a service
  with SLOs links to the SLOs page.
- The drawer of a system puts its target and environment in the URL of the
  Manual and DR links.

- **API:** `GET /api/starmap`, and in the drawer `GET /api/experiments`,
  `GET /api/gate/{target}`, `GET /api/posture`,
  `GET /api/manual/experiments` and `GET /api/risks`.

### Topology

Route `/topology`. An old link. The page opens the Star Map and keeps the
`range` of the link.

- **API:** none.
