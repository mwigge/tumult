---
title: Resilience metadata standard
parent: Reference
nav_order: 3
has_children: true
# The page links its four parts in a table, so no list of child pages.
has_toc: false
summary: "The resilience.* names for spans, attributes and metrics, and what Tumult writes"
---

# Resilience metadata standard

The `resilience.*` names say, in telemetry, what a resilience test ran,
what it hit, which fault it injected and how it ended. They follow the
[OpenTelemetry semantic conventions](https://opentelemetry.io/docs/specs/semconv/),
so any tool can write them and any backend can query them.

## Where the names go

![A run opens the root span resilience.experiment. The step spans resilience.action and resilience.probe and the load span resilience.load are its children. The daemon stores each span as a row of the spans table: 13 names get a column of their own, every other attribute goes in the span_attrs column. The phases and the regulatory block stay in the journal.](images/3.0/diagrams/model-metadata-standard.svg)

| Thing | What it is | Where to read it |
|---|---|---|
| Root span `resilience.experiment` | One a run. Holds the experiment, target and outcome names | Traces page of Krönika; the `spans` table |
| Step span `resilience.action` or `resilience.probe` | One a step. Holds the fault, the target type and the plugin | The same trace, under the root span |
| Load span `resilience.load` | One a run with a `load` block | The same trace |
| `spans` table | One row a span, in the lake of the daemon | SQL, the Traces page |
| Journal | The file of the run. Holds the five phases and the regulatory block | `tumult report`, the lake `experiments` table |

## The four parts of the standard

| Part | Groups | Level |
|---|---|---|
| [Name the run, target, fault and outcome](metadata-standard/required-groups.md) | experiment, target, fault, outcome | Required on every experiment |
| [Record the five phases](metadata-standard/phase-groups.md) | estimate, baseline, during, after, analysis | Required for a run in five phases |
| [Add optional context](metadata-standard/optional-groups.md) | safety, environment, regulatory, load, taxonomy, scores | Optional |
| [Fault types, metrics and conformance](metadata-standard/faults-metrics-conformance.md) | the closed fault sets, the metric instruments, the rules | Reference |

## Example: the root span of one run

The DR run of `examples/recorded/postgres-failover.journal.toon` killed
the idle connections of PostgreSQL and checked that the database came
back. Its journal says `status: completed`, `mttr_s: 0`, and an RTO verdict
`met` against `rto_target_s: 30`. A run that ends like this writes on its
root span:

```text
span name                          resilience.experiment
resilience.experiment.title        PostgreSQL failover — kill connections and verify recovery
resilience.experiment.id           07869393-6435-451a-8686-2684fbe031de
resilience.test.kind               dr
resilience.outcome.status          completed
resilience.outcome.hypothesis_met  true
resilience.outcome.recovery_time_s 0
resilience.outcome.rto_target_s    30
resilience.outcome.rto_state       met
```

The journal names no `target` block, so the root span has no
`resilience.target.*` names. A definition with a target, such as
`examples/postgres-failover.toon`, adds `resilience.target.system`
`demo-postgres`, `.technology` `postgresql` and `.environment` `demo`.

The daemon stores the root span as one row of `spans`. Read it back:

```sql
SELECT experiment_name, outcome_status, hypothesis_met, recovery_time_s,
       span_attrs['resilience.outcome.rto_state'] AS rto_state
FROM spans
WHERE span_name = 'resilience.experiment'
  AND experiment_id = '07869393-6435-451a-8686-2684fbe031de';
```

| experiment_name | outcome_status | hypothesis_met | recovery_time_s | rto_state |
|---|---|---|---|---|
| `PostgreSQL failover — kill connections and verify recovery` | completed | true | 0.0 | met |

`experiment_name` takes `resilience.experiment.name`, or the title when
the span has no name, as a Tumult span does.

## What Tumult writes

Tumult writes part of the standard on its spans. The rest stays in the
journal, or is not written. The spans and every attribute are on the
[telemetry reference](guides/telemetry-reference.md).

| Group | What Tumult writes | Where it differs from the standard |
|---|---|---|
| experiment | `id` and `title` on the root span; `name` only as a label of the deviation metric | `title` is not in the standard. `version`, `suite`, `tags`, `created_by` and `run_number` are not written |
| `resilience.test.kind` | on the root span | |
| target | `system`, `technology`, `environment`, `criticality`, `version` and `version_source` on the root span, from the `target` block; `type`, `name` and `component` on step spans | `type` is `process`, `native` or `script`. `version`, `version_source` and `name` are not in the standard. `tier` and `region` are not written |
| fault | `type` and `name` on step spans; `blast_radius` on the root span | `type` is `injection` for an action and `observation` for a probe, not a value of the closed set. `blast_radius` is the free note of the definition. `subtype`, `severity`, `duration_s`, `reversible`, `plugin` and `action` are not written; the plugin is `resilience.plugin.name` |
| outcome | `status`, `hypothesis_met`, `recovery_time_s`, `impact_observed`, `recovered`, `rto_target_s`, `rto_state`, `rpo_target_s`, `rpo_measured_s` and `rpo_state` on the root span, each but `status` only when the run has that fact | `recovery_time_s` runs from the outage the probes saw, not from the end of the fault. `rto_state` and `recovered` come from the verdict on `rto_target_s`. `rpo_state` comes from the verdict that measured the data lost. The other outcome names are not written |
| load | on the `resilience.load` span | also `script`, `latency_p50_ms`, `latency_p99_ms`, `total_requests`, `aborted`, `truncated`, the window counts, `reason` and `error` |
| estimate, during, after, analysis | no span attribute | the journal keeps them as `estimate`, `during_result`, `post_result` and `analysis` |
| baseline, safety, environment, regulatory, taxonomy, scores | nothing | the journal keeps the `regulatory` block of the definition |

## What the daemon reads from any sender

The daemon reads these names from any tool that sends OTLP. Thirteen get
a column of `spans`. Every other attribute goes in the `span_attrs` map.

| Column of `spans` | Read from |
|---|---|
| `experiment_id` | `resilience.experiment.id` |
| `experiment_name` | `resilience.experiment.name`, else `.title` |
| `outcome_status` | `resilience.outcome.status` |
| `hypothesis_met` | `resilience.outcome.hypothesis_met` |
| `recovery_time_s` | `resilience.outcome.recovery_time_s` |
| `fault_type`, `fault_subtype`, `fault_severity` | `resilience.fault.type`, `.subtype`, `.severity` |
| `blast_radius` | `resilience.fault.blast_radius` |
| `plugin_name` | `resilience.fault.plugin`, else `resilience.plugin.name` |
| `target_system`, `target_technology` | `resilience.target.system`, `.technology` |
| `target_environment` | `resilience.target.environment`, else `deployment.environment.name` |

A span attribute wins over a resource attribute of the same name.

## Conventions

| Rule | Detail |
|---|---|
| Names | Lowercase, dot-separated, snake_case segments: `resilience.<group>.<attribute>` |
| Levels | **Required**: on every conforming span. **Recommended**: when known. **Optional**: may be there. **Conditional**: required when a stated condition is true |
| Enums | Closed sets. Add a value by changing this standard |
| Arrays | `string[]`, a JSON array on a span |
| Timestamps | Epoch nanoseconds, `int64`, such as `1711670400000000000` |
| Durations | Seconds, `float64`. A definition may say `120s` or `5m`; a runner turns that into seconds before it writes an attribute |
| Spans | Every attribute is a span attribute. `resilience.experiment.*` is also a resource attribute of the root span, and `resilience.target.*` goes on every span of the trace |
| Metric labels | Only bounded values: `fault.type` (7), `fault.subtype` (about 35), `target.system` (12), `target.technology`, `target.environment` (4), `outcome.status` (6). Never free text, `target.component` or `probe.{name}.*`; for a probe, use one instrument with a `probe.name` label |

<!-- Screenshot to come: docs/images/3.1.2/screenshots/traces-root-span-attributes.png, the Traces page of Krönika with the root span resilience.experiment of a DR run open and its resilience.outcome attributes in view. -->

Tumult itself uses `tumult.*` for metrics, `resilience.*` for the spans of
a run, and one prefix per component for other spans (`k8s.*`, `cypher.*`).
Its [log events](guides/logging.md) use the `resilience.*` names for ids.
