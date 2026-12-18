---
title: Slow responses
parent: The chaos lab
grand_parent: Learn labs
nav_order: 1
summary: "Add 400 ms to each answer of a small API, predict what it does to the objective, and compare with what Tumult measured"
---

# Slow responses

The first lesson of [the chaos lab](chaos-lab.md). A service can answer
HTTP 200 and still break a latency objective. You predict what 400 ms more
on each answer does, run it, and compare.

```mermaid
flowchart LR
  accTitle: The five steps of a chaos lesson
  accDescr: Predict what the fault does. The lab measures a baseline, turns the fault on, measures again, and turns it off for the recovery. Then you compare the result with your prediction.
  predict["Predict"] --> baseline["Baseline"]
  baseline --> fault["Fault active"]
  fault --> recovery["Recovery"]
  recovery --> compare["Compare"]
```

## What you get

- A run with three phases: **Baseline**, **Fault active** and
  **Recovery**.
- Your prediction, judged by Tumult.
- The SLO check of the teaching API, and the run saved in Krönika.

## Before you start

- The demo stack is up: `make demo`. See
  [Your first hour with Tumult](first-hour.md#1-start-the-stack).
- The hypothesis of every lesson: each sampled request succeeds, and the
  p95 stays at or below 200 ms.

## The steps

1. Open <http://localhost:8088/chaos/>. The **Your lab** box says which
   Tumult runs the lab and whether its small API is ready.

   ![The chaos lab with its four lesson cards and the progress of each](../images/3.0/screenshots/labs-chaos.png)

2. Select **Slow responses**.
3. Read the hypothesis. Then choose your prediction: **It holds: every
   request succeeds within 200 ms.** or **It breaks while the fault is
   on.**
4. Tick **I understand this changes only the bundled sandbox**.
5. Select **Run experiment**. It waits until you made a prediction.

   ![The lesson with the two predictions and the run button](../images/3.0/screenshots/labs-chaos-predict.png)

The run panel follows the baseline, the fault and the recovery. Each phase
sends eight requests. A run takes less than a minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-run.png, a
run of the lesson with its three phases. -->

## What you see

**The verdict.** `deviated`: the objective broke while the fault was on,
and baseline and recovery held. That is the result to expect. `held`
means every phase met the objective. `inconclusive` means the lab could
not compare, for example because the baseline was already slow.

**Your prediction.** The lab saved it in the experiment as its `estimate`
block, and Tumult judged it:

- **Right**: the run measured what you predicted.
- **Not this time**: the run measured another outcome. Compare the fault
  window with your prediction.
- **Not judged**: the run stopped before Tumult could judge it.

![The verdict of the run with your prediction next to it](../images/3.0/screenshots/labs-chaos-prediction.png)

**Journal checks.** Each check of the lesson reads one fact from the
Tumult journal, with pass or fail. Every lesson checks the status, that
the baseline held before the fault, and that both rollback steps ran with
no failure.

**The SLO.** **The SLO lab-teaching-api-availability** says what the run
did to the SLO of the teaching API, from `tumult slo check` on
`chaos-lab/agent/slos/teaching-api.slo.yaml`. A fault misses the SLO on
purpose. The checks decide whether the lesson is done.

![The journal checks of the run](../images/3.0/screenshots/labs-chaos-checks.png)

**Saved in Krönika** links to the run. Its name starts with `lab `, and it
counts for Tumult Learning Lab. **Export evidence** and **Tumult journal**
download the run.

## What to learn from it

Latency went over 200 ms while every request still said 200. A success
status is not enough: users feel the wait. Ask yourself: why is a success
status not enough for this service?

Eight requests a phase make a mechanism visible. They do not measure a
production p95.

## What next

Select **Next lesson: HTTP failures**, and follow
[HTTP failures](chaos-lesson-http-errors.md).
