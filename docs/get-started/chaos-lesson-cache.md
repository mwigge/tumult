---
title: Unavailable cache
parent: The chaos lab
grand_parent: Learn labs
nav_order: 3
summary: "Make the cache of the teaching API unavailable, and see how a service couples to what it depends on"
---

# Unavailable cache

Lesson 3 of [the chaos lab](chaos-lab.md). How a service couples to what it depends on, and when graceful degradation could help.

## What you get

- A run with three phases: **Baseline**, **Fault active** and
  **Recovery**.
- Your prediction, judged by Tumult, the journal checks and the SLO check
  of the teaching API.
- The run saved in Krönika, for Tumult Learning Lab.

## Before you start

- You did [HTTP failures](chaos-lesson-http-errors.md). This lesson works the same way.
- The demo stack is up, and <http://localhost:8088/chaos/> is open.

## The steps

1. Select **Unavailable cache**.
2. Read the hypothesis: each sampled request succeeds, and the p95 stays
   at or below 200 ms.
3. Choose your prediction: **It holds: every request succeeds within
   200 ms.** or **It breaks while the fault is on.**
4. Tick **I understand this changes only the bundled sandbox**.
5. Select **Run experiment**. A run takes less than a minute.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/chaos-cache-run.png,
the run of the lesson Unavailable cache with its three phases. -->

## What you see

The teaching API acts as if its cache does not answer, and fails the request. The cache is simulated in the app: there is no real Redis to break.

The requests of the fault window fail. The service has no fallback, so a lost cache is a lost answer.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/chaos-cache-verdict.png,
the verdict of the lesson Unavailable cache, your prediction and the journal checks. -->

The rest is as in lesson 1. **Your prediction** says **Right** or **Not
this time**. **Journal checks** lists each check with pass or fail.
**Saved in Krönika** links to the run.

## What to learn from it

What should the service do without its cache: serve without it, serve old data, or fail clearly? Each choice has a cost.

## What next

Select **Next lesson: Database timeout**, and follow
[Database timeout](chaos-lesson-db-timeout.md).
