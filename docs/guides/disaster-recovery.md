---
title: Disaster recovery
parent: Run experiments
grand_parent: Guides
nav_order: 7
summary: "Test that a system comes back in time and keeps its data: where the evidence lives and how a DR test gets its verdict"
---

# Disaster recovery

A disaster recovery (DR) test shows that a system comes back after you lose
it, within its RTO (the time it may be down), and loses no more data than
its RPO (the seconds of writes it may lose). Tumult keeps two kinds of DR
test, judges both the same way, and shows when each target needs its next
one.

| Task | Page |
|---|---|
| Write a DR test that Tumult runs | [Write a DR test](dr-write-a-test.md) |
| Record a restore, failover or drill that people ran | [Record a DR exercise by hand](dr-exercise-by-hand.md) |
| Read the verdict, the due dates and the reports | This page |

## The data model

![Where the DR evidence lives in the lake: a run in experiments, its objectives in nfr_verdicts and its target in run_roots; a record in manual_experiments with its plan, steps, files and sign-offs; the view dr_tests joins both](../images/3.0/diagrams/erd-dr-evidence.svg)

- A **run** of `kind: dr` is one row of `experiments`. Its target comes
  from the root of the run (`run_roots`). The verdicts of its objectives
  are rows of `nfr_verdicts`.
- A **record** of an exercise people ran is one row of `manual_experiments`.
  It can fulfil a **plan** (`manual_exercise_plans`), and it holds steps,
  files and sign-offs.
- The view **`dr_tests`** puts both in one list, one row a DR test, each
  with a verdict. The DR page, the risk scan and the reports read it.

In the scores, DR counts as robustness. The DR page and the findings show
it on its own.

## One row of dr_tests

| Column | Type | What it means | Example |
|---|---|---|---|
| `test_id` | text | `origin:evidence_id` | `manual:01JF...` |
| `origin` | text | `automated` for a run, `manual` for a record | `manual` |
| `evidence_id` | text | The run id, or the record id | |
| `experiment_name` | text | The title of the run or the record | `config-db failover drill` |
| `exercise_type` | text | Empty for a run. For a record: `backup`, `drill`, `failover` or `restore` | `failover` |
| `target_system`, `target_environment` | text | The target the test covers | `config-db`, `demo` |
| `executed_at_ns` | number | When it ran, in nanoseconds since 1970 | |
| `outcome` | text | The status of a run, or the outcome of a record | `passed` |
| `rto_target_s`, `rto_measured_s` | seconds | The RTO it had to meet, and the one it measured | `900`, `420` |
| `rpo_target_s`, `rpo_measured_s` | seconds | The RPO it had to meet, and the one it measured | `60`, `10` |
| `recovered` | boolean | It came back while it was watched | `true` |
| `no_outage` | boolean | A run whose probes saw no outage. Empty for a record | |
| `data_verified` | boolean | A record only: the data was checked after the recovery | `true` |
| `verdict` | text | See [How the verdict is decided](#how-the-verdict-is-decided) | `met` |
| `reviewer`, `plan_id` | text | A record only: who signed it off, and the plan it fulfils | `bob` |

Which tests are rows of the view:

| Source | A row when |
|---|---|
| A run | Its kind is `dr`, and it did not end `aborted` or `interrupted`: those prove nothing |
| A record | Its status is `submitted` or `verified`, and its type is `backup`, `drill`, `failover` or `restore` |

## How the verdict is decided

The view reads the rules in this order. The first rule that holds wins.

| # | Rule | Verdict |
|---|---|---|
| 1 | `recovered` is `false` | `not_recovered` |
| 2 | The measured RTO is over its target, or the measured RPO is over its target | `breached` |
| 3 | A target is set, and each target that is set was measured | `met` |
| 4 | Anything else: no target, or a target that nothing measured | `not_measured` |

A run reads its RTO from `rto_measured_s`, else from `mttr_s`. A stored
`0` measured nothing, so it reads as empty. A record reads its RTO from
`recovery_time_s`, and a record with a recovery time counts as recovered.

### Worked example 1: a restore run that met both targets

A restore of the DR lab. The backup was 6.4 s old when the database was
lost.

| Value | In the journal | In `dr_tests` |
|---|---|---|
| RTO target | `rto_target_s: 30` | `rto_target_s = 30` |
| RTO measured | `rto_measured_s: 3.758477512` | `rto_measured_s = 3.76` |
| RPO target | `rpo_target_s: 10` | `rpo_target_s = 10` |
| RPO measured | `rpo_measured_s: 6.427896` | `rpo_measured_s = 6.43` |
| Recovered | the `rto` verdict has `recovered: true` | `recovered = true` |

1. Rule 1: `recovered` is `true`. Go on.
2. Rule 2: 3.76 is not over 30, and 6.43 is not over 10. Go on.
3. Rule 3: both targets are set, and both were measured. The verdict is
   **`met`**.

The journal of this run is on [Write a DR test](dr-write-a-test.md#what-the-run-writes).

### Worked example 2: a restore that lost too much

Lesson 3 of the DR lab, `missed-target`: an RTO target of 20 s, an RPO
target of 10 s, and a backup that is about 15 s old when the database is
lost.

1. Rule 1: the app comes back in time, so `recovered` is `true`.
2. Rule 2: the measured RPO is about 15, over 10. The verdict is
   **`breached`**.

The RPO objective is `blocking`, so the run itself ends `deviated`. It is
still a DR test: a miss is evidence too.

### Worked example 3: the records of the docs demo

The docs demo enters six DR exercises by hand. In SQL:

```sql
SELECT experiment_name, rto_target_s, rto_measured_s,
       rpo_target_s, rpo_measured_s, verdict
FROM dr_tests
WHERE origin = 'manual'
ORDER BY executed_at_ns DESC
LIMIT 4;
```

| experiment_name | rto_target_s | rto_measured_s | rpo_target_s | rpo_measured_s | verdict |
|---|---|---|---|---|---|
| config-db failover drill | 900 | 420 | 60 | 10 | `met` |
| message-queue restore | 1800 | 2400 | 300 | 60 | `breached` |
| api-worker queue restore | 1800 | 1500 | 300 | 120 | `met` |
| config-service restore drill | 30 | 25 | 5 | 3 | `met` |

`message-queue restore` took 2400 s against a target of 1800 s, so rule 2
gives `breached`, though its RPO was met. More columns of the view are in
[the analytics guide](analytics-guide.md#dr-tests).

## The DR page

The **Disaster recovery** page (`/dr`) shows the DR tests of each target,
runs and records together, and a due register: when each target needs its
next test.

![The Disaster recovery page: the due register of each target, and its RTO and RPO over time](../images/3.0/screenshots/dr.png)

<!-- Screenshot to come: docs/images/3.1.2/screenshots/dr-tests-verdicts.png, the list of DR tests of config-service on the DR page, with the columns origin, RTO, RPO and verdict, one row met and one row not recovered. -->

| State | When |
|---|---|
| `ok` | The next test is due in more than 30 days |
| `due` | The next test is due within 30 days |
| `overdue` | The next test is past its due date |
| `never tested` | The target declares an RTO or has a planned DR exercise, and has no DR test yet |

The next test is due one interval after the last test. The interval is
the `interval_days` of a planned DR exercise of the target, else that of
the DR test plan of its function, else 365 days. Two kinds of test do not
count as the last test: a run that saw no outage, and a record with the
outcome `inconclusive`.

Worked example: the last DR test of a target ran on 1 March, and no plan
gives an interval. The next test is due 365 days later. The state is `ok`
until 30 days before that date, then `due`, then `overdue`.

The risk scan reads the same facts: see
[Findings about recovery](../reference/kronika-pages.md#findings-about-recovery).

## Exercises run by hand

A restore test, a failover drill or a tabletop that people run is a manual
record: plan it, record it, attach files, and one other user signs it off.
See [Record a DR exercise by hand](dr-exercise-by-hand.md).

![A manual failover drill: the plan it fulfils, its recovery against its targets, steps, actions, the file it holds and its sign-off](../images/3.0/screenshots/manual.png)

## Robustness under load

Two load profiles of oha judge robustness. A soak checks that the p95 and
the error rate do not drift. A spike checks that the p95 comes back after
the peak.

![A spike and the recovery after it: the p95 of ten windows is about 100 ms before the spike, rises to about 400 ms during it, and is back below 120 ms, 1.2 times the p95 before, three windows after the spike ends](../images/3.0/charts/dr-spike-recovery.png)

| Metric | Needs | Example objective |
|---|---|---|
| `load.p95_drift_pct` | a `soak` | `lte 20`: the p95 drifts at most 20 % |
| `load.error_rate_drift` | a `soak` | |
| `load.spike_recovery_s` | a `spike` with `sample_interval_s` | `lte 10`: back within 10 s after the spike |

```toon
nfr[2]:
  - id: p95-drift
    kind: latency
    metric: load.p95_drift_pct
    operator: lte
    threshold: 20
  - id: back-after-spike
    kind: recovery
    metric: load.spike_recovery_s
    operator: lte
    threshold: 10
```

See [Judge a soak or a spike](load-testing-guide.md#judge-a-soak-or-a-spike).

## Reports for an auditor

Make them on the Reports page or with `POST /api/reports/v2/generate`.
`tumultd report` makes R4 and R5 too. It only reads the lake, so it works
while the daemon runs. Each report states the SHA-256 of its PDF.

![A DR test report: the due state of a target and its DR tests against their RTO and RPO](../images/3.0/screenshots/report-dr-test.png)

| Report | What it holds | Request |
|---|---|---|
| R4, DR test report | The DR tests of one target over a period, each against its RTO and RPO, with its evidence | `{"type": "dr-test", "target": "config-service"}` |
| R5, DR exercise report | One manual DR exercise: plan, people, steps, RTO and RPO, actions, files, sign-offs and the audit verify | `{"type": "dr-exercise", "record_id": "<id>"}` |
| R2, evidence pack | The DORA matrix from the requirement registry, the tests with their RTO and RPO, and how many name an external tester | `{"type": "evidence-pack", "framework": "dora"}` |

```bash
tumultd report --template dr-test --target config-service --out config-service.pdf
```

More in [Reports](../reference/kronika-pages.md#reports).

## Plan scenarios of RTS 2024/1774

The DORA ICT risk RTS (Delegated Regulation (EU) 2024/1774) names the
scenarios that continuity plans must be tested against, such as a cyber
attack or a power outage. A run names them in `regulatory.scenarios`, a
record in `scenarios`. The lake keeps those of a run in
`experiments.dora_scenarios`, such as `["backup_restore"]`.

![Plan scenarios per function: which scenarios passed, failed, are overdue or were never tested](../images/3.0/screenshots/scores-dora-scenarios.png)

The DORA view shows, for each critical or important function, which
scenarios passed, failed, are overdue or were never tested. A run counts
for `backup_restore` only when it ran a backup or restore step. The view
shows what was tested. It does not say that a plan complies. The ids are
in [Plan scenarios](dora-score.md#plan-scenarios).

## Next

- [Write a DR test](dr-write-a-test.md): the file, the RTO clock and the RPO markers.
- [Record a DR exercise by hand](dr-exercise-by-hand.md): plans, records and sign-off.
- [Objectives](objectives.md): every metric and verdict of a run.
- [tumult-db](../plugins/tumult-db.md#postgresql-disaster-recovery): the
  PostgreSQL steps for backup, restore and failover.
- [DORA score](dora-score.md): how DR tests count for DORA.
