---
title: HTTP failures
parent: The chaos lab
grand_parent: Learn labs
nav_order: 2
summary: "Make the teaching API answer HTTP 503 during the fault, and see that a fast failure is still a failure"
---

# HTTP failures

Lesson 2 of [the chaos lab](chaos-lab.md). Fast failures are still failures. Compare availability with latency.

## What you get

- A run with three phases: **Baseline**, **Fault active** and
  **Recovery**.
- Your prediction, judged by Tumult, the journal checks and the SLO check
  of the teaching API.
- The run saved in Krönika, for Tumult Learning Lab.

## Before you start

- You did [Slow responses](chaos-lesson-slow.md). This lesson works the same way.
- The demo stack is up, and <http://localhost:8088/chaos/> is open.

## The steps

1. Select **HTTP failures**.
2. Read the hypothesis: each sampled request succeeds, and the p95 stays
   at or below 200 ms.
3. Choose your prediction: **It holds: every request succeeds within
   200 ms.** or **It breaks while the fault is on.**
4. Tick **I understand this changes only the bundled sandbox**.
5. Select **Run experiment**. A run takes less than a minute.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/chaos-http-errors-run.png,
the run of the lesson HTTP failures with its three phases. -->

## What you see

The teaching API answers HTTP 503 while the fault is on. The answers are fast.

The requests of the fault window fail, fast. The p95 can stay low: the API answers at once, with an error.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/chaos-http-errors-verdict.png,
the verdict of the lesson HTTP failures, your prediction and the journal checks. -->

The rest is as in lesson 1. **Your prediction** says **Right** or **Not
this time**. **Journal checks** lists each check with pass or fail.
**Saved in Krönika** links to the run.

## What to learn from it

A dashboard that shows only latency would miss this outage. How would you see it? With an availability SLI: requests that did not fail, of all requests.

## What next

Select **Next lesson: Unavailable cache**, and follow
[Unavailable cache](chaos-lesson-cache.md).
