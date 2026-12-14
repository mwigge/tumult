---
title: RTO and RPO in depth
parent: The DR lab
grand_parent: Get started
nav_order: 2
summary: "Restore the orders database after a wait, and read from the run how Tumult measured the RTO and the RPO"
---

# RTO and RPO in depth

The second lesson of [the DR lab](dr-lab.md). It runs the restore of the
first lesson with targets of its own: an RTO of 20 seconds and an RPO of
10 seconds. After the loss, the lesson waits 6 seconds before the
restore, as a team that must first notice the loss. You read, step by
step, how Tumult measured the RTO and the RPO.

You need the lesson [Back up and restore](dr-lesson-backup-restore.md)
done.

## 1. Open the lesson

On <http://localhost:8088/dr/>, select **RTO and RPO in depth**. Under
the title the page shows **RTO target 20 s** and **RPO target 10 s**.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-rto-rpo.png, the
lesson with its targets. -->

## 2. Read what the run does

**What the run does** lists seven steps. They are the steps of the first
lesson, with one more before the restore: **Notice the loss**, a wait of
6 seconds. **What the run promises** names the two targets.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-rto-rpo-steps.png,
the seven steps and the two promises. -->

## 3. Predict

Under **Predict first**, answer the question: what does the RTO measure?
Choose one answer. **Run the lesson** stays off until you choose.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-rto-rpo-predict.png,
the question of the lesson. -->

## 4. Run the lesson

Select **Run the lesson**. The run takes about half a minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-rto-rpo-run.png,
the run going on. -->

## 5. Read how Tumult measured it

When the run ends, **How Tumult measured it** lists each step with the
second it started and how long it took. Two lines in it are reads of the
orders app:

| Line | What it means |
|---|---|
| The first read that failed | The RTO clock starts |
| The first read that passed again | The RTO clock stops |

The RTO is the time between the two lines: about 7 to 9 seconds. The
6 seconds of **Notice the loss** are inside it, and so is the restore.
The clock starts when the orders app takes no orders, not when someone
starts to fix it.

The RPO is the newest marker the run wrote, minus the newest marker the
restored database holds: about 4 seconds, the writes after the backup.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-rto-rpo-timeline.png,
the steps of the run and the two reads of the RTO clock. -->

## 6. Read the promises, the checks and the auditor

**The promises, judged** marks the RTO and the RPO met. **Journal
checks** says the run completed, the orders app took orders again, the
RTO was at least 5 seconds, so the wait counted, and the restore lost the
writes after the backup. **What an auditor reads** says what this test
shows as evidence.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-rto-rpo-checks.png,
the promises, the checks and what an auditor reads. -->

## Next

Select **Next lesson: A missed target**, or read
[A missed target](dr-lesson-missed-target.md).
