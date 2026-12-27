---
title: Back up and restore
parent: The DR lab
grand_parent: Learn labs
nav_order: 1
summary: "Back up the orders database, lose it, restore it, and read the RTO and the RPO of the restore"
---

# Back up and restore

The first lesson of [the DR lab](dr-lab.md). Tumult backs up the orders
database, writes for 4 more seconds, loses the database and restores the
backup, while the orders app goes on trying to write. You read how long
the orders app took no orders, the RTO, and which data the restore lost,
the RPO.

You need the demo stack: run `make demo` (see
[Your first hour with Tumult](first-hour.md#1-start-the-stack)).

## 1. Open the lesson

Open <http://localhost:8088/dr/>. **Back up and restore** is selected.
The box **Your lab** says **The primary takes writes** and **The orders
app writes to lab-pg-primary:5432**.

![The DR lab with the box Your lab: the primary takes writes and the orders app writes to it](../images/3.0/screenshots/dr-lab.png)

## 2. Read what the run does and promises

**What the run does** lists the six steps: write markers, back up the
database, write markers for 4 more seconds, lose the database, wait until
the orders app takes no orders, and restore the backup. **What the run
promises** names the two targets: an RTO of at most 30 seconds and an RPO
of at most 10 seconds.

![The six steps and the two promises of the lesson Back up and restore](../images/3.0/screenshots/dr-steps.png)

## 3. Predict

Under **Predict first**, answer the question: which orders does the
restore lose? **Run the lesson** stays off until you choose.

![The question of the lesson, which orders does the restore lose, with one answer chosen](../images/3.0/screenshots/dr-predict.png)

## 4. Run the lesson

Select **Run the lesson**. The steps **Check the pair**, **Back up, lose,
restore** and **Read the journal** show how far it is. The run takes
about half a minute.

![The run going on, with the progress steps and your prediction](../images/3.0/screenshots/dr-run.png)

## 5. Read the RTO and the RPO

When the run ends, the run panel shows:

| Number | About |
|---|---|
| RTO | A few seconds, target 30 seconds |
| RPO | About 4 seconds, target 10 seconds |

The RTO runs from the first read that saw the orders app down to the read
where it took orders again. The restore is part of it. The RPO is the
orders written after the backup: the backup is a copy of one moment, so
they are nowhere else. **Your prediction** says whether you were right,
and why.

![The RTO of 2.4 s and the RPO of 4.3 s of the run with their targets](../images/3.0/screenshots/dr-numbers.png)

## 6. Read the promises and the checks

**The promises, judged** marks the RTO and the RPO met. **Journal checks**
lists each check of the lesson on the Tumult journal: the run completed,
the orders app took orders again, the RTO and the RPO were met, and the
restore lost the orders written after the backup. When all pass, the
panel says **Lesson done**.

![The promises met, the journal checks passed and the lesson done](../images/3.0/screenshots/dr-checks.png)

## 7. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. The run is
in the environment `lab`, under Tumult Learning Lab. **Open the DR page**
opens the page of Krönika with every DR test of the orders app.

![The panel Saved in Krönika with its links to the run and to the DR page](../images/3.0/screenshots/dr-saved.png)

## Next

Select **Next lesson: RTO and RPO in depth**, or read
[RTO and RPO in depth](dr-lesson-rto-rpo.md).
