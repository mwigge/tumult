---
title: A missed target
parent: The DR lab
grand_parent: Learn labs
nav_order: 3
summary: "Restore a backup that is older than the RPO allows, and read the miss as Tumult and an auditor read it"
---

# A missed target

The third lesson of [the DR lab](dr-lab.md). It runs the restore of the
second lesson with the same targets, an RTO of 20 seconds and an RPO of
10 seconds. This time the orders go on for 15 seconds after the backup,
so the backup is older than the RPO allows. The run misses its target on
purpose. You read the miss in plain words, and what an auditor reads
from it.

You need the lesson [RTO and RPO in depth](dr-lesson-rto-rpo.md) done.

## 1. Open the lesson

On <http://localhost:8088/dr/>, select **A missed target**. **What the
run does** lists the steps of the second lesson. The orders after the
backup now go on for 15 seconds.

![The lesson A missed target with its steps and its targets](../images/3.0/screenshots/dr-missed.png)

## 2. Predict

Under **Predict first**, answer the question: the restore works and the
orders app comes back in time, so what does Tumult say of the run?
Choose one answer.

![The question of the lesson, what Tumult says of the run, with one answer chosen](../images/3.0/screenshots/dr-missed-predict.png)

## 3. Run the lesson

Select **Run the lesson**. The run takes less than a minute.

![The run of A missed target going on](../images/3.0/screenshots/dr-missed-run.png)

## 4. Read the miss

When the run ends, the page says **Tumult status: deviated**.

| Number | About |
|---|---|
| RTO | About 7 to 9 seconds, target 20 seconds: met |
| RPO | About 15 seconds, target 10 seconds: breached |

**The promises, judged** marks the RTO met and the RPO breached. **The
target the run missed** says it in plain words: the run lost more
seconds of orders than the target allows. The restore worked. The
backup was too old. The RPO promise is blocking, so Tumult marks the run
deviated.

![The promises with the RPO breached and the target the run missed in plain words](../images/3.0/screenshots/dr-missed-result.png)

## 5. Read the checks and what an auditor reads

**Journal checks** expects the miss: the run is deviated, the orders app
took orders again, the RTO is met, and the RPO is breached by more than
a second. When all pass, the panel says **Lesson done**. The lesson is
done because the run missed its target as the lesson said it would.

**What an auditor reads** explains the run as evidence. A test that
misses its target is no failure to hide. DORA Art. 12(6) asks for RTO
and RPO targets that are met, and this run shows the RPO is not. Art.
24(5) asks you to fix what a test finds, for example to back up more
often, and to test again.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-missed-auditor.png,
the journal checks and what an auditor reads. -->

## 6. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. Its
status there is deviated, as in the journal. **Open the DR page** shows
the run as a DR test of the orders app with the verdict breached.

![The panel Saved in Krönika with its links to the run and to the DR page](../images/3.0/screenshots/dr-missed-saved.png)

## Next

Select **Next lesson: A planned switchover**, or read
[A planned switchover](dr-lesson-switchover.md).
