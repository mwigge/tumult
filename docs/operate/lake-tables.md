---
title: What the lake holds
parent: Operate
nav_order: 2.6
summary: "The tables of the lake, what one row is, and how the tables link, with a run traced through them"
---

# What the lake holds

The lake is one DuckDB file with 81 tables and 6 views. Read this before
you write a query, an export job or a report.

## How the tables link

A run's `experiment_id` ties its evidence together.

![The tables of a run: runs and run_registry of the daemon, experiments with its steps, probe samples, verdicts and load results, the spans of its trace and its node in the graph](../images/3.0/diagrams/erd-lake-runs.svg)

The register, SLOs, incidents and manual records hang off the LEI.

![The tables of the register and the score, the incidents, the manual exercise plans and records, and the SLOs with the cost of each run to an SLO](../images/3.0/diagrams/erd-lake-dora.svg)


| Rule | What it means for a query |
|---|---|
| No foreign keys | A link is a column with the same value, such as `experiment_id`. The code keeps it right, not the database. Join on it yourself |
| Few unique keys | Only `agentic_runs`, `autopilot_decisions`, `evidence_attachments`, `graph_nodes`, `manual_experiment_audit` and `schema_meta` have a primary key. A table that keeps history, such as `slo_definitions`, has one row for each version |
| Times are nanoseconds | A column that ends in `_ns` is nanoseconds since 1970 in UTC. A column that ends in `_s` or `_ms` is a length of time. `as_of` is a `DATE` |

Why so few keys and indexes: a daemon killed mid-write could come back with a broken DuckDB index
that fails every later write.

## Follow one run

One run of a small DR test, stored in an empty lake with `tumult run`:

```toon
title: Lake tour
kind: dr
target:
  system: lake-tour
  environment: lab
rto_target_s: 5

steady_state_hypothesis:
  title: The service answers
  probes[1]:
    - name: answers
      activity_type: probe
      provider:
        type: native
        plugin: tumult-hold
        function: noop
        arguments:
          text: ok
      tolerance:
        type: regex
        pattern: "ok"

method[1]:
  - name: restart
    activity_type: action
    provider:
      type: native
      plugin: tumult-hold
      function: hold
      arguments:
        seconds: 1
```

The run prints:

```text
Status: Completed
Hypothesis: met before, met after
Objectives: 0 met, 0 breached, 1 inconclusive
  inconclusive: rto: recovery.mttr_s must be at most 5, no outage observed
```

Read it back with `tumult analyze --query` (run id
`b09beb93-c844-4d46-a631-64bdc94d9c75`; yours differs):

| Step | Query | What comes back |
|---|---|---|
| 1. The run | `SELECT title, status, test_kind, duration_ms, rto_target_s, rto_measured_s, impact_observed FROM experiments` | `Lake tour`, `completed`, `dr`, `1006`, `5.0`, `NULL`, `false` |
| 2. Its steps | `SELECT name, phase, status, duration_ms FROM activity_results ORDER BY started_at_ns` | 3 rows, see below |
| 3. Its samples | `SELECT probe_name, phase, ok FROM probe_samples ORDER BY ts_ns` | 3 rows: `answers` `during` `true` twice, then `answers` `post` `true` |
| 4. Its objective | `SELECT nfr_id, metric, threshold, observed, state, reason FROM nfr_verdicts` | `rto`, `recovery.mttr_s`, `5.0`, `NULL`, `inconclusive`, `no outage observed` |
| 5. Its DR verdict | `SELECT test_id, verdict, no_outage FROM dr_tests` | `automated:b09beb93-...`, `not_measured`, `true` |
| 6. Its graph | `SELECT src, rel, dst FROM graph_edges` | `exp:Lake tour` `yielded` `run:b09beb93-...`, and `exp:Lake tour` `injects` `fault:tumult-hold::hold` |

The steps of step 2. The command prints tabs between the columns, and
`column -t -s $'\t'` lines them up. A step of less than 1 ms shows `0`:

```text
name     phase              status     duration_ms
answers  hypothesis_before  succeeded  1
restart  method             succeeded  1001
answers  hypothesis_after   succeeded  1
```

The probe never failed, so there was no recovery to time: `NULL`,
`inconclusive`, `not_measured`. See
[Disaster recovery](../guides/disaster-recovery.md).

A join, with a time in nanoseconds made readable:

```sql
SELECT e.title, e.status, count(a.name) AS steps,
       make_timestamp(e.started_at_ns // 1000) AS started
FROM experiments e
JOIN activity_results a ON a.experiment_id = e.experiment_id
GROUP BY ALL
```

```text
title      status     steps  started
Lake tour  completed  3      2026-12-18 16:26:57.688391
```

The run sent no trace, so `run_roots` lists it with `journal_only` `true`.
Each open also writes 35 `compliance_article` nodes, such as
`compliance:DORA/Art.24`.

![tumult analyze --query on the table experiments, then on activity_results, of the run Lake tour](../images/3.1.2/screenshots/terminal-lake-tour.png)

## The tables, by area

**Export**: whether the portable archive (`POST /api/lake/export`) holds
the table. A backup holds every table. `tumult store export` writes runs
only. See [Data portability](../guides/data-portability.md).

### A run and its evidence

| Table | One row per | Links by | Export |
|---|---|---|---|
| `experiments` | Run: title, `status`, times, `test_kind`, the hypothesis before and after, RTO and RPO targets and measures, `resilience_score` | `experiment_id` | yes |
| `activity_results` | Step of a run, with its `phase` | `experiment_id` | yes |
| `probe_samples` | Reading of a probe, or of a load window | `experiment_id` | yes |
| `nfr_verdicts` | Objective of a run: target, observed value, `state` | `experiment_id`, `slo_id` | yes |
| `load_results` | Load test of a run: tool, throughput, p50, p95, p99, errors | `experiment_id` | yes |
| `run_slo_impacts` | SLO a run named: bad events, budget burned, band at start | `experiment_id`, `slo_id` | yes |
| `evidence_attachments` | File or link added to a run or a manual record | `experiment_id` | yes |
| `graph_nodes`, `graph_edges` | Node and edge of the ChaosGraph. A run is the node `run:<experiment_id>` | `id`, `src`, `dst`, `run_id` | yes |
| `topology_services`, `topology_dependencies` | Service, or dependency, that one source declares. The declared nodes and edges of the graph are made from them | `source`, `service` | yes |
| `agentic_runs` and three `agentic_*` tables | Run of an AI agent test, its contracts, faults and replays | `run_id`, `experiment_id` | yes |

Every column, its type and an example: [Lake column reference](../reference/lake/index.md).

### Runs the daemon starts

| Table | One row per | Links by | Export |
|---|---|---|---|
| `run_registry` | Experiment file the daemon may run, with its hash | `id` | yes |
| `experiment_drafts` | Version of a draft of an experiment that a person or an agent asked for | `id`, `registry_id` | yes |
| `runs` | Run the daemon queued, and its `state` | `registry_id`, `experiment_id` once it ran | yes |
| `run_audit` | Event of a run, hash-chained, with the `actor` | `run_id` = `runs.id` | yes |
| `approval_requests`, `approval_decisions` | Request for approval, and each decision on it | `run_id` | yes |
| `run_schedules` | Schedule that starts a run every `interval_s` | `registry_id`, `last_run_id` | yes |
| `run_recovery_plans`, `run_execution_pins` | What a cleanup may touch, and the hash of what ran | `run_id` | no |
| `webhooks`, `webhook_cursors`, `webhook_dead_letters` | Webhook, how far it read, and each event it gave up on | `webhook_id` | cursors and dead letters only |

How a draft, an approval and a token link to a run:
[From a draft to a run](../reference/lake/daemon.md#from-a-draft-to-a-run).

### Telemetry

| Table | One row per | Links by | Export |
|---|---|---|---|
| `spans` | Span the ingest received | `trace_id`, `span_id`, `experiment_id` on a span of a run | yes |
| `logs` | Log record | `trace_id`, `span_id` | yes |
| `metric_sums`, `metric_gauges`, `metric_histograms` | Point of a metric | `metric_name`, `experiment_name` | yes |
| `service_version_sightings` | Version of a service seen in an environment | `service_name`, `environment` | yes |
| `service_changes` | Change of a service that a person or a CI job recorded | `service_name` | yes |
| `alert_events` | Alert that Alertmanager or Grafana sent, or that a connector found, from its start to its end. See [Receive alerts](../guides/receive-alerts.md) | `service`, `environment` | yes |
| `outside_services`, `outside_calls` | Service, or pair of services, that a [connector](connect-your-tools.md) saw in its tool | `service`; `client`, `server` | yes |
| `outside_series_hourly` | Hour of a series of a service, from a connector | `service` | yes |
| `connector_feeds`, `connector_runs` | Thing a connector does, with how far it is; run it sent back | `connector`, `run_id` | yes |
| `entity_versions` | Version of an entity the OTel Collector reported. See [Entity events](../guides/entity-events.md) | `entity_key`, `environment` | yes |

### The register, the score and DORA

| Table | One row per | Links by | Export |
|---|---|---|---|
| `ict_legal_entities` | Legal entity of the org file | `lei` | yes |
| `ict_functions` | Function a legal entity registers, with its `register_code` (`F1`, `F2`) | `function_id`, `lei` | yes |
| `ict_function_services` | Service name or entity id that maps telemetry to a function | `function_id` | yes |
| `ict_register_history`, `house_params_history` | Version of the register and of the house parameters a score used | `version`, `params_hash` | yes |
| `requirement_status_daily` | Status of one requirement of one function on one day | `function_id`, `requirement_id` | yes |
| `maturity_daily` | Level and index of one legal entity on one day | `lei` | yes |
| `incident_imports`, `incident_versions`, `incident_links` | Import of an incident file or read of an incident tool, each report of an incident or each incident of a tool, each link to a function, service, workload or test | `lei`, `incident_ref`, `import_id` | yes |
| `incident_causes` | Cause of an incident that a person confirmed from a [post-mortem](../guides/odd-behaviour.md#read-the-cause-from-a-post-mortem), without the text | `lei`, `incident_ref` | yes |
| `incident_texts` | Title and post-mortem of an incident of a tool. No SQL of a caller reads it, and no snapshot has it | `lei`, `incident_ref` | no |
| `roi_imports` and four `roi_*` tables | Import of a register of information, with the rows of B_06.01, B_05.01, B_02.02 and B_07.01 | `import_id` | yes |

### SLOs

| Table | One row per | Links by | Export |
|---|---|---|---|
| `slo_definitions` | Version of an SLO. A save that changes it adds a version | `slo_id`, `version` | yes |
| `slo_daily` | Good and valid events of an SLO version on a day | `slo_id`, `slo_version` | yes |
| `run_slo_impacts` | What a run cost an SLO (see above) | `experiment_id`, `slo_id` | yes |

See [SLIs and SLOs](../guides/slis-and-slos.md) and
[From SLI to DORA](../sli-to-dora/index.md).

### Manual records

| Table | One row per | Links by | Export |
|---|---|---|---|
| `manual_experiments` | Manual test: a DR exercise, a drill, a tabletop | `id`, `plan_id` | yes |
| `manual_exercise_steps`, `manual_experiment_links`, `manual_action_items` | Step, link and action item of a record | `experiment_id` = `manual_experiments.id` | yes |
| `manual_exercise_plans` | Plan for an exercise, with its due date | `id`, `function_id` | yes |
| `manual_signoffs` | Sign-off of a record or a plan, hash-chained | `subject_id` | yes |
| `manual_experiment_audit`, `manual_plan_audit` | Change of a record or a plan, hash-chained | `experiment_id`, `plan_id` | yes |
| `import_batches` | Batch of records imported at once | `id` | yes |

### Analysis

| Table | One row per | Links by | Export |
|---|---|---|---|
| `perf_verdicts` | Regression verdict between two versions of a target | `target`, `probe` | yes |
| `forecasts` | Forecast of a series, with its model and quantiles | `series_key` | yes |
| `autopilot_decisions`, `autopilot_events`, `autopilot_change_events` | Decision of the autopilot, each event of it, each change it saw | `id`, `decision_id`, `service_id` | yes |
| `risk_suppressions` | Finding an operator accepted for a while, hash-chained | `risk_id` | yes |

### Access and the schema

| Table | One row per | Export |
|---|---|---|
| `users`, `user_env_scopes` | User of Krönika, and each environment a user may see | no |
| `tokens`, `sessions` | API token and browser session, stored as hashes | no |
| `schema_meta`, `schema_ledger` | The schema version, and each schema step that ran. See [The lake and its upgrades](lake.md#the-schema-version) | no |
| `sightings_backfill` | How far the read of old spans into the sightings has come | no |

## The views

A view is a query the lake keeps. Read it as a table.

| View | One row per | Built from |
|---|---|---|
| `run_roots` | Run: its root span, or the same columns from the journal of a run that sent no trace | `spans`, `experiments`, `graph_nodes` |
| `run_completions` | Run: its newest `experiment.completed` log | `logs` |
| `experiment_runs` | Run: start, end, outcome and hypothesis, rolled up from its spans | `run_roots`, `run_completions` |
| `dr_tests` | DR test: a run of kind `dr`, or a manual DR record, with a `verdict`. See [DR tests](../guides/analytics-guide.md#dr-tests) | `experiments`, `nfr_verdicts`, `manual_experiments` |
| `entities_current` | Entity: its newest version, with `liveness` | `entity_versions` |
| `incident_latest` | Incident that a legal entity reported: its newest stage and merged fields | `incident_versions` |

## Ask the lake yourself

List every column of a table:

```bash
tumult analyze --query "SELECT column_name, data_type FROM information_schema.columns WHERE table_name = 'run_slo_impacts'"
```

More: [Lake column reference](../reference/lake/index.md),
[Analytics guide](../guides/analytics-guide.md) and
[SQL guide](../reference/sql-guide.md).
