---
title: The resilience lab
parent: Learn labs
nav_order: 6
has_children: true
summary: "Put the shop under load while its database fails over or its payment provider gets slow, and read what the users saw and what it cost"
---

# The resilience lab

The resilience lab is a lab of the labs shell, at
<http://localhost:8088/resilience/>. It has no target of its own. Each
lesson combines the targets of the other labs: the shop of the
[performance lab](performance-lab.md), the orders app and the Postgres
pair of the [DR lab](dr-lab.md), and the teaching API of the chaos lab as
the payment provider of the shop. A fault under load is not a fault at
idle: the lesson shows what the users saw, and what it cost.

```mermaid
flowchart LR
  accTitle: The targets of the resilience lab
  accDescr: oha sends checkouts to the shop. In Payday failover, for each checkout the shop asks the orders app, and the orders app writes to the primary of the Postgres pair. The standby copies the primary. When the primary is lost, the checkouts fail until the standby is promoted and the orders app writes to it. In the slow third party lessons, for each checkout the shop pays at the payment provider, the teaching API of the chaos lab, which gets slow.
  oha["oha<br/>4 users"] --> shop["Shop<br/>checkout"]
  shop -->|"each checkout"| orders["Orders app"]
  orders --> primary["Postgres primary"]
  primary -->|"replication"| standby["Postgres standby"]
  orders -.->|"after the failover"| standby
  shop -.->|"each checkout, or"| payment["Payment provider<br/>chaos lab API"]
```

The targets are teaching targets, not a real shop. While a lesson runs,
the shop calls the orders app, or pays at the payment provider, for each
checkout. After the run the lab puts the shop back to work alone, resets
the pair and ends any fault of the payment provider, so the performance
lab, the DR lab and the chaos lab find their targets as they left them.

## The lessons

Do the lessons in order: each one opens the next. The time is the time of
the run, or of the reading for lesson 5.

| # | Lesson | What you learn | Time | After it |
|---|---|---|---|---|
| 1 | [Payday failover](resilience-lesson-payday-failover.md) | A failover can meet its RTO and its RPO and still cost the users something; the SLO turns that cost into a share of the error budget and a reading against RTS 2024/1772 | 2 minutes | The shop works alone, the pair is reset |
| 2 | [A slow third party](resilience-lesson-slow-third-party.md) | A shop is as slow as the slowest service it waits for: with no timeout, the p95 follows a slow payment provider, while no checkout fails | 1 minute | The shop works alone on build 1.0.0, the fault of the payment provider ends |
| 3 | [A timeout and a fallback](resilience-lesson-slow-third-party.md#6-run-a-timeout-and-a-fallback) | A timeout bounds each wait, a fallback keeps the checkout working, and a breaker stops the waiting: the p95 stays near the baseline | 1 minute | As after lesson 2 |
| 4 | [The GameDay](resilience-lesson-gameday.md) | A GameDay is a plan, not a button: a run sheet and a forecast first, then a slow third party and a failover under one shared load, and one score. A shared load gives the day its load impact, but no run has windows of its own | 3 minutes | As after lessons 1 and 2 |
| 5 | [Read the evidence](resilience-lesson-read-the-evidence.md) | Evidence is the output of a test: the same runs feed the DR page of the shop, the GameDays page and the DORA view of Tumult Learning Lab, with their targets, what they cost and the rows they count for | 10 minutes of reading | Nothing runs, so nothing is put back |
| 6 | [From budget to evidence](resilience-lesson-budget-to-evidence.md) | The error budget says how hard you may test now: read the test advice of the SLO, pick the test it allows, run it, and find it under Art. 25 of the DORA view | 1 minute | As after lesson 2 |

After each run the lab puts the targets back itself, also after a run that
failed or that you stopped. Your runs stay in Krönika, so lesson 5 can
read them.

## Before you start

You need the demo stack of [Your first hour with Tumult](first-hour.md#1-start-the-stack):
`make demo` starts it. Open <http://localhost:8088/resilience/>. The box
**Your lab** says which Tumult runs the lab, which build the shop runs and
whether it calls the orders app or the payment provider, whether the
primary takes writes, whether the standby streams a copy, which server the
orders app writes to, and whether the payment provider answers.

## Reset

If **Your lab** says the primary takes no writes, the orders app takes no
orders or the payment provider does not answer, select **Reset the lab**.
It has the shop work alone on build 1.0.0, ends the fault of the payment
provider and resets the pair. If that is not enough, run
`make lab-reset LAB=resilience`: it starts the shop, the pair, the orders
app and the payment provider again from new. Neither deletes your runs:
the lessons you did stay done, and Krönika keeps their evidence.
`make demo-reset` deletes everything, and you start again at lesson 1.
See [Reset a lab](reset-a-lab.md).

## What a run gives you

| Part of the page | What it shows |
|---|---|
| RTO, RPO, error budget, downtime handled | For Payday failover: what the run measured, next to each target, and what the outage cost the SLO of the checkout |
| p95, before the fault, failed checkouts, checkouts a second | For a slow third party: the numbers of the load, next to the promise of the p95 and the first window |
| Failed checkouts in each window | For Payday failover: one bar for each 2 second window of the load; the windows that saw the outage are marked |
| The p95 of each window | For a slow third party: one bar for each 2 second window; the windows over the promise of the p95 are marked |
| What the outage cost the SLO | The share of the error budget, and the outage read against the duration threshold of RTS 2024/1772, in plain words |
| The SLO lab-checkout-availability | What the run did to the SLO of the shop, the one SLO file of the performance lab, from `tumult slo check`: met or missed, in words, with the test advice of the run alone. A GameDay holds many runs, so its line says to read each run in Krönika |
| How Tumult measured it | Each step of the run, and for a failover the checkouts that start and stop the RTO clock |
| The promises, judged | Each objective of the run, met or breached, with what the run measured |
| Your prediction | What you predicted, the answer and why. In lesson 6, the test you picked |
| The test advice when the run started | For lesson 6: the band of the SLO of the checkout when the run started, as Krönika gave it, and why |
| What an auditor reads | What the run shows as evidence |
| The run sheet | For the GameDay: the hypothesis, the blast radius and the abort criteria of each run, and the roles of the day |
| Score, load impact, RTO, RPO | For the GameDay: the score of the day against the bar of 0.90, the share of the checkouts of the shared load that worked, and the failover |
| The score of the day | For the GameDay: each part of the score with its weight, and why `tumult gameday run` exited as it did |
| Failed checkouts in each window of the day | For the GameDay: one bar for each 2 second window of the shared load, in the colour of the run it saw |
| Each run of the day | For the GameDay: each run with its verdict, its promises, and your forecast against what Tumult measured |
| Journal checks | Each check of the lesson, on a fact of the Tumult journal |
| Saved in Krönika | The link to the run in Krönika, and for a failover to the DR page of the shop. For the GameDay, a link to the GameDay and to each of its runs |

One run goes on at a time, in any lab of the shell. Each run is saved in
Krönika, in the environment `lab`, under Tumult Learning Lab: see
[See your lab runs in Krönika](see-lab-runs-in-kronika.md).

A run never calls an outage a major incident. RTS 2024/1772 needs two
criteria for that, and a run reads one of them: duration and service
downtime. See [SLIs and SLOs](../guides/slis-and-slos.md#read-an-outage-against-rts-20241772).
