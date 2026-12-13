---
title: Find the capacity of the shop
parent: The performance lab
grand_parent: Get started
nav_order: 4
summary: "Run 32 users against 8 workers and see throughput stop at the capacity while each checkout waits longer"
---

# Find the capacity of the shop

The fourth lesson of [the performance lab](performance-lab.md). 32 users
buy for 30 seconds on build 1.0.0: four times the 8 workers of the shop.
You see where the shop stops serving more.

```mermaid
flowchart LR
  accTitle: Where the users of the lesson wait
  accDescr: 32 users send checkouts. 8 workers serve them, 20 ms each, so at most 400 a second. The other 24 users wait in the queue, which holds 32. A user past the queue gets 503 at once.
  users["32 users"] --> queue["Queue<br/>holds 32"]
  queue --> workers["8 workers<br/>20 ms each"]
  workers --> served["At most 400<br/>checkouts a second"]
```

You need the lesson [Find a leak with a soak](perf-lesson-soak.md) done.

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Find the capacity of the shop**.
The run promises at least 300 checkouts a second, p95 at most 50 ms, and at
most 1 % failed checkouts.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-saturation.png,
the lesson with its promises. -->

## 2. Predict

Under **Predict first**: what do 32 users get? Choose one.

## 3. Run the lesson

Select **Run the lesson**. The run sets the shop to build 1.0.0 and sends
32 users for 30 seconds.

## 4. Read the numbers

| Number | 4 users (baseline) | 32 users |
|---|---|---|
| Throughput | 200 a second | 390 a second |
| p95 | 20 ms | 80 ms |
| Failed | 0 % | 0 % |

8 workers at 20 ms serve at most 400 checkouts a second, the capacity of
the shop. 8 times the users gave twice the throughput, and no more. The
other users wait in the queue: 32 users / 400 a second = 80 ms for each
checkout.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-saturation-numbers.png,
the numbers of the run, near 400 a second and 80 ms. -->

## 5. Read the windows and the checks

Each bar of **p95 of each window** is over the p95 of 50 ms the run
promises, so each is in the other colour. **The promises, judged** marks
the capacity met, p95 breached and the errors met: the shop was slow, not
down. **Journal checks** expects that, and a throughput of at most 440 a
second.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-saturation-checks.png,
the windows over the promise, and the checks. -->

Past 40 users the queue is full, and the shop answers 503 at once. That is
how a service sheds load.

## 6. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. This run
names no version, so the **Performance page** does not take it as a
baseline of build 1.0.0: it is another load.

## Next

Select **Next lesson: Load the shop during a fault**, or read
[Load the shop during a fault](perf-lesson-fault.md).
