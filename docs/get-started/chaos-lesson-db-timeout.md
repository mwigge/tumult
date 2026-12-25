---
title: Database timeout
parent: The chaos lab
grand_parent: Learn labs
nav_order: 4
summary: "Make the database of the teaching API slow until it times out, and see a slow dependency use up time before it fails"
---

# Database timeout

Lesson 4 of [the chaos lab](chaos-lab.md). A slow dependency uses up time before it fails: timeout budgets and isolation.

## What you get

- A run with three phases: **Baseline**, **Fault active** and
  **Recovery**.
- Your prediction, judged by Tumult, the journal checks and the SLO check
  of the teaching API.
- The run saved in Krönika, for Tumult Learning Lab.

## Before you start

- You did [Unavailable cache](chaos-lesson-cache.md). This lesson works the same way.
- The demo stack is up, and <http://localhost:8088/chaos/> is open.

## The steps

1. Select **Database timeout**.
2. Read the hypothesis: each sampled request succeeds, and the p95 stays
   at or below 200 ms.
3. Choose your prediction: **It holds: every request succeeds within
   200 ms.** or **It breaks while the fault is on.**
4. Tick **I understand this changes only the bundled sandbox**.
5. Select **Run experiment**. A run takes less than a minute.

![The run of the lesson Database timeout with its three phases](../images/3.1.2/screenshots/chaos-db-timeout-run.png)

## What you see

The teaching API waits about 600 ms, then answers HTTP 503. The database is simulated in the app.

The requests of the fault window are slow and then fail. This breaks both parts of the hypothesis: the time and the success.

![The verdict of the lesson Database timeout, your prediction and the journal checks](../images/3.1.2/screenshots/chaos-db-timeout-verdict.png)

The rest is as in lesson 1. **Your prediction** says **Right** or **Not
this time**. **Journal checks** lists each check with pass or fail.
**Saved in Krönika** links to the run.

## What to learn from it

Which timeout should expire first: the one of the caller, or the one of the database? A timeout budget says how long each part may wait.

## What next

This is the last lesson of the chaos lab. Select **Back to all labs**.

- Break something of your own: [Your own server](your-own-server.md).
- Put a small shop under load: [The performance lab](performance-lab.md).
- Set the lab back to its start: [Reset a lab](reset-a-lab.md).
- Go further: change a copy of the target and run the same lesson again.
  Try a cache fallback, a bounded retry, a timeout budget or a circuit
  breaker, and look at what each costs. The
  [learning guide](https://github.com/mwigge/tumult/blob/main/chaos-lab/docs/learning-guide.md)
  says how.
