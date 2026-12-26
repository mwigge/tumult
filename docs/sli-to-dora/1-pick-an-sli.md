---
title: 1. Pick an SLI
parent: From SLI to DORA
nav_order: 1
summary: "Find the number your users feel, ask Tumult to propose SLIs, and pick one"
---

# 1. Pick an SLI

## What you get

One SLI: the number your users feel when the service goes wrong. In the
example it is **jobs accepted**, of all jobs sent to `/jobs` of
api-worker.

```mermaid
flowchart LR
  accTitle: Step 1 of 6: pick an SLI
  accDescr: Step 1 takes the telemetry Tumult holds, the entry spans of the service. With tumult slo suggest or the page New SLO it gives one SLI, in the example availability on /jobs. Step 2 sets an SLO on it.
  input["Telemetry Tumult holds:<br/>entry spans of api-worker"] --> step["Step 1: pick an SLI<br/>tumult slo suggest,<br/>or the page New SLO"]
  step --> out["One SLI:<br/>availability on /jobs"]
  out --> next["Step 2: set an SLO<br/>and its budget"]
  classDef here stroke-width:3px,font-weight:bold
  class step here
```

## Before you start

- The demo stack is up: `make demo`.
- You are signed in to Krönika at <http://localhost:14318/> as `admin`.

## What an SLI is

An SLI is good events divided by valid events. Valid events are the ones
the SLI judges. Leave out health checks and requests the client
cancelled.

| Service | SLI | A good event |
|---|---|---|
| Request and answer (API, web page) | Availability | The request did not fail |
| | Latency | The answer came within a time, such as 300 ms |
| Pipeline (batch or stream) | Freshness | The data was updated within a time |
| Storage | Durability | Data that was written can be read back |

Start from what users do, not from what is easy to measure. A busy CPU is
not an SLI: users do not feel it. They feel a slow answer.

## The steps

1. List the journeys that matter to your users. In the demo, the journey
   is "place an order": api-worker accepts the jobs of an order.
2. For each journey, ask what the user sees when it goes wrong. For
   api-worker, the job is not accepted.
3. Ask Tumult to propose SLIs from the telemetry it holds. Use the
   command line, or the page **New SLO**, as below.
4. Pick the SLI your users feel. For api-worker it is availability on
   `/jobs`.

### Ask from the command line

Point the CLI at the daemon, with a token. A viewer token is enough. Make
one on the page **Users**, under **API tokens**, with **Mint token**.

```sh
export TUMULT_DAEMON_URL=http://localhost:14318
export TUMULT_DAEMON_TOKEN=kro_...
tumult slo suggest --service api-worker --range 14d
```

Tumult reads the entry spans of api-worker. It leaves out health checks
and keeps the busiest operations. For each one it proposes an
availability SLI and a latency SLI, each with a target the service meets
today. It stores nothing.

![The output of tumult slo suggest for api-worker in a terminal](../images/3.1.2/screenshots/slo-suggest-terminal.png)

### Ask in Krönika

1. Open **SLOs** in the sidebar and select **New SLO**.
2. Under **1 · Start from**, choose **A proposal**.
3. Type `api-worker` in **Service**, and select **Propose SLIs**.
4. The table lists each operation with its SLI, its events and the
   **Proposed target**. Select **Use** on the row of `/jobs`,
   availability.

![The page New SLO with the SLIs the telemetry proposes for api-worker](../images/3.1.2/screenshots/slos-new-sli.png)

## What you see

The proposal fills the SLI of the SLO: the service, the kind
(availability), where the events come from (entry spans) and the
operation `/jobs`. The next step sets its target.

A proposal is a draft. Review it before you save it.

## In the lab

The lesson [Set an SLO and spend its budget](../get-started/perf-lesson-slo.md)
of the performance lab picks the journey of a small shop, then finds its
SLIs with RED on your own baseline run.

![The journey Buy in the shop picked, with why it is right](../images/3.0/screenshots/perf-slo-journey.png)

## On your system

- Send the telemetry of your services to Tumult first. See
  [Send telemetry](../guides/send-telemetry.md).
- Then run `tumult slo suggest --service <your service>`, or use **New
  SLO**.
- The rules of a proposal, such as how Tumult finds the busiest
  operations, are in
  [Let Tumult propose SLIs](../guides/slo-propose-slis.md#ask-for-proposals).

## What next

[2. Set an SLO and its budget](2-set-an-slo.md).
