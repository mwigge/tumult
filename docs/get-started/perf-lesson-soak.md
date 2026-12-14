---
title: Find a leak with a soak
parent: The performance lab
grand_parent: Get started
nav_order: 3
summary: "Run a 60 second soak on a build that slows a little with each checkout, and read the drift"
---

# Find a leak with a soak

The third lesson of [the performance lab](performance-lab.md). Four users
buy for 60 seconds on build 1.3.0, which slows 1 ms for every 2000
checkouts. A short test misses a leak like this; a soak finds it.

You need the lesson [Find the slow tail with p99](perf-lesson-tail.md)
done.

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Find a leak with a soak**. The
run promises p95 at most 50 ms, and a p95 that grows at most 10 % from the
first windows to the last.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-soak.png, the
lesson with its two promises. -->

## 2. Predict

Under **Predict first**: after 60 seconds, which promise breaks? Choose
one.

## 3. Run the lesson

Select **Run the lesson**. It takes a little over a minute.

## 4. Read the windows

**p95 of each window** has 30 bars, one for each 2 seconds. They grow
slowly from left to right: about 20 ms at the start, about 25 ms at the
end. The p95 of the whole run is about 23 ms.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-soak-windows.png,
the 30 windows of the soak, growing to the right. -->

## 5. Read the promises and the checks

**The promises, judged** marks p95 at most 50 ms met: the whole run looks
fine. The growth of p95, the drift, is about 20 %, and breaks its promise
of 10 %. The drift compares the last quarter of the windows with the
first, so it sees what one number for the whole run hides. **Journal
checks** expects the drift breached and the run deviated.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-soak-checks.png,
the promises and the journal checks. -->

## 6. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. Its status
there is deviated, as in the journal. The windows stay in the journal of
the run, which **Tumult journal** downloads from the lesson page.

## Next

Select **Next lesson: Find the capacity of the shop**, or read
[Find the capacity of the shop](perf-lesson-saturation.md).
