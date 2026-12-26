---
title: Write a DR test
parent: Run experiments
grand_parent: Guides
nav_order: 7.1
summary: "A run of kind dr: its targets, how it measures the RTO and the RPO, and what it writes"
---

# Write a DR test

An experiment of `kind: dr`: the method takes the system down and brings it
back, and the probes say when it is back. The verdict is on
[Disaster recovery](disaster-recovery.md).

## Start from a test that runs

```bash
tumult new --from dr-starter
tumult run dr-starter.toon
```

It needs nothing but Tumult: a file stands for the service, is away for 4
seconds and comes back. The run ends with `Objectives: 1 met`. Then try a test
that misses its target of 30 seconds:

```bash
tumult new --from dr-starter --set down_s=40 --out too-slow.toon
tumult run too-slow.toon --journal-path too-slow.journal.toon
```

Now change the steps to your own failover or restore, and the check to your
own service.

## The fields of a DR test

| Field | Type | What it means | Example |
|---|---|---|---|
| `kind` | text | Must be `dr` | `dr` |
| `rto_target_s` | seconds | The longest time the system may be down. Required for `dr` | `30` |
| `rpo_target_s` | seconds | The most seconds of writes it may lose | `10` |
| `recovery.window_s` | seconds | How long the run watches for recovery after the method. Default 30, at most 3600 | `40` |
| `recovery.interval_s` | seconds | How often it reads the probes then. Default 1 | `1` |
| `nfr` | list | An `rpo` objective that reads the RPO probe | see below |
| `regulatory.scenarios` | list | The plan scenarios the test covers | `backup_restore` |

All other fields are in the [experiment format](experiment-format.md#the-sections).

## A small DR test

`dr-lab/drlab/experiments/backup-restore.toon`, lesson 1 of the DR lab:

| # | Step | Type | Provider | What it does |
|---|---|---|---|---|
| 1 | `write-before-the-backup` | action | `tumult-db-postgres` `write-markers` | Writes 3 markers, and notes each in the ledger |
| 2 | `back-up-the-database` | action | `tumult-db-postgres` `backup` | Backs up the database `orders` |
| 3 | `write-after-the-backup` | action | `tumult-db-postgres` `write-markers` | Writes more markers, which the backup misses |
| 4 | `lose-the-database` | action | `tumult-db-postgres` `drop-database` | Drops the database `orders`. On a daemon or MCP server the operator lists this function first, see [tumult tools](cli-reference.md#tumult-tools) |
| 5 | `orders-app-lost-the-database` | probe | `tumult-http` `wait_until` | Waits until the app answers 503, at most 10 s |
| 6 | `restore-the-backup` | action | `tumult-db-postgres` `restore` | Restores the backup |

The head of the file, with the targets and the RPO probe:

```toon
title: lab dr backup-restore of the orders database
kind: dr
target:
  system: dr-orders
  technology: postgresql
  environment: lab
rto_target_s: 30
rpo_target_s: 10
nfr[1]:
  - id: rpo
    kind: rpo
    metric: probe.orders-lost.lost_s
    operator: lte
    threshold: 10
    criticality: blocking
regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: dora.art12.2
      description: Backup and restoration tested with a restore
      evidence: The journal of the run, with the RTO and the RPO it measured
  scenarios[1]: backup_restore

steady_state_hypothesis:
  title: The orders app takes orders and the markers of the orders database can be read
  probes[2]:
    - name: orders-app
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "${orders}/health"
          expect_status: 200
          timeout_s: 3
      tolerance:
        type: regex
        pattern: "\"status\":200\\b"
    - name: orders-lost
      activity_type: probe
      provider:
        type: script
        plugin: tumult-db-postgres
        function: markers-lost
        arguments:
          pg_host: lab-pg-primary
          pg_user: postgres
          pg_database: orders
          ledger_path: ${ledger}
        timeout_s: 30.0
      tolerance:
        type: number
```

The steps: [PostgreSQL steps](../plugins/tumult-db.md#postgresql-disaster-recovery).
`tumult validate` warns when `recovery.window_s` is shorter than
`rto_target_s`.

![The page of a DR run: its RTO and RPO against their targets, and the verdicts of its objectives](../images/3.0/screenshots/run-dr.png)

## The RTO starts at the outage

After the method the run reads the probes every `interval_s` for at most
`window_s`. `tumult run --recovery-window 90` sets the window for one run.

```mermaid
flowchart LR
  accTitle: The RTO clock of a DR run
  accDescr: The method injects the fault. When a probe read fails, the clock starts. The run reads the probes until they pass, and the clock stops. When the window ends first, the run did not recover and breaches its RTO. When no read fails, the run saw no outage and its RTO is inconclusive.
  fault["The method<br/>injects the fault"] --> fail["A read fails:<br/>the clock starts"]
  fail --> back["A read passes:<br/>the clock stops, RTO met or breached"]
  fail --> late["The window ends:<br/>not recovered, RTO breached"]
  fault --> none["No read fails:<br/>no outage observed, inconclusive"]
```

| What the probes saw | RTO | Verdict of the `rto` objective |
|---|---|---|
| A failed read, then a passing read | From the first failure to the first pass after the last failure | `met` or `breached` |
| A failed read, and no pass before the window ended | At least the time it watched | `breached`, with `recovered: false` |
| No failed read | None: the run saw no outage | `inconclusive`. It is no evidence of recovery |

**Inconclusive, with "no outage observed"?** No check of the steady state
failed. The system must stay down for longer than one read, so longer than
`recovery.interval_s` (1 second). A step `tumult-hold` `hold` with its
`seconds` between the fault and the repair does that, as in `dr-starter`. Or
the check does not look at what you broke.

A recorded run of this restore:

| Journal field | Value |
|---|---|
| `post_result.outage_started_at_ns` | `1795557018564833471` |
| `post_result.recovered_at_ns` | `1795557022323310983` |
| The difference | 3 758 477 512 ns = **3.758 s** |
| `post_result.mttr_s` | `3.758477512` |
| Against `rto_target_s: 30` | 3.76 is at most 30: `met`, margin 26.24 s |

## The RPO comes from markers


```mermaid
sequenceDiagram
  accTitle: How a DR run measures the RPO
  accDescr: A writer step writes markers to the store and to a ledger. The store is backed up, and the writer goes on. The store is lost and restored from the backup. The reader probe prints the newest time in the ledger minus the newest marker left in the store. That is the RPO.
  participant writer as Writer step
  participant store as Store under test
  participant ledger as Ledger
  participant reader as Reader probe
  writer->>store: markers
  writer->>ledger: the same times
  Note over store: backup, then more markers
  Note over store: the store is lost and restored
  reader->>store: newest marker left
  reader->>ledger: newest time
  Note over reader: newest time minus newest marker: the RPO
```

The reader has the tolerance `number`; an `rpo` objective reads it as
`probe.<reader>.lost_s`. The recorded run printed `6.427896`: against
`rpo_target_s: 10`, `met` with a margin of 3.57 s. See
[Measure the RPO](objectives.md#measure-the-rpo) and
[the RPO example of the demo](../plugins/tumult-db.md#the-rpo-example-of-the-demo).

## What the run writes

The end of the journal of that recorded run, cut short:

```toon
post_result:
  mttr_s: 3.758477512
  impact_observed: true
  outage_started_at_ns: 1795557018564833471
  recovered_at_ns: 1795557022323310983
kind: dr
objectives:
  rto_target_s: 30
  rpo_target_s: 10
  rto_measured_s: 3.758477512
  rpo_measured_s: 6.427896
  verdicts[2]:
    - nfr_id: rpo
      kind: rpo
      metric: "probe.orders-lost.lost_s"
      operator: lte
      threshold: 10
      observed: 6.427896
      state: met
      margin: 3.5721040000000004
      criticality: blocking
    - nfr_id: rto
      kind: rto
      metric: recovery.mttr_s
      operator: lte
      threshold: 30
      observed: 3.758477512
      state: met
      margin: 26.241522488
      criticality: blocking
      recovered: true
```

In the lake:

| Journal | Lake |
|---|---|
| `kind` | `experiments.test_kind` = `dr` |
| `objectives.rto_target_s`, `rpo_target_s` | `experiments.rto_target_s` = 30, `rpo_target_s` = 10 |
| `objectives.rto_measured_s`, `rpo_measured_s` | `experiments.rto_measured_s` = 3.758, `rpo_measured_s` = 6.428 |
| `post_result.mttr_s` | `experiments.mttr_s` = 3.758 |
| `post_result.impact_observed` | `experiments.impact_observed` = `true` |
| `regulatory.scenarios` | `experiments.dora_scenarios` = `["backup_restore"]` |
| Each entry of `objectives.verdicts` | One row of `nfr_verdicts` |

`dr_tests` gives it `met`: see
[worked example 1](disaster-recovery.md#worked-example-1-a-restore-run-that-met-both-targets).

## Next

- [Disaster recovery](disaster-recovery.md): the verdict, the DR page and the reports.
- [Record a DR exercise by hand](dr-exercise-by-hand.md): for a test people run.
- [Objectives](objectives.md#recovery-targets): every recovery metric.
