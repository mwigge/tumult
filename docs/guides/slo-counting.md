---
title: How an SLO is counted
parent: SLIs and SLOs
grand_parent: Run experiments
nav_order: 3
summary: "One row a day in slo_daily, and the sums that give the attainment, the budget left and the burn rate"
---

# How an SLO is counted

The daemon counts the good and the valid events of each SLO one UTC day at
a time, and keeps each day in the lake. A window adds up its days, so it
does not depend on how long the lake keeps the spans.

![The data of an SLO: the day job reads the telemetry and stores one row a day in slo_daily; the window sums read those rows](../images/3.0/diagrams/model-slo.svg)

## The table slo_daily

| Column | Type | What it means | Example |
|---|---|---|---|
| `slo_id` | text | The SLO | `api-worker-jobs-availability` |
| `slo_version` | number | The version the day was counted by | `2` |
| `as_of` | date | The UTC day | `2026-12-15` |
| `environment` | text | The environment of the events | `demo` |
| `good` | number | Good events of the day | `594` |
| `valid` | number | Valid events of the day | `600` |
| `computed_at_ns` | number | When the day was counted | |

A day without events is kept as 0 of 0. A new version counts its window
again from the spans still in the lake.

## What counts as an event

| What | Rule |
|---|---|
| Valid event, from spans | An entry span of the service: kind `server` or `consumer`. On a day with neither, its root spans |
| Valid event, from a histogram | The requests each point of the histogram counts, for the `service.name` of the SLO. A point is read on its own, not as a running total |
| Operation | The `http.route`, else the span name. With `operations` in the file, only those count |
| Environment | With `environment` in the file, only the events of that environment count |
| Good, availability | The span status is not an error, and the HTTP status, when there is one, is below `http_status_below` |
| Good, latency | At most `threshold_ms`. For a histogram, the requests of each bucket whose upper bound is at most the threshold, in seconds |

## When the daemon counts

| When | What happens |
|---|---|
| At start | Fills the days missed while the daemon was down |
| 10 minutes after each UTC midnight | Counts the day that just ended, so late spans are in |
| Once an hour | Counts every day of the window again |
| A save or a decision in Krönika | Counts the window of the new version at once |

Only the newest version of each SLO is counted, a draft or active. A
retired SLO is not. A day that now has more valid events than the lake
holds takes the new count, within the hour. A count with the same or fewer
valid events changes nothing, so a day keeps its events when its spans
are gone. Late telemetry, a backlog of a collector or an import of old
spans enters on its own: you never recount by hand.

## The sums

Over the valid events of the window:

| Number | Sum | Example: 995 good of 1,000, target 99 % |
|---|---|---|
| Attainment | good / valid | 99.5 % |
| Error budget | (1 - target) x valid: the bad events the target allows | 10 bad events |
| Budget left | 1 - bad / error budget, from 100 % down to 0 % | 5 bad of 10: 50 % |
| Burn rate | (bad / valid) / (1 - target) | 0.5 |
| Burn rate of the last day | The same sum on the last complete UTC day | |

- When the data is shorter than the window, the sums use the days there
  are.
- A budget spent more than once shows 0 % left, never less.
- A window with no valid event has no attainment and no budget. It is
  never a met SLO.
- An alert fires when the burn rates of its long and its short window are
  both at or above its `burn_rate`. A window with no event burns nothing.
- Days cannot tell a window shorter than a day. On the counts of the lake,
  an alert with a short window under a day says "needs counts finer than
  a day". On the samples of a run, every window can be read.

## Worked example: the demo SLO

A fresh demo sends 14 days of requests of `api-worker`: 600 to `/jobs` and
300 to `/jobs/{id}` a day, with one bad day 3 days ago. These are the
rows of `slo_daily` for `api-worker-jobs-availability` (`/jobs`, HTTP
status below 500):

| `as_of` | `good` | `valid` | SLI |
|---|---|---|---|
| 14 to 4 days ago, each day | 598 | 600 | 99.67 % |
| 3 days ago, the bad day | 594 | 600 | 99.00 % |
| 2 days ago and yesterday, each day | 598 | 600 | 99.67 % |

Step by step, with a target of 99.5 %:

| Step | Sum | Result |
|---|---|---|
| Valid events | 14 x 600 | 8,400 |
| Bad events | 13 x 2 + 6 | 32 |
| Attainment | 8,368 / 8,400 | 99.62 %, met |
| Error budget | 0.005 x 8,400 | 42 bad events |
| Budget left | 1 - 32 / 42 | 23.81 % |
| Burn rate of the window | (32 / 8,400) / 0.005 | 0.76 |
| Burn rate of the last day | (2 / 600) / 0.005 | 0.67 |

The three SLOs of the demo, counted the same way:

| SLO | Target | Bad of valid | Attainment | Budget left | Last day | Advice |
|---|---|---|---|---|---|---|
| `api-worker-jobs-availability` | 99.5 % | 32 of 8,400 | 99.62 % | 23.81 % | 0.67 | care |
| `api-worker-jobs-latency` (300 ms) | 95 % | 396 of 8,400 | 95.29 % | 5.71 % | 0.40 | protect |
| `api-worker-job-status-availability` (draft) | 99.9 % | 19 of 4,200 | 99.55 % | 0 %, spent | 3.33 | freeze |

![The SLOs page of the demo with these numbers](../images/3.0/screenshots/slos.png)

Why each SLO gets its band is in [Read the test advice](slo-test-advice.md).

## Next

- [Read the test advice](slo-test-advice.md)
- [Use an SLO in a run](slo-in-a-run.md)
