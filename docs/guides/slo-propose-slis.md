---
title: Find and propose SLIs
parent: SLIs and SLOs
grand_parent: Run experiments
nav_order: 1
summary: "Pick the numbers users feel, and let Tumult propose SLIs from the telemetry it holds"
---

# Find and propose SLIs

An SLI counts what a user feels: an answer that worked, an answer that
came in time. Tumult can read the telemetry it holds and propose an
availability SLI and a latency SLI for the busiest operations of each
service. It stores nothing: you review a proposal and save it as an SLO.
The steps with pictures are in [1. Pick an SLI](../sli-to-dora/1-pick-an-sli.md).

![The data of an SLO, from the SLO file to the DORA evidence](../images/3.0/diagrams/model-slo.svg)

## Where SLIs come from

| Method | What it lists | Use it for |
|---|---|---|
| Four golden signals | Latency, traffic, errors and saturation | A first look at any service |
| RED | Rate, errors and duration of each request-driven service | SLIs: errors give availability, duration gives latency |
| USE | Utilisation, saturation and errors of each resource, such as CPU, disk or a pool | Finding the cause. Not SLIs: users do not feel a busy CPU |

In OpenTelemetry, one request is one entry span of the service.

| OpenTelemetry field | What Tumult reads from it |
|---|---|
| Span kind `server` or `consumer` | One valid event |
| `http.route`, else the span name | The operation, such as `/jobs` |
| `http.response.status_code` | Bad at 500 or more |
| Span status error | Bad |
| Span duration | Fast enough, or not, for a latency SLI |
| Histogram `http.server.request.duration` with `http.route` | The same requests, counted by bucket |

See [Send telemetry](send-telemetry.md) to bring them into Tumult. For
storage, test durability with a DR run that measures the data lost: see
[Measure the RPO](objectives.md#measure-the-rpo).

## Ask for proposals

```bash
tumult slo suggest --service api-worker --range 30d --json
```

`GET /api/slo/suggest?service=api-worker&range=30d` gives the same (a
viewer may ask; `range` is `7d` by default). On the page **New SLO**,
choose **A proposal** and **Propose SLIs**.

![The page New SLO with the proposals of a service](../images/3.0/screenshots/slos-new.png)

## The fields of a proposal

| Field | Type | What it means | Example |
|---|---|---|---|
| `service` | text | The `service.name` of the telemetry | `api-worker` |
| `environment` | text or null | The environment the events name | `demo` |
| `operation` | text | The `http.route`, else the span name | `/jobs` |
| `kind` | `availability` or `latency` | What the SLI measures | `availability` |
| `threshold_ms` | number or null | The threshold of a latency SLI | `null` |
| `query` | object | The good and the valid events, in words | |
| `good_events`, `valid_events` | number | The events of the range | `8368`, `8400` |
| `days` | number | The days with valid events | `14` |
| `target` | number | A share the service meets today | `0.995` |
| `notes` | list | `few_days` under 7 days, `few_events` under 1,000 events | `[]` |
| `slo` | object | The proposal as an SLO file, ready to review | |

## The rules

| Step | Rule |
|---|---|
| Events | The entry spans of each service. On a day with none, its root spans count, but not the root of a Tumult run. A service that sends the histogram with an `http.route` is read from the histogram |
| Health checks | Left out: an operation with the word `health`, `healthz`, `healthcheck`, `livez`, `readyz`, `liveness`, `readiness` or `ping`, in any case |
| Busiest | The operations with the most events, until they carry 90 % of the events of the service |
| Availability | Good: the span status is not an error, and the HTTP status, when set, is below 500. A 404 is the fault of the client, so it is good |
| Latency | Good: at most a threshold. The threshold is the 95th percentile rounded up to 100, 200, 250, 300 or 500 ms, 1, 2, 2.5, 3 or 5 s, and so on up to 50 s. Above that, no latency SLI |
| Target | The SLI of the day at the 10th percentile (nearest rank), rounded down to 99.9 %, 99.5 % or 99 %, else to a whole percent. Below 1 %, no SLI |
| Window | 28 days, with no alert yet |

The events are counted as the daemon counts the days of a saved SLO, so
the numbers do not change when you save it. A caller with environment
scopes gets the proposals of its own environments only. Metric points
stored before version 3.0.10 name no service, so the proposer reads the
spans of that time.

## Worked example: the demo service api-worker

The demo sends 14 days of requests of `api-worker`. Each day has 600
requests to `/jobs` and 300 to `/jobs/{id}`. On an ordinary day 2
requests to `/jobs` fail; on the bad day, 3 days ago, 6 fail.

| Step | `/jobs` |
|---|---|
| Valid events | 14 x 600 = 8,400 |
| Bad events | 13 days x 2 + 1 day x 6 = 32 |
| Good events | 8,368 |
| SLI of each day, sorted | 99.00 % (the bad day), then 13 days at 99.67 % |
| Day at the 10th percentile | Rank 2 of 14 (14 / 10, rounded up): 99.67 % |
| Rounded down to a step | 99.5 % |
| Notes | none: 14 days and 8,400 events |

`/jobs` carries two thirds of the requests, under 90 %, so `/jobs/{id}`
is proposed too. Its days give the same target, 99.5 %. The demo saves
the `/jobs` proposal as the SLO `api-worker-jobs-availability`, with the
target the proposal gives.

## Next

- [Write and activate an SLO](slo-define.md): review the proposal and
  save it.
