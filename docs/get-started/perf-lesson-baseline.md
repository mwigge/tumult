---
title: Measure a baseline
parent: The performance lab
grand_parent: Get started
nav_order: 1
summary: "Run four users against the shop for 30 seconds and read throughput, p50, p95, p99 and errors"
---

# Measure a baseline

The first lesson of [the performance lab](performance-lab.md). Four users
buy in the shop for 30 seconds on build 1.0.0, and you read the numbers of
one steady run. The next lessons compare with them.

You need the demo stack: run `make demo` (see
[Open the learn labs](open-the-learn-labs.md)).

## 1. Open the lesson

Open <http://localhost:8088/perf/>. **Measure a baseline** is selected: it
is the one lesson that is open. The other four say **Locked** and what to
finish first.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-lab.png, the
performance lab with its five lessons, the first one open. -->

## 2. Read what the run promises

Under **What the run promises** the lesson lists the objectives Tumult
judges on the run: p95 at most 50 ms, at most 1 % failed checkouts, and at
least 100 checkouts a second.

## 3. Predict

Under **Predict first**, answer the question: about how many checkouts a
second does the shop serve? **Run the lesson** stays off until you choose.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-predict.png, the
lesson with its promises and the question. -->

## 4. Run the lesson

Select **Run the lesson**. The run sets the shop to build 1.0.0, and oha
sends checkouts for 30 seconds. The steps **Set the build**, **Under load**
and **Read the journal** show how far it is.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-run.png, the run
under load, with your prediction. -->

## 5. Read the numbers

When the run ends, the run panel shows:

| Number | About |
|---|---|
| Throughput | 200 checkouts a second |
| p50, p95, p99 | 20 ms each |
| Failed | 0 % |
| Checkouts | 5,900 |

Each user waits 20 ms for a checkout and then buys again, so 4 users make
about 200 a second: users = throughput x time (Little's law). **Your
prediction** says whether you were right, and why.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-numbers.png, the
numbers of the run. -->

## 6. Read the windows and the checks

**p95 of each window** has a bar for each 2 second window. They are all
the same height: the shop is steady. **The promises, judged** marks each
promise met. **Journal checks** lists each check of the lesson on the
Tumult journal; when all pass, the panel says **Lesson done**.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-checks.png, the
windows, the promises and the journal checks. -->

## 7. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. The run is
in the environment `lab`, under Tumult Learning Lab. **Open the Performance
page** opens the page of Krönika that compares the builds of the shop.

## Next

Select **Next lesson: Find the slow tail with p99**, or read
[Find the slow tail with p99](perf-lesson-tail.md).
