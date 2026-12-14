---
title: The GameDay
parent: The resilience lab
grand_parent: Get started
nav_order: 3
summary: "Read the run sheet, forecast the failover, then run a slow third party and Payday failover as one GameDay under one shared load, and read its score"
---

# The GameDay

The fourth lesson of [the resilience lab](resilience-lab.md). A GameDay is
a plan before it is a run. You read the run sheet first: what each run
tests, what it may break, when it stops, and who does what. You forecast
the RTO and the RPO of the failover. Then one load of 4 users runs on the
checkout for 100 seconds, and under it two runs follow each other:

1. **A slow third party on build 1.5.0**: the payment provider gets 400 ms
   slower, and the shop answers with its fallback.
2. **Payday failover**: the primary of the orders database crashes, and
   the standby is promoted after 10 seconds.

`tumult gameday run` scores the day and exits 0 when both runs ran and the
score is 0.90 or more.

```mermaid
flowchart LR
  accTitle: The GameDay of the resilience lab
  accDescr: You read the run sheet and forecast the failover. One oha load runs on the checkout for the whole day. Under it the slow third party runs first, then Payday failover. Tumult writes one journal for the day with the journal of each run in it, and a score of four parts. Krönika keeps each run and the GameDay.
  sheet["Run sheet<br/>and forecast"] --> load["One load<br/>for the whole day"]
  load --> slow["Run 1<br/>a slow third party"]
  slow --> failover["Run 2<br/>Payday failover"]
  failover --> score["Score of the day<br/>exit code"]
  score --> kronika["Krönika<br/>GameDays page"]
```

You need the demo stack: run `make demo`, then open
<http://localhost:8088/resilience/>. Finish
[A timeout and a fallback](resilience-lesson-slow-third-party.md#6-run-a-timeout-and-a-fallback)
first: it opens this lesson.

## 1. Open the lesson

Select **The GameDay**. Under the title the page shows **4 users for 100
s, shared by 2 runs**, **RTO target 30 s**, **RPO target 5 s** and **Bar
0.90**. **What the run does** lists the two runs in order. **What the run
promises** lists the bar of the day and the promise of each run.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday.png,
the lesson with its runs and its promises. -->

## 2. Read the run sheet

**The run sheet** gives each run its part of the plan:

| Part | Run 1: a slow third party | Run 2: Payday failover |
|---|---|---|
| Hypothesis | Checkouts work | Checkouts work and the standby holds the markers the primary confirmed |
| Blast radius | The checkout and its payment provider; payments 400 ms slower for 26 seconds | The orders database pair, the orders app and the shop; checkouts fail while no server takes writes |
| Abort | Tumult stops the run when a checkout fails 3 times in a row | Tumult stops the run when the shop does not answer 3 times in a row |

**Roles** says who does what: you are the facilitator, Tumult is the
responder that promotes the standby, and Krönika is the scribe that keeps
each journal. You may stop the day at any time with **Stop the run**.

**One load for the whole day** says the trade of a GameDay. One load runs
under both runs, so the journal of the day has a load impact: the share
of the checkouts of the day that worked. The price: no run has a load of
its own, so no run has windows of its own, and the failover cannot say
what it cost the SLO, as [Payday failover](resilience-lesson-payday-failover.md)
does.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-sheet.png,
the run sheet with its runs, roles and the trade. -->

## 3. Forecast the failover

Under **Forecast the failover**, choose what you expect of the failover
under the shared load. The lab writes your forecast into the failover run
as its `estimate` block: an RTO of about 15 s, or over 30 s, and whether
orders are lost. Tumult compares it with what the run measures.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-forecast.png,
the forecast with its three choices. -->

## 4. Run the GameDay

Select **Run the lesson**. The lab ends any fault of the payment provider,
resets the pair, and has the shop run build 1.5.0 and pay at the payment
provider. Then `tumult gameday run` starts the shared load and the first
run. When the first run ends, the second one has the shop call the orders
app instead. **Your lab** shows the shop switch. The day takes about two
and a half minutes.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-run.png,
Your lab during the day. -->

## 5. Read the score of the day

When the day ends, **The score of the day** gives each part with its
weight:

| Part | About | What it is |
|---|---|---|
| Pass rate | 1.00 | Both runs passed |
| Recovery | 1.00 | The failover came back within its RTO of 30 s |
| Load impact | 0.90 | About 1 in 10 checkouts of the day failed: those of the failover |
| Compliance | 1.00 | The articles each run covers |

The score is about 0.97, at or above the bar of 0.90, so
`tumult gameday run` exited 0. The bar decides the exit code. The
`pass_threshold` of the GameDay, the share of runs that must pass, decides
whether Krönika marks the campaign passed.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-score.png,
the score of the day with its four parts. -->

## 6. Read the windows of the day

**Failed checkouts in each window of the day** shows one bar for each 2
second window of the shared load, in the colour of the run it saw. The
windows of run 1 have no failed checkouts: the fallback kept them
working. A few windows of run 2 fail almost every checkout: the outage
of the failover. The last windows come after the runs: the load runs to
the end of its plan. These windows belong to the day, not to a run.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-windows.png,
the windows of the day by run. -->

## 7. Read each run and your forecast

**Each run of the day** lists each run with its verdict, its time in the
day and its promises. Run 1 says the shop answered with its fallback while
the provider was slow. Run 2 says the orders app writes to
`lab-pg-standby:5432` after the failover, with its RTO and RPO met. Under
run 2 your forecast stands next to what Tumult measured: an RTO of about
11 s, faster than the 15 s you forecast, and the outcome you forecast,
recovered.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-runs.png,
each run of the day and the forecast. -->

## 8. Read the checks

**Journal checks** reads the journal of the GameDay: the day ran 2 runs and
did not stop, the shared load has a load impact below 1, the score is 0.90
or more, and `exit_code` is 0. Then `run.1` and `run.2`: each completed,
each met its promises, and each has `load_result` false: no load of its
own.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-checks.png,
the journal checks of the GameDay. -->

## 9. Open the GameDay in Krönika

Under **Saved in Krönika**, select **Open the GameDay in Krönika**. The
GameDays page shows the GameDay with its score, its medal and the source
`CLI`, in the environment `lab`. Its steps score for the team `learners`,
never for a team of Demo Firm. The links **Run 1 in Krönika** and **Run 2
in Krönika** open each run, under Tumult Learning Lab.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-kronika.png,
the GameDay on the GameDays page of Krönika. -->

## 10. See the targets put back

After the day the lab has the shop work alone again on build 1.0.0, ends
the fault of the payment provider and resets the pair, as **Reset the
lab** does. **Your lab** says the shop works alone, the primary takes
writes, the standby streams a copy and the payment provider answers, with
no fault.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-gameday-after.png,
the run of the day and the targets put back. -->

## Next

Select **Next lesson: Read the evidence**:
[Read the evidence](resilience-lesson-read-the-evidence.md) reads in
Krönika what the lessons left there. To write a GameDay of your own, see
[GameDays](../guides/gamedays.md) and
[`tumult gameday`](../guides/cli-reference.md#tumult-gameday). To start
the targets of the lab again from nothing, see
[Reset a lab](reset-a-lab.md).
