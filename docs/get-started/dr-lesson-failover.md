---
title: A failover after a crash
parent: The DR lab
grand_parent: Learn labs
nav_order: 5
summary: "Crash the primary while the standby lags behind, promote the standby, and read the data the failover lost"
---

# A failover after a crash

The fifth lesson of [the DR lab](dr-lab.md). This time the primary is
lost without warning. The run pauses the copy to the standby, as a
standby that lags behind when the primary is busy, writes for 4 more
seconds, and then crashes the primary. It promotes the standby, and the
orders app follows it. You read the RTO, and an RPO above 0: the orders
the standby had not copied yet.

You need the lesson [A planned switchover](dr-lesson-switchover.md) done.

```mermaid
flowchart LR
  accTitle: A failover after a crash in the DR lab
  accDescr: The lab resets the pair. The run pauses the copy to the standby and writes 4 more seconds of markers to the primary. Then the primary crashes, so it cannot send its last changes. The run promotes the standby, and the orders app writes to it. The markers of the 4 seconds are lost. After the run, the lab resets the pair.
  pause["Pause the copy<br/>to the standby"] --> write["4 more seconds<br/>of writes"]
  write --> crash["Crash<br/>the primary"]
  crash --> promote["Promote<br/>the standby"]
  promote --> lost["The writes of<br/>the 4 seconds are lost"]
```

## 1. Open the lesson

On <http://localhost:8088/dr/>, select **A failover after a crash**.
Under the title the page shows **RTO target 30 s** and **RPO target
10 s**. **What the run does** lists seven steps. **Pause the copy to the
standby** and **Write while the standby is behind** come before **Crash
the primary**.

![The lesson A failover after a crash with its seven steps and its targets](../images/3.0/screenshots/dr-failover.png)

## 2. Predict

Under **Predict first**, answer the question: the copy is paused, the
primary goes on for 4 seconds and crashes, and the standby is promoted.
Which orders does the failover lose? Choose one answer.

![The question of the lesson, which orders does the failover lose, with one answer chosen](../images/3.0/screenshots/dr-failover-predict.png)

## 3. Run the lesson

Select **Run the lesson**. The lab resets the pair first, then Tumult
runs the seven steps. The run takes less than a minute.

![The run of the failover going on, at the step pause, crash, promote](../images/3.0/screenshots/dr-failover-run.png)

## 4. Read the RTO and the RPO

When the run ends, the page shows the numbers of the run:

| Number | About |
|---|---|
| RTO | A few seconds, target 30 seconds: met |
| RPO | About 4 seconds, target 10 seconds: met |

A crash gives the primary no time to send its last changes. The standby
holds what it copied before the pause, so the markers of the 4 seconds
after it are lost. That loss is the RPO. Nobody pauses the copy in real
life, but a standby lags behind when the primary is busy or the network
is slow, and a crash loses that lag. The RPO target says how much loss is
fine. **How Tumult measured it** shows the crash, the first read that
failed, the promote and the first read that passed again.

![The RTO of 2.5 s and the RPO of 4.4 s of the failover with their targets](../images/3.0/screenshots/dr-failover-numbers.png)

## 5. Read the checks

**Journal checks** says the run completed, the RTO and the RPO are met,
the RPO is 3 seconds or more, and
`step.orders-app-writes-to-the-standby.body.server` is `lab-pg-standby:5432`: the
orders app writes to the new primary. The run never starts the old
primary again. If it came back on its own, two servers would take
writes, and the orders would split between them.

![The journal checks of the failover, with the orders app writing to lab-pg-standby:5432](../images/3.0/screenshots/dr-failover-checks.png)

## 6. See the pair put back

After the run, the lab resets the pair as **Reset the lab** does: it
stops the standby first, starts lab-pg-primary, and copies the standby
again, so the copy streams once more. **Your lab** says the primary
takes writes and the standby streams a copy. **What an auditor reads**
says what the run shows as evidence, and **Open the DR page** under
**Saved in Krönika** shows the run as a DR test of the orders app.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-failover-after.png,
the pair put back and what an auditor reads. -->

## Next

Select **Next lesson: A drill by hand**, or read
[A drill by hand](dr-lesson-manual-drill.md).
