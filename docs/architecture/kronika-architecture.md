---
title: Architecture
parent: Concepts
nav_order: 2
summary: "The CLI, the daemon, the lake and the web UI, with the C4 diagrams"
---

# Architecture

Tumult has two programs. The CLI, `tumult`, runs experiments. The daemon,
`tumultd`, takes in evidence, keeps it in one database and serves the web
UI. This page shows the parts and how the data moves between them.

## Who uses Tumult

![C4 level 1: who uses Tumult and what it talks to](../images/3.0/diagrams/c4-1-context.svg)

People use the web UI. A CI pipeline calls the CLI. An AI agent talks to the
MCP server. Your services send telemetry, and Tumult tests them.

## The parts

![C4 level 2: the programs that make up Tumult](../images/3.0/diagrams/c4-2-containers.svg)

| Part | Job |
|---|---|
| `tumult` (CLI) | Runs experiments. Works alone, or sends its results to the daemon. |
| Plugins | The faults, probes and load tools that touch your systems. |
| `tumultd` (daemon) | Takes in evidence, runs approved experiments, scores, and serves the API and the web UI. |
| Krönika (web UI) | Built into the daemon, on the same port as the API. |
| Lake | One DuckDB file. One writer, many readers. |
| MCP server | Gives AI agents the tools of Tumult, with roles. |
| Forecast sidecar | Optional. The daemon has a forecaster of its own. |

## Evidence in

![C4 level 3: the parts of tumultd that receive telemetry and write the lake](../images/3.0/diagrams/c4-3a-ingest-and-store.svg)

| What comes in | How | Becomes |
|---|---|---|
| Telemetry | OTLP over gRPC on port 4317, which also takes OTel-Arrow streams | `spans`, `logs` and `metric_*` rows |
| Telemetry | OTLP over HTTP on port 4318 | The same rows |
| Journals from the CLI | `POST /api/import/journal`, with `TUMULT_DAEMON_URL` set | `experiments` and its steps, samples and verdicts |
| Manual records | The web UI or the API | `manual_*` rows |
| Runs of the daemon | Its own worker | `runs`, and the same rows as a journal |

With `KRONIKA_INGEST_TOKEN` set, every sender of telemetry needs that token.

Everything goes through one queue to one writer. When a write fails, the
sender gets an answer that tells it to send again: gRPC `UNAVAILABLE`, or
HTTP 503.

The size limits of the gRPC port are in
[observability setup](../guides/observability-setup.md).

## Answers out

![C4 level 3: the parts of tumultd that answer the API and build the evidence](../images/3.0/diagrams/c4-3b-intelligence-and-api.svg)

| Answer | Made from | Stored in the lake? |
|---|---|---|
| Scores and maturity | The stored rows and `org.yaml` | A snapshot each day: `requirement_status_daily`, `maturity_daily` |
| Risks | The stored rows | No: worked out when you ask |
| Star Map | Spans, runs, `org.yaml` and the Kubernetes manifests | No: worked out when you ask |
| Performance verdict | The windows of two builds | When you save it: `perf_verdicts` |
| Forecast | The built-in Holt-Winters model, or the `tumult-forecastd` sidecar when `TUMULTD_FORECAST_URL` is set | As a cache: `forecasts` |
| State of an SLO | The good and valid events of each day | One row a day: `slo_daily` |

- The API opens a reader for each request. It sees each write once it is
  committed, and never waits for the writer.
- When the sidecar fails, the daemon uses Holt-Winters and says so.
- Each page of the web UI calls this API with your session. The
  [page reference](../reference/kronika-pages.md) lists the API of each page.

## The lake

| Question | Answer |
|---|---|
| Where is it? | `TUMULT_LAKE_PATH`, for the CLI and the daemon. The default is `~/.tumult/lake.duckdb` |
| Who may write? | One process at a time. It holds the lock `lake.duckdb.lock`, and a running daemon holds it all the time |
| What if the daemon runs? | A CLI command that writes stops with an error. One that only reads works. Import through `TUMULT_DAEMON_URL`, and get a report from `GET /report` |
| Who can read the file? | Its owner only. DuckDB does not encrypt it, so keep it on an encrypted disk |
| Which schema? | v44 since 3.2.0. `GET /readyz` shows it |
| What does an upgrade do? | It copies the lake file first, such as `lake.duckdb.v43-to-v44.bak`, then runs each missing step in one transaction. A build does not write a lake that a newer build made |
| Is there an export? | Every 24 hours (`KRONIKA_LAKE_INTERVAL`), to Parquet files without users, sessions and tokens. Nothing is deleted by itself |

Take `tumult store backup` before an upgrade too: the copy is on the same
disk. More: [the lake and its upgrades](../operate/lake.md) and
[data portability](../guides/data-portability.md).

### The tables

![The tables of a run and how they link by experiment_id](../images/3.0/diagrams/erd-lake-runs.svg)

| What | Tables |
|---|---|
| Telemetry | `spans`, `logs`, `metric_sums`, `metric_gauges`, `metric_histograms` |
| Journals | `experiments`, `activity_results`, `load_results`, `probe_samples`, `nfr_verdicts` |
| Daemon runs | `run_registry`, `runs`, `run_audit`, `approval_requests`, `approval_decisions`, `run_schedules`, `run_recovery_plans`, `run_execution_pins` |
| Manual evidence | `manual_experiments`, `manual_experiment_audit`, `evidence_attachments`, `manual_exercise_steps`, `manual_action_items`, `manual_experiment_links`, `manual_exercise_plans`, `manual_plan_audit`, `manual_signoffs`, `import_batches` |
| Function register | `ict_legal_entities`, `ict_functions`, `ict_function_services`, `ict_register_history` |
| Scores and findings | `requirement_status_daily`, `maturity_daily`, `house_params_history`, `risk_suppressions`, `perf_verdicts`, `forecasts` |
| Service level objectives | `slo_definitions`, `slo_daily`, `run_slo_impacts` |
| Incidents | `incident_imports`, `incident_versions`, `incident_links`, `incident_texts` |
| Service changes | `service_changes`, recorded by a person or a CI job through `POST /api/changes` |
| Register of information | `roi_imports`, `roi_functions`, `roi_providers`, `roi_service_links`, `roi_assessments` |
| Entities and versions | `entity_versions`, written only with `KRONIKA_ENTITY_EVENTS` set; `service_version_sightings`, `sightings_backfill` |
| Graph | `graph_nodes`, `graph_edges`, `topology_services`, `topology_dependencies` |
| Autopilot | `autopilot_decisions`, `autopilot_events`, `autopilot_change_events` |
| Agentic runs | `agentic_runs`, `agentic_contract_outcomes`, `agentic_fault_applications`, `agentic_replay_outcomes` |
| Webhooks | `webhooks`, `webhook_cursors`, `webhook_dead_letters` |
| Access | `users`, `sessions`, `tokens`, `user_env_scopes` |
| Schema | `schema_meta`, `schema_ledger` |

What one row of each table is: [What the lake holds](../operate/lake-tables.md).

## Settings

The daemon reads environment variables with three prefixes.

| Prefix | For |
|---|---|
| `KRONIKA_*` | The daemon: ingest, tokens, lake export, scores. The names stay as they are. |
| `TUMULTD_*` | Newer daemon settings: the run queue, approvals, forecasts. |
| `TUMULT_*` | The CLI, and the path of the lake. |

[Production deployment](../guides/production-deployment.md) lists them.

## Next

- [Runs, approvals and roles](runs-and-approvals.md): how the daemon decides
  who may run what.
- [How a run works](../guides/execution-flow.md): the steps of one run.
