---
title: Fault types, metrics and conformance
parent: Resilience metadata standard
grand_parent: Reference
nav_order: 4
summary: "The closed sets of fault types and subtypes, the metric instruments, the scientific rules and when a tool conforms"
---

# Fault types, metrics and conformance

The closed sets of faults, the four metric instruments, and the rules a
tool meets to conform. Use this page to check a span before you send it.

![The names of a run: spans carry the fault group, and the daemon stores fault_type, fault_subtype and fault_severity in columns of the spans table.](../images/3.0/diagrams/model-metadata-standard.svg)

## Fault types and subtypes

Each subtype belongs to exactly one type.

| Type | Subtypes |
|---|---|
| `termination` | `process-kill`, `container-kill`, `vm-stop`, `node-shutdown`, `pod-delete`, `service-stop` |
| `resource-stress` | `cpu-stress`, `memory-stress`, `io-stress`, `disk-fill`, `fd-exhaustion`, `thread-exhaustion` |
| `network` | `latency-injection`, `packet-loss`, `partition`, `dns-failure`, `bandwidth-limit`, `corruption`, `port-block`, `connection-reset` |
| `state` | `connection-kill`, `lock-injection`, `replication-lag`, `failover-trigger`, `leader-election`, `cache-flush` |
| `dependency` | `upstream-timeout`, `downstream-error`, `circuit-break`, `service-unavailable` |
| `configuration` | `config-change`, `feature-toggle`, `resource-limit`, `permission-revoke` |
| `data` | `corruption`, `deletion`, `reorder`, `duplication`, `schema-drift` |

## Example: check one span

| Span attributes | Conforms? | Why |
|---|---|---|
| `fault.type=state`, `fault.subtype=connection-kill` | yes | `connection-kill` is a subtype of `state` |
| `fault.type=network`, `fault.subtype=process-kill` | no | `process-kill` belongs to `termination` (rule 5) |
| `fault.duration_s=2m` | no | A duration is seconds as a number: `120.0` (rule 4) |
| `probe.Query-Latency.mean` | no | A probe name is lowercase snake_case: `query_latency` (rule 6) |
| `resilience.vendor.acme.ticket=OPS-12` | yes | An extra name under a prefix of its own (rule 8) |

## Metrics

Recommended metric instruments:

| Metric | Type | Unit | Labels |
|---|---|---|---|
| `resilience.experiment.duration` | Histogram | `s` | `fault.type`, `target.system`, `outcome.status` |
| `resilience.experiment.count` | Counter | `{experiment}` | `fault.type`, `target.system`, `outcome.status` |
| `resilience.recovery.duration` | Histogram | `s` | `fault.type`, `target.system` |
| `resilience.deviation.count` | Counter | `{deviation}` | `fault.type`, `target.system`, `fault.severity` |

A data point of `resilience.experiment.count`, for one run that killed
connections of a database and completed:

```text
resilience.experiment.count{fault.type="state", target.system="database", outcome.status="completed"} 1
```

Tumult names its own metrics `tumult.*`. See the
[telemetry reference](../guides/telemetry-reference.md).

## Scientific rules

| Rule | What it asks |
|---|---|
| Reproducible | The experiment, target, fault, safety and environment groups are filled, and the definition is under version control and named by `resilience.experiment.version` |
| Falsifiable | The hypothesis has numbers: `estimate.expected_outcome`, `estimate.expected_recovery_s`, and a verdict in `outcome.hypothesis_met`. "Recovers within 30 seconds after a failover" can fail; "is resilient" cannot |
| Raw samples | The baseline count and summary are written, and the journal keeps the raw samples |
| Controlled variables | `environment.*` and `target.*` show what changed between runs |
| Blast radius | `fault.blast_radius` is declared before the fault and `safety.max_blast_radius` is the hard limit; a runner stops a run that goes beyond it |
| Predictions | `estimate.*` before the fault, `analysis.estimate_accuracy` and `analysis.trend` after it |

## Conformance

A tool conforms when:

| # | Rule |
|---|---|
| 1 | Every Required attribute is on every experiment span |
| 2 | Every Conditional attribute is there when its condition is true |
| 3 | Enum values come from the documented sets |
| 4 | Timestamps are epoch nanoseconds and durations are seconds |
| 5 | Each fault subtype is used with its own type |
| 6 | Probe attributes follow `probe.{name}.*` with a lowercase snake_case name |
| 7 | High-cardinality attributes are not metric labels |
| 8 | Extra attributes use a prefix of their own, such as `resilience.vendor.mycompany.*` |

Tumult does not conform in full: see
[What Tumult writes](../resilience-metadata-standard.md#what-tumult-writes).
