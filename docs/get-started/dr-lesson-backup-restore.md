---
title: Back up and restore
parent: The DR lab
grand_parent: Get started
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
[Open the learn labs](open-the-learn-labs.md)).

## 1. Open the lesson

Open <http://localhost:8088/dr/>. **Back up and restore** is selected.
The box **Your lab** says **The primary takes writes** and **The orders
app writes to lab-pg-primary:5432**.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-lab.png, the DR
lab with its first lesson open and the pair ready. -->

## 2. Read what the run does and promises

**What the run does** lists the six steps: write markers, back up the
database, write markers for 4 more seconds, lose the database, wait until
the orders app takes no orders, and restore the backup. **What the run
promises** names the two targets: an RTO of at most 30 seconds and an RPO
of at most 10 seconds.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-steps.png, the
steps and the promises of the lesson. -->

## 3. Predict

Under **Predict first**, answer the question: which orders does the
restore lose? **Run the lesson** stays off until you choose.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-predict.png, the
question of the lesson. -->

## 4. Run the lesson

Select **Run the lesson**. The steps **Check the pair**, **Back up, lose,
restore** and **Read the journal** show how far it is. The run takes
about half a minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-run.png, the run
going on, with your prediction. -->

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

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-numbers.png, the
RTO and the RPO of the run. -->

## 6. Read the promises and the checks

**The promises, judged** marks the RTO and the RPO met. **Journal checks**
lists each check of the lesson on the Tumult journal: the run completed,
the orders app took orders again, the RTO and the RPO were met, and the
restore lost the orders written after the backup. When all pass, the
panel says **Lesson done**.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-checks.png, the
promises and the journal checks. -->

## 7. Open the run in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. The run is
in the environment `lab`, under Tumult Learning Lab. **Open the DR page**
opens the page of Krönika with every DR test of the orders app.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-saved.png, the
panel Saved in Krönika with its two links. -->

## Next

Select **Back to all labs**, or reset the pair with **Reset the lab**:
see [Reset a lab](reset-a-lab.md).
