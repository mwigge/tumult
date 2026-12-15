---
title: SQL analytics
parent: Read the evidence
grand_parent: Guides
nav_order: 5
summary: "SQL over your results"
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

`--no-ingest` runs an experiment without adding it to the lake.

## Ask a question

```bash
# A summary of the latest run
tumult analyze

# Any SQL, read-only
tumult analyze --query "SELECT status, count(*) FROM experiments GROUP BY status"

# The same over journal files, without the lake
tumult analyze journals/ --query "SELECT * FROM experiments WHERE status = 'deviated'"
```

Useful queries:

```sql
-- Runs and average time by status
SELECT status, count(*) AS runs, avg(duration_ms) AS avg_ms
FROM experiments GROUP BY status;

-- The slowest steps
SELECT name, phase, avg(duration_ms) AS avg_ms
FROM activity_results GROUP BY name, phase ORDER BY avg_ms DESC LIMIT 10;

-- Pass rate: the runs that passed among the runs that passed or failed.
-- An aborted or interrupted run proves nothing and is left out.
SELECT count(*) FILTER (WHERE status = 'completed')
    / nullif(count(*) FILTER (WHERE status NOT IN ('aborted', 'interrupted')), 0) AS pass_rate
FROM experiments;
```

## The main tables

| Table | One row per |
|---|---|
| `experiments` | run: title, `status`, times, `duration_ms`, hypothesis before and after, `test_kind`, `target_version`, the RTO and RPO targets and measures. What the probes saw: `impact_observed`, `outage_started_at_ns`, `recovered_at_ns`, and `mttr_s`, the time to recovery |
| `nfr_verdicts` | objective of a run: its target, what was observed and `state`. `recovered` says whether the run recovered (the RTO only), `reason` why the verdict is what it is, such as `no outage observed`, and `slo_id` the SLO the objective names |
| `run_slo_impacts` | SLO a run named: `bad_events`, `budget_burned`, `downtime_seen_s`, `projected_downtime_s`, the RTS 2024/1772 reading in `rts_json`, and `band_at_start`, the test advice band of the SLO when the run started. See [SLIs and SLOs](slis-and-slos.md#what-the-run-cost-the-slo) |
| `run_roots` | run: its root span, or the same columns from the journal of a run that sent no trace. Then `recovery_time_s` is the time to recovery of the journal |
| `dr_tests` | DR test: a run of kind `dr`, or a manual DR record. See [DR tests](#dr-tests) |
| `activity_results` | step of a run: `name`, `activity_type`, `status`, `phase`, `duration_ms`, `output`, `error` |
| `load_results` | load test: tool, throughput, p50, p95 and p99 latency, error rate |
| `probe_samples` | sample of a probe or of a load window, with its phase. `value` is the probe duration, `reading` the number a `number` or `range` probe printed |
| `spans`, `logs` | span and log record the daemon received |

A column added in a later version is empty on the runs stored before it.
`status` of a run is `completed`, `deviated`, `failed`, `aborted`,
`interrupted` or `halted`. `phase` of a step is `hypothesis_before`,
`method`, `hypothesis_after` or `rollback`. To see every column of a
table:

```bash
tumult analyze --query "SELECT column_name, data_type FROM information_schema.columns WHERE table_name = 'experiments'"
```

## DR tests

The view `dr_tests` lists every DR test of a target in one place. A test
is a run of kind `dr`, or a manual record of a DR exercise once it is
submitted or verified. By default `failover`, `drill`, `restore` and
`backup` are DR exercises. Drafts and rejected records are left out, and
so are runs that were aborted or interrupted.

| Column | What it holds |
|---|---|
| `test_id` | `automated:` or `manual:` and the `evidence_id` |
| `origin` | `automated` or `manual` |
| `experiment_name`, `exercise_type` | the name of the test, and the exercise type of a manual record |
| `target_system`, `target_environment` | the target the test was on |
| `executed_at_ns` | when the run started or the exercise ran |
| `outcome` | the status of the run, or the outcome of the record |
| `rto_target_s`, `rto_measured_s` | the RTO planned and measured. A run that did not recover has no measured RTO |
| `recovered` | whether the target recovered. Empty when nothing says |
| `no_outage` | a run whose probes saw no outage, so it measured no recovery. Empty for a manual record |
| `rpo_target_s`, `rpo_measured_s` | the RPO planned and measured |
| `data_verified` | a manual record: the data was checked after the recovery |
| `verdict` | `met`, `breached`, `not_recovered` or `not_measured` |
| `evidence_id` | the run id, or the id of the manual record |
| `reviewer`, `plan_id` | a manual record: who verified it, and the plan it fulfils |

The verdict reads the numbers. `not_recovered`: the run did not recover
while it was watched. `breached`: a measured RTO or RPO is over its
target. `met`: every target was measured and met. `not_measured`: there
is no target, or nothing measured one.

```bash
tumult analyze --query "SELECT target_system, executed_at_ns, origin, verdict FROM dr_tests ORDER BY executed_at_ns DESC"
```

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
