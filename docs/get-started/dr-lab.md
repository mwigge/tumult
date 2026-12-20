---
title: The DR lab
parent: Learn labs
nav_order: 5
has_children: true
summary: "Back up the orders database of a small Postgres pair, lose it, restore it, and read the RTO and the RPO"
---

# The DR lab

The DR lab is a lab of the labs shell, at <http://localhost:8088/dr/>. Each
lesson breaks the orders database of a small Postgres pair on purpose.
Tumult measures how long the orders app took no orders, the RTO, and how
much data was lost, the RPO. You predict the result first, then read the
journal.

```mermaid
flowchart LR
  accTitle: One lesson of the DR lab
  accDescr: You predict the result. Tumult backs up the orders database, loses it and restores the backup, while the orders app goes on trying to write. Tumult writes the journal with the RTO and the RPO, and the lab judges the lesson on it. The run is saved in Krönika, on the DR page of the orders app.
  predict["Predict"] --> backup["Back up<br/>the database"]
  backup --> lose["Lose the database"]
  lose --> restore["Restore the backup"]
  restore --> journal["Tumult journal<br/>RTO and RPO"]
  journal --> checks["Journal checks"]
  journal --> kronika["Krönika<br/>DR page"]
```

The pair is a teaching target, not a real database. An orders app writes
an order every 200 ms to the primary, and a standby streams a copy of it.
The DR lab has a pair of its own: its lessons break it, and the demo pair
and the evidence of Demo Firm stay as they are.

## The lessons

| Lesson | What you learn | Time |
|---|---|---|
| [Back up and restore](dr-lesson-backup-restore.md) | A backup counts once a restore proves it; the RTO and the RPO of a restore | 1 minute |
| [RTO and RPO in depth](dr-lesson-rto-rpo.md) | The RTO runs from the first failed read to the first good one, so the time to notice the loss counts | 1 minute |
| [A missed target](dr-lesson-missed-target.md) | A restore that works can still miss its target; the run is deviated, and an auditor reads the miss | 1 minute |
| [A planned switchover](dr-lesson-switchover.md) | A fast stop sends the last changes to the standby first, so a planned move of the primary role loses nothing | 1 minute |
| [A failover after a crash](dr-lesson-failover.md) | A crash loses the changes the standby had not copied yet; the RPO says how much | 1 minute |
| [A drill by hand](dr-lesson-manual-drill.md) | A drill that people do counts as evidence once it is recorded and another person verifies it | 10 minutes |
| [Read it like an auditor](dr-lesson-auditor.md) | An auditor reads the evidence as a whole; a missed target stays open until a later run of the same test passes, and its fix needs an owner and a due date | 15 minutes |

Each lesson opens once the lesson before it is done.

## Before you start

You need the demo stack of [Your first hour with Tumult](first-hour.md#1-start-the-stack):
`make demo` starts it. Open <http://localhost:8088/dr/>. The box
**Your lab** says which Tumult runs the lab, whether the primary takes
writes, whether the standby streams a copy, and which server the orders
app writes to.

If it says the orders app takes no orders, select **Reset the lab**. If
that is not enough, run `make lab-reset LAB=dr`: see
[Reset a lab](reset-a-lab.md).

## What a run gives you

| Part of the page | What it shows |
|---|---|
| RTO and RPO | What the run measured, next to each target |
| How Tumult measured it | Each step of the run, and the reads that start and stop the RTO clock |
| The promises, judged | Each objective of the run, met or breached, with what the run measured |
| The target the run missed | Each target the run missed, in plain words |
| The SLO lab-orders-availability | What the run did to the SLO of the orders app, from `tumult slo check` on its file `dr-lab/drlab/slos/orders.slo.yaml`. A lesson that loses the database misses it on purpose; the checks of the lesson decide |
| Your prediction | What you predicted, the answer and why |
| What an auditor reads | What the run shows as evidence, in the lessons that say so |
| Journal checks | Each check of the lesson, on a fact of the Tumult journal |
| Saved in Krönika | The link to the run in Krönika, and to the DR page of the orders app |

One run goes on at a time, in any lab of the shell. Each run is saved in
Krönika, in the environment `lab`, under Tumult Learning Lab: see
[See your lab runs in Krönika](see-lab-runs-in-kronika.md).

If you stop a run after the database is lost, the lab checks the
database and restores the last backup, so the next lesson finds the
orders app taking orders.
The lesson files have no rollback: the lab does this restore. If you
run a lesson file alone, outside the lab, nothing restores the database.
Run the `restore` action of `tumult-db-postgres` yourself.

The switchover and the failover move the primary role to the standby.
The lab resets the pair before and after each of them, as **Reset the
lab** does, so the next lesson finds lab-pg-primary as the primary and a
standby that streams a copy. If that reset fails, the run says so:
select **Reset the lab**.

The drill by hand runs no experiment. The lab restores the last backup
into a check database, which is the one step it does for you, and enters
your record of the drill in Krönika as the user `learner`. The user
`reviewer` verifies the record in Krönika: the lab holds no password or
token of `reviewer`.

Read it like an auditor runs no experiment either. The lab enters the
plan of the fix of the missed target in Krönika as the user `learner`,
with the due date you pick. Then you read the evidence in Krönika,
signed in as `learner`.
