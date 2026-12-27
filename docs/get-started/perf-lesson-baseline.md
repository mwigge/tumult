---
title: Measure a baseline
parent: The performance lab
grand_parent: Learn labs
nav_order: 1
summary: "Run four users against the shop for 30 seconds and read throughput, p50, p95, p99 and errors"
---

# Measure a baseline

The first lesson of [the performance lab](performance-lab.md). Four users
buy in the shop for 30 seconds on build 1.0.0, and you read the numbers of
one steady run. The next lessons compare with them.

```mermaid
flowchart LR
  accTitle: The baseline run of the performance lab
  accDescr: Four users buy in the shop on build 1.0.0 for 30 seconds. The run gives throughput, p50, p95, p99 and errors. Tumult judges three objectives on them: p95 at most 50 ms, at most 1 % failed checkouts, and at least 100 checkouts a second.
  users["4 users<br/>30 seconds"] --> shop["The shop<br/>build 1.0.0"]
  shop --> numbers["Throughput, p50,<br/>p95, p99, errors"]
  numbers --> judge["Objectives<br/>p95 at most 50 ms<br/>at most 1 % failed<br/>at least 100 a second"]
```

You need the demo stack: run `make demo` (see
[Your first hour with Tumult](first-hour.md#1-start-the-stack)).

## 1. Open the lesson

Open <http://localhost:8088/perf/>. **Measure a baseline** is selected: it
is the one lesson that is open. The other seven say **Locked** and what to
finish first.

![The performance lab with its eight lessons, the first one open and the others locked](../images/3.0/screenshots/perf-lab.png)

## 2. Read what the run promises

Under **What the run promises** the lesson lists the objectives Tumult
judges on the run: p95 at most 50 ms, at most 1 % failed checkouts, and at
least 100 checkouts a second.

## 3. Predict

Under **Predict first**, answer the question: about how many checkouts a
second does the shop serve? **Run the lesson** stays off until you choose.

![The lesson Measure a baseline with its promises and the question, About 200 chosen](../images/3.0/screenshots/perf-predict.png)

## 4. Run the lesson

Select **Run the lesson**. The run sets the shop to build 1.0.0, and oha
sends checkouts for 30 seconds. The steps **Set the build**, **Under load**
and **Read the journal** show how far it is.

![The run going on, with your prediction](../images/3.0/screenshots/perf-run.png)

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

![The numbers of the run: 197 checkouts a second, p50, p95 and p99 near 20 ms, no failed checkouts](../images/3.0/screenshots/perf-numbers.png)

## 6. Read the windows and the checks

**p95 of each window** has a bar for each 2 second window. They are all
the same height: the shop is steady. **The promises, judged** marks each
promise met. **Journal checks** lists each check of the lesson on the
Tumult journal; when all pass, the panel says **Lesson done**.

![The run panel with the windows, the promises met and the journal checks passed](../images/3.0/screenshots/perf-checks.png)

## 7. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. The run is
in the environment `lab`, under Tumult Learning Lab. **Open the Performance
page** opens the page of Krönika that compares the builds of the shop.

## Next

Select **Next lesson: Find the slow tail with p99**, or read
[Find the slow tail with p99](perf-lesson-tail.md).
