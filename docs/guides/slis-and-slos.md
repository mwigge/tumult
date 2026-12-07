---
title: SLIs and SLOs
parent: Run experiments
grand_parent: Guides
nav_order: 3.5
summary: "Find the numbers users feel, set targets for them, and read an outage against DORA"
---

# SLIs and SLOs

An SLI (service level indicator) measures how a service behaves for its
users. An SLO (service level objective) is a target for an SLI over a time
window. This page shows how to find good SLIs, pick a target, spend the
error budget and read an outage against the DORA incident rules.

```mermaid
flowchart LR
    accTitle: From a user journey to an action
    accDescr: Pick a journey users care about. Measure it as an SLI, the good events over the valid events. Set an SLO, a target over a window. What the target leaves is the error budget. Burn-rate alerts watch how fast the budget goes and tell the team when to act.
    journey[A journey users care about] --> sli[SLI: good events over valid events]
    sli --> slo[SLO: a target over a window]
    slo --> budget[Error budget: what the target leaves]
    budget --> alerts[Burn-rate alerts]
    alerts --> act[Act: page, ticket, or slow down changes]
```

## The words

| Word | What it is | Example |
|---|---|---|
| SLI | Good events divided by valid events, from 0 to 100 % | Requests to `GET /orders` that did not fail, of all requests to it |
| SLO | A target for an SLI over a rolling window | 99.5 % over 28 days |
| Error budget | The share of events that may be bad: 100 % minus the target | 0.5 % of the requests in 28 days |
| Burn rate | How fast the budget goes, compared with the speed the target allows | At 1, the budget lasts exactly one window |
| SLA | A promise to a customer, with a penalty | Keep the SLO stricter than the SLA |

## Find the SLIs

Start from what users do, not from what is easy to measure.

1. List the journeys that matter, such as place an order, log in or check
   a payment.
2. For each one, ask what the user sees when it goes wrong. That is the SLI.
3. Write it as good events over valid events. Valid events are the ones the
   SLI judges: leave out health checks and requests the client cancelled.

Pick the SLI by the kind of service:

| Service | SLI | A good event |
|---|---|---|
| Request and answer (API, web page) | Availability | The request did not fail: no error, an HTTP status below 500 |
| | Latency | The answer came within a threshold, such as 300 ms |
| | Quality | The answer was complete, not a fallback |
| Pipeline (batch or stream) | Freshness | The data was updated within a time, such as 10 minutes |
| | Correctness | The output was right for a known input |
| | Coverage | The input was processed |
| Storage | Durability | Data that was written can be read back |

Three methods help you find candidates:

| Method | What it lists | Use it for |
|---|---|---|
| Four golden signals | Latency, traffic, errors and saturation | A first look at any service |
| RED | Rate, errors and duration of each request-driven service | SLIs: errors give availability, duration gives latency |
| USE | Utilisation, saturation and errors of each resource, such as CPU, disk or a pool | Finding the cause. Not SLIs: users do not feel a busy CPU, they feel a slow answer |

In OpenTelemetry, one request is one entry span of the service (span kind
`server`). The attribute `http.route` names the operation and
`http.response.status_code` gives the result. The histogram
`http.server.request.duration` counts the same requests. See
[Send telemetry](send-telemetry.md) to bring them into Tumult.

For storage, test durability with a DR run that measures the data lost, see
[Measure the RPO](objectives.md#measure-the-rpo).

## Let Tumult propose SLIs

Do you not know where to start? Let Tumult read the telemetry it already
holds. For the busiest operations of each service, it proposes an
availability SLI and a latency SLI, each as an SLO with a target the service
meets today. A proposal is a draft: review it before you save it. Tumult
stores nothing.

```mermaid
flowchart LR
    accTitle: How Tumult proposes SLIs
    accDescr: Tumult reads the entry spans or the request histogram of each service. It leaves out health checks and keeps the busiest operations. For each one it proposes an availability SLI and a latency SLI with a target the service meets today. A person reviews each proposal before saving it as an SLO.
    telemetry[Entry spans or request histogram] --> operations[Busiest operations, no health checks]
    operations --> slis[Availability and latency SLIs]
    slis --> target[A target met today]
    target --> review[A person reviews and saves]
```

Ask from the command line, or call `GET /api/slo/suggest` (a viewer may):

```sh
tumult slo suggest --service demo-app --range 7d
```

```text
Proposed SLIs from the telemetry of the last 7d. Each is an SLO to review before you save it.

demo-app in demo
  /orders availability: target 99.5 %, from 9962 good of 10000 events in 7 days
    SLO id: demo-app-demo-orders-availability
    Good: entry spans of service "demo-app" in environment "demo" with operation "/orders" whose status is not Error and whose HTTP status, when set, is below 500
    Valid: entry spans of service "demo-app" in environment "demo" with operation "/orders"
  /orders latency at most 250 ms: target 94 %, from 9530 good of 10000 events in 7 days
    SLO id: demo-app-demo-orders-latency
    Good: entry spans of service "demo-app" in environment "demo" with operation "/orders" that took at most 250 ms
    Valid: entry spans of service "demo-app" in environment "demo" with operation "/orders"
```

With `--json`, each proposal also has its SLO in the `slo` field, in the
shape of the SLO file. The rules:

| Step | Rule |
|---|---|
| Events | The entry spans of each service: spans of kind `server` or `consumer`. On a day when a service sent neither, its root spans count instead, but not the root of a Tumult run. A service that sends the histogram `http.server.request.duration` with an `http.route` is read from the histogram instead |
| Operations | The `http.route` of a span or point, else the span name. Each service and environment is proposed apart |
| Health checks | Left out: an operation with the word `health`, `healthz`, `healthcheck`, `livez`, `readyz`, `liveness`, `readiness` or `ping` in it, in any case |
| Busiest | The operations with the most events, until they carry 90 % of the events of the service |
| Availability | Good: the span status is not an error, and the HTTP status, when set, is below 500. A 404 is the fault of the client, so it is good |
| Latency | Good: the request took at most a threshold. The threshold is the 95th percentile rounded up to 100, 200, 250, 300 or 500 ms, 1, 2, 2.5, 3 or 5 s, and so on up to 50 s. For a histogram it is the bound of a bucket. Above 50 s, or above the last bucket, there is no latency SLI |
| Target | The SLI of each UTC day. Take the day at the 10th percentile and round it down to 99.9 %, 99.5 % or 99 %, else to a whole percent. Below 1 % there is no SLI |
| Window | 28 days, with no alert yet. Add the alerts when you review it |
| Notes | `few_days` when the events cover fewer than 7 days, `few_events` when there are fewer than 1,000. Check the target again later |

The events of a proposal are counted the way the daemon counts the days of
a saved SLO, so the numbers do not change when you save it. Spans and
histogram points that name an environment are proposed in that
environment. A caller with environment scopes gets the proposals of its own
environments only.

Tumult keeps the `service.name` of a metric point from version 3.0.10 on.
Points stored before name no service, so the proposer reads the spans of
that time.

## Pick a target and a window

- Use a rolling window of 28 days. Four whole weeks hold each weekday four
  times, so the quiet weekends do not move the result.
- Set a target you meet today. Look at the SLI of each day in the last weeks
  and pick a value at or below a normal bad day. Raise it later.
- Each extra nine costs a lot. The budget below is in minutes of full
  outage in 28 days, when traffic is even.

| Target | Error budget in 28 days | One outage of 2 h uses |
|---|---|---|
| 99 % | 6 h 43 min | 30 % of the budget |
| 99.5 % | 3 h 22 min | 60 % |
| 99.7 % | 2 h 1 min | 99 % |
| 99.9 % | 40 min | 3 budgets |

## Spend the error budget

The budget is there to be used: for releases, maintenance and experiments.
Agree in advance what the team does when it runs low, for example stop risky
releases and fix reliability first. This is the error budget policy.

A chaos experiment spends budget on purpose. Keep its blast radius small,
and stop it when the service suffers too much, with a
[guard](experiment-format.md#guards-and-controls).

## Alert on the burn rate

The burn rate is the error share seen divided by the budget (1 minus the
target). An alert fires when the burn rate is above its limit over both of
its windows. The long window shows the problem is real. The short window
shows it is still going on.

| Alert | Budget used | Long window | Short window | Burn rate |
|---|---|---|---|---|
| Page | 2 % | 1 h | 5 min | 14.4 |
| Page | 5 % | 6 h | 30 min | 6 |
| Ticket | 10 % | 3 days | 6 h | 1 |

These rates are for a 30-day window. For another window, the burn rate is
the budget used times the SLO window, divided by the long window.

The rate sets how soon you know. At 99.9 %, a full outage burns at 1,000 and
pages in about 1 minute. When 2 % of the requests fail, it burns at 20 and
pages after about 43 minutes.

Burn-rate alerts are the alert thresholds of DORA Art. 10(2) and the early
warning indicators of Art. 17(3)(a). The [DORA score](dora-score.md) has a
row for each.

## Use an SLO in a run

A run lasts minutes and an SLO weeks. A run never shows that an SLO is met.
It shows what a fault costs. Write the SLO as an [objective](objectives.md)
of the run:

| SLO | Objective of the run |
|---|---|
| Availability of 99.5 % | `during.error_rate`, `lte`, `0.005` |
| Latency of 300 ms | `probe.<name>.p95_ms`, `lte`, `300`. Under load: `load.latency_p95_ms` |
| Durability | `probe.<name>.lost_s`, `lte`, the RPO |

## Read an outage against RTS 2024/1772

Under DORA, a financial entity classifies its ICT incidents with the rules
of RTS 2024/1772 (Commission Delegated Regulation (EU) 2024/1772). It must
report a major incident. An SLO helps you see how close an outage comes to
the thresholds. It does not classify the incident: that stays with the firm.

An incident is major when it affected critical services and one of two
conditions holds (Art. 8(1)):

- (a) the threshold of Art. 9(5)(b) is met: a successful, malicious and
  unauthorised access that may lead to data losses, or
- (b) the thresholds of two or more other criteria of Art. 9(1) to (6) are
  met.

Critical services are ICT services that support critical or important
functions (Art. 6(a)). The criteria and their thresholds:

| Article | Criterion | The threshold is met when, in short |
|---|---|---|
| 9(1) | Clients, financial counterparts and transactions | Over 10 % of the clients of the service, or over 100,000 clients, are affected, or another limb such as the transactions holds |
| 9(2) | Reputation | For example, the media report it or clients complain again and again |
| 9(3) | Duration and service downtime | The incident lasts over 24 h, or a service that supports critical or important functions is down over 2 h |
| 9(4) | Geographical spread | It has an impact in two or more Member States |
| 9(5) | Data losses | It harms the availability, authenticity, integrity or confidentiality of data in a way that hurts the business or its compliance, or (b) the malicious access above |
| 9(6) | Economic impact | Costs and losses are over EUR 100,000 |

**Downtime over 2 hours and duration over 24 hours are one criterion.**
Both are limbs of Art. 9(3), and meeting both still counts once. So a long
outage alone is not a major incident. Art. 8(1)(b) needs a second
criterion, such as the clients of Art. 9(1).

Downtime counts from when the service is fully or partially unavailable to
its users until it is back at its level before the incident (Art. 3(2)). One
way to read partial: the error share is above what the target allows.

A run gives the times to add up:

| Time | Where it comes from |
|---|---|
| Time to detect | When the page alert would fire at the error share of the run |
| Time to act | The time your team needs to start the fix. Agree a number and write it down |
| Time to recover | The recovery the run measured (`recovery.mttr_s`) |

When the sum passes 2 hours, say it like this: handled as fast as in this
run, the fault would meet the duration and downtime criterion, which is 1
of the 2 criteria Art. 8(1)(b) needs. Never call a run a major incident.
Whether a real incident is major also depends on the clients, data, costs
and spread, and a run measures none of them. Client numbers come from the
business: mark a guess as an estimate.

## Sources

- Google SRE book: [Service level objectives](https://sre.google/sre-book/service-level-objectives/)
  and [Monitoring distributed systems](https://sre.google/sre-book/monitoring-distributed-systems/)
- Google SRE workbook: [Implementing SLOs](https://sre.google/workbook/implementing-slos/),
  [Alerting on SLOs](https://sre.google/workbook/alerting-on-slos/) and
  [Error budget policy](https://sre.google/workbook/error-budget-policy/)
- [The RED method](https://grafana.com/blog/2018/08/02/the-red-method-how-to-instrument-your-services/)
  and [the USE method](https://www.brendangregg.com/usemethod.html)
- [OpenSLO](https://github.com/OpenSLO/OpenSLO), a file format for SLOs
- [RTS 2024/1772](https://eur-lex.europa.eu/eli/reg_del/2024/1772/oj) and
  [DORA](https://eur-lex.europa.eu/eli/reg/2022/2554/oj) on EUR-Lex

## Next

- [Objectives](objectives.md): the numbers a run must meet.
- [DORA score](dora-score.md): coverage per article and a 1 to 5 level.
- [Disaster recovery](disaster-recovery.md): test that a system comes back
  in time.
