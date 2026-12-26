---
title: SQL analytics
parent: Read the evidence
grand_parent: Guides
nav_order: 5
summary: "SQL over your results, with worked queries and the rows they return"
---

# SQL analytics

Every run lands in one DuckDB store, the lake. You can ask it anything
in SQL, from the command line, without a server.

```mermaid
flowchart LR
    accTitle: From a run to SQL
    accDescr: Each run writes a journal. The journal goes into the DuckDB lake. You query the lake with tumult analyze, or export a journal to Parquet, CSV, JSON or Arrow.
    A["tumult run"] --> B["Journal .toon"]
    B --> C[(DuckDB lake)]
    C --> D["tumult analyze --query"]
    B --> E["tumult export"]
```

## Where the lake is

`tumult run` adds each journal to `~/.tumult/lake.duckdb`. Set
`TUMULT_LAKE_PATH` to put it somewhere else.

```bash
tumult store path     # where the lake is
tumult store stats    # how much it holds
```

`--no-ingest` runs an experiment without adding it to the lake. How data
gets in and out of the lake:
[The lake and its upgrades](../operate/lake.md#how-data-gets-in-and-out).

## Ask a question

```bash
# A summary of the latest run
tumult analyze

# Any SQL, read-only
tumult analyze --query "SELECT status, count(*) FROM experiments GROUP BY status"

# The same over journal files, without the lake
tumult analyze journals/ --query "SELECT * FROM experiments WHERE status = 'deviated'"
```

`--query` takes one `SELECT` or `WITH`. It prints the column names, the
rows split by tabs and the number of rows. The results below are aligned
for reading.

## Worked queries

The results come from a new lake that holds seven runs of four small
experiments, all with the `process` provider:

| Experiment | Kind | What it does | Runs |
|---|---|---|---|
| Lake tour | `dr`, RTO 5 s | Sleeps 1 s. The probe never fails | 2 |
| Restore drill | `dr`, RTO 5 s | Removes a data file and puts it back 2 s later. The probe checks the file | 2 |
| Checkout answers | chaos | Sleeps 0.5 s | 2 |
| Checkout goes down | chaos | Removes the file the health probe checks | 1 |

Lake tour is the experiment of
[What the lake holds](../operate/lake-tables.md#follow-one-run). Restore
drill is the same with an outage. Your times and ids differ.

### Runs by status

```sql
SELECT status, count(*) AS runs, avg(duration_ms)::BIGINT AS avg_ms
FROM experiments GROUP BY status ORDER BY status
```

```text
Reading the store: 7 run(s)

status     runs      avg_ms
--------   --------  --------
completed  6         1185
deviated   1         30021

2 row(s)
```

The deviated run took 30 s. After the method its probe kept failing,
and the run sampled it 31 times before it stopped.

### Pass rate

The runs that passed among the runs that passed or failed. An aborted or
interrupted run proves nothing and is left out.

```sql
SELECT count(*) FILTER (WHERE status = 'completed')
    / nullif(count(*) FILTER (WHERE status NOT IN ('aborted', 'interrupted')), 0) AS pass_rate
FROM experiments
```

```text
Reading the store: 7 run(s)

pass_rate
---------
0.8571

1 row(s)
```

6 of 7 runs completed: 6 / 7 = 0.8571.

### The slowest steps

```sql
SELECT name, phase, count(*) AS runs, avg(duration_ms)::BIGINT AS avg_ms
FROM activity_results GROUP BY name, phase ORDER BY avg_ms DESC LIMIT 5
```

```text
Reading the store: 7 run(s)

name              phase              runs      avg_ms
--------          --------           --------  --------
lose-and-restore  method             2         2014
restart           method             2         1004
slow-network      method             2         506
stop-checkout     method             1         9
data-present      hypothesis_before  2         4

5 row(s)
```

`phase` is `hypothesis_before`, `method`, `hypothesis_after` or
`rollback`.

### What the probes saw during a run

A run samples its probes while the method runs (`during`) and after it
(`post`). The newest Restore drill:

```sql
SELECT p.probe_name, p.phase, p.ok, (p.ts_ns - e.started_at_ns) // 1000000 AS at_ms
FROM probe_samples AS p
JOIN experiments AS e ON p.experiment_id = e.experiment_id
WHERE e.title = 'Restore drill'
    AND e.started_at_ns = (SELECT max(started_at_ns) FROM experiments WHERE title = 'Restore drill')
ORDER BY p.ts_ns
```

```text
Reading the store: 7 run(s)

probe_name    phase     ok        at_ms
----------    --------  --------  --------
data-present  during    true      5
data-present  during    false     1008
data-present  during    false     2012
data-present  post      true      2020

4 row(s)
```

The file was gone from about 1 s to 2 s. The run stores what it made of
the samples:

```sql
SELECT title, impact_observed, mttr_s, rto_measured_s
FROM experiments WHERE test_kind = 'dr' ORDER BY started_at_ns
```

```text
Reading the store: 7 run(s)

title          impact_observed  mttr_s    rto_measured_s
--------       ---------------  --------  --------------
Lake tour      false            NULL      NULL
Restore drill  true             1.0091    1.0091
Lake tour      false            NULL      NULL
Restore drill  true             1.0117    1.0117

4 row(s)
```

`mttr_s` is `recovered_at_ns` less `outage_started_at_ns`: from the
failed sample at about 1008 ms to the good one at about 2020 ms. Lake
tour saw no outage, so it measured no recovery.

### The objectives of each run

```sql
SELECT e.title, v.nfr_id, v.threshold, v.observed, v.state, v.reason
FROM nfr_verdicts AS v
JOIN experiments AS e ON v.experiment_id = e.experiment_id
ORDER BY e.started_at_ns
```

```text
Reading the store: 7 run(s)

title          nfr_id    threshold  observed  state         reason
--------       --------  ---------  --------  --------      --------
Lake tour      rto       5.0000     NULL      inconclusive  no outage observed
Restore drill  rto       5.0000     1.0091    met           NULL
Lake tour      rto       5.0000     NULL      inconclusive  no outage observed
Restore drill  rto       5.0000     1.0117    met           NULL

4 row(s)
```

`state` is `met`, `breached` or `inconclusive`. A run with no outage has
nothing to time, so its RTO is `inconclusive`. See
[Objectives](objectives.md).

### Times you can read

A column that ends in `_ns` is nanoseconds since 1970 in UTC.
`make_timestamp` takes microseconds:

```sql
SELECT title, status, make_timestamp(started_at_ns // 1000) AS started
FROM experiments ORDER BY started_at_ns
```

```text
Reading the store: 7 run(s)

title               status     started
--------            --------   --------
Lake tour           completed  2026-12-18 22:55:29.842034
Checkout answers    completed  2026-12-18 22:55:36.204518
Restore drill       completed  2026-12-18 22:55:40.578486
Checkout answers    completed  2026-12-18 22:55:46.46157
Lake tour           completed  2026-12-18 22:55:50.822596
Checkout goes down  deviated   2026-12-18 22:55:55.732667
Restore drill       completed  2026-12-18 22:56:29.574938

7 row(s)
```

### Runs by target

`run_roots` has one row a run: its root span, or the same columns from
the journal of a run that sent no trace.

```sql
SELECT target_system, outcome_status, count(*) AS runs
FROM run_roots GROUP BY ALL ORDER BY ALL
```

```text
Reading the store: 7 run(s)

target_system  outcome_status  runs
-------------  --------------  --------
checkout       completed       2
checkout       deviated        1
lake-tour      completed       2
orders-db      completed       2

4 row(s)
```

## DR tests

The view `dr_tests` lists every DR test of a target in one place. A test
is a run of kind `dr`, or a manual record of a DR exercise once it is
submitted or verified. By default `failover`, `drill`, `restore` and
`backup` are DR exercises. Drafts and rejected records are left out, and
so are runs that were aborted or interrupted.

```sql
SELECT experiment_name, target_system, rto_target_s, rto_measured_s, no_outage, verdict
FROM dr_tests ORDER BY executed_at_ns
```

```text
Reading the store: 7 run(s)

experiment_name  target_system  rto_target_s  rto_measured_s  no_outage  verdict
---------------  -------------  ------------  --------------  ---------  --------
Lake tour        lake-tour      5.0000        NULL            true       not_measured
Restore drill    orders-db      5.0000        1.0091          false      met
Lake tour        lake-tour      5.0000        NULL            true       not_measured
Restore drill    orders-db      5.0000        1.0117          false      met

4 row(s)
```

| Verdict | When |
|---|---|
| `not_recovered` | The run did not recover while it was watched |
| `breached` | A measured RTO or RPO is over its target |
| `met` | Every target was measured and met |
| `not_measured` | There is no target, or nothing measured one |

Every column: [the views](../reference/lake/views.md#dr_tests).

The picture shows the same query on a smaller lake, with three runs:

![tumult analyze --query on dr_tests in a lake of three runs: two restore drills that met their RTO and one run with no outage](../images/3.1.2/screenshots/terminal-analytics-dr-tests.png)

```bash
tumult analyze --query "SELECT target_system, executed_at_ns, origin, verdict FROM dr_tests ORDER BY executed_at_ns DESC"
```

## The main tables

| Table | One row per | Columns |
|---|---|---|
| `experiments` | Run: title, `status`, times, hypothesis, `test_kind`, RTO and RPO, what the probes saw | [A run and its evidence](../reference/lake/runs.md#experiments) |
| `activity_results` | Step of a run, with its `phase` | [A run and its evidence](../reference/lake/runs.md#activity_results) |
| `probe_samples` | Sample of a probe or of a load window | [A run and its evidence](../reference/lake/runs.md#probe_samples) |
| `nfr_verdicts` | Objective of a run: target, observed value, `state` | [A run and its evidence](../reference/lake/runs.md#nfr_verdicts) |
| `load_results` | Load test of a run | [A run and its evidence](../reference/lake/runs.md#load_results) |
| `run_slo_impacts` | SLO a run named: what the run cost it. See [SLIs and SLOs](slo-in-a-run.md#what-the-run-cost-the-slo) | [SLOs](../reference/lake/slos.md#run_slo_impacts) |
| `run_roots` | Run: its root span, or the same columns from its journal | [The views](../reference/lake/views.md#run_roots) |
| `dr_tests` | DR test. See [DR tests](#dr-tests) | [The views](../reference/lake/views.md#dr_tests) |
| `spans`, `logs` | Span and log record the daemon received | [Telemetry](../reference/lake/telemetry.md#spans) |

`status` of a run is `completed`, `deviated`, `failed`, `aborted`,
`interrupted` or `halted`. A column added in a later version is empty on
the runs stored before it. To see every column of a table or view:

```sql
SELECT column_name, data_type, is_nullable
FROM information_schema.columns WHERE table_name = 'dr_tests'
ORDER BY ordinal_position LIMIT 6
```

```text
Reading the store: 7 run(s)

column_name         data_type  is_nullable
-----------         ---------  -----------
test_id             VARCHAR    YES
origin              VARCHAR    YES
experiment_name     VARCHAR    YES
exercise_type       VARCHAR    YES
target_system       VARCHAR    YES
target_environment  VARCHAR    YES

6 row(s)
```

All tables and views: [Lake column reference](../reference/lake/index.md).

## Export and trends

```bash
# The run in journal.parquet, its steps in activities/journal.parquet
tumult export journal.toon --format parquet

# Also csv, json or arrow
tumult export journal.toon --format csv

# How a metric moves across runs
tumult trend journals/ --metric resilience_score --last 30d
```

## Keep the lake safe

DuckDB does not encrypt the file. Tumult creates the lake folder for the
owner only, but put it on an encrypted volume when the data is sensitive
(`TUMULT_LAKE_PATH=/mnt/encrypted/tumult/lake.duckdb`).

To back it up, export it or remove old runs, see
[Data portability](data-portability.md).

## Next

- [ChaosGraph](chaosgraph.md): the same results as a graph.
- [MCP guide](mcp-guide.md): let an agent query the lake.
