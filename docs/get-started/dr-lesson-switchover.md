---
title: A planned switchover
parent: The DR lab
grand_parent: Learn labs
nav_order: 4
summary: "Move the primary role to the standby as planned, lose no data, and read the RTO, the RPO and the new primary from the journal"
---

# A planned switchover

The fourth lesson of [the DR lab](dr-lab.md). A switchover moves the
primary role to the standby on purpose, for example before you patch the
primary. The run stops the primary with a fast stop, promotes the
standby, and the orders app follows the new primary on its own. You read
the RTO, an RPO of 0, and which server takes the orders after the switch.

You need the lesson [A missed target](dr-lesson-missed-target.md) done.

```mermaid
flowchart LR
  accTitle: A planned switchover in the DR lab
  accDescr: The lab resets the pair. The run writes markers to the primary and stops it with a fast stop, which sends the last changes to the standby first. Once the orders app takes no orders, the run promotes the standby, and the orders app writes to it. After the run, the lab resets the pair, so lab-pg-primary is the primary again.
  reset1["The lab resets<br/>the pair"] --> stop["Fast stop<br/>of the primary"]
  stop --> promote["Promote<br/>the standby"]
  promote --> follow["The orders app<br/>writes to the standby"]
  follow --> reset2["The lab resets<br/>the pair again"]
```

## 1. Open the lesson

On <http://localhost:8088/dr/>, select **A planned switchover**. Under
the title the page shows **RTO target 30 s** and **RPO target 10 s**.
**What the run does** lists five steps: **Write before the switchover**,
**Stop the primary**, **Orders app lost the primary**, **Promote the
standby** and **Orders app writes to the standby**.

![The lesson A planned switchover with its five steps and its targets](../images/3.0/screenshots/dr-switchover.png)

## 2. Predict

Under **Predict first**, answer the question: the primary stops as
planned and the standby is promoted, so how many of the orders the
primary confirmed does the switchover lose? Choose one answer. **Run the
lesson** stays off until you choose.

![The question of the lesson, how many confirmed orders the switchover loses, with one answer chosen](../images/3.0/screenshots/dr-switchover-predict.png)

## 3. Run the lesson

Select **Run the lesson**. First the lab resets the pair, as **Reset the
lab** does, so the standby is a fresh copy of the primary that streams.
Then Tumult runs the five steps. The run takes less than a minute.

![The run of the switchover going on, while the lab resets the pair](../images/3.0/screenshots/dr-switchover-run.png)

## 4. Read the RTO and the RPO

When the run ends, the page shows the numbers of the run:

| Number | About |
|---|---|
| RTO | A few seconds, target 30 seconds: met |
| RPO | 0 seconds, target 10 seconds: met |

The RTO runs from the first read that saw the orders app down, just after
the stop, to the first read where it took orders from the standby. The
RPO is 0. A fast stop is a planned stop: the primary sends the last of
its changes to the standby and waits until the standby has them. So the
standby holds every marker the primary confirmed.

![The RTO of 2.7 s and the RPO of 0 s of the switchover with their targets](../images/3.0/screenshots/dr-switchover-numbers.png)

## 5. Read which server takes the orders

**Journal checks** has a check that reads a step of the run:
`step.orders-app-writes-to-the-standby.body.server` is `lab-pg-standby:5432`. After
the switch, the orders app writes to the standby. Nobody told it to: its
address names both servers and asks for the one that takes writes. The
other checks say the run completed, the RTO and the RPO are met, and
nothing was lost.

![The journal checks of the switchover, with the orders app writing to lab-pg-standby:5432](../images/3.0/screenshots/dr-switchover-checks.png)

## 6. See the pair put back

After the run, the lab resets the pair again. It stops the standby
first, then starts lab-pg-primary, then copies the standby again, so two
servers never take writes. **Your lab** says the primary takes writes,
the standby streams a copy, and the orders app writes to lab-pg-primary.
**What an auditor reads** says what the run shows as evidence: DORA Art.
11(6), second subparagraph, asks that a switchover is tested.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-switchover-after.png,
the pair put back and what an auditor reads. -->

## Next

Select **Next lesson: A failover after a crash**, or read
[A failover after a crash](dr-lesson-failover.md).
