---
title: The resilience lab
parent: Get started
nav_order: 11
has_children: true
summary: "Put the shop under load while its database fails over, and read the RTO, the RPO, the failed checkouts and what the outage cost the SLO"
---

# The resilience lab

The resilience lab is a lab of the labs shell, at
<http://localhost:8088/resilience/>. It has no target of its own. Each
lesson combines the targets of the other labs: the shop of the
[performance lab](performance-lab.md), and the orders app and the Postgres
pair of the [DR lab](dr-lab.md). A fault under load is not a fault at
idle: the lesson shows what the users saw, and what it cost.

```mermaid
flowchart LR
  accTitle: The targets of the resilience lab
  accDescr: oha sends checkouts to the shop. For each checkout the shop asks the orders app, and the orders app writes to the primary of the Postgres pair. The standby copies the primary. When the primary is lost, the checkouts fail until the standby is promoted and the orders app writes to it.
  oha["oha<br/>4 users"] --> shop["Shop<br/>checkout"]
  shop -->|"each checkout"| orders["Orders app"]
  orders --> primary["Postgres primary"]
  primary -->|"replication"| standby["Postgres standby"]
  orders -.->|"after the failover"| standby
```

The targets are teaching targets, not a real shop. While a lesson runs,
the shop calls the orders app for each checkout. After the run the lab
puts the shop back to work alone and resets the pair, so the performance
lab and the DR lab find their targets as they left them.

## The lessons

| Lesson | What you learn | Time |
|---|---|---|
| [Payday failover](resilience-lesson-payday-failover.md) | A failover can meet its RTO and its RPO and still cost the users something; the SLO turns that cost into a share of the error budget and a reading against RTS 2024/1772 | 2 minutes |

More lessons come next: a GameDay with a shared load, a slow third party,
and reading the evidence.

## Before you start

You need the demo stack of [Open the learn labs](open-the-learn-labs.md):
`make demo` starts it. Open <http://localhost:8088/resilience/>. The box
**Your lab** says which Tumult runs the lab, which build the shop runs and
whether it calls the orders app, whether the primary takes writes, whether
the standby streams a copy, and which server the orders app writes to.

If it says the primary takes no writes or the orders app takes no
orders, select **Reset the lab**. If that is not enough, run
`make lab-reset LAB=resilience`: it starts the shop, the pair and the
orders app again from new. See [Reset a lab](reset-a-lab.md).

## What a run gives you

| Part of the page | What it shows |
|---|---|
| RTO, RPO, error budget, downtime handled | What the run measured, next to each target, and what the outage cost the SLO of the checkout |
| Failed checkouts in each window | One bar for each 2 second window of the load; the windows that saw the outage are marked |
| What the outage cost the SLO | The share of the error budget, and the outage read against the duration threshold of RTS 2024/1772, in plain words |
| How Tumult measured it | Each step of the run, and the checkouts that start and stop the RTO clock |
| The promises, judged | Each objective of the run, met or breached, with what the run measured |
| Your prediction | What you predicted, the answer and why |
| What an auditor reads | What the run shows as evidence |
| Journal checks | Each check of the lesson, on a fact of the Tumult journal |
| Saved in Krönika | The link to the run in Krönika, and to the DR page of the shop |

One run goes on at a time, in any lab of the shell. Each run is saved in
Krönika, in the environment `lab`, under Tumult Learning Lab: see
[See your lab runs in Krönika](see-lab-runs-in-kronika.md).

A run never calls an outage a major incident. RTS 2024/1772 needs two
criteria for that, and a run reads one of them: duration and service
downtime. See [SLIs and SLOs](../guides/slis-and-slos.md#read-an-outage-against-rts-20241772).
