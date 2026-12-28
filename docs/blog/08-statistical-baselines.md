---
title: "Statistical Baselines: From Magic Numbers to Data-Derived Tolerances"
parent: Blog
nav_order: 8
updated: 2026-12-28
---

# <img src="/images/tumult.png" alt="Tumult Logo" width="100" valign="middle"> Statistical Baselines: From Magic Numbers to Data-Derived Tolerances

*Part 8 of the Tumult series. [← Part 7: Kubernetes Chaos](./07-kubernetes-chaos.md)*

---

Every chaos experiment has a steady-state hypothesis: a set of probes that define what "healthy" looks like, with tolerances that define the acceptable range. Get the tolerances wrong; too tight and experiments fail spuriously; too loose and real degradation goes undetected.

Most chaos tools require you to set these tolerances manually. You guess. You pick "response time under 500ms" because it sounds reasonable, or because it is what the SLA says. But the SLA latency target and the actual baseline latency of the system are two different things. If your service normally runs at 45ms, a 500ms tolerance will not catch the moment when it spikes to 300ms after a database connection kill.

Tumult's baseline engine measures what is normal, so you can replace the guess.

**Update, December 2026:** since 3.1.4 a run does what this post says. The text now says exactly what is measured, and that the tolerances of your file are not changed by it.

---

## The Problem With Static Thresholds

Static tolerances look like this:

```toon
tolerance:
  type: range
  from: 0
  to: 500    # "latency must be under 500ms"
```

They work until they do not. Problems:

1. **They are coupled to the SLA, not the system.** Your SLA says 500ms. Your system runs at 45ms. The tolerance is not testing whether the system degraded; it is testing whether it crossed the SLA boundary. Those are different questions.

2. **They are environment-specific in ways that are hard to manage.** The staging environment runs at 120ms (more load, less hardware). The production environment runs at 45ms. A static tolerance valid for one is wrong for the other.

3. **They do not account for normal variance.** Some metrics have high natural variance. A tight static threshold will generate false alarms. A loose threshold will miss real degradation.

The baseline engine helps with all three: it measures the system before the fault and derives bounds from what it measured. You read the bounds in the journal and put them in your file.

---

## How Baseline Acquisition Works

When a Tumult experiment has a `baseline` section, the run measures before it injects the fault:

```
1. Check the steady state once; if it does not hold, the run ends here
2. Warmup; read the probes and discard the samples (settling time)
3. Sample; read the probes every interval_s for duration_s
4. Compute statistics: mean, stddev, p50, p95, p99, min, max
5. Check whether the baseline itself looks normal
6. Derive bounds with the chosen method
7. Record all of it in the journal, and go on to the fault
```

A sample is the number the probe reads, when its tolerance reads a number. For any other probe it is the time the probe took, in milliseconds.

The derived bounds are evidence beside the tolerances of your file. The run is still judged by the tolerances you wrote, so a measured value never changes a verdict behind your back. The warmup and the duration together take an hour at most.

---

## The Four Baseline Methods

### 1. Static (pass-through)

When fixed thresholds are right. The run still measures and checks the system, and derives no bounds.

```toon
baseline:
  method: static
  duration_s: 60.0
  interval_s: 2.0
```

Use for: binary health checks (up/down), known-exact expected values, compatibility with traditional experiments.

---

### 2. Mean ± Nσ (mean_stddev)

The most common method. Measures the arithmetic mean and standard deviation, then derives the bounds `mean ± N × stddev`. Without `sigma`, N is 2.

```toon
baseline:
  method: mean_stddev
  duration_s: 120.0
  warmup_s: 15.0
  interval_s: 2.0
  sigma: 2.0
  confidence: 0.95
```

**What this gives you**: if your service normally runs at 45ms with a stddev of 5ms, the derived bounds are `45 ± 2×5 = [35ms, 55ms]`. Any post-fault measurement outside that range is a deviation.

**When to use**: throughput metrics (requests/second), connection counts, error rates; metrics that are approximately normally distributed.

**σ selection guide**:
- σ=1.5 → 86% of normal values in bounds (tighter, more sensitive)
- σ=2.0 → 95% of normal values in bounds (standard choice)
- σ=2.5 → 99% of normal values in bounds (permissive, use for noisy metrics)
- σ=3.0 → 99.7% of normal values in bounds (very permissive)

---

### 3. Percentile

Uses the 95th percentile, with 20% headroom above it. Designed for latency metrics, which are right-skewed: the tail is much longer than the body of the distribution.

```toon
baseline:
  method: percentile
  duration_s: 120.0
  interval_s: 2.0
```

**What this gives you**: if p95 latency during baseline is 52ms, the derived upper bound is `52 × 1.2 = 62.4ms`, and the lower one is 0. The percentile and the headroom are fixed.

**When to use**: latency (p50, p95, p99), response time distributions, any right-skewed metric where mean ± stddev does not capture the tail behavior.

**Why not use mean for latency**: latency distributions are notoriously right-skewed. A mean-based tolerance will miss latency spikes that only affect the tail. The p95 represents "what 95% of real users experience"; a much more meaningful basis for a tolerance.

---

### 4. IQR (Interquartile Range)

Robust to outliers. Uses Q1 - 1.5×IQR to Q3 + 1.5×IQR (Tukey's fences). Works well in noisy environments where occasional outliers should not widen the tolerance bounds.

```toon
baseline:
  method: iqr
  duration_s: 120.0
  interval_s: 2.0
```

**What this gives you**: the "normal" range excluding outliers. If your metric has occasional spikes unrelated to the experiment (cron jobs, GC pauses), IQR ignores them when setting the baseline.

**When to use**: noisy environments, metrics with frequent outliers, anywhere mean ± stddev is too sensitive to outlier pollution.

---

## Method Selection Guide

| Metric | Method | Why |
|--------|--------|-----|
| HTTP response time (p50, p95, p99) | Percentile | Skewed distribution; tail matters |
| Throughput (requests/second) | Mean ± Nσ | Approximately normal |
| Error rate (0.0–1.0) | Mean ± Nσ (σ=2) | Bounded, approximately normal |
| Database connections | Mean ± Nσ | Count, approximately normal |
| Kafka consumer lag | Percentile | Skewed; spikes are meaningful |
| CPU utilization | IQR | Noisy; resistant to outliers |
| Binary health check | Static (exact) | Not a distribution; it's 0 or 1 |
| Cold-start metrics | Percentile + warmup | Discard settling period |

---

## Warmup: Discarding Settlement Noise

Many systems need time to stabilize after connections are established. Connection pools initialize, caches warm up, DNS entries propagate. The first samples after a connection is established reflect initialization, not steady-state.

The `warmup_s` parameter discards early samples. This block discards the first 15 seconds and then collects 120 seconds of data:

```toon
baseline:
  method: percentile
  warmup_s: 15.0
  duration_s: 120.0
  interval_s: 2.0
```

With `warmup_s: 15` and `interval_s: 2`, the first 8 samples are discarded. The statistical baseline is computed from the remaining samples only.

This is especially important for:
- Cold-start systems that JIT-compile on first use
- Connection-pooled databases that initialize on first query
- CDN-backed services where DNS changes propagate gradually

---

## Anomaly Detection: Don't Run Chaos on a Sick System

The baseline engine checks each probe for these signs of a sick system:

```
High variance:      coefficient_of_variation > 0.5 (50%)
Extreme range:      max - min > 10 × median
Insufficient data:  fewer than 5 samples
```

Times that all lie within 10 ms of each other are never marked: such a difference comes from the machine that measures.

If any of these conditions are true, the engine flags the baseline instead of trusting it: the journal's baseline result records `anomaly_detected: true` with each reason in `anomalies`, `tumult run` prints the reason, and the OTel span `resilience.baseline` carries an `anomaly.detected` event with the reason and the coefficient of variation:

```
anomaly.detected
  baseline.anomaly.reason: "probe 'latency-probe': high variance: coefficient of variation 0.73 exceeds 0.50"
  baseline.anomaly.cv: 0.73
```

Running a chaos experiment on an already-degraded system produces meaningless results. The baseline anomaly check is a guardrail against this mistake; when you see the flag, look at the system first, then run again. The flag does not stop the run.

---

## Baseline in the Journal: Phase 1 Evidence

The derived baseline is recorded in the journal as Phase 1 evidence. Here is what it looks like for a latency probe with mean_stddev method:

```toon
baseline_result:
  started_at_ns: 1705327391000000000
  ended_at_ns: 1705327511000000000
  duration_s: 120.0
  warmup_s: 15.0
  samples: 60
  interval_s: 2.0
  method: mean_stddev
  sigma: 2.0
  source: live
  anomaly_detected: false
  probes[1]{name,mean,stddev,p50,p95,p99,min,max,error_rate,samples,derived_lower,derived_upper}:
    latency-probe,45.2,3.8,44.0,52.3,58.7,38.1,61.4,0.0,60,37.6,52.8
```

This is permanent evidence in the journal. An auditor or engineer can see exactly what the system's normal operating parameters were on the day the experiment ran, and check the tolerances of the file against measured data.

---

## A complete experiment with a baseline

Here is a production-grade experiment that uses the mean_stddev baseline for a database query latency probe:

```toon
title: Database primary kill validates connection failover
description: Measure database query latency baseline, kill primary connections, and verify recovery.

tags[3]: database, postgresql, resilience

configuration:
  db_host:
    type: env
    key: DATABASE_HOST

estimate:
  expected_outcome: recovered
  expected_recovery_s: 20.0
  expected_degradation: severe
  expected_data_loss: false
  confidence: high

baseline:
  duration_s: 120.0
  warmup_s: 15.0
  interval_s: 2.0
  method: mean_stddev
  sigma: 2.0
  confidence: 0.95

steady_state_hypothesis:
  title: Database query latency is normal
  probes[1]:
    - name: query-latency
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "start=$(date +%s%N); psql -tAc 'SELECT 1' >/dev/null; echo $(( ($(date +%s%N) - start) / 1000000 ))"
        env:
          PGHOST: ${config.db_host}
          PGUSER: tumult
          PGDATABASE: payments
        timeout_s: 10.0
      tolerance:
        type: range
        from: 0
        to: 9999

method[1]:
  - name: kill-primary-connections
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: kill-connections
      arguments:
        pg_database: payments
    pause_after_s: 5.0

rollbacks[1]:
  - name: wait-for-reconnect
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: ready
      arguments:
        pg_host: localhost
      timeout_s: 10.0
```

The wide `0–9999` tolerance on `query-latency` is a start. After the first run, read the derived bounds in the journal and write them in the file, such as `from: 38` and `to: 53`. From then on, a run fails when the latency does not come back to normal.

After this experiment runs, the journal contains:
- The measured baseline of `query-latency`, with its derived bounds (e.g., `[38, 53]`)
- What the probe read during the fault
- The recovery time (how long until the probe held its written tolerance again)

---

## Baseline Mode Options

When running experiments, you can control baseline behavior:

```bash
# Measure the baseline, inject the fault, measure recovery (the default)
tumult run experiment.toon --baseline-mode full

# Do not measure a baseline
tumult run experiment.toon --baseline-mode skip

# Read the probes once, without a fault
tumult run experiment.toon --baseline-mode only
```

`--baseline-mode only` reads each probe one time and stores no run. Use it to see that the probes work before you run the full experiment. It takes no samples over time, so it derives no bounds.

---

*Try Tumult at [tumult.rs](https://tumult.rs)*

*Next in the series: [Part 9; Compliance as Code →](./09-regulatory-compliance.md)*
