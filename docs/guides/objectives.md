---
title: Objectives
parent: Run experiments
grand_parent: Guides
nav_order: 3
summary: "Say which numbers a run must meet"
---

# Objectives

An objective is a number a run must meet, such as a p95 latency under
250 ms. Each run checks its objectives and gives each one a verdict: met,
breached or inconclusive. The verdicts are the evidence a report, a gate
and the DORA score read.

## The data of an objective

![The data of an objective: the nfr list of the experiment names a metric, the run measures it, the verdict goes to the journal and to the lake table nfr_verdicts, and the run page and the JUnit report show it](../images/3.0/diagrams/model-objectives.svg)

## Write an objective

Objectives go in the `nfr` list of the [experiment file](experiment-format.md).
The SLO lesson of the performance lab has three:

```toon
nfr[3]:
  - id: checkouts-work
    kind: error_rate
    metric: probe.checkout.error_rate
    operator: lte
    threshold: 0.005
    criticality: blocking
    slo: lab-checkout-availability
  - id: no-errors
    kind: error_rate
    metric: load.error_rate
    operator: lte
    threshold: 0.01
    criticality: major
  - id: at-least-300-rps
    kind: throughput
    metric: load.throughput_rps
    operator: gte
    threshold: 300
    criticality: major
```

| Field | Type | What it means | Example |
|---|---|---|---|
| `id` | text | A name, unique in the file | `checkouts-work` |
| `kind` | text | `latency`, `availability`, `throughput`, `error_rate`, `rto`, `rpo`, `capacity`, `recovery` or `data_integrity` | `error_rate` |
| `metric` | text | What the run measured: see [Metrics](#metrics) | `probe.checkout.error_rate` |
| `operator` | text | `lte`, `gte` or `eq`, against `threshold` | `lte` |
| `threshold` | number | The limit | `0.005` |
| `criticality` | text | `blocking`, `major` (default) or `minor` | `blocking` |
| `slo` | text, optional | The id of an SLO. The journal then says what the run cost it: see [Use an SLO in a run](slo-in-a-run.md) | `lab-checkout-availability` |
| `window_s`, `description` | optional | Notes. The run checks the whole phase that made the metric | |

## Verdicts

| Verdict | When | `blocking` | `major`, `minor` | JUnit case |
|---|---|---|---|---|
| `met` | The measured value meets the threshold | | | passed |
| `breached` | It does not | The run is `deviated` | Recorded, the status stays | failed for `blocking`, a note for the others |
| `inconclusive` | The run did not measure the metric. Never counted as met | | | skipped |

The run of the SLO lesson above, at 48 users on build 1.0.0, kept these
verdicts in its journal (`objectives.verdicts`):

| `nfr_id` | `observed` | `state` | `margin` | `criticality` |
|---|---|---|---|---|
| `checkouts-work` | 0.8214 | `breached` | -0.8164 | `blocking` |
| `no-errors` | 0.9617 | `breached` | -0.9517 | `major` |
| `at-least-300-rps` | 9842.4 | `met` | 9542.4 | `major` |

A `blocking` objective is breached, so the run is `deviated`. The margin
is `threshold - observed` for `lte` and `observed - threshold` for `gte`:
0.005 - 0.8214 = -0.8164.

![A run page with one objective: its metric, target, observed value and verdict](../images/3.0/screenshots/experiment-evidence.png)

## The table nfr_verdicts

The lake keeps one row for each objective of each run.

| Column | Type | What it means | Example |
|---|---|---|---|
| `experiment_id` | text | The run | `4841d574-6094-45b8-9068-004c51b6fd32` |
| `nfr_id`, `kind`, `metric`, `operator`, `threshold`, `criticality` | | As in the file | `checkouts-work`, ... |
| `observed` | number | The measured value. NULL when not measured | `0.8214` |
| `state` | text | `met`, `breached` or `inconclusive` | `breached` |
| `margin` | number | Signed headroom. NULL when inconclusive, or not recovered | `-0.8164` |
| `recovered` | yes or no | For a recovery time: whether the run came back. NULL for other objectives | NULL |
| `reason` | text | Why, when the numbers do not say | `no outage observed` |
| `slo_id` | text | The SLO the objective names | `lab-checkout-availability` |

| `reason` | When |
|---|---|
| `no outage observed` | The recovery time of a run whose probes never failed |
| `no objective measures lost data` | `rpo_target_s` set, and no `rpo` objective |
| `too few load windows to judge` | A drift or spike objective whose load kept too few windows |

## Metrics

| Metric | Comes from | Kinds it measures |
|---|---|---|
| `load.throughput_rps`, `load.total_requests` | The [load](load-testing-guide.md) of the run | `throughput`, `capacity` |
| `load.latency_p50_ms`, `load.latency_p95_ms`, `load.latency_p99_ms` | The load | `latency` |
| `load.error_rate` | The load | `error_rate`, `availability` |
| `load.p95_drift_pct` | The windows of a soak: how much the p95 grew from the first quarter to the last. See [Judge a soak or a spike](load-testing-guide.md#judge-a-soak-or-a-spike) | `latency` |
| `load.error_rate_drift` | The same, for the error rate | `error_rate` |
| `load.spike_recovery_s` | The windows of a spike: seconds until the p95 is back in the band before it | `latency`, `recovery` |
| `recovery.mttr_s` | The probes, from the first failed read after the method started to the read where all were back | `rto`, `recovery` |
| `recovery.time_s` | The recovery check right after the method, from the end of the method | `rto`, `recovery` |
| `during.error_rate`, `during.availability` | The probes, sampled during the method | `error_rate`, `availability` |
| `post.error_rate`, `post.availability` | The probes, sampled after the method | `error_rate`, `availability`, `recovery` |
| `probe.<name>.mean_ms`, `.max_ms`, `.p95_ms` | One probe, sampled during the method | `latency` |
| `probe.<name>.error_rate` | One probe, sampled during the method | `error_rate`, `availability`, `data_integrity` |
| `probe.<name>.lost_s` | The number one probe printed at its last read, when the run recovered. See [Measure the RPO](#measure-the-rpo) | `rpo` |
| `fault.duration_s` | The length of the method | `recovery` |

Validation refuses any other metric, a `probe.<name>` that is not a probe
of the steady-state hypothesis, and a kind its metric does not measure,
such as an `rpo` objective on `fault.duration_s`. It refuses a drift on a
load that is not a soak, and `load.spike_recovery_s` on a load that is
not a spike with `sample_interval_s`.

## Recovery targets

`rto_target_s` adds a blocking objective: `recovery.mttr_s` at most that
many seconds. A run of `kind: dr` must set it. `rpo_target_s` is recorded
with the run, and an `rpo` objective measures it.

| What the probes saw | RTO verdict | `observed` | Journal post phase |
|---|---|---|---|
| A failed read, then all back within the recovery window | `met` or `breached` | First failed read to first read that passed after the last failure | `impact_observed: true`, `outage_started_at_ns`, `recovered_at_ns` |
| A failed read, not back by the end of the window | `breached`, `recovered: false`, no margin | The time watched: a lower bound | `impact_observed: true` |
| Never a failed read | `inconclusive`, reason `no outage observed` | | `impact_observed: false` |
| The method failed, or the run was stopped | `inconclusive` | | |

The clock is as close to the outage as the probes read: once a second by
default. An outage inside the method counts, and so does a wait in it.

A run that did not recover says it the same way in every report, with the
time watched as a lower bound:

| Where | Text |
|---|---|
| HTML report, RTO measured | `at least 29.0 s, not recovered` |
| HTML report, row of the objective | `at least 29.023, not recovered` |
| Summary of `tumult run`, JUnit message | `observed at least 29.023, not recovered` |
| GameDay report (R3), recovery time | `at least 29.0s, not recovered` |

## Set the recovery window

After the method, the run reads the steady-state probes until they pass:

```toon
kind: dr
rto_target_s: 60
recovery:
  window_s: 90
  interval_s: 1
```

| Field | Default | What it does |
|---|---|---|
| `window_s` | `30` | How many seconds the run watches. Above 0, at most `3600` |
| `interval_s` | `1` | Seconds between two reads. Above 0, at most `window_s` |

The run reads at once when the method ends, then every `interval_s`. The
last read starts when the window ends, so a run that is back by then
counts as recovered. `tumult run --recovery-window 90` sets `window_s` for
one run. Make the window at least as long as `rto_target_s`: a run that
comes back after the window breaches its RTO. `tumult validate` warns when
the RTO is longer than the window.

## Measure the RPO

The RPO of a run is the seconds of committed writes from before the outage
that the run lost. The experiment writes markers before the fault and
reads them back after the recovery.

```mermaid
flowchart LR
    accTitle: How a run measures the RPO
    accDescr: Before the fault a writer step writes markers to the store and, when the store has each one, to a ledger. The fault loses the newest markers. After the recovery a probe prints the newest ledger time minus the newest marker in the store.
    writer[Writer step: a marker every interval] -->|write| store[(Store under test)]
    writer -->|when the store has it| ledger[(Ledger)]
    fault[Fault: the newest markers are lost] --> store
    store --> reader[Reader probe, after the recovery]
    ledger --> reader
    reader --> rpo[Newest ledger time minus newest marker]
```

| Part | What it does |
|---|---|
| Marker | A time in epoch seconds in the store under test: a row of a table, or a line of a file |
| Writer step | In the method, before the fault: writes a marker every interval, and the same time to a ledger outside the store when the store confirms it. It stops before the method ends |
| Reader probe | In the steady-state hypothesis, with the tolerance `number`: prints the newest ledger time minus the newest marker. 0 when nothing is lost. When no marker is left, the newest minus the oldest ledger time. It fails when it cannot read the store |
| `probe.<reader>.lost_s` | The number the reader printed at its last read after the method. It counts only when the method ran as written and the run recovered |

The reader here is `markers-lost` of the PostgreSQL plugin:

```toon
kind: dr
rto_target_s: 30
rpo_target_s: 1
steady_state_hypothesis:
  title: The store answers
  probes[1]:
    - name: data-lost
      activity_type: probe
      provider:
        type: script
        plugin: tumult-db-postgres
        function: markers-lost
        arguments:
          pg_host: db.internal
          pg_database: orders
          ledger_path: orders.ledger
      tolerance:
        type: number
nfr[1]:
  - id: rpo
    kind: rpo
    metric: probe.data-lost.lost_s
    operator: lte
    threshold: 1
    criticality: blocking
```

The demo measures one for real: `examples/postgres-restore-rpo.toon`
restores a backup that misses the last 4 seconds of writes, and the time
the backup took. Its `rpo_target_s` is 10, so its RPO objective
(`probe.orders-lost.lost_s`, `lte`, `10`) allows 10 s lost. See
[tumult-db](../plugins/tumult-db.md#the-rpo-example-of-the-demo).

The writer stamps the store and the ledger with one clock reading, so the
RPO never compares two clocks. It is as fine as the writer interval.
Validation refuses an `rpo` objective that is not `lte`, a threshold that
is not `rpo_target_s`, and a reader without the tolerance `number`. The
number is in the journal (`probe_samples` `reading`) and in the lake
(`probe_samples.reading`, `experiments.rpo_measured_s`).

## Recovery over many runs

`tumult compliance` and the GameDay score both give a recovery share: of
the runs that measured a recovery, the share that came back in time. Each
run is judged against its own `rto_target_s`. A run with none is judged
against 30 seconds for `tumult compliance`, and `scoring.mttr_target_s`
(default 30) for a GameDay.

```mermaid
flowchart TD
  accTitle: How one run counts in the recovery share
  accDescr: A run without a steady state is left out. A run that watched and measured no recovery is left out, or counts as late when the GameDay requires recovery. A run that came back is in time when it came back within its RTO, or within the default target when it has no RTO. A run that did not come back is late.
  run["A run"] --> watched{"Did it watch<br/>for recovery?"}
  watched -->|"no steady state"| out["Left out"]
  watched -->|yes| measured{"Did it measure<br/>a recovery?"}
  measured -->|"no outage seen, method failed,<br/>or watch cut short"| required{"recovery_required?"}
  required -->|no| out
  required -->|yes| late["Late"]
  measured -->|"did not come back"| late
  measured -->|"came back"| target{"Within its RTO,<br/>or the default target?"}
  target -->|yes| time["In time"]
  target -->|no| late
```

| A run | In the recovery share |
|---|---|
| Came back within its `rto_target_s`, or the default target | In time |
| Came back later, or watched to the end and did not come back | Late |
| Saw no outage, its method failed, or a stop cut its watch short | Left out. Late when the GameDay sets `recovery_required: true` |
| Has no steady state | Left out. It counts in the pass rate only |

The share is the runs in time over the runs in time and late. Example: 3
runs in time, 1 late and 2 left out give 3 / 4 = 75 %. When no run is in
time or late, the recovery is `not measured`, never full marks.

## Next

- [SLIs and SLOs](slis-and-slos.md): the numbers users feel, and targets
  for them.
- [Load testing](load-testing-guide.md): the source of the `load.*` metrics.
- [Disaster recovery](disaster-recovery.md): test DR and read the results.
- [Performance verdicts](performance-regression.md): compare runs between
  builds.
