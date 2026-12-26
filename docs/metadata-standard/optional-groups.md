---
title: Add optional context
parent: Resilience metadata standard
grand_parent: Reference
nav_order: 3
summary: "The safety, environment, regulatory, load, taxonomy and scores groups"
---

# Add optional context

Six optional groups add what a reader needs to compare runs: the limits
of the run, where it ran, which rules it gives evidence for, the load
that ran with it, classes to slice by, and scores. Of these, Tumult
writes only the load group on spans.

![The names of a run: the load span resilience.load is a child of the root span, and the daemon keeps its attributes in the span_attrs column of the spans table.](../images/3.0/diagrams/model-metadata-standard.svg)

| Group | Tumult writes it | Where Tumult keeps it instead |
|---|---|---|
| [Safety](#safety) | no | the guards and rollbacks of the definition |
| [Environment](#environment) | no | |
| [Regulatory](#regulatory) | no | the `regulatory` block of the journal |
| [Load](#load) | yes, on `resilience.load` | the `load_result` of the journal |
| [Taxonomy](#taxonomy) | no | |
| [Scores](#scores) | no | the scores of the daemon |

## Example: the load span of a spike test

`examples/checkout-spike-oha.toon` runs `oha` against the checkout of the
demo for 60 seconds, from 10 virtual users with a spike to 200:

```toon
load:
  tool: oha
  script: http://127.0.0.1:8080/checkout/1
  vus: 10
  duration_s: 60
```

Its recorded run, `examples/recorded/checkout-spike-oha.journal.toon`,
puts these names on the `resilience.load` span:

| Name | Value | Set |
|---|---|---|
| `resilience.load.tool` | `oha` | at the start |
| `resilience.load.vus` | `10` | at the start, from the definition |
| `resilience.load.script` | `http://127.0.0.1:8080/checkout/1` | at the start |
| `resilience.load.throughput_rps` | `437.66` | at the end |
| `resilience.load.latency_p95_ms` | `130.58` | at the end |
| `resilience.load.error_rate` | `0` | at the end |
| `resilience.load.total_requests` | `26283` | at the end |
| `resilience.load.thresholds_met` | `true` | at the end |
| `resilience.load.duration_s` | `60.11` | at the end |
| `resilience.load.planned_windows`, `.completed_windows` | `3`, `3` | at the end |
| `resilience.load.unanswered_windows`, `.lost_to_unanswered` | `0`, `0` | at the end |
| `resilience.load.aborted`, `.truncated` | `false`, `false` | at the end |

The values at the end are rounded here; the span has every digit.

## Safety

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.safety.abort_conditions` | `string[]` | Recommended | Conditions that stop the run, such as `error_rate > 0.5` | |
| `resilience.safety.max_duration_s` | `float` | Recommended | Longest allowed run; a runner must stop the run after it | |
| `resilience.safety.max_blast_radius` | `string` | Recommended | Widest allowed scope; a runner must not go beyond it | |
| `resilience.safety.requires_approval` | `boolean` | Optional | Whether a person must approve the fault | |
| `resilience.safety.rollback_strategy` | `string` | Required | When rollbacks run | `always`, `on-deviation`, `never`, `manual` |

## Environment

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.environment.platform` | `string` | Required | Compute platform | `bare-metal`, `vm`, `container`, `kubernetes`, `serverless` |
| `resilience.environment.cloud_provider` | `string` | Optional | Cloud provider | `aws`, `gcp`, `azure`, `on-premise` |
| `resilience.environment.cluster` | `string` | Optional | Cluster, such as `prod-eu-01` | |
| `resilience.environment.namespace` | `string` | Optional | Kubernetes namespace or a similar boundary | |

## Regulatory

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.regulatory.frameworks` | `string[]` | Recommended | Frameworks the run is evidence for | `DORA`, `NIS2`, `PCI-DSS`, `ISO-22301`, `ISO-27001`, `SOC2`, `Basel-III` |
| `resilience.regulatory.requirement_id` | `string` | Recommended | Control within the framework. A DORA control is its registry id | `dora.art25.1` |
| `resilience.regulatory.evidence_type` | `string` | Recommended | Kind of evidence | `recovery-test` |

A run gives evidence, not a verdict, so the standard has no name for a
compliance status. Tumult keeps the `regulatory` block in the journal;
see [Regulatory mapping](../regulatory-mapping.md), and the DORA ids in
[Requirement ids](../guides/dora-rows.md#requirement-ids).

## Load

For a load test that runs with the experiment, with k6 or oha.

| Attribute | Type | Level | Meaning |
|---|---|---|---|
| `resilience.load.tool` | `string` | Optional | `k6` or `oha` |
| `resilience.load.vus` | `int` | Optional | Virtual users |
| `resilience.load.duration_s` | `float` | Optional | Length of the load |
| `resilience.load.throughput_rps` | `float` | Optional | Requests per second |
| `resilience.load.latency_p95_ms` | `float` | Optional | 95th percentile latency in milliseconds |
| `resilience.load.error_rate` | `float` | Optional | Error rate, `0.0` to `1.0` |
| `resilience.load.thresholds_met` | `boolean` | Optional | Whether every threshold of the load passed |

Tumult also writes `script`, `latency_p50_ms`, `latency_p99_ms`,
`total_requests`, `aborted`, `truncated`, the window counts, `reason` and
`error`, as the example shows.

## Taxonomy

Classes to slice experiments by. All are Optional `string`.

| Attribute | Values |
|---|---|
| `resilience.taxonomy.track` | `chaos`, `security`, `performance`, `continuity` |
| `resilience.taxonomy.category` | `fault_injection`, `latency`, `resource_stress`, `state_manipulation`, `dependency_failure` |
| `resilience.taxonomy.domain` | `compute`, `network`, `storage`, `data`, `platform`, `application` |
| `resilience.taxonomy.component` | `cpu`, `memory`, `io`, `disk`, `broker`, `primary`, `replica`, `pod`, `node`, `gateway` |
| `resilience.taxonomy.scenario` | `cpu_stress`, `memory_pressure`, `io_saturation`, `partition`, `failover`, `leader_election`, `connection_kill` |

## Scores

Three optional layers, computed from journals after a run. Tumult writes
none of these names; the daemon computes its own scores.

| Attributes | Meaning |
|---|---|
| `resilience.score.quality.complexity`, `.risk` | `low`, `medium`, `high`, `critical`, from steps, settings, rollbacks, a missing hypothesis and past deviations |
| `resilience.score.quality.blast_radius` | `contained`, `moderate`, `broad`, `systemic` |
| `resilience.score.quality.rollback` | `none`, `weak`, `good`, `excellent` |
| `resilience.score.quality.grade` | `A` (90 % or more of the last 10 runs passed), `B` (70 %), `C` (50 %), `D` (less) |
| `resilience.score.quality.otel_score`, `.needs_review` | `0` to `100` for trends; true when risk is high or critical and blast radius is broad or systemic |
| `resilience.fault.fmea_severity`, `.fmea_detectability`, `.fmea_rpn` | FMEA ratings from 1 to 10 (IEC 60812:2018), and their product |
| `resilience.score.devops.deployment_frequency_per_day`, `.lead_time_hours`, `.change_failure_rate`, `.mttr_hours`, `.chaos_coverage_pct` | The Accelerate four keys, plus the share of services with runs |
| `resilience.score.regulatory.framework`, `.control_id` | Framework and control, such as `PCI-DSS-12.10.2` |
| `resilience.score.regulatory.confidence` | `0.0` to `1.0`: base weight x quality x complexity factor x rollback factor x min(probes / threshold, 1) x outcome factor |
| `resilience.score.regulatory.outcome_factor` | Passed `1.0`, failed with a good rollback `0.85`, failed `0.30` |

A worked confidence, with made-up factors to show the sum: a base weight
of `0.9`, quality `1.0`, complexity `0.9`, rollback `1.0`, 3 probes of a
threshold of 3, and a run that passed:

| Step | Value |
|---|---|
| 0.9 x 1.0 | 0.90 |
| x 0.9 | 0.81 |
| x 1.0 x min(3 / 3, 1) | 0.81 |
| x 1.0 (passed) | **0.81** |

The `devops` layer (Forsgren, Humble and Kim, *Accelerate*, 2018) needs
data from CI and incident tools. It is not the EU Digital Operational
Resilience Act, which has the same short name DORA.
