---
title: Payday failover
parent: The resilience lab
grand_parent: Get started
nav_order: 1
summary: "Load the checkout while the primary of the orders database crashes, promote the standby, and read what the outage cost the users and the SLO"
---

# Payday failover

The first lesson of [the resilience lab](resilience-lab.md). It is payday,
and 4 users buy in the shop for 60 seconds. After 15 seconds the primary of
the orders database crashes. The team takes 10 seconds to decide, then
promotes the standby, and the checkouts work again. You read the RTO and
the RPO, the checkouts that failed in each window, and what the outage
cost the SLO of the checkout.

```mermaid
flowchart LR
  accTitle: The Payday failover lesson
  accDescr: The lab resets the pair and turns on the calls of the shop to the orders app. oha loads the checkout for 60 seconds. After 15 seconds the primary crashes and the checkouts fail. The team waits 10 seconds, then promotes the standby, and the checkouts work again. Tumult reads the RTO, the RPO and the SLO from the journal. After the run the lab puts the shop and the pair back.
  load["oha loads<br/>the checkout"] --> crash["The primary<br/>crashes"]
  crash --> fail["Checkouts fail"]
  fail --> decide["The team decides<br/>10 s"]
  decide --> promote["Promote<br/>the standby"]
  promote --> back["Checkouts<br/>work again"]
  back --> read["RTO, RPO<br/>and the SLO"]
```

You need the demo stack: run `make demo`, then open
<http://localhost:8088/resilience/>.

## 1. Open the lesson

On <http://localhost:8088/resilience/>, select **Payday failover**. Under
the title the page shows **4 users for 60 s**, **RTO target 30 s**,
**RPO target 5 s** and **SLO 99.5 % over 30 days**. **What the run does**
lists six steps, from **Write under load** to **Hold for the load**.
**Your lab** says the primary takes writes and the orders app writes to
it.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday.png,
the lesson with its steps, its targets and the SLO. -->

## 2. Predict

Under **Predict first**, answer the question: the SLO of the checkout is
99.5 % over 30 days, an error budget of 216 minutes of full outage. The
failover meets its RTO of 30 s. How much of that budget does the outage
cost? Choose one answer.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday-predict.png,
the question of the lesson. -->

## 3. Run the lesson

Select **Run the lesson**. The lab resets the pair first and turns on the
calls of the shop to the orders app. Then Tumult runs the load and the six
steps. The run takes about 2 minutes.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday-run.png,
the run going on. -->

## 4. Read the windows

When the run ends, **Failed checkouts in each window** shows one bar for
each 2 second window of the load. The bars are flat at first: every
checkout works. After about 15 seconds the marked windows show the
outage: nearly every checkout fails, because the orders app has no
database to write to. After the promote the bars are flat again.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday-windows.png,
the windows of the load with the outage marked. -->

## 5. Read the RTO, the RPO and the SLO

The numbers at the top of the run:

| Number | About |
|---|---|
| RTO | About 11 to 14 seconds, target 30 seconds: met |
| RPO | Under a second, target 5 seconds: met |
| Error budget | About 0.1 % of the 216 minutes of 30 days |
| Downtime handled | About 20 minutes, against a limit of 2 hours |

**What the outage cost the SLO** says it in words. A met RTO still costs
something: each checkout that failed counts against the error budget. The
second sentence reads the outage against RTS 2024/1772: the page alert of
the SLO fires after about 4 minutes, the team takes 15 minutes to act,
and the checkout came back in the time the run measured. Added up, that
is far below the 2 hours of service downtime of Art. 9(3)(b), so the
outage does not cross the duration threshold. A run reads one criterion
of a major incident and never calls an outage major.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday-slo.png,
the numbers and what the outage cost the SLO. -->

## 6. Read the checks

**Journal checks** says the run completed, the RTO, the RPO and
**Back to normal** are met, the orders app writes to `lab-pg-standby:5432`
after the failover, the windows cover the whole outage and at least two
of them have failed checkouts, the SLO saw the outage, the outage cost at
most 1 % of the budget, and it does not cross the duration threshold.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday-checks.png,
the journal checks of the run. -->

## 7. See the targets put back

After the run, the lab turns off the calls of the shop and resets the
pair as **Reset the lab** does. **Your lab** says the shop works alone and
the primary takes writes. **What an auditor reads** says what the run
shows as evidence, and **Open the run in Krönika** under
**Saved in Krönika** shows the run with its SLO budget.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-payday-after.png,
the targets put back and what an auditor reads. -->

## Next

Select **Next lesson: A slow third party**, and follow
[A slow third party](resilience-lesson-slow-third-party.md). To start the
targets of the lab again from nothing, see [Reset a lab](reset-a-lab.md).
