---
title: The performance lab
parent: Learn labs
nav_order: 4
has_children: true
summary: "Put a small shop under load with oha, and learn to read throughput, p95, p99, capacity, a fault, a regression between builds and the DORA evidence of your runs"
---

# The performance lab

The performance lab is a lab of the labs shell, at
<http://localhost:8088/perf/>. Each lesson sends checkouts to a small shop
with oha, and Tumult judges the run on its journal. You predict the result
first, then read the numbers. The last lesson runs nothing: you read your
runs as DORA evidence in Krönika.

```mermaid
flowchart LR
  accTitle: One lesson of the performance lab
  accDescr: The lesson sets the build of the shop. You predict the result. oha sends checkouts to the shop for 30 or 60 seconds. Tumult writes the journal, and the lab judges the lesson on it. The run is saved in Krönika, on the Performance page of the shop.
  build["Set the build<br/>of the shop"] --> predict["Predict"]
  predict --> load["oha sends checkouts<br/>to the shop"]
  load --> journal["Tumult journal"]
  journal --> checks["Journal checks"]
  journal --> kronika["Krönika<br/>Performance page"]
```

The shop is a teaching target, not a real shop. It has 8 workers and a
queue of 32, and each checkout of build 1.0.0 takes 20 ms. Its times are
waits, not work, so a slow laptop changes them little. Each lesson
switches the shop to the build it needs, and puts it back when it ends.

## The lessons

Do them in their order: each lesson opens once the one before it is done.

| Lesson | What you learn | Time |
|---|---|---|
| [Measure a baseline](perf-lesson-baseline.md) | Throughput, p50, p95, p99 and the error rate of one steady run | 1 minute |
| [Find the slow tail with p99](perf-lesson-tail.md) | The median and p95 hide a slow tail; p99 shows it | 1 minute |
| [Find a leak with a soak](perf-lesson-soak.md) | A soak compares its first and last windows, and the drift shows a leak | 2 minutes |
| [Find the capacity of the shop](perf-lesson-saturation.md) | Past its capacity a service serves no more; each user waits longer | 1 minute |
| [Load the shop during a fault](perf-lesson-fault.md) | Spare workers absorb a fault until they run out | 1 minute |
| [Catch a regression between builds](perf-lesson-regression.md) | A build can keep every promise and still be slower; `tumult perf` compares two builds | 1 minute |
| [Set an SLO and spend its budget](perf-lesson-slo.md) | Pick the journey users care about, find its SLI with RED, and see a load past the queue spend the error budget | 3 minutes |
| [Read your runs as DORA evidence](perf-lesson-art9.md) | Which runs count for RTS 2024/1774 Art. 9, and why a failed test still counts | 5 minutes |

## Before you start

You need the demo stack of [Your first hour with Tumult](first-hour.md#1-start-the-stack):
`make demo` starts it. Open <http://localhost:8088/perf/>. The box
**Your lab** says which Tumult runs the lab, and which build the shop runs
with how many workers.

If it says the shop does not answer, run `make demo` again: it starts
what is not running.

## What a run gives you

| Part of the page | What it shows |
|---|---|
| The numbers | Throughput, p50, p95, p99, the share of failed checkouts and the number of checkouts |
| p95 of each window | One bar for each 2 second window of the load |
| The promises, judged | Each objective of the experiment, met or breached, with what the run measured |
| The SLO lab-checkout-availability | What the run did to the SLO of the shop, from `tumult slo check`: met, missed or nothing to judge, in words, with the command |
| Two builds, side by side | In the regression lesson: the p95 of the baseline and of the new build, and the verdict of `tumult perf` in words |
| Your prediction | What you predicted, the answer and why |
| Journal checks | Each check of the lesson, on a fact of the Tumult journal |
| Saved in Krönika | The link to the run in Krönika, and to the Performance page of the shop |

One run goes on at a time, in any lab of the shell. Each run is saved in
Krönika, in the environment `lab`, under Tumult Learning Lab: see
[See your lab runs in Krönika](see-lab-runs-in-kronika.md).
