---
title: Load the shop during a fault
parent: The performance lab
grand_parent: Get started
nav_order: 5
summary: "Lose 6 of 8 workers while 4 users buy, and see the spare capacity run out"
---

# Load the shop during a fault

The last lesson of [the performance lab](performance-lab.md). Four users
buy for 30 seconds on build 1.0.0. After 6 seconds the shop loses 6 of its
8 workers for 20 seconds, then gets them back. You see what spare capacity
does for a fault, and when it runs out.

You need the lesson [Find the capacity of the shop](perf-lesson-saturation.md)
done.

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Load the shop during a fault**.
The run promises p95 at most 25 ms, and at most 1 % failed checkouts.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-fault.png, the
lesson with its promises. -->

## 2. Predict

Under **Predict first**: 4 users buy while the shop loses 6 of its 8
workers. What happens? Choose one.

## 3. Run the lesson

Select **Run the lesson**. The experiment sets the fault itself, at the
sixth second, and ends it in its rollback. When the run ends, the lab ends
any fault that is left.

## 4. Read the windows

**p95 of each window** shows three parts: about 20 ms before the fault,
about 40 ms for the 10 windows of the fault, and 20 ms again after it.
The windows of the fault are in the other colour: they are over the 25 ms
the run promises.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-fault-windows.png,
the windows of the run, a step up for the fault and down again. -->

4 users need 4 workers. With 2 workers left, each checkout waits for one
ahead of it: 20 ms more. Had the shop lost 4 workers, each user would
still have one, and nothing would show: that is spare capacity.

## 5. Read the promises and the checks

**The promises, judged** marks p95 breached, at about 30 ms for the whole
run, and the errors met: the queue held the users, so no checkout failed.
**Journal checks** expects that, the shop healthy after the run, and a
rollback that worked. The panel says **Lesson done**.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-fault-checks.png,
the promises and the journal checks. -->

## 6. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. Its kind is
robustness: a load and a fault in one run.

## Next

This was the last lesson: **Back to all labs** takes you to the labs
shell. Open your runs in Krönika as `learner`, the user that sees the
labs only: [See your lab runs in Krönika](see-lab-runs-in-kronika.md).
