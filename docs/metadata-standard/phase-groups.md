---
title: Record the five phases
parent: Resilience metadata standard
grand_parent: Reference
nav_order: 2
summary: "The estimate, baseline, during, after and analysis groups of a run in five phases"
---

# Record the five phases

A run in five phases predicts, measures the normal, injects the fault,
watches the recovery and compares. Each phase has a group of names. Tumult
keeps these groups in the journal, not on spans; another tool may put
them on spans.

```mermaid
flowchart LR
  accTitle: The five phases of a run and their groups
  accDescr: Estimate before the fault, baseline of the normal, during the fault, after the fault, and analysis of the estimate against what was measured. Each phase has its own group of names and its own field in the journal.
  e["1. Estimate<br/>resilience.estimate.*<br/>journal: estimate"] --> b["2. Baseline<br/>resilience.baseline.*<br/>journal: baseline_result"]
  b --> d["3. During the fault<br/>resilience.during.*<br/>journal: during_result"]
  d --> p["4. After the fault<br/>resilience.post.*<br/>journal: post_result"]
  p --> a["5. Analysis<br/>resilience.analysis.*<br/>journal: analysis"]
```

| Phase | Group | Field of the journal |
|---|---|---|
| Estimate | `resilience.estimate.*` | `estimate` |
| Baseline | `resilience.baseline.*` | `baseline_result` |
| During the fault | `resilience.during.*` | `during_result` |
| After the fault | `resilience.post.*` | `post_result` |
| Analysis | `resilience.analysis.*` | `analysis` |

## Example: a prediction that came true

The chaos lab journal `chaos-lab/tests/journals/latency-estimate.journal.toon`
predicted that the teaching API would deviate under latency. It did:

```toon
status: deviated
estimate:
  expected_outcome: deviated
analysis:
  estimate_accuracy: 1
  resilience_score: 0
```

| Name | Value | Why |
|---|---|---|
| `resilience.estimate.expected_outcome` | `deviated` | The prediction |
| `resilience.analysis.estimate_accuracy` | `1` | The run deviated, as predicted |
| `resilience.analysis.resilience_score` | `0` | The run did not complete |

## Example: during and after a fault

The DR run of `examples/recorded/postgres-failover.journal.toon` sampled
one probe, `pg-query`, during and after the fault:

```toon
during_result:
  fault_active_s: 0.09639114
  sample_interval_s: 1
  probes[1]{name,samples,mean,max,min,error_rate,breach_count}:
    "pg-query",1,53,53,53,0,0
post_result:
  duration_s: 0.041981997
  samples: 1
  probes[1]{name,mean,p95,error_rate,returned_to_baseline,recovery_time_s}:
    "pg-query",41,41,0,true,0
  recovery_time_s: 0
  full_recovery: true
```

In the names of the standard, with the probe name in snake_case:

| Name | Value |
|---|---|
| `resilience.during.fault_active_s` | `0.09639114` |
| `resilience.during.sample_interval_s` | `1` |
| `resilience.during.probe.pg_query.samples` | `1` |
| `resilience.during.probe.pg_query.mean` | `53` |
| `resilience.during.probe.pg_query.breach_count` | `0` |
| `resilience.post.duration_s` | `0.041981997` |
| `resilience.post.probe.pg_query.returned_to_baseline` | `true` |
| `resilience.post.recovery_time_s` | `0` |
| `resilience.post.full_recovery` | `true` |

## Estimate

The prediction, written before the fault.

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.estimate.expected_outcome` | `string` | Required | Predicted outcome | `deviated`, `recovered`, `unaffected` |
| `resilience.estimate.expected_recovery_s` | `float` | Recommended | Predicted recovery time | |
| `resilience.estimate.expected_degradation` | `string` | Recommended | Predicted degradation | `none`, `minor`, `moderate`, `severe` |
| `resilience.estimate.expected_data_loss` | `boolean` | Recommended | Whether data loss is expected | |
| `resilience.estimate.confidence` | `string` | Recommended | Confidence in the prediction | `low`, `medium`, `high` |
| `resilience.estimate.rationale` | `string` | Recommended | Why. High cardinality: spans only | |
| `resilience.estimate.prior_runs` | `int` | Optional | Earlier runs the estimate used | |

## Baseline

The steady state before the fault: the normal that a deviation is
measured against.

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.baseline.method` | `string` | Required | How thresholds are set | `static`, `percentile`, `mean-stddev`, `iqr`, `learned` |
| `resilience.baseline.started_at` | `int64` | Required | Start of the window | |
| `resilience.baseline.ended_at` | `int64` | Required | End of the window | |
| `resilience.baseline.duration_s` | `float` | Required | Length of the window | |
| `resilience.baseline.warmup_s` | `float` | Recommended | Warm-up left out of the statistics | |
| `resilience.baseline.samples` | `int` | Required | Samples in the window | |
| `resilience.baseline.interval_s` | `float` | Required | Time between samples | |
| `resilience.baseline.confidence` | `float` | Recommended | Confidence level, `0.0` to `1.0` | |
| `resilience.baseline.sigma` | `float` | Conditional | Standard deviations of the threshold, when the method is `mean-stddev` | |
| `resilience.baseline.source` | `string` | Recommended | Where the data came from | `live`, `historical`, `aqe` |
| `resilience.baseline.anomaly_detected` | `boolean` | Recommended | Whether the window held anomalies | |

| Per probe, under `resilience.baseline.probe.{name}.*` | Type | Level |
|---|---|---|
| `mean` | `float` | Required |
| `stddev`, `p50`, `p95`, `p99`, `min`, `max` | `float` | Recommended |
| `error_rate`, `0.0` to `1.0` | `float` | Recommended |

## During the fault

| Attribute | Type | Level | Meaning |
|---|---|---|---|
| `resilience.during.started_at` | `int64` | Required | When the fault started |
| `resilience.during.ended_at` | `int64` | Required | When the fault ended |
| `resilience.during.fault_active_s` | `float` | Required | How long the fault was active |
| `resilience.during.sample_interval_s` | `float` | Required | Time between samples |

| Per probe, under `resilience.during.probe.{name}.*` | Type | Level |
|---|---|---|
| `samples` | `int` | Required |
| `mean` | `float` | Required |
| `max`, `min`, `error_rate` | `float` | Recommended |
| `breached_at`, the first breach, absent without one | `int64` | Recommended |
| `breach_count` | `int` | Recommended |

## After the fault

| Attribute | Type | Level | Meaning |
|---|---|---|---|
| `resilience.post.started_at` | `int64` | Required | Start of the recovery window |
| `resilience.post.ended_at` | `int64` | Required | End of the recovery window |
| `resilience.post.duration_s` | `float` | Required | Length of the window |
| `resilience.post.samples` | `int` | Required | Samples in the window |
| `resilience.post.recovery_time_s` | `float` | Required | Seconds from the end of the fault until every probe is back within its threshold. When a probe did not come back: the largest time of a probe, so recovery takes at least this long |
| `resilience.post.full_recovery` | `boolean` | Required | Whether every probe came back |

| Per probe, under `resilience.post.probe.{name}.*` | Type | Level |
|---|---|---|
| `mean` | `float` | Required |
| `returned_to_baseline` | `boolean` | Required |
| `recovery_time_s`; when the probe did not come back, the time of its last failing sample | `float` | Required |
| `p95`, `error_rate` | `float` | Recommended |

## Analysis

| Attribute | Type | Level | Meaning | Values |
|---|---|---|---|---|
| `resilience.analysis.estimate_accuracy` | `float` | Recommended | `1` when the predicted outcome is the outcome the run measured, else `0`. Empty for a run that failed or was stopped | |
| `resilience.analysis.estimate_recovery_delta` | `float` | Recommended | Measured minus predicted recovery time; positive means slower than predicted | |
| `resilience.analysis.estimate_data_loss_correct` | `boolean` | Optional | Whether the predicted data loss is what the measured RPO shows | |
| `resilience.analysis.trend` | `string` | Recommended | Trend against earlier runs | `improving`, `stable`, `degrading` |
| `resilience.analysis.resilience_score` | `float` | Recommended | `1` when the run completed, else `0` | |
| `resilience.analysis.regulatory_evidence` | `string[]` | Recommended | Ids of the evidence the run produced, such as report ids | |

The journal names the recovery delta `estimate_recovery_delta_s`. Tumult
leaves `trend` empty: it would need the journals of earlier runs.
