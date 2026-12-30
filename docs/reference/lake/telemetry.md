---
title: Telemetry
parent: Lake column reference
grand_parent: Reference
nav_order: 3
summary: "The columns of spans, logs, metrics, version sightings, recorded changes, entities and alerts"
---

# Telemetry

What services send to the daemon over OTLP, and what the daemon keeps from it.

![Where the telemetry of a run lands: logs and spans by trace, metrics by name, spans by experiment_id](../../images/3.0/diagrams/erd-telemetry-tables.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

## Example queries

Run each with `tumult analyze --query "<SELECT>"`. The rows are from a
daemon that received two runs of `tumult run` with
`OTEL_EXPORTER_OTLP_ENDPOINT` set. Yours differ.

The spans the lake holds, by name:

```sql
SELECT span_name, count(*) AS spans
FROM spans
GROUP BY ALL
ORDER BY spans DESC
LIMIT 6
```

```text
span_name                     spans
script.execute                41
resilience.probe              13
resilience.hypothesis.before  2
resilience.hypothesis.after   2
resilience.analytics.ingest   2
resilience.action             2
```

The spans of one run:

```sql
SELECT span_name, service_name, duration_ns // 1000000 AS ms
FROM spans
WHERE experiment_name = 'Lake tour'
ORDER BY ts_ns
```

```text
span_name                    service_name  ms
resilience.experiment        tumult        3078
resilience.analytics.ingest  tumultd       70
```

The counters:

```sql
SELECT metric_name, count(*) AS points, sum(value) AS total
FROM metric_sums
GROUP BY ALL
ORDER BY metric_name
```

```text
metric_name                            points  total
tumult.actions.total                   2       2.0000
tumult.experiments.total               2       2.0000
tumult.plugin.script.executions.total  1       41.0000
tumult.probes.total                    4       13.0000
```

Which version of each service was seen where:

```sql
SELECT service_name, environment, service_version, deployments
FROM service_version_sightings
```

```text
service_name  environment  service_version  deployments
tumult        NULL         3.1.2            1
tumult        lab          3.1.2            1
tumultd       NULL         3.1.2            1
tumult        demo         3.1.2            1
```

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `spans`

One row per span that the OTLP ingest received.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | no | When the span started, in ns since 1970 UTC. | `1766074017688391000` |
| `trace_id` | `VARCHAR` | no | The trace id, as hex. | `4bf92f3577b34da6a3ce929d0e0e4736` |
| `span_id` | `VARCHAR` | no | The span id, as hex. | `00f067aa0ba902b7` |
| `parent_span_id` | `VARCHAR` | yes | The span id of the parent. NULL on a root span. | `NULL` |
| `span_name` | `VARCHAR` | no | The name of the span. The root span of a run is `resilience.experiment`. | `resilience.experiment` |
| `span_kind` | `VARCHAR` | no | The OTLP kind: `Unspecified`, `Internal`, `Server`, `Client`, `Producer` or `Consumer`. | `Internal` |
| `duration_ns` | `BIGINT` | no | End time less start time, in ns. | `1006000000` |
| `status_code` | `VARCHAR` | no | The OTLP status: `Unset`, `Ok` or `Error`. | `Ok` |
| `status_message` | `VARCHAR` | no | The status message. Empty when the sender gave none. |  |
| `service_name` | `VARCHAR` | no | The `service.name` of the resource. Empty when it names none. | `tumult` |
| `service_version` | `VARCHAR` | yes | The `service.version` of the resource. | `3.1.1` |
| `experiment_id` | `VARCHAR` | yes | `resilience.experiment.id` of the span, else of its resource. Links to `experiments.experiment_id`. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `experiment_name` | `VARCHAR` | yes | `resilience.experiment.name`, else `resilience.experiment.title`, of the span, else of its resource. | `Lake tour` |
| `outcome_status` | `VARCHAR` | yes | `resilience.outcome.status` of the span: the status of the run on its root span. | `completed` |
| `fault_type` | `VARCHAR` | yes | `resilience.fault.type` of the span. A Tumult run writes `injection` on an action and `observation` on a probe. | `injection` |
| `fault_subtype` | `VARCHAR` | yes | `resilience.fault.subtype` of the span. A Tumult run does not write it. | `NULL` |
| `fault_severity` | `VARCHAR` | yes | `resilience.fault.severity` of the span. A Tumult run does not write it. | `NULL` |
| `blast_radius` | `VARCHAR` | yes | `resilience.fault.blast_radius` of the span. A Tumult run writes the blast radius note of the experiment on the root span. | `NULL` |
| `target_system` | `VARCHAR` | yes | `resilience.target.system` of the span, else of its resource. | `lake-tour` |
| `target_technology` | `VARCHAR` | yes | `resilience.target.technology` of the span, else of its resource. | `postgresql` |
| `target_environment` | `VARCHAR` | yes | `resilience.target.environment` of the span, else of its resource, else `deployment.environment.name` or `deployment.environment` of the resource. | `lab` |
| `plugin_name` | `VARCHAR` | yes | `resilience.fault.plugin`, else `resilience.plugin.name`, of the span. | `process` |
| `hypothesis_met` | `BOOLEAN` | yes | `resilience.outcome.hypothesis_met` of the span. | `true` |
| `recovery_time_s` | `DOUBLE` | yes | `resilience.outcome.recovery_time_s` of the span, in seconds. | `2.5` |
| `span_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The other attributes of the span, as text. A malformed `ict.entity.id` is flagged here. | `{resilience.fault.name=restart}` |
| `resource_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the resource that have no column, as text. | `{host.name=node-1}` |
| `events` | `JSON` | yes | The events of the span: a JSON array of `time_unix_nano`, `name` and `attributes`. | `[]` |

## `logs`

One row per log record that the OTLP ingest received.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | no | The time of the record, in ns since 1970 UTC. The event time, else the observed time, else when the daemon received it. | `1766074018694000000` |
| `severity_text` | `VARCHAR` | no | The severity as the sender wrote it. | `INFO` |
| `body` | `VARCHAR` | no | The body of the record, as text. | `experiment.completed` |
| `trace_id` | `VARCHAR` | yes | The trace of the record, as hex. NULL when it has none. | `4bf92f3577b34da6a3ce929d0e0e4736` |
| `span_id` | `VARCHAR` | yes | The span of the record, as hex. NULL when it has none. | `00f067aa0ba902b7` |
| `service_name` | `VARCHAR` | no | The `service.name` of the resource. | `tumult` |
| `log_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the record, as text. | `{experiment_id=b09beb93-c844-4d46-a631-64bdc94d9c75}` |
| `resource_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the resource that have no column, with `resilience.target.environment`. | `{resilience.target.environment=lab}` |
| `event_name` | `VARCHAR` | yes | The OTLP `EventName`. NULL when the sender left it empty, and on rows stored before v21. | `entity.state` |
| `scope_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the instrumentation scope. NULL on rows stored before v21. | `{}` |

## `metric_sums`

One row per data point of a sum metric.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | no | The time of the point, in ns since 1970 UTC. | `1766074018694000000` |
| `metric_name` | `VARCHAR` | no | The name of the metric. | `tumult.actions.total` |
| `value` | `DOUBLE` | no | The value of the point. | `1.0` |
| `experiment_name` | `VARCHAR` | yes | `resilience.experiment.name` of the point. | `Lake tour` |
| `outcome_status` | `VARCHAR` | yes | `resilience.outcome.status` of the point. | `completed` |
| `plugin_name` | `VARCHAR` | yes | `resilience.fault.plugin`, else `resilience.plugin.name`, of the point. | `process` |
| `attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The other attributes of the point, as text. | `{}` |
| `resource_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the resource, with `resilience.target.environment`. | `{resilience.target.environment=lab}` |

## `metric_gauges`

One row per data point of a gauge metric.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | no | The time of the point, in ns since 1970 UTC. | `1766074018694000000` |
| `metric_name` | `VARCHAR` | no | The name of the metric. | `queue.depth` |
| `value` | `DOUBLE` | no | The value of the point. | `12.0` |
| `experiment_name` | `VARCHAR` | yes | `resilience.experiment.name` of the point. | `NULL` |
| `outcome_status` | `VARCHAR` | yes | `resilience.outcome.status` of the point. | `NULL` |
| `plugin_name` | `VARCHAR` | yes | `resilience.fault.plugin`, else `resilience.plugin.name`, of the point. | `NULL` |
| `attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The other attributes of the point, as text. | `{}` |
| `resource_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the resource, with `resilience.target.environment`. | `{resilience.target.environment=lab}` |

## `metric_histograms`

One row per data point of a histogram metric, with its buckets.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `ts_ns` | `BIGINT` | no | The time of the point, in ns since 1970 UTC. | `1766074018694000000` |
| `metric_name` | `VARCHAR` | no | The name of the metric. | `http.server.duration` |
| `count` | `UBIGINT` | no | How many values the point holds. | `7` |
| `sum` | `DOUBLE` | no | The sum of the values. | `42.0` |
| `min` | `DOUBLE` | yes | The smallest value, when the sender gave it. | `1.0` |
| `max` | `DOUBLE` | yes | The largest value, when the sender gave it. | `9.0` |
| `bucket_counts` | `BIGINT[]` | yes | The count in each bucket. | `[1, 2, 4]` |
| `explicit_bounds` | `DOUBLE[]` | yes | The upper bounds of the buckets. | `[5.0, 10.0]` |
| `attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The other attributes of the point, as text. | `{}` |
| `resource_attrs` | `MAP(VARCHAR, VARCHAR)` | yes | The attributes of the resource, with `resilience.target.environment`. | `{resilience.target.environment=lab}` |
| `experiment_name` | `VARCHAR` | yes | `resilience.experiment.name` of the point. | `NULL` |
| `outcome_status` | `VARCHAR` | yes | `resilience.outcome.status` of the point. | `NULL` |
| `plugin_name` | `VARCHAR` | yes | `resilience.fault.plugin`, else `resilience.plugin.name`, of the point. | `NULL` |

## `service_version_sightings`

One row per service, environment and `service.version` that the spans of the service carried. The writer keeps it up to date as spans arrive.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `service_name` | `VARCHAR` | no | The `service.name`. | `payments-api` |
| `environment` | `VARCHAR` | yes | The environment of the spans. NULL for spans that name none. | `prod` |
| `service_version` | `VARCHAR` | no | The `service.version`, cut to the bounds every version is held to. | `1.5.0` |
| `first_seen_ns` | `BIGINT` | no | The first time the spans carried this version, in ns since 1970 UTC. | `1767225600000000000` |
| `last_seen_ns` | `BIGINT` | no | The last time the spans carried this version, in ns since 1970 UTC. | `1767229200000000000` |
| `last_deployed_ns` | `BIGINT` | yes | When the latest deployment of this version began: its first sight, or the sight after 10 minutes in which another version spoke. | `1767225600000000000` |
| `deployments` | `INTEGER` | yes | How many times this version was deployed: 1 unless it came back. | `1` |
| `sanitized` | `BOOLEAN` | yes | True when the version text broke the bounds and was cut. | `false` |
| `first_anchor_ns` | `BIGINT` | yes | Where the rollup first put the first sight. It never moves. Late spans move `first_seen_ns` back by at most 10 minutes from here. | `1767225600000000000` |

## `sightings_backfill`

One row: how far the read of old spans into `service_version_sightings` has come.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `done` | `BOOLEAN` | no | True once every old span was read. | `true` |
| `cursor_ns` | `BIGINT` | yes | The time of spans the next step reads from, in ns since 1970 UTC. NULL before the first step. | `NULL` |

## `service_changes`

One row per change of a service that a person or a CI job recorded. A row is never changed or removed.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | A UUID. | `0f6d1e7a-3c55-4c1e-9b0c-2f4b7e9a1d21` |
| `service_name` | `VARCHAR` | no | The `service.name` that changed. | `payments-api` |
| `environment` | `VARCHAR` | yes | The environment it changed in. NULL when the change names none. | `prod` |
| `service_version` | `VARCHAR` | no | The `service.version` it runs since the change. | `1.5.0` |
| `previous_version` | `VARCHAR` | yes | The version it ran before, when the recorder knows it. | `1.4.2` |
| `changed_at_ns` | `BIGINT` | no | When the change went live, in ns since 1970 UTC. | `1767225600000000000` |
| `source` | `VARCHAR` | no | Who or what recorded it: `ci`, `deploy`, `manual` or `webhook`. | `ci` |
| `reference` | `VARCHAR` | yes | A commit, a pull request or a ticket. | `abc123` |
| `substantive` | `BOOLEAN` | yes | What the recorder declares: true substantive, false not. NULL lets the house rule decide. | `true` |
| `recorded_by` | `VARCHAR` | no | Who recorded the change. | `ci-bot` |
| `recorded_at_ns` | `BIGINT` | no | When it was recorded, in ns since 1970 UTC. | `1767225660000000000` |

## `alert_events`

One row per alert that Alertmanager or Grafana sent or that a connector found in its tool, from its start to its end. A repeat, or the word that it ended, changes its row. An alert that fires again is a new row.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the alert: a hash of the source that told of it first, its environment, fingerprint and start. | `alert-3f1c9a0b7d2e4c5f8a6b1d0e9c7f2a34` |
| `source` | `VARCHAR` | no | The kind of tool it is from: `alertmanager`, `grafana`, `signoz` or `dynatrace`. | `alertmanager` |
| `environment` | `VARCHAR` | no | The environment of the token it came with, or of the connector. | `staging` |
| `fingerprint` | `VARCHAR` | no | What the source calls the set of labels of the alert. | `c5c1bd8d2f1f2a11` |
| `name` | `VARCHAR` | no | The label `alertname`. | `CheckoutSlow` |
| `service` | `VARCHAR` | yes | The service it is about, from the first label of the setting KRONIKA_ALERT_SERVICE_LABELS that is there. NULL when none is. | `checkout` |
| `severity` | `VARCHAR` | yes | The label `severity`, in small letters. NULL when there is none. | `critical` |
| `summary` | `VARCHAR` | yes | The annotation `summary`, at most 256 characters. Text of the source. | `Checkout answers slowly` |
| `started_at_ns` | `BIGINT` | no | When it started, by the clock of the source, in ns since 1970 UTC. | `1795000000000000000` |
| `resolved_at_ns` | `BIGINT` | yes | When it ended, in ns since 1970 UTC. NULL when nobody told Tumult that it did. | `NULL` |
| `first_seen_ns` | `BIGINT` | no | When the first notice came, in ns since 1970 UTC. | `1795000030000000000` |
| `last_seen_ns` | `BIGINT` | no | When the last notice came, in ns since 1970 UTC. | `1795014430000000000` |
| `notices` | `BIGINT` | no | How many notices came. 0 when only a connector found it. | `2` |
| `sent_json` | `VARCHAR` | no | What the source sent, as JSON: at most 40 labels, the description, and the links to the runbook and the rule. Text of the source. | `{"labels":{"service":"checkout"}}` |
| `connector` | `VARCHAR` | yes | The connector that found it in its tool. NULL when only messages told of it. | `signoz-team` |
| `confirmed_ns` | `BIGINT` | yes | When that connector last found it there, in ns since 1970 UTC. | `1795014430000000000` |

## `outside_services`

One row per service that a connector saw in its tool, for each connector and environment. Nothing here is declared, and the numbers of two connectors are never added up. See [Connect Tumult to your tools](../../operate/connect-your-tools.md).

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `source` | `VARCHAR` | no | The name of the connector in the connectors file. | `signoz-team` |
| `environment` | `VARCHAR` | no | The environment that file gives the connector. | `staging` |
| `service` | `VARCHAR` | no | The name of the service, as the tool writes it. | `checkout` |
| `remote_id` | `VARCHAR` | yes | The id the tool has for it, when that is not its name. | `NULL` |
| `calls_per_s` | `DOUBLE` | yes | Requests a second in the last window. NULL when the tool gives none. | `1.5` |
| `error_share` | `DOUBLE` | yes | The share of them that failed, from 0 to 1. | `0.006` |
| `p99_ns` | `DOUBLE` | yes | The time that 99 of 100 stay under, in ns. | `134904709.2` |
| `first_seen_ns` | `BIGINT` | no | When the tool saw it first, as far as Tumult knows, in ns since 1970 UTC. | `1795000000000000000` |
| `last_seen_ns` | `BIGINT` | no | The end of the last window in which the tool saw it, in ns since 1970 UTC. | `1795014430000000000` |
| `confirmed_ns` | `BIGINT` | no | When Tumult last asked and it was there, in ns since 1970 UTC. | `1795014430000000000` |

## `outside_calls`

One row per pair of services that a connector saw call each other, for each connector and environment.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `source` | `VARCHAR` | no | The name of the connector in the connectors file. | `signoz-team` |
| `environment` | `VARCHAR` | no | The environment that file gives the connector. | `staging` |
| `client` | `VARCHAR` | no | The service that calls. | `checkout` |
| `server` | `VARCHAR` | no | What it calls. SigNoz names a database by its kind, Grafana by its address. | `postgresql` |
| `server_kind` | `VARCHAR` | yes | What the called end is: `service` or `peer`. NULL when the tool does not say, as SigNoz. Dynatrace says it. | `NULL` |
| `calls_per_s` | `DOUBLE` | yes | Calls a second in the last window. NULL when the tool gives none. | `1.5` |
| `error_share` | `DOUBLE` | yes | The share of them that failed, from 0 to 1. | `0.006` |
| `p99_ns` | `DOUBLE` | yes | The time that 99 of 100 stay under, in ns. | `134904709.2` |
| `first_seen_ns` | `BIGINT` | no | When the tool saw it first, as far as Tumult knows, in ns since 1970 UTC. | `1795000000000000000` |
| `last_seen_ns` | `BIGINT` | no | The end of the last window in which the tool saw it, in ns since 1970 UTC. | `1795014430000000000` |
| `confirmed_ns` | `BIGINT` | no | When Tumult last asked and it was there, in ns since 1970 UTC. | `1795014430000000000` |

## `outside_series_hourly`

One row per complete UTC hour of one series of a service that Tumult knows. A connector adds at most 2,400 rows for one day, and a row goes after 400 days.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `source` | `VARCHAR` | no | The name of the connector in the connectors file. In a demo also `numbers made up for this demo`. | `signoz-team` |
| `environment` | `VARCHAR` | no | The environment that file gives the connector. | `staging` |
| `service` | `VARCHAR` | no | The service. | `checkout` |
| `series` | `VARCHAR` | no | What was measured: `p99_ns`, and `spans_per_s` or, from Dynatrace, `requests_per_s`. | `p99_ns` |
| `hour_ns` | `BIGINT` | no | The start of the hour, in ns since 1970 UTC. | `1794999600000000000` |
| `low` | `DOUBLE` | no | The smallest value of the hour. | `98000000.0` |
| `mean` | `DOUBLE` | no | The mean of the values. | `120000000.0` |
| `high` | `DOUBLE` | no | The largest value. | `310000000.0` |
| `points` | `BIGINT` | no | How many values the tool gave: 12 for a whole hour. | `12` |
| `confirmed_ns` | `BIGINT` | no | When Tumult read the hour, in ns since 1970 UTC. | `1795003500000000000` |

## `connector_feeds`

One row per thing that a connector does: how far it is, and why the last try failed. A restart goes on from here.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `connector` | `VARCHAR` | no | The name of the connector. | `signoz-team` |
| `environment` | `VARCHAR` | no | The environment of the connector. | `staging` |
| `feed` | `VARCHAR` | no | What it does: `services`, `calls`, `alerts`, `metrics`, or `runs` for the runs that go back. | `services` |
| `read_to_ns` | `BIGINT` | yes | The end of the last window that was read, in ns since 1970 UTC. For `runs`, the time from which finished runs are looked for. | `1795014430000000000` |
| `last_try_ns` | `BIGINT` | no | When it last tried, in ns since 1970 UTC. | `1795014430000000000` |
| `last_good_ns` | `BIGINT` | yes | When a try last went well, in ns since 1970 UTC. NULL before the first. | `1795014430000000000` |
| `next_try_ns` | `BIGINT` | no | When it tries again, in ns since 1970 UTC. | `1795014730000000000` |
| `failures` | `BIGINT` | no | How many tries in a row failed. | `0` |
| `problem` | `VARCHAR` | yes | Why the last try failed, in plain words. NULL when it went well. | `NULL` |
| `note` | `VARCHAR` | yes | What to know of a good try, such as that the answer was only a part. | `NULL` |
| `facts` | `BIGINT` | no | How many facts the last good try brought. For `runs`, all runs that were sent. | `42` |

## `connector_runs`

One row per finished run that a connector told its tool of, so that none goes out twice.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `connector` | `VARCHAR` | no | The name of the connector. | `signoz-team` |
| `run_id` | `VARCHAR` | no | The id of the run, `experiments.experiment_id`. | `7d0c1b52-2f0e-4c1c-9a53-6a4c2a9c3f10` |
| `sent_at_ns` | `BIGINT` | no | When the tool took it, in ns since 1970 UTC. | `1795014430000000000` |

## `entity_versions`

One row per distinct state of one entity that entity events reported. A repeated state only moves the times of its row.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `entity_key` | `VARCHAR` | no | The type, `\|`, then the identifying attributes as `name=value` sorted by name and joined with `,`. | `k8s.pod\|k8s.cluster.uid=c-1,k8s.pod.uid=u-1` |
| `environment` | `VARCHAR` | no | The environment the sending resource names. Empty when it names none. Default `''`. |  |
| `entity_type` | `VARCHAR` | no | The type of the entity. | `host` |
| `entity_id` | `MAP(VARCHAR, VARCHAR)` | no | The identifying attributes. | `{host.id=h-1}` |
| `state_hash` | `VARCHAR` | no | SHA-256, as hex, of the description and the relationships with keys sorted. | `9f86d081884c7d65...0f00a08` |
| `description` | `JSON` | yes | The descriptive attributes, a JSON object. | `{"host.name": "node-1"}` |
| `relationships` | `JSON` | yes | The relationships, a JSON array kept as sent. | `[{"relationship.type": "runs_on", "entity.type": "k8s.node"}]` |
| `valid_from_ns` | `BIGINT` | no | When this state began, by the sender's clock, in ns since 1970 UTC. Grows with each row of an entity. | `1767225600000000000` |
| `last_seen_ns` | `BIGINT` | no | The newest event time of this state, by the sender's clock. | `1767225660000000000` |
| `last_received_ns` | `BIGINT` | no | When the daemon last received this state, by its own clock. Liveness counts from here. | `1767225660000000000` |
| `interval_s` | `BIGINT` | no | Seconds between the reports of the sender. 0 when it sends none, so the entity never expires. Default `0`. | `60` |
| `deleted_at_ns` | `BIGINT` | yes | When a delete event ended the entity. NULL while it lives. | `NULL` |
| `delete_reason` | `VARCHAR` | yes | The reason the delete event gave. | `NULL` |
| `wire_form` | `VARCHAR` | no | The form of the event: `spec` (`EventName` = `entity.state`) or `legacy` (`otel.entity.event.type`). | `spec` |
| `observer` | `VARCHAR` | no | A name for the ingest token that carried the event, or for the lack of one. A record only. | `tok:test` |
| `schema_url` | `VARCHAR` | yes | The schema URL of the event, when it has one. | `NULL` |

<!-- lake-columns: end -->
