---
title: Krönika pages
parent: Reference
nav_order: 2
summary: "Every page of the web UI: what it shows, its evidence and its API calls"
---

# Krönika pages

Every page of the web UI, by sidebar group: what you see, where the data
comes from, and the API calls the page makes. For a guided tour, read the
[platform walkthrough](../guides/platform-walkthrough.md).

Krönika is the web UI inside `tumultd`. Each page reads the lake through the
JSON API, with the role and environment scopes of the user who signed in. A
page keeps no data of its own. Every page also calls `GET /api/me`, and
`POST /api/auth/logout` when you sign out. Every route of the API, with its
role and its body, is in the [HTTP API](http-api.md) reference.

## Colours of a run

Badges, chart bands and legends use one colour for each way a run can end.

```mermaid
flowchart LR
  accTitle: The three colours of a run
  accDescr: A completed run is a pass in green. A deviated, failed or halted run is a fail in red. An aborted or interrupted run is no evidence in grey.
  pass["completed<br/>pass"]:::pass
  fail["deviated, failed, halted<br/>fail"]:::fail
  none["aborted, interrupted<br/>no evidence"]:::none
  classDef pass fill:#d1fae5,stroke:#059669,color:#064e3b
  classDef fail fill:#fee2e2,stroke:#dc2626,color:#7f1d1d
  classDef none fill:#f3f4f6,stroke:#6b7280,color:#374151
```

| Colour | Run ended as | What it means |
|---|---|---|
| Green | `completed` | A pass: the hypothesis held. |
| Red | `deviated`, `failed`, `halted` | A fail. |
| Grey | `aborted`, `interrupted` | No evidence: the run proves nothing either way. It is left out of counts, rates and scores. |

A run that has not ended yet (queued, running) is grey too. Amber marks a
state in between: a manual record that partly passed, a pending rollback, or
an approval request that was rejected or expired.

## The scores

The compliance and resilience scores run from 0 to 100.

- **Compliance score** (the Scores page, the trend on the Resilience page,
  the gate, the drawer of the Star Map and the digest R1). Each experiment
  scores its latest run: pass 100, pass older than 30 days 75, failure 50,
  never run 0. A verified manual record scores the same way, and a record
  that partly passed (`partial`) scores 75. An `inconclusive` record does
  not count. A target, a unit of `org.yaml` and the company follow one
  rule: the mean of their experiments, weighted by criticality. An
  experiment marked `critical` in `org.yaml` counts 3 times, `high` 2
  times, any other once. With no `org.yaml`, each experiment counts once.
  The company score is `portfolio` in `GET /api/scores` and the top node of
  `GET /api/scores/tree`, so both give the same number. The digest calls it
  the portfolio score.
- **Resilience score** (Resilience page). A continuous score from objective
  margins, discipline coverage, evidence freshness and recovery against
  target, per target and weighted by criticality.

Two more scores run from 0 to 1 and belong to one run:

- **GameDay score** (`tumult gameday run` and `analyze`). Pass rate 30 %,
  recovery 25 %, load impact 25 % and compliance coverage 20 %. Each run is
  judged against its own RTO. When no run measured a recovery, the recovery
  is `not measured` and the other three share its weight. A campaign of
  the daemon runs no shared load: a declared load is `not measured` and
  shares its weight in the same way. An aborted or
  interrupted run is left out of the pass rate. When no run passed or
  failed, the pass rate is `none` and the score is 0. `tumult gameday run`
  exits 0 at a score of 0.90 or more. The score is no compliance verdict.
- **Agentic score** (agentic runs). The share of contracts that passed,
  weighted by their severity.

Three more numbers are shares, not scores:

- **Pass rate** (the Overview, `tumult compliance` and the MCP tool
  `tumult_compliance`). Of the runs that passed or failed, the share that
  passed. An aborted or interrupted run is in neither part. The Overview
  counts the runs of its window in the lake. `tumult compliance` counts the
  journals in a folder.
- **Recovery share** (`tumult compliance` prints it as "Recovery within
  target", the MCP tool `tumult_compliance` as `recovery_compliance`). Of
  the runs that measured a recovery, the share that came back within their
  RTO. Read [Recovery over many runs](../guides/objectives.md#recovery-over-many-runs).
- **DORA coverage** (the DORA view). How well the evidence covers each DORA
  requirement, from 0 to 1. Read [Coverage](../guides/dora-score.md#coverage).

## Time ranges

A page with a time range keeps it in the URL, such as `/traces?range=15m`,
so a link to the page opens the same window.

| Page | Ranges |
|---|---|
| Logs, Traces | `15m`, `1h`, `6h`, `24h`, `7d`, `14d` |
| Overview, Experiments, Metrics, Scores | `24h`, `7d`, `14d` |
| Star Map | `24h`, `7d`, `14d`, `30d` |
| Performance | `24h`, `7d`, `30d`, `90d` |

- Logs and Traces read the raw log records and spans, so a short range is
  exact. A trace you open from either page keeps the range. Its link back
  and the filters of its span drawer return to the same window.
- The other pages show runs, scores and evidence. A run takes minutes, and
  a few minutes hold hardly one, so these pages start at a day. The DORA
  page, the reports and the performance baselines read days and months.
- The Metrics page has a bucket control of its own: `5m`, `1h` or `1d`.

The API takes `15m`, `1h`, `6h`, `24h`, `7d`, `14d` and `30d` on every
endpoint with a `range`. It refuses any other range with a `400`, such as
`invalid range "5m"; expected 15m|1h|6h|24h|7d|14d|30d`. A change against
the period before compares a range with the range just before it, of the
same length: the last 15 minutes with the 15 minutes before them.

A chart over a range is cut into buckets. Each range has one bucket width:

| Range | Bucket |
|---|---|
| `15m` | 15 seconds |
| `1h` | 1 minute |
| `6h` | 5 minutes |
| `24h` | 1 hour |
| `7d`, `14d`, `30d` | 1 day |

`GET /api/logs/volume`, `GET /api/timeseries` and `GET /api/metrics/query`
take an `interval` of `15s`, `1m`, `5m`, `1h` or `1d`. Without one, they use
the bucket of the range. `GET /api/forecast` and `GET /api/perf` keep ranges
of their own: see [Forecasting](../guides/forecasting.md) and
[Performance regression](../guides/performance-regression.md).

## Evidence and intelligence

### Overview

Route `/`. KPI cards with sparklines, runs per day split by outcome, a pie of
fault injections by type and plugin, and the target systems.

![Overview: KPI cards, runs per day with the outcome legend, fault injections](../images/3.0/screenshots/overview.png)

Each card counts the runs that started in the range you pick:

| Card | What it counts |
|---|---|
| Experiments | Every run that started, whatever its outcome. |
| Run pass rate | The share of the runs that completed, of the runs that passed or failed. |
| Deviation rate | The share of the runs that deviated, of the same runs as the pass rate. |
| Mean time to recover | The mean recovery time, in seconds, of the runs that measured one. |
| Target coverage | The target systems that the spans of the range name. |

- The two rates read the status each run ended with. They count a run that
  sent its trace, a run stored only as a journal and an imported journal
  alike. An aborted or interrupted run, or a run that has not ended, is in
  neither rate.
- A failed or halted run is a fail but not a deviation: the hypothesis was
  not checked after the method. So the two rates add up to 100 % when no
  run failed or halted.
- The small number on a card is the change against the range just before
  it: a count, percentage points (`pp`) for a rate, or seconds.
- **Runs per day:** at `24h`, one bar a day, split by outcome in the colours
  of a run: completed, then deviated, failed or halted, then aborted,
  interrupted or not ended. At `7d` and `14d`, a calendar coloured by the
  number of runs on each day.
- **Target systems:** the ten targets with the most runs, with the run pass
  rate of each. A run is on the list when its experiment names its target.
- **Evidence:** the runs in the range you pick and their fault steps.
- **API:** `GET /api/overview`.

### Resilience

Route `/resilience`; old `/posture` links open it. Top risks with an inline
accept, accepted risks, a coverage heatmap and radar of the four
disciplines, an objectives heatmap coloured by margin, the
[compliance score](#the-scores) over 14 days, the telemetry contract and
the resilience score per target.

![Resilience: objectives, telemetry contract and resilience score](../images/3.0/screenshots/posture-score.png)

![Resilience: accepted risks](../images/3.0/screenshots/posture-suppressed.png)

- **Evidence:** findings of the passive risk scan, objective verdicts,
  discipline coverage, score history, and which services follow the
  OpenTelemetry naming contract.
- **API:** `GET /api/risks`, `GET /api/posture`, `GET /api/scores/tree`,
  `GET /api/otel/conformance`, `POST /api/risks/{id}/suppress`.

#### Findings about recovery

The risk scan reads the RTO and the RPO of each DR run and of each verified
manual record, and the register of when each target needs its next DR
test. A record is judged against its own targets. Five rules look at
recovery. A critical target here is one of criticality `critical` or
`high`.

| Rule | It fires when | Severity |
|---|---|---|
| `recovery_target_missed` | The latest run took longer than its RTO, or did not recover at all. A manual record over its RTO fires it too, and the finding says it is a manual record. | High, critical on a critical target |
| `rpo_missed` | The latest run or a manual record lost more data than its RPO allows. The finding gives the RPO measured and the target. | High, critical on a critical target |
| `recovery_not_measured` | The target declares an RTO, and none of its DR runs of the last 30 days measured a recovery: no outage was seen, the method failed or the watch was cut short. A manual record of that time that recovered within its targets proves the RTO. | Low, medium on a critical target |
| `dr_test_overdue` | The next DR test of the target is past due, and no planned DR exercise covers it. See [When a DR test is overdue](#when-a-dr-test-is-overdue). | Medium, high after 30 days past due; one step more on a critical target |
| `objective_breached` | The latest run breached an objective. For a run that did not recover, the text says "not recovered" and gives the time it watched. | By the objective: blocking is high |

A run did not recover when the runner marked the verdict on its RTO so.
The lake keeps that mark, and the risk scan, the DORA score and the DR page
read it.

The text of a finding gives each number with four digits that count, as
the run page does: `at least 2.517s`, and an RTO of `5s`.

A late DR test is one finding. When the target also has DR runs of the
last 30 days that measured no recovery, the finding of the late test names
them, and the target gets no `recovery_not_measured`. When a planned DR
exercise covers the target, that finding is the `manual_exercise_overdue`
of the plan.

The recovery part of the resilience score reads the same facts:

- A run within its RTO scores 100. A slower run scores less, and 0 at
  twice its RTO.
- A run that did not recover scores 0.
- A run that measured no recovery is left out.
- A manual record with a recovery time and an RTO counts as a run does.

### Performance

Route `/performance`. Pick a target. The page shows the verdict for two
versions, the difference at the compared quantile with its confidence
interval, the latency distribution, tables per version, and the stored
verdicts. Read [Performance regression](../guides/performance-regression.md)
for how a verdict is made.

![Performance: the stored verdicts of one target](../images/3.0/screenshots/performance-verdicts.png)

- **Evidence:** latency samples of two `service.version`s of one target in
  one environment, and the verdicts an operator stored.
- **API:** `GET /api/perf`, `GET /api/perf/{target}`,
  `POST /api/perf/{target}/verdicts`.

### Scores

Route `/scores`. The company score with a trend, a treemap of domains that
drills down to members, and a member table. Two tabs at the top switch
between **Org scores** and **DORA and maturity**.

![Scores: one unit and its members](../images/3.0/screenshots/scores-teams.png)

- **Evidence:** the latest run of each experiment, rolled up through the
  `org.yaml` hierarchy, with coverage against expected evidence. Each node
  shows the [compliance score](#the-scores) of its experiments.
- **API:** `GET /api/scores/tree`.

### DORA

Route `/scores?view=dora`. A heatmap of DORA articles against functions or
org units, expected against actual evidence with an evidence drawer per row,
and the maturity level with the component that caps it. A table of plan
scenarios shows, for each critical or important function, which scenarios of
RTS 2024/1774 passed, failed, are overdue or were never tested. The page reports
what evidence exists; it does not say that an entity complies. Read the
[DORA score guide](../guides/dora-score.md).

![DORA: maturity level, gates and nodes](../images/3.0/screenshots/scores-maturity.png)

- **Heatmap rows:** **Functions** or **Org units**. The URL keeps the
  choice: `/scores?view=dora&by=org` opens the heatmap by org unit.
- **Evidence:** runs and manual records matched to the DORA requirements,
  the daily snapshots, and the function register in `org.yaml`. A row that
  reads a feed lists in its evidence drawer each incident, SLO or import
  it read. An SLO there links the [SLO detail](#slo-detail) page.
- **Downloads:** under reporting readiness, **Download B_06.01** and a link
  to each DORA export: the OSCAL results of the legal entity on show, the
  catalogue as Tumult JSON, the OSCAL catalog and its profiles. The links
  go to `/api/dora/export/`, and the daemon names each file. Read
  [Exports for auditors and authorities](../guides/dora-exports.md).
- **Feeds:** each feed of the score, connected or not, with the reason.
  The incident feed links the [Incidents](#incidents) page, and the SLO
  feed links the [SLOs](#slos) page.
- **API:** `GET /api/dora` (with `by=entity` or `by=org`),
  `GET /api/dora/{article}`, `GET /api/maturity`,
  `GET /api/roi/b_06.01.csv`.

### Disaster recovery

Route `/dr`. The DR tests of each target, automated and manual together,
and when the next one is due. A DR test is a run of kind `dr`, or a
submitted or verified manual record of a type the house counts as DR: by
default `failover`, `drill`, `restore` and `backup`. A run that was aborted
or interrupted proves nothing, so it is no DR test. The page, the API, the
DR test report and the due register leave it out of every list and count.

![Disaster recovery: the due register of each target, and its RTO and RPO over time](../images/3.0/screenshots/dr.png)

- **Due register.** One row per target: its state (`ok`, `due` within 30
  days, `overdue` or `never tested`), its last DR test with its date,
  origin and verdict, when the next one is due, the interval and where it
  comes from, the plan that covers it, and the RTO and RPO it is held to
  against what its last test measured. Under the day the next test is
  due, a row names the changes of an open
  [re-test after a change](../guides/retest-after-change.md) that a DR
  test of the target answers. Read
  [When a DR test is overdue](#when-a-dr-test-is-overdue) for how the
  register works.
- **RTO and RPO over time.** Per target, a chart of the RTO and one of the
  RPO that each test measured, with the target as a dashed line. A diamond
  marks a manual test. A triangle marks a run that did not recover. It is
  drawn at the least its RTO was: the time from the outage seen to the end
  of the watch.
- **DR tests in the period.** Newest first, 20 to a page. A run links to
  its page, and a manual record to that record, open on the Manual page.
- **Filters.** A target, an environment and a period of 90 days, 1 year or
  3 years. The URL keeps them, so a link opens the same view. The period
  selects the tests. The register shows the targets as they are now.

A lake with no DR test says so, and links to the
[DR guide](../guides/disaster-recovery.md) and to the Manual page.

`GET /api/dr` answers with `targets` (the register), `tests` (one page of
the DR tests of the period, with the columns of `dr_tests`) and `summary`
(the targets per state, and the tests per origin and verdict). A run that
did not recover measured no RTO. Its test, and a target whose last test it
is, have `rto_at_least_s`: the least its RTO was. A target has `retest`,
the open re-test after a change that a DR test of it answers, and `cause`,
what asks for its next test first: `interval`, or `change` when the
re-test is due sooner. `from` and `to` set the
period in unix nanoseconds, both ends included. By default it is the 365
days up to now. `target` keeps one target system, and `environment` one of
your environments. `limit` (100 by default, 1000 at most) and `cursor` page
the tests as `GET /api/entities` does. A query field the API does not know
is refused with 400.

- **Evidence:** the lake view
  [`dr_tests`](../guides/analytics-guide.md#dr-tests), the planned manual
  exercises, and the DR test plans of the functions in `org.yaml`.
- **API:** `GET /api/dr`.

### Incidents

Routes `/incidents` and `/incidents/{lei}/{ref}`. The major ICT-related
incidents of a legal entity, from the reports it sent to its authority.
`?lei=` picks the legal entity; with none, the page shows the first one of
the register. Read
[Read the incidents](../guides/dora-score.md#read-the-incidents).

![Incidents: the incident feed and one row per incident, with its stage, dates, loop, late reports and links](../images/3.0/screenshots/incidents.png)

![Incidents: one incident with its loop, links, reports and dates](../images/3.0/screenshots/incident-detail.png)

- **List:** the incident feed of the DORA score, with the last import.
  Then one row per incident: its reference, stage, when it occurred, when
  its last report was sent, its loop (`closed`, `open` or `not scored`),
  the number of late reports and its links.
- **Incident:** the loop and why, its links, each report as it was sent
  with a sentence for each late one, and its dates by name.
- **Links:** a function opens the DORA page, a service and a test the
  Experiments page. A workload is not a link.
- **Roles:** a viewer reads the ids, stages, dates and links, and the page
  says so. An operator also reads the text of the reports and the records
  of activities, adds a link with the form under the links, and removes
  one with its `×`.
- An empty list says whether no file was imported yet, or whether the last
  import said there was no incident in its period.
- **Evidence:** the incident tables of the lake, and the runs of the
  linked tests.
- **API:** `GET /api/incidents`, `GET /api/incidents/{lei}/{ref}`,
  `POST /api/incidents/{lei}/{ref}/links`,
  `DELETE /api/incidents/{lei}/{ref}/links`.
### SLOs

Route `/slos`. Each SLO the lake keeps, with how it stands over its window:
its `window_days` days up to the last complete UTC day. Read
[Define and follow SLOs in Krönika](../guides/slis-and-slos.md#define-and-follow-slos-in-krönika).

![SLOs: each SLO with its attainment, error budget left and burn rate](../images/3.0/screenshots/slos.png)

- **Table.** One row per SLO: its name and id, the attainment with `met` or
  `missed`, the error budget left, the burn rate of the last day, the test
  advice, the target with the window, the status (`draft`, `active` or
  `retired`), and the service with its environment and the kind of SLI. The
  numbers come first, so a phone shows them beside the name. A window with
  no event shows a dash and `not checked`.
- **Test advice.** A chip with the band in words: `room`, `care`, `protect`
  or `freeze`, or `no band` when the window holds no event. The reason is
  on hover, and a screen reader reads it.
- **New SLO.** The button opens the guided flow.
- A lake with no SLO says so, and links to the guided flow.
- **Evidence:** `slo_definitions` and `slo_daily`, in the environments of
  your scopes.
- **API:** `GET /api/slos`.

### SLO detail

Route `/slos/{id}`. One SLO: the attainment, the error budget left as a
share and as a time, the burn rate of the window and of the last day, its
test advice, its tests, the good and valid events of each day of the
window, its burn-rate alerts, its file and every version with who saved it
and when.

![The page of one SLO](../images/3.0/screenshots/slo-detail.png)

- **Test advice.** Under the numbers: the band in words, with its reason.
  **Test this SLI** opens the experiments that named the SLO. When no run
  named it yet, it opens the guide on naming an SLO in an objective.
- **Tests of this SLO.** The runs that named the SLO, newest first: the
  date, the experiment, the verdict with how the run ended, the band at
  start and the budget burned. A row opens its run. With no run, the panel
  says to name the SLO in an experiment objective with `slo: <id>`, and
  links the guide. Only the runs of the environments of your scopes.
- **Decide.** An approver sees **Activate** on a draft and **Retire** on a
  draft or an active SLO. The person who saved a draft may not activate it.
  A refused decision shows the reason of the API.
- **Edit.** An operator sees **Edit**. It opens the guided flow with the
  fields of the SLO, and a save adds a new draft version.
- **Bring back as draft.** On a retired SLO, an operator saves its file
  again as a new draft. An approver then activates it.
- **Operations that match nothing.** When the SLO names operations and no
  event of its window has one of them, the page says so. It says how many
  entry spans the service sent with other operations, and that an
  operation is the `http.route` of a span, else its name.
- **Alerts.** Each alert with its windows, the burn rate it fires at, and
  what it says now: **firing**, **quiet**, or **may fire** with the burn
  rate of its long window. Days cannot tell a window under a day. So an
  alert whose long window burns at its rate may fire: only its short window
  could say. An alert whose long window is under a day says that it needs
  counts finer than a day.
- An SLO that is not there, or is outside your scopes, shows the error of
  the API with the link back to the list.
- **API:** `GET /api/slos/{id}`, `GET /api/slos/{id}/runs`, `POST /api/slos`,
  `POST /api/slos/{id}/activate` and `POST /api/slos/{id}/retire`.

### New SLO

Route `/slos/new`. The guided flow in five steps: start from a proposal of
the telemetry or a blank SLO, the SLI, the target and window with the
error budget as a time, the alerts and the DORA function, then the id, the
name and a check of the file.

![The new SLO page](../images/3.0/screenshots/slos-new.png)

- **Proposals.** A service to narrow them (optional) and the window of
  telemetry they read: 7, 14 or 30 days. **Use** fills the steps from a
  proposal.
- **Edit.** `/slos/new?from={id}`, the link **Edit** of an SLO page, starts
  from the saved SLO. Its title is **Edit SLO**. Alerts other than the page
  and the ticket of the flow are kept as written.
- **Check.** The page saves only a file that the check passed as it
  stands. A field changed after the check asks for a new check. When the
  lake keeps an SLO of the same id, the check says its version and status:
  a save adds a new draft version of that SLO.
- **Save as draft** needs the operator role, and opens the page of the SLO.
- **API:** `GET /api/slo/suggest`, `POST /api/slo/check`,
  `GET /api/slos/{id}` and `POST /api/slos`.

### Star Map

Route `/starmap`; old `/topology` links point to it. One graph of org units,
ICT entities, systems, components, services, external peers, workloads,
hosts, definitions and SLOs, with three lenses (evidence, risk, conformance) and an evidence
drawer per node.
Read the [Star Map guide](../guides/star-map.md).

![Star Map, risk lens](../images/3.0/screenshots/starmap-risk.png)

- **Evidence:** spans, runs, verified manual records, accepted risks,
  `org.yaml` with its function register, the manifests under
  `KRONIKA_MANIFESTS_DIR`, and entity events when they are on.
- **Drawer of a system:** links to its manual records and to its DR page,
  with the target and environment of the system in the URL.
- **Drawer of an SLO:** its status, its objective, the attainment and the
  error budget left over its window, as on its page, and a link to that
  page. An SLO is saved in Krönika and its numbers come from telemetry, so
  its drawer never says it was not seen in telemetry. The drawer of a
  service with SLOs links to the SLOs page.
- **Node list:** two nodes of the same kind and name show their
  environment, such as `system cdn · demo` and `system cdn · production`.
- **API:** `GET /api/starmap`, and in the drawer `GET /api/experiments`,
  `GET /api/gate/{target}`, `GET /api/posture`,
  `GET /api/manual/experiments` and `GET /api/risks`.

## Experiments and runs

### Experiments

Route `/experiments`. A table you can filter: status, experiment, ID, start,
duration, faults and target.

![Experiments](../images/3.0/screenshots/experiments.png)

- **Evidence:** the newest 500 runs in the lake, from the CLI, MCP, the
  daemon or a manual record. A draft is not on the list. A submitted record
  is, as waiting for review.
- **A manual record** opens on the Manual page, among its records:
  `/manual?tab=records&record=<id>`.
- **The runs of an SLO.** `/experiments?slo=<id>`, the link **Test this
  SLI** of an SLO page, keeps the runs whose objectives named the SLO. A
  chip names the SLO; a click on it shows the runs of every SLO again.
- **API:** `GET /api/experiments`, `GET /api/dimensions`.

### Experiment detail

Route `/experiments/{id}`. Steady state, objectives, steps, load charts,
probe samples with the fault window marked, the trace waterfall, logs and
metric points.

![Experiment detail: steady state, objectives and steps](../images/3.0/screenshots/run-detail.png)

- **SLO budget:** what the run cost each SLO its objectives name. A run
  that kept the test advice of an SLO at its start shows the band at start.
  A journal without it shows the panel as before.
- **Recovery:** the RTO and the RPO the run declares, against what it
  measured. A run that did not recover shows `at least N s, not recovered`,
  and a run that measured no RTO shows the reason, such as
  `no outage observed`.
- **No trace:** a run that is a journal only says it sent no trace, and
  counts no spans.
- **Not found:** an id that is not in the lake shows the reason, and the
  link back to the list.
- **Evidence:** the journal of the run as the lake keeps it, and the spans
  and metric points of the run.
- **API:** `GET /api/experiments/{id}`, `GET /api/experiments/windows`.

### Runs

Route `/runs`. Daemon runs with a state filter and a two-step **Halt all**.
The URL keeps the filter: `/runs?state=failed`.

![Runs](../images/3.0/screenshots/runs.png)

- **API:** `GET /api/runs`, `POST /api/runs/stop-all`.

### New run

Route `/runs/new`. Pick a definition, fill in its parameters and see a dry
run of the resolved plan before you start it.

![New run with a dry run](../images/3.0/screenshots/runs-new.png)

- **Definitions:** the experiments the run queue can run. A GameDay is not
  on the list: it starts on its own page.
- **Approval:** when no one could approve the run, the dry run says why and
  what to do. See
  [when no approval can release a run](../architecture/runs-and-approvals.md#when-no-approval-can-release-a-run).

- **API:** `GET /api/registry`, `GET /api/registry/{id}`,
  `POST /api/runs/dry-run`, `POST /api/runs`.

### Run detail

Route `/runs/{id}`. The run header with the stop button, the planned blast
radius (a plan, not a measure), the live trace, the **Impact** panel (each
probe against its forecast band), the approval chain and the audit timeline.
The Impact panel is the only chart of a forecast; see
[Forecasting](../guides/forecasting.md).

![A stopped run: aborted in grey, rollback completed](../images/3.0/screenshots/run-stopped.png)

- **API:** `GET /api/runs/{id}`, `GET /api/runs/{id}/impact`,
  `GET /api/experiments/{id}`, `GET /api/experiments/windows`,
  `POST /api/runs/dry-run`, `POST /api/runs/{id}/stop`,
  `POST /api/runs/{id}/approve`, `POST /api/runs/{id}/reject`,
  `POST /api/runs/{id}/break-glass`.

### Author

Routes `/author` and `/author/new`. The fault catalog of the mounted plugins
and a wizard that writes a TOON experiment. The wizard opens from an action
of the catalog. Opened with no action, it links back to the catalog. Each
action shows the arguments its script reads, with a star on the ones the
script stops without. Native plugins are not in this catalog.

![Author: the fault catalog](../images/3.0/screenshots/author.png)

- **API:** `GET /api/authoring/catalog`, `POST /api/authoring/scaffold`,
  `POST /api/runs/validate`.

`POST /api/runs/validate` answers `{"valid": false, "error": ...}` for a
definition that does not hold up. The error starts with the stage that
failed: `parse`, `config`, `secrets`, `template` or `validate`. The rule:

- A fault in the definition itself is named, as `tumult validate` names
  it. Examples: `validate: experiment has no method steps`, or a
  `template` error that names a placeholder with no value. The API finds
  the fault on a copy of the definition where every secret and every
  configuration value read from the environment is `[REDACTED]`, so the
  error can only hold what you sent.
- A fault that comes from reading a secret or a configuration value is
  not named: the error says the definition could not be resolved. A
  `config` or `secrets` error is never named, and nor is a fault that
  only shows once the real values are in place.

### GameDays

Routes `/gamedays` and `/gamedays/{id}`. Campaigns and a form to register
one; a campaign with its child runs and the **Environment** it runs in.
The campaign line counts the steps that passed against every step of the
plan, so a step that waits for its turn counts too.

![The page of one GameDay: its scoreboard, the steps and their teams, and the achievements](../images/3.0/screenshots/gameday-detail.png)

Operators plan a GameDay with **Plan a GameDay** on the list, in five
steps: the day and its goal; the registered experiments to play, in order,
with the requirements each covers; the targets (pass threshold, recovery
target, whether every step must show a recovery); the medals and
achievements there are to win; and the frame of the day: when it starts,
how long it lasts, where, the medal to aim for, the teams, the roles and the
agenda. The form writes the GameDay, with the frame as its `plan`, and shows
it as TOON; **Paste TOON instead** takes a GameDay as text. A **Run sheet
for the day** below says what to do before, on and after the day. The page
of a GameDay with a plan opens on **The day**: when, how far off, where,
the aim, the teams, the roles and the agenda in clock time. The list says
when the next day of each GameDay is.

![Plan a GameDay filled in: the day and its goal, three experiments in order, the targets, the medals and the frame of the day](../images/3.0/screenshots/gameday-plan.png)

![The day of a GameDay: when, where, the medal to aim for, the teams, the roles and the agenda in clock time](../images/3.0/screenshots/gameday-day.png)

GameDays are also a game for the teams that run them. The list shows the
latest and the best score of each GameDay, the change since the campaign
before and how many achievements it has, and a **Team leaderboard**: each
step of a finished campaign scores for the team that owns its experiment in
the org file, 1 point for a verdict, 2 more when it passes and 1 more when
its target is back in time. The page of one GameDay opens on its
**Scoreboard**: the score of the latest finished campaign against the bar of
0.90 with its medal (gold from 0.90, silver from 0.75, bronze from 0.50),
how far the next medal is, the change since the campaign before, whether it
is the best yet, the four parts of the score and the team of each step.
Below are its **Achievements**, earned or still to earn, and the
**Campaign history** with the score, medal, change and achievements of each
campaign. The score is the one of `tumult gameday run`, computed by the
daemon from the runs of the campaign. A campaign that was aborted, or that
ran fewer steps than its plan, scores the share of its plan that ran: two
of three steps at a full score give `0.67`, bronze. It shows where it
stopped beside its score and medal, such as `stopped after 2 of 3 steps`,
and its teams get the same share of their pass points. The rules are in
[the GameDay score](../guides/cli-reference.md#tumult-gameday).

![The GameDays list with the latest and best score of each GameDay, one stopped after 2 of 3 steps, and the team leaderboard](../images/3.0/screenshots/gamedays-board.png)

![The scoreboard of a GameDay: the latest score 0.92 and gold, the steps and their teams, the achievements and the campaign history with a campaign of the CLI that stopped](../images/3.0/screenshots/gameday-scoreboard.png)

A GameDay that `tumult gameday run` ran shows here too, as a campaign with
its runs. The **Source** column of the list says where the campaigns of
each GameDay ran, `CLI` or `daemon`, and so does the **Campaign history**.
A campaign of the command line is in the environment that every experiment
of its GameDay names, such as `lab` for the GameDay of the resilience lab;
else it names none, and only a user with no environment scope sees it. Its
score holds the load impact that its shared
load measured. `tumult gameday run` sends such a campaign to the daemon
through the import route of the [HTTP API](http-api.md); the page only reads it.

- **API:** `GET /api/gamedays`, `GET /api/gamedays/{id}`,
  `GET /api/gamedays/{id}/scoreboard`, `GET /api/gamedays/board`,
  `POST /api/gamedays/validate`, `POST /api/gamedays/{id}/runs`,
  `GET /api/registry`, `GET /api/registry/{id}` (the planner's step picker),
  `GET /api/runs` (with `registry_id` or `gameday_id`), `GET /api/runs/{id}`.

### Approvals

Route `/approvals`. Pending requests with approve and reject. Each request
is pinned to the hash of its content.

![Approvals](../images/3.0/screenshots/approvals.png)

- **No approval can release it:** the row says why and what to do, and has
  no **Approve** button. **Reject** stays. The run page says the same.

- **API:** `GET /api/approvals`, `POST /api/runs/{id}/approve`,
  `POST /api/runs/{id}/reject`.
- Approve and reject take one optional field, `note`. Any other field,
  such as `reason`, is refused with 422 and nothing is recorded.
- A rejection writes one `rejected` event to the audit trail of the run.
  The event names the approver and holds the note.

### Schedules

Route `/schedules`, for operators. Recurring runs of registered definitions.
The list of definitions has no GameDay: a GameDay does not run on a
schedule.

![Schedules](../images/3.0/screenshots/schedules.png)

- **API:** `GET /api/schedules`, `GET /api/registry`, `POST /api/schedules`,
  `POST /api/schedules/{id}/enable`, `POST /api/schedules/{id}/delete`.

### Manual

Route `/manual`. Manual evidence: DR exercises and other tests run by hand.
You plan them, record them, attach evidence, sign them off and verify their
audit trail. A record is a draft, submitted, verified or rejected.

![Manual evidence: a failover drill open, with the plan it fulfils, its recovery, steps, actions, file and sign-off](../images/3.0/screenshots/manual.png)

The page has five tabs:

- **New entry** records an exercise. See [Record a DR exercise](#record-a-dr-exercise).
- **Plans** lists the plans with their due dates, and plans an exercise.
- **Verification queue** lists the submitted records. Open one to sign it off.
- **All records** lists every record. Open one to see its plan scenarios,
  steps, actions, evidence, sign-offs and audit trail, and to verify it.
- **Import** takes records as JSON, as drafts in one batch.

**Plans**, **Verification queue** and **All records** keep to the target in
the URL: `/manual?tab=records&target=payments-db&environment=production`.
The Star Map drawer opens the page this way. **Show every target** clears it.
A link can also open one record in the list: `/manual?tab=records&record=<id>`.
The DR page and the Experiments page link to a manual record this way.
The status filter of **All records** is in the URL too:
`/manual?tab=records&status=verified`.

A link in the evidence of a record opens in a new tab when its address is
http or https. Any other address shows as text, such as a ticket key like
`OPS-7`. A `javascript:` link stored by an older version shows as text too.

When the API refuses a change, the page shows the reason the API gives.

- **API:** `GET /api/manual/experiments`, `GET /api/manual/experiments/{id}`,
  `POST /api/manual/experiments`, `PUT /api/manual/experiments/{id}`,
  `POST /api/manual/experiments/{id}/submit`,
  `POST /api/manual/experiments/{id}/verify`,
  `POST /api/manual/experiments/{id}/reject`,
  `GET /api/manual/experiments/{id}/audit/verify`,
  `POST /api/manual/experiments/{id}/attachments`,
  `GET /api/manual/experiments/{id}/attachments/{attachment_id}/file`,
  `POST /api/manual/import`, `GET /api/manual/plans`,
  `POST /api/manual/plans`, `GET /api/manual/plans/{id}`,
  `PATCH /api/manual/plans/{id}`, `POST /api/manual/plans/{id}/cancel`,
  `GET /api/manual/plans/{id}/audit/verify`.
- `GET /api/manual/experiments?status=` takes `draft`, `submitted`,
  `verified` or `rejected`. Any other status is a 400 that lists them, as a
  bad `state` of the run list is. An empty status lists every record.

#### Record a DR exercise

The form of **New entry** takes what an auditor asks of a restore test, a
failover drill or a tabletop:

- the exercise type, `restore` and `backup` included, the target system and
  environment, and the plan it fulfils. The list shows the planned plans of
  the same type and target. A plan you pick fills the target and the planned
  RTO and RPO where the form is blank.
- the planned RTO and RPO, the actual recovery time and RPO, and whether the
  data was verified after the recovery.
- the participants with their roles, the steps in order with their start,
  end and result, and the actions with an owner and a due date.
- how much the findings matter and how much each action matters: `low`,
  `medium`, `high` or `critical` (DORA Art. 24(5)). An action can also name
  the run or the record that retested it.
- the tester, and whether the tester is `internal` or `external` (DORA
  Art. 24(4)).
- the requirements the record is evidence for, in **Framework refs**. See
  [Cite a requirement](#cite-a-requirement).
- the plan scenarios of RTS 2024/1774 the exercise tested, in **Plan
  scenarios**, such as `premises_loss, power_outage`. An id that is not one
  is refused with 422 and the nearest id. See
  [Plan scenarios](../guides/dora-score.md#plan-scenarios).

The form sends the actions as `actions`. It no longer sends the older
`action_items` list. Nor do the MCP tool `tumult_manual_create_draft`, the
draft of a break-glass run and the demo seed. When you edit an older draft,
each of its plain action items becomes an action that still needs an owner.

Save the draft first. Then attach files and links to it in **Evidence**, and
submit it with **Save & submit**.

#### Cite a requirement

A record names the requirements it is evidence for in `framework_refs`.
Name a DORA requirement by its registry id: `dora.art12.1` for Art. 12(1),
`dora.art12` for the article. The
[DORA score](../guides/dora-score.md#requirement-ids) explains the ids.

- A DORA id the registry does not know is refused with 422, and nothing is
  stored. The answer names the id it is read as, never another row:
  `'dora.art12.9' is not a requirement id of the DORA registry; did you mean 'dora.art12'?`.
  A reference that names no framework, such as a bare `Art. 12(1)`, is
  refused the same way. The same check runs on a draft edit, an import and
  a draft over MCP.
- An older form of a known id, such as `DORA Art. 12(1)`, is taken and kept
  as written. The score, the Star Map and a run report read it as
  `dora.art12.1`, so they show the same requirement.
- A reference to another framework, such as `ISO 27001 A.5.30` or
  `NIS2 Art. 21(2)(c)`, is kept as written and not checked: the registry
  holds DORA only.

#### Record a TLPT

A record of type `tlpt` is a threat-led penetration test. Next to the
fields of any record it takes the TLPT block, from the TLPT RTS
(Delegated Regulation (EU) 2025/1190): the reference and the date of the
attestation the TLPT authority issued (Art. 14), and the reference of the
test summary report (Art. 12). Its actions are the remediation plan
(Art. 13): each item has an owner, a due date, a severity, and the run or
the record that retested it.

```mermaid
flowchart LR
  accTitle: The parts of a TLPT record
  accDescr: A TLPT record holds the attestation of the TLPT authority and the test summary report. Its actions are the remediation plan. Each item names the run or the record that retested it.
  tlpt["record of type tlpt<br/>tester: external"] --> att["attestation<br/>reference and date"]
  tlpt --> tsr["test summary report<br/>reference"]
  tlpt --> plan["remediation plan<br/>the actions"]
  plan --> item["item: owner, due date,<br/>severity"]
  item -->|retested by| retest["a run or a record"]
```

On the page, choose the type `tlpt`: the **TLPT** panel opens and
**Actions** becomes **Remediation plan**. With the API:

```json
{"exercise_type": "tlpt", "findings_severity": "high",
 "tester": {"name": "Red Team Ltd", "kind": "external"},
 "tlpt": {"attestation_ref": "TLPT-ATT-2026-07", "attested_at_ns": 1795000000000000000,
          "summary_report_ref": "TSR-2026-07"},
 "actions": [{"title": "Remove stale VPN accounts", "owner": "carol", "severity": "critical",
              "retest": {"kind": "run", "id": "exp-vpn-retest"}}]}
```

- The `tlpt` block is refused with 400 on a record of another type.
- A severity is `low`, `medium`, `high` or `critical`; a tester kind is
  `internal` or `external`; a retest kind is `run` (an automated run, by its
  id) or `record` (a manual record, by its id). Any other value is refused
  with 400 and the values it may be.
- The record reads them back as `findings_severity`, `tester`,
  `tester_kind`, `tlpt_attestation_ref`, `tlpt_attested_at_ns` and
  `tlpt_summary_ref`, and each action as `severity`, `retest_kind` and
  `retest_id`.
- All of them are part of the seal of the record, so the audit verify finds
  a direct edit of any of them.

#### Plan an exercise

A plan says which manual exercise is due when, and who owns it. Plan one on
the **Plans** tab, or send `POST /api/manual/plans` with a name, an exercise
type, the target system and environment, an owner and a due date
(`due_at_ns`). A plan can also name a function of the register
(`function_id`), what it will test (`scope`), a planned date, an interval
in days and the planned RTO and RPO. On the page a due date holds the whole
day: the plan is due at the end of it.

```mermaid
flowchart LR
  accTitle: The life of a plan
  accDescr: A plan starts as planned. A verified record that names it fulfils it, and a plan with an interval then comes back as a new planned plan. Someone can cancel a planned plan. A planned plan past its due date is overdue.
  planned["planned"] -->|record verified| fulfilled["fulfilled"]
  planned -->|cancel| cancelled["cancelled"]
  planned -->|due date passed| overdue["overdue finding"]
  fulfilled -->|interval| next["next plan, planned"]
```

- A plan of a DR type that names no interval comes back every 365 days.
  The DR types are the ones the house counts as `dr`: by default
  `failover`, `drill`, `restore` and `backup`.
- Change a planned plan with **Edit** on its row, or with
  `PATCH /api/manual/plans/{id}`. A field you send as `null` is cleared.
  Cancel it with **Cancel** and a reason, or with
  `POST /api/manual/plans/{id}/cancel`.
- Every change seals the plan and adds a row to its audit trail.
  `GET /api/manual/plans/{id}` shows both. On the page, open the row of the
  plan.
- To fulfil the plan, send its id as `plan_id` with the record of the
  exercise. The plan must still be planned, and the record must test what
  the plan planned: the same exercise type, and the same target system,
  target environment and function (a `function` link) where the plan sets
  them. If not, the API answers 422 and names the field that differs. The
  same check runs again when the record is verified.
- When the record is verified (see [Sign off a record](#sign-off-a-record)),
  the plan is fulfilled. A plan with an interval then comes back, due one
  interval after the day the exercise ran. A rejected record leaves the
  plan as it was.

#### When a plan is overdue

A plan that is still planned after its due date is marked overdue on the
**Plans** tab. It is also a finding on the Resilience page, with the rule
`manual_exercise_overdue`. It is medium for
the first 30 days past the due date, and high after that. The finding goes
away when a verified record fulfils the plan, or when someone cancels it.
An overdue plan does not change the compliance score.

#### When a DR test is overdue

The risk scan keeps a register of when each target needs its next DR
test. A target is in it when it has a DR test, declares an RTO, or has a
planned DR exercise. The next test is due one interval after the last
one. A DR run whose probes saw no outage is no last test: it proved
nothing about recovery. The interval comes from a planned DR exercise of
the target, else
from the DR test plan of its function in the register, else it is 365
days.

A target past that date is a finding on the Resilience page, with the
rule `dr_test_overdue` (see [Findings about recovery](#findings-about-recovery)).
It is medium for the first 30 days, and high after
that. On a target of criticality `critical` or `high` it is one step more:
high, then critical. A target that a planned DR exercise covers gets no
such finding: its plan is the one that is overdue, with
`manual_exercise_overdue`. So one late test is one finding.

A change can make a DR test due sooner. A substantive change of a service
of a critical or important function asks for a re-test, which a `dr` test
of a target of that function answers, in the environment of the change.
When that re-test is due before the interval asks for a test, the DR page
shows the target `due` by the day of the re-test, or `overdue` once that
day is past, with the cause `change`. A target never tested stays
`never tested`. The finding of an open re-test is
`retest_after_change`, not `dr_test_overdue`. Read
[Re-test after a change](../guides/retest-after-change.md).

#### Sign off a record

Verifying a record is a sign-off. A record stays submitted until it has
enough approving sign-offs, each from another user. The house sets how many
each exercise type needs, in the `score:` section of the org file. A type it
does not list needs one, so a house that sets nothing works as before.

```yaml
score:
  manual_required_signoffs: {failover: 2, restore: 2}
```

```mermaid
flowchart LR
  accTitle: The sign-offs of a record that needs two
  accDescr: A submitted record gets a first approval and stays submitted. A second approval by another user verifies it. A reject by any reviewer rejects it, also after an approval.
  submitted["submitted"] -->|approval| one["submitted, 1 of 2"]
  one -->|approval by another user| verified["verified"]
  submitted -->|reject| rejected["rejected"]
  one -->|reject| rejected
```

- On the page, open the record in **Verification queue** and choose
  **Approve** or **Reject** with a note. The page says how many sign-offs
  are still needed.
- Approve with `POST /api/manual/experiments/{id}/verify`. Reject with
  `POST /api/manual/experiments/{id}/reject` and a note. The answer gives
  the `status` and the sign-offs still needed (`signoffs_needed`).
- The user who entered the record, edited it, submitted it or attached
  evidence to it may not sign it off. One user signs a record once. The API
  answers 422 with the reason.
- The last approval verifies the record and fulfils its plan.
- `GET /api/manual/experiments/{id}` lists the `signoffs`, with
  `signoffs_required` and `signoffs_needed`.
- A sign-off is a row of `manual_signoffs`. It keeps the seal of the record
  it signed (`signed_hash`) and links the sign-off before it.

#### Attach a file

A record can keep files as evidence: a runbook log, a screenshot, an export
of the data you restored. On the page, choose the file in **Evidence** of the
record and **Upload file**. The list shows the type, the size and the SHA-256
of each file, and **Download** gives it back. With the API, send the bytes of
one file as the body, and its name in the query:

```bash
curl -H "Authorization: Bearer $TOKEN" --data-binary @runbook-log.pdf \
  -H 'Content-Type: application/octet-stream' \
  "$TUMULT/api/manual/experiments/$ID/attachments?name=runbook-log.pdf"
```

While auth is open, also send who attaches it, with `&added_by=alice`.

```mermaid
flowchart LR
  accTitle: How a file becomes evidence
  accDescr: The bytes of the file are sent as the body. Tumult reads its type from the bytes and stores it once in the lake folder by its SHA-256. An attach row of the audit trail names the file and its hash. The seal of the record stays as it was.
  body["bytes of one file<br/>application/octet-stream"] --> check["type read from the bytes<br/>at most 25 MB"]
  check --> store["lake folder<br/>attachments/3f/3f9a..."]
  check --> audit["audit row: attach<br/>names the file and its hash"]
```

- A file can be at most 25 MB (26,214,400 bytes). A larger file is
  refused with 413, and nothing of it is kept.
- The allowed types are PDF, PNG, JPEG, plain text, CSV and JSON. Tumult
  reads the type from the bytes, not from what the client says. Text is CSV
  or JSON when the name ends in `.csv` or `.json`. Any other file, and a
  name that says another type than the bytes are, is refused with 415 and
  the list of allowed types.
- The file is stored once, by its SHA-256, in the `attachments` folder next
  to the lake database. The same file sent twice is one stored file.
- You can attach a file in any status, also after the record is verified.
  The attach is a row of the audit trail that names the file and its hash.
  It does not change the seal of the record. A file cannot be removed.
- The body must be `application/octet-stream`. Any other content type,
  such as a form or plain text, is refused with 415. A page on another site
  cannot send this type without asking first, so it cannot attach a file
  in your name.
- A link (`url` or `ticket`) is still sent as JSON, while the record is a
  draft or submitted.
- `GET /api/manual/experiments/{id}` lists each file with its
  `file_hash`, `media_type`, `size_bytes`, and its name as `label`.
- `GET /api/manual/experiments/{id}/attachments/{attachment_id}/file`
  downloads a file (Viewer). It always comes as a download, never as a
  page the browser opens.
- The lake export and the full backup carry the files, in their
  `attachments` folder, and a restore brings them back.

#### Verify the audit trail

`GET /api/manual/experiments/{id}/audit/verify` and
`GET /api/manual/plans/{id}/audit/verify` check a record or a plan again,
straight from the lake. They need the Viewer role, as the verify of a run
does. On the page, open the record or the plan and choose **Verify audit
trail**: it says ok, or lists each problem.

```mermaid
flowchart LR
  accTitle: What the audit verify checks
  accDescr: Each audit row links the row before it, and the last one leaves the seal the record holds. Each sign-off links the sign-off before it and signs a seal of the audit trail.
  create["audit row: create"] --> submit["audit row: submit"] --> signoff["audit row: signoff"] --> verify["audit row: verify"]
  verify -->|new_hash| seal["seal of the record"]
  first["sign-off 1"] --> second["sign-off 2"]
  first -.->|signed_hash| submit
  second -.->|signed_hash| submit
```

- The seal is computed again, in the form the record was sealed in
  (`hash_version`), and compared with the stored one. A record verified
  before 3.0.4 keeps form 1, which does not cover the reviewer, the steps,
  the actions or the links.
- Each audit row must start from the seal the row before it left, and the
  last row must leave the stored seal.
- Each audit row has a `link_hash` over its own fields and the row before
  it, so a changed, moved or deleted row shows. Rows written before 3.0.4
  have none: they count as `legacy_rows`, and the chain starts after them.
- The reviewer must be the one of the verify or reject row. Each sign-off
  must link the one before it, sign a seal the audit trail holds, and have
  the audit row that names it.
- Each attachment must have the attach row that names it, and each attach
  row must name an attachment that is there. Each stored file must be in
  the lake folder and hash to its `file_hash`.

The answer is `ok: true`, or `ok: false` with `problems`. Each problem names
the `table` and the `row`, and the `field` when the check can tell.

```json
{"experiment_id": "01KAQ...", "ok": false, "chain_valid": false,
 "hash_version": 2, "legacy_rows": 0,
 "problems": [{"table": "manual_experiments", "row": "01KAQ...",
   "field": "reviewed_by",
   "problem": "reviewed_by is 'mallory', but the verify row of the audit trail is by 'carol'"}]}
```

#### From the command line

`tumult manual` does all of this from a terminal or a script. It sends each
request to the daemon API, with the URL of `TUMULT_DAEMON_URL` and the token
of `TUMULT_DAEMON_TOKEN`, so the same roles and rules apply. The
[CLI reference](../guides/cli-reference.md#tumult-manual) lists every flag.

```bash
tumult manual create --file failover.toon     # the record body, as TOON or JSON
tumult manual submit 01KAQ...
tumult manual sign-off 01KAQ... --approve     # as another user
tumult manual attach 01KAQ... runbook-log.pdf
tumult manual verify 01KAQ...                 # exits 1 when it is not ok
tumult manual show 01KAQ... --format json
```

```mermaid
flowchart LR
  accTitle: Who does what from the command line and over MCP
  accDescr: An agent over MCP may list and read records and plans, and draft a record. A person with tumult manual submits the draft, other people sign it off, and anyone may verify it. Both reach the same records.
  agent["agent over MCP<br/>list, read, draft"] --> lake["manual records"]
  person["person with tumult manual<br/>submit, sign off, attach, verify"] --> api["daemon API"] --> lake
```

- The file of `create` is the body that `POST /api/manual/experiments`
  takes, and the file of `plans create` the body of `POST /api/manual/plans`.
  A field the API does not know is refused, and the error names it.
- `list` filters by `--status`, `--type`, `--target`, `--from` and `--to`.
  `show` prints the steps, actions, links, attachments and sign-offs, and how
  many sign-offs are still needed. It also prints the severity of the
  findings and of each action, the tester, the TLPT block and what retested
  an action.
- Every read takes `--format json` and prints what the API answered.
- While the daemon has no user yet, `--by` names who acts. With auth on, the
  user of the token acts.
- The MCP tools `tumult_manual_list`, `tumult_manual_get`,
  `tumult_manual_create_draft` and `tumult_manual_plans_list` let an agent
  read and draft. No MCP tool submits, signs off, verifies or attaches: an
  agent may draft, a person signs.

## Telemetry explorers

### Logs

Route `/logs`. Log volume by severity and a table you can search, for the
log records that came in over OTLP and OTel-Arrow.

![Logs](../images/3.0/screenshots/logs.png)

- **Ranges:** `15m`, `1h`, `6h`, `24h`, `7d` and `14d`. The bars of the
  volume are 15 seconds wide over 15 minutes, 1 minute over an hour and 5
  minutes over 6 hours. See [Time ranges](#time-ranges).
- **API:** `GET /api/logs`, `GET /api/logs/volume`.

### Traces

Routes `/traces` and `/traces/{id}`. A scatter of trace durations, a trace
table, and a waterfall per trace with a span drawer.

![Traces](../images/3.0/screenshots/traces.png)

- **Ranges:** `15m`, `1h`, `6h`, `24h`, `7d` and `14d`. A trace you open
  keeps the range: `/traces/{id}?range=15m`. Its link back and the filters
  of its span drawer go to the traces of the same range.
- **API:** `GET /api/traces`, `GET /api/traces/durations`,
  `GET /api/traces/{id}`, `GET /api/experiments/windows`.

### Metrics

Route `/metrics`. One metric as a line, area or bar chart, grouped by an
attribute if you like, with experiment windows on top.

![Metrics](../images/3.0/screenshots/metrics.png)

- **API:** `GET /api/metrics/catalog`, `GET /api/metrics/query`,
  `GET /api/experiments/windows`.

### Ask

Route `/ask`. Ask a question about the lake; see the SQL it became and the
rows. The query is read only, reads only your environments, and gives at
most 500 rows.

![Ask](../images/3.0/screenshots/ask.png)

- **Example questions:** the six buttons, such as "How many experiments
  ran?" and "What is the pass rate?", have SQL of their own. They answer
  with no language model. Case and a last `?` do not matter.
- **Other questions** go to a language model: `KRONIKA_LLM_BASE_URL`, by
  default a local Ollama, with `KRONIKA_LLM_MODEL` and
  `KRONIKA_LLM_API_KEY`. See
  [Daemon settings](../operate/daemon-settings.md#reports-and-questions). The
  SQL of the model is checked before it runs: one read of the tables of
  runs and telemetry, with no access to files or the network. Tumult also
  checks the plan of the query, so it never reads the tables of sign-in or
  webhooks, such as `users` and `tokens`. An answer has at most 500 rows,
  whatever `LIMIT` the SQL holds.
- **No model:** when none answers within 30 seconds, the page says that AI
  analytics is not configured and names the settings. The example
  questions still work.
- **API:** `POST /api/ask`.

## Reports and administration

### Reports

Route `/reports`. Compliance reports R1 to R6 with their SHA-256, an
HTML preview and a PDF download, and quick metric digests. R1 gives the
[compliance score](#the-scores) of the company, of each target and of each
domain. R1, R2, R4, R5 and R6 end with the same note: the report holds
evidence, and it is not a compliance verdict.

![Reports](../images/3.0/screenshots/reports.png)

- **API:** `GET /api/reports/v2`, `POST /api/reports/v2/generate`,
  `GET /api/reports`, `POST /api/reports/generate`, `GET /api/experiments`,
  `GET /api/metrics`, `GET /api/dr`.

The page makes R1 to R5, and it offers only what the API takes. R6, the
testing year report, is made by the API and `tumultd report` only.

What each report on the page asks for:

- R1 and R2: a period of 24 hours, 7 days, 14 days or 30 days. R2 also
  asks for a framework: DORA, NIS2, ISO 27001 or SOC 2.
- R3: a run. The page lists the newest 500 runs on record, of any age. A
  manual record is not a run, so it is not in the list.
- R4: a target of the DR register and a period of 90 days, 1 year or 3
  years.
- R5: a manual DR exercise. The page lists the manual tests of the DR view
  of all time. Each one is a submitted or verified record of a type that
  your house counts as DR, in one of your environments.

`POST /api/reports/v2/generate` makes every report. `tumultd report` makes
R4, R5 and R6 from the command line. It only reads the lake, so it works
while the daemon runs. Each report states the SHA-256 of its PDF and the
time it was built.

A user with environment scopes sees only the reports made for environments
inside those scopes. A report made by a user with no scopes covers every
environment, so a scoped user does not see it in the list, and its link is
a 404. The same holds for the quick digests.

#### Quick digests

A digest shows the metrics of the metrics folder of tumultd
(`KRONIKA_METRICS_DIR`) as an HTML page. The list shows them newest first.

- **Make one now:** the page, or `POST /api/reports/generate` with
  `{"metric": "<name>"}`. It shows one metric over all the data, and is
  written as `manual_<metric>_<time>.html`.
- **On a schedule:** set `KRONIKA_REPORT_INTERVAL`, such as `1h`. Each
  interval, the daemon writes `report_<time>.html`: every metric over the
  last interval, with a short summary when a language model answers. It
  covers every environment.
- **Without storing it:** `GET /report?metric=<name>` answers the digest of
  one metric at once, and `tumultd report --metric <name>` prints it, or
  writes it to `--out`.
- Digests are files in the `reports` folder next to the lake. The API
  serves each one at `/api/reports/<name>`.

When the metrics folder is missing or holds no metric definition, the panel
says so, and `GET /api/metrics` gives the same words in `notice`. To fix
it, set `KRONIKA_METRICS_DIR` to the folder of your metric definitions, or
start tumultd in the folder that holds `metrics/`.

#### Executive digest (R1)

The resilience of the company over a period, for the management body: the
compliance score of the company and its change against the period before,
how many experiments ran in the period, the open weaknesses and the issues
fixed with their mean time to recover. Then the score trend, the score of
each experiment, each domain of `org.yaml` and each target, what is
tested, the open weaknesses and an outlook.

- Request: `{"type": "executive-digest", "period": "7d"}`. The period is a
  [time range](#time-ranges), 7 days by default.

#### Game-day report (R3)

One run in detail, for the team: a summary, the blast radius and safety
checks, the timeline of its spans, the verdict of its hypothesis and
objectives, the findings, the rollback and the configuration.

- Request: `{"type": "game-day", "experiment_id": "<id>"}`, with the id of
  a run on the Experiments page.
- A run stored only as its journal sent no trace, so its R3 says it has
  no timeline of its steps. It does not list the spans the daemon wrote
  while it stored the journal.

#### DR test report (R4)

The DR tests of one target over a period, for an auditor. Each DR test, a
run of kind `dr` or a manual DR exercise, stands against the RTO and the
RPO it planned, with its verdict. A test that did not recover says "not
recovered". A run whose probes saw no outage says "no outage observed". A
planned RPO that nothing measured is "not measured", never "met".

![A DR test report](../images/3.0/screenshots/report-dr-test.png)

- The due state of the target: its last DR test, when the next one is due
  and the planned exercise that covers it.
- The evidence of each test. For a run: its id and its trace id. For a
  manual record: its id, the reviewer, the sign-offs and each file with
  its SHA-256. The lake does not keep the SHA-256 of a journal: `tumult
  run` prints it when it writes the journal.
- A block for the DR owner and the reviewer to sign.
- Request: `{"type": "dr-test", "target": "ledger"}`. `from` and `to` set
  the period in unix nanoseconds, by default the 365 days up to now.
  `environment` reads one of your environments.
- The target must be named by a run, a manual record or a manual plan in
  the environments the report reads. A name that none of them carries,
  such as a typo, is a 404: `target names no run, manual record or plan in
  your environments`. A target with runs but no DR test still gets its
  report, which says it has no DR test.
- Command line, with the daemon running or not:
  `tumultd report --template dr-test --target ledger --out ledger.pdf`.
  `--from` and `--to` take a day as `YYYY-MM-DD`, `--environment` reads
  one environment, and `--format html` writes the HTML. It prints the document id, the SHA-256 of the file and
  the time it was built. A target that nothing names fails with
  `unknown target "<name>": no run, manual record or plan names it`.

#### DR exercise report (R5)

One manual DR exercise: its plan, the people who took part, the steps with
their times, the RTO and the RPO planned and actual with met or not, the
data check, the findings with their severity, the actions with their
owners and the severity of each, the files with their SHA-256 and the
sign-offs. It also says what the audit verify of the
record finds when the report is made, and it ends with a block for the DR
owner and the reviewer to sign.

![A DR exercise report](../images/3.0/screenshots/report-dr-exercise.png)

- Request: `{"type": "dr-exercise", "record_id": "<id>"}`. The record must
  be a submitted or verified DR exercise in your environments.
- Command line, with the daemon running or not:
  `tumultd report --template dr-exercise --record <id> --out drill.pdf`.

#### Testing year report (R6)

One critical or important function in one calendar year, for the
management body (DORA Art. 13(5), RTS 2024/1774 Art. 25). The year runs
from 1 January to 31 December, in UTC, and the report counts what the
DORA score counts for that year (the `year` parameter of `/api/dora`).

![A testing year report](../images/3.0/screenshots/report-testing-year.png)

- Five numbers: tests, rows without evidence, findings opened, findings
  closed and re-tests.
- The tests by kind, as runs and manual records, and each test with its
  date and id.
- Service level objectives: each active SLO that serves the function,
  with its attainment, error budget left and test advice, and the tests of
  the year that named it, each with its band at start and the budget it
  burned. See
  [What a test cost an SLO](../guides/dora-score.md#what-a-test-cost-an-slo).
- The rows of the DORA registry that bind the function and hold no run or
  record of the year.
- The findings: each test that did not pass, the re-tests of the same
  experiment after it, and the day a later passing test closed it.
- Numbers and ids only.
- Request: `{"type": "testing-year", "function": "cif-0001", "year": 2025}`.
  Without `year` it is this year. A year that has not started is an error
  400, and a function that is not a critical or important function of the
  register in your environments is an error 404.
- Command line, with the daemon running or not:
  `tumultd report --template testing-year --function cif-0001 --year 2025 --out year.pdf`.

#### Evidence pack (R2)

The pack is made for one framework: `dora`, `nis2`, `iso27001` or `soc2`,
as in `{"type": "evidence-pack", "framework": "dora", "period": "30d"}`.
Write `iso27001` with no dash here, though `tumult compliance` names it
`iso-27001`. Only the DORA pack maps evidence to rows. The NIS2, ISO 27001
and SOC 2 packs list a few clauses of the framework, each as `Unmapped`:
no reviewed mapping holds evidence for them yet. PCI-DSS, ISO 22301 and
Basel have no pack. See
[the regulatory mapping](../regulatory-mapping.md#the-evidence-pack).

A pack follows its period. Its test register, its independence count, its
attestation appendix and its findings log list only the runs and records
executed in the period. Each experiment shows its latest run in the period.
The scope line of the pack says so. The traceability matrix is the DORA
score at the end of the period, and the approval chain lists the requests
made in the period.

The DORA pack builds its traceability matrix from the DORA requirement
registry, as the DORA score of `/api/dora` reads it. Each row is one
paragraph, with its evidence status and the ids of the runs and records
behind it. A status says what evidence is held. It is not a compliance
verdict. A row of status none that holds a run or a record reads
`insufficient`: the evidence is below the threshold, or a function of the
row has none. Every pack also gives the kind, the RTO and the RPO of each test
of its register, and the DR detail of each manual DR record in its
attestation appendix. The appendix names a DORA citation of a record by
its registry id, such as `dora.art24.6`.

The DORA pack also lists what each stored day was scored with: the version
of the function register, the first 12 characters of the hash of the house
parameters, and the version of the requirement registry. Days with the same
inputs share a line. A day stored before Tumult 3.0.7 shows `not
recorded`. See
[what each stored day keeps](../guides/dora-score.md#what-each-stored-day-keeps).

Under Independence, a pack counts the tests of its register that name an
external tester, as "N of M tests name an external tester". A named tester
is a count, not a proof of independence, so the pack does not call it
verified. It reads the tester of each manual record. A run names its
tester only in its journal, and the lake does not keep it, so no run is
counted. The note to check each clause reference against the licensed
framework text is said once, under the traceability matrix.

![The scope of an evidence pack and its independence line](../images/3.0/screenshots/report-evidence-pack.png)

### Events

Route `/events`. Run lifecycle events with their actor, newest first. A
filter shows one kind of event, and the URL keeps it: `/events?kind=failed`.

![Events](../images/3.0/screenshots/events.png)

- **API:** `GET /api/events`.

### Users

Route `/users`, for admins. Accounts, roles, environment scopes and API
tokens.

![Users](../images/3.0/screenshots/users.png)

- **API:** `GET /api/users`, `POST /api/users`,
  `POST /api/users/{id}/role`, `POST /api/users/{id}/scopes`,
  `POST /api/users/{id}/password`, `POST /api/users/{id}/disable`,
  `GET /api/tokens`, `POST /api/tokens`, `POST /api/tokens/{id}/revoke`.
- The environment scopes of a user are `env_scopes`, the name
  `GET /api/users` shows. `POST /api/users` and
  `POST /api/users/{id}/scopes` both take `env_scopes`, and both also take
  `environments`, the older name of the scopes route. An empty list means
  every environment.
- Revoking a token id the lake does not have is a 404, as for a user.

### Webhooks

Route `/webhooks`, for admins. Sinks for run events.

![Webhooks](../images/3.0/screenshots/webhooks.png)

- **API:** `GET /api/webhooks`, `POST /api/webhooks`,
  `POST /api/webhooks/{id}/enable`, `POST /api/webhooks/{id}/delete`.
- **What it sends:** one signed JSON `POST` for each run event. The body,
  the event names and how to check the signature are in
  [Webhooks](../operate/daemon-settings.md#webhooks).
- **Addresses:** a webhook may not reach loopback, private or link-local
  addresses, and it does not follow redirects. See
  [Webhook addresses](../operate/daemon-settings.md#webhook-addresses).

### Login

Route `/login`. Sign in, and change the password at the first sign in.

When a page finds that you are not signed in, it sends you here. The link
holds the page you were on, with its filters, and you go back to it after
you sign in. Only a path of this site counts: it starts with one `/`, not
two, and has no backslash. Any other link, and a link back to this page,
takes you to the Overview.

A password change ends every session of the user, this one too, and
revokes the API tokens of the user. So after the change, the page shows
the sign-in form again with a note. Sign in with the new password, and you
go on to the page you came from.

![Login](../images/3.0/screenshots/login.png)

- **API:** `POST /api/auth/login`, `POST /api/auth/change-password`.

## Errors of the API

Every error of the JSON API has one shape: an object with the reason in
`error`. A few answers add a field beside it, such as `reason` or
`allowed`.

```json
{"error": "Failed to deserialize the JSON body into the target type: missing field `justification` at line 1 column 2"}
```

When the API cannot read a body, a query or a path, the reason names the
field. The status says what went wrong:

| Status | When |
|---|---|
| 400 | A query, a path or a JSON body does not parse. |
| 401 | No valid session or token, once the daemon has users. This check comes first, so a caller without a token cannot tell which paths exist. |
| 403 | The role or the environment scopes of the caller do not allow it. |
| 404 | Nothing is there. A path under `/api`, `/report`, `/healthz`, `/readyz`, `/metrics` or `/v1` that no route takes is a 404 too. |
| 405 | The path does not take this method, and `Allow` lists the methods it takes. A method that the path does not take needs the admin role, so a lower role gets 403. |
| 409 | The request conflicts with stored data. |
| 413, 415, 422 | The body is too large, its `Content-Type` is wrong, or a field is missing, unknown or of the wrong type. |
| 429, 503 | Too many requests, or the daemon cannot do it now. Try again later. |
| 500 | Something failed in the daemon. The answer says only `internal error`, and the log has the detail. |

Every other path is a page of the web UI: `GET` gets the page, and any
other method gets a 404. The three OTLP routes answer a batch they refuse
with an OTLP status, as
[observability setup](../guides/observability-setup.md#send-your-services-to-the-daemon)
says.

## Not on a page yet

- Entities from [entity events](../guides/entity-events.md): read them with
  `GET /api/entities`.
- Forecast bands of semantic metrics: `GET /api/forecast`.
- A new org file, for admins: `POST /api/org` checks it and puts it in
  force at once. See
  [Star Map data](../guides/star-map-data.md#check-a-file-and-load-it-at-once).
- Every other route without a page, such as `GET /api/lake/status` and
  `POST /api/risks/{id}/recommend`, is in the [HTTP API](http-api.md).

## Theme and small screens

The theme button at the foot of the sidebar switches between dark, light
and auto. Auto follows your system, and dark is the default. The browser
keeps your choice. The pages and the charts follow the theme, and tooltips
escape every value that comes from the lake.

![The Overview in the dark theme](../images/3.0/screenshots/overview-dark.png)

Below 900 px wide, the sidebar folds behind the **Menu** button of a top
bar, and a wide table scrolls inside its panel. The
[UI standard](ui-standard.md#phone-layout) shows it.
