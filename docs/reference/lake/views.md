---
title: The views
parent: Lake column reference
grand_parent: Reference
nav_order: 8
summary: "The columns of the six views: run roots, run completions, run rollups, DR tests, current entities and the latest incidents"
---

# The views

A view is a query the lake keeps. Read it as a table. Each open of the lake makes the views again.

![The six views and the tables each one reads](../../images/3.0/diagrams/erd-lake-views.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `run_roots`

A view. One row per run: the root span of a run that sent its trace, or the same columns made from the journal of a run that sent none. Columns as in `spans`, apart from those below.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | yes | When the run started, in ns since 1970 UTC. | `1766074017688391000` |
| `trace_id` | `VARCHAR` | yes | The trace id. NULL for a run with no trace. | `NULL` |
| `span_id` | `VARCHAR` | yes | The span id of the root. NULL for a run with no trace. | `NULL` |
| `parent_span_id` | `VARCHAR` | yes | The span id of the parent. NULL on a root span. | `NULL` |
| `span_name` | `VARCHAR` | yes | Always `resilience.experiment`. | `resilience.experiment` |
| `span_kind` | `VARCHAR` | yes | The OTLP kind: `Unspecified`, `Internal`, `Server`, `Client`, `Producer` or `Consumer`. | `Internal` |
| `duration_ns` | `BIGINT` | yes | End time less start time, in ns. | `1006000000` |
| `status_code` | `VARCHAR` | yes | The OTLP status. From a journal: `Ok` for a completed run, else `Error`. | `Ok` |
| `status_message` | `VARCHAR` | yes | The status message. Empty when the sender gave none. |  |
| `service_name` | `VARCHAR` | yes | The `service.name` of the root. From a journal: `tumult`. | `tumult` |
| `service_version` | `VARCHAR` | yes | The `service.version` of the resource. | `3.1.1` |
| `experiment_id` | `VARCHAR` | yes | `resilience.experiment.id` of the span, else of its resource. Links to `experiments.experiment_id`. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `experiment_name` | `VARCHAR` | yes | The name of the run. From a journal: its title. | `Lake tour` |
| `outcome_status` | `VARCHAR` | yes | The status of the run, in lower case. | `completed` |
| `fault_type` | `VARCHAR` | yes | `resilience.fault.type` of the span. A Tumult run writes `injection` on an action and `observation` on a probe. | `injection` |
| `fault_subtype` | `VARCHAR` | yes | `resilience.fault.subtype` of the span. A Tumult run does not write it. | `NULL` |
| `fault_severity` | `VARCHAR` | yes | `resilience.fault.severity` of the span. A Tumult run does not write it. | `NULL` |
| `blast_radius` | `VARCHAR` | yes | `resilience.fault.blast_radius` of the span. A Tumult run writes the blast radius note of the experiment on the root span. | `NULL` |
| `target_system` | `VARCHAR` | yes | The target system. From a journal: what the definition declared, read from the run node of the graph. | `lake-tour` |
| `target_technology` | `VARCHAR` | yes | The target technology. From a journal: read from the run node of the graph. | `NULL` |
| `target_environment` | `VARCHAR` | yes | The target environment. From a journal: read from the run node of the graph. | `lab` |
| `plugin_name` | `VARCHAR` | yes | `resilience.fault.plugin`, else `resilience.plugin.name`, of the span. | `process` |
| `hypothesis_met` | `BOOLEAN` | yes | Whether the hypothesis held. From a journal: the verdict after the method, false when it failed before the method, NULL when none was judged. | `true` |
| `recovery_time_s` | `DOUBLE` | yes | The time to recovery, in seconds. From a journal: `mttr_s`, else the measured RTO. NULL when it is 0, which measured nothing. | `NULL` |
| `span_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The other attributes of the span, as text. A malformed `ict.entity.id` is flagged here. | `{resilience.fault.name=restart}` |
| `resource_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the resource that have no column, as text. | `{host.name=node-1}` |
| `events` | `JSON` | yes | The events of the span: a JSON array of `time_unix_nano`, `name` and `attributes`. | `[]` |
| `journal_only` | `BOOLEAN` | yes | True for a row made from the journal of a run that sent no trace. | `true` |

## `run_completions`

A view. One row per run: its newest `experiment.completed` log record.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | yes | The time of the record, in ns since 1970 UTC. | `1766074018694000000` |
| `log_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the record, such as `experiment_id` and `status`. | `{experiment_id=b09beb93-c844-4d46-a631-64bdc94d9c75, status=Completed}` |
| `experiment_id` | `VARCHAR` | yes | `log_attrs['experiment_id']`: the run. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |

## `experiment_runs`

A view. One row per run, rolled up from `run_roots` and `run_completions`.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | yes | The id of the run. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `experiment_name` | `VARCHAR` | yes | The name of the run. | `Lake tour` |
| `started_at_ns` | `BIGINT` | yes | When the run started, in ns since 1970 UTC. | `1766074017688391000` |
| `ended_at_ns` | `BIGINT` | yes | When the run ended: start plus duration of its root, in ns since 1970 UTC. | `1766074018694391000` |
| `duration_ns` | `BIGINT` | yes | The duration of its root, in ns. | `1006000000` |
| `outcome_status` | `VARCHAR` | yes | The status of the run, in lower case: from the root span, else from the `status` of its completion log. | `completed` |
| `hypothesis_met` | `BOOLEAN` | yes | Whether the hypothesis held. | `true` |

## `dr_tests`

A view. One row per DR test: a run of kind `dr`, or a submitted or verified manual record of a DR exercise type. An aborted or interrupted run is no row.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `test_id` | `VARCHAR` | yes | `automated:` or `manual:`, then `evidence_id`. | `automated:b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `origin` | `VARCHAR` | yes | `automated` for a run, `manual` for a record. | `automated` |
| `experiment_name` | `VARCHAR` | yes | The name of the test. | `Lake tour` |
| `exercise_type` | `VARCHAR` | yes | The exercise type of a manual record. NULL for a run. | `NULL` |
| `target_system` | `VARCHAR` | yes | The target system of the test. | `lake-tour` |
| `target_environment` | `VARCHAR` | yes | The target environment of the test. | `lab` |
| `executed_at_ns` | `BIGINT` | yes | When the run started or the exercise ran, in ns since 1970 UTC. | `1766074017688391000` |
| `outcome` | `VARCHAR` | yes | The status of the run in lower case, or the outcome of the record. | `completed` |
| `rto_target_s` | `DOUBLE` | yes | The RTO planned, in seconds. | `5.0` |
| `rto_measured_s` | `DOUBLE` | yes | The RTO measured, in seconds. NULL for a run that did not recover or measured nothing. | `NULL` |
| `recovered` | `BOOLEAN` | yes | Whether the target recovered. NULL when nothing says. | `NULL` |
| `no_outage` | `BOOLEAN` | yes | True when the probes of a run saw no outage, so it measured no recovery. NULL for a manual record and a run stored before v24. | `true` |
| `rpo_target_s` | `DOUBLE` | yes | The RPO planned, in seconds. | `NULL` |
| `rpo_measured_s` | `DOUBLE` | yes | The RPO measured, in seconds. | `NULL` |
| `data_verified` | `BOOLEAN` | yes | A manual record: the data was checked after the recovery. NULL for a run. | `NULL` |
| `verdict` | `VARCHAR` | yes | `not_recovered`, `breached` (a measure over its target), `met` (every target measured and met) or `not_measured`. | `not_measured` |
| `evidence_id` | `VARCHAR` | yes | The run id, or the id of the manual record. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `reviewer` | `VARCHAR` | yes | A manual record: who verified it. NULL for a run. | `NULL` |
| `plan_id` | `VARCHAR` | yes | A manual record: the plan it fulfils. NULL for a run. | `NULL` |

## `entities_current`

A view. One row per entity and environment: its newest row of `entity_versions`, with its liveness. Columns as in `entity_versions`, with `liveness` added.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `entity_key` | `VARCHAR` | yes | The type, `\|`, then the identifying attributes as `name=value` sorted by name and joined with `,`. | `k8s.pod\|k8s.cluster.uid=c-1,k8s.pod.uid=u-1` |
| `environment` | `VARCHAR` | yes | The environment the sending resource names. Empty when it names none. |  |
| `entity_type` | `VARCHAR` | yes | The type of the entity. | `host` |
| `entity_id` | `MAP(VARCHAR, VARCHAR)` | yes | The identifying attributes. | `{host.id=h-1}` |
| `state_hash` | `VARCHAR` | yes | SHA-256, as hex, of the description and the relationships with keys sorted. | `9f86d081884c7d65...0f00a08` |
| `description` | `JSON` | yes | The descriptive attributes, a JSON object. | `{"host.name": "node-1"}` |
| `relationships` | `JSON` | yes | The relationships, a JSON array kept as sent. | `[{"relationship.type": "runs_on", "entity.type": "k8s.node"}]` |
| `valid_from_ns` | `BIGINT` | yes | When this state began, by the sender's clock, in ns since 1970 UTC. Grows with each row of an entity. | `1767225600000000000` |
| `last_seen_ns` | `BIGINT` | yes | The newest event time of this state, by the sender's clock. | `1767225660000000000` |
| `last_received_ns` | `BIGINT` | yes | When the daemon last received this state, by its own clock. Liveness counts from here. | `1767225660000000000` |
| `interval_s` | `BIGINT` | yes | Seconds between the reports of the sender. 0 when it sends none, so the entity never expires. | `60` |
| `deleted_at_ns` | `BIGINT` | yes | When a delete event ended the entity. NULL while it lives. | `NULL` |
| `delete_reason` | `VARCHAR` | yes | The reason the delete event gave. | `NULL` |
| `wire_form` | `VARCHAR` | yes | The form of the event: `spec` (`EventName` = `entity.state`) or `legacy` (`otel.entity.event.type`). | `spec` |
| `observer` | `VARCHAR` | yes | A name for the ingest token that carried the event, or for the lack of one. A record only. | `tok:test` |
| `schema_url` | `VARCHAR` | yes | The schema URL of the event, when it has one. | `NULL` |
| `liveness` | `VARCHAR` | yes | `gone` once deleted, `expired` after three report intervals with nothing received, else `live`. An entity with `interval_s` 0 never expires. | `live` |

## `incident_latest`

A view. One row per incident that a legal entity reported, a pair of LEI and reference: its newest version. A version is newer when its stage ranks higher, then when it was sent later, then when it was stored later.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `lei` | `VARCHAR` | yes | The LEI of the legal entity. | `529900T8BM49AURSDO55` |
| `incident_ref` | `VARCHAR` | yes | The reference of the incident. | `INC-1` |
| `stage` | `VARCHAR` | yes | The stage of the newest version: `initial`, `intermediate`, `final` or `reclassified`. | `final` |
| `major` | `BOOLEAN` | yes | False when the newest version reclassified the incident as non-major. | `true` |
| `submitted_at_ns` | `BIGINT` | yes | When the newest version was sent, in ns since 1970 UTC. | `1767225600000000000` |
| `versions` | `BIGINT` | yes | How many versions the incident has. | `3` |
| `fields_json` | `JSON` | yes | Each field from the newest version that has it, as one JSON object. | `{}` |
| `records_json` | `VARCHAR` | yes | The records of activities of the newest version that has any, as a JSON array. | `[]` |

<!-- lake-columns: end -->
