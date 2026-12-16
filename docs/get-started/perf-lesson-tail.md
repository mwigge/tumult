---
title: Find the slow tail with p99
parent: The performance lab
grand_parent: Learn labs
nav_order: 2
summary: "Run the baseline load on a build where 1 checkout in 50 is slow, and see only p99 move"
---

# Find the slow tail with p99

The second lesson of [the performance lab](performance-lab.md). The load
of the baseline runs on build 1.1.1, where 1 checkout in 50 takes 400 ms.
You see which number shows the slow ones.

You need the lesson [Measure a baseline](perf-lesson-baseline.md) done.

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Find the slow tail with p99**.
The run promises p50 and p95 at most 50 ms, and p99 at most 200 ms.

![The lesson Find the slow tail with p99 with its three promises](../images/3.0/screenshots/perf-tail.png)

## 2. Predict

Under **Predict first**: which number grows, p50, p95 or p99? Choose one.

## 3. Run the lesson

Select **Run the lesson**. The run sets the shop to build 1.1.1 for 30
seconds, and puts build 1.0.0 back when it ends.

## 4. Read the numbers

| Number | Baseline | This run |
|---|---|---|
| p50 | 20 ms | 20 ms |
| p95 | 20 ms | 20 ms |
| p99 | 21 ms | 400 ms |
| Throughput | 200 a second | 130 a second |

2 checkouts in 100 are slow. p95 is the time 95 in 100 stay under, so it
does not see them. p99 does. Throughput drops too: a user that waits
400 ms buys nothing in that time.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-tail-numbers.png,
the numbers of the run, p99 near 400 ms. -->

## 5. Read the promises and the checks

**The promises, judged** marks p50 and p95 met, and p99 breached. The p99
promise is blocking, so Tumult marks the run deviated. **Journal checks**
expects exactly that, and the panel says **Lesson done**.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-tail-checks.png,
the promises and the journal checks. -->

## 6. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. Its status
there is deviated, as in the journal.

## Next

Select **Next lesson: Find a leak with a soak**, or read
[Find a leak with a soak](perf-lesson-soak.md).
