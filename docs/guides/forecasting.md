---
title: Forecasting and run impact
parent: Read the evidence
grand_parent: Guides
nav_order: 4
summary: "Where a metric is heading, and what a run did to your system: how long it was down and what each check read"
---

# Forecasting and run impact

Tumult forecasts two things from the telemetry in the lake:

- **Where a metric is heading.** `GET /api/forecast` returns the recent
  series of a metric with a band for the next steps.
- **What a run did to the system.** `GET /api/runs/{id}/impact`
  says how long the target was down and what each check read, and compares
  that with the usual range where it can. The run page shows this as the
  **Impact** panel.

The built-in model needs no network and no model weights. A sidecar with
a larger model is optional. Every answer names the model that made it.

![How a forecast is made, with or without the sidecar](../images/3.0/diagrams/flow-forecast.svg)

## Read the band

A forecast gives three values for each future step: the 10th, 50th and
90th percentile. The chart draws the median as a dashed line and the 10
to 90 range as a shaded **80 % band**.

Read the band as: if the series keeps behaving as it did, about eight of
ten values fall inside it. It is not a promise and not an SLO. A value
outside the band is unusual for recent history, which is what a fault
should cause. The band grows wider the further ahead it looks.

## The numbers of a service

The page **Metrics** shows three numbers of each service that sends its server
spans to Tumult:

| Number | Metric | What it says |
|---|---|---|
| Answer time | `service_answer_time_p95` | 95 of 100 requests were answered within this time |
| Requests | `service_requests_per_second` | The requests the service answered each second |
| Errors | `service_error_share` | How many of 100 requests ended in an error |

- A solid line is measured. Dashes and a band are predicted, and a small sign
  names the model: "predicted by Timestral" or "predicted by the built-in model".
  The line "now" is where the measured part ends.
- The spans of Tumult itself do not count.
- The forecast does not learn from the time of a run, unless fewer than eight
  readings would be left.
- Five runs are compared: those in whose time the service left the band, then
  the newest. Each gets a band of its own, from the readings before it began.
  It needs 20 of them.
- The service left the band when one reading was farther out than the band is
  wide, or when more than half of six or more were outside on one side.
- One failed request is no problem. The band of the errors has room for at
  least one request more than usual in each step: with 50 requests in 10
  seconds, that is 2 %.
- Each level piece of the line is one reading, over the time it covers: 10
  seconds in the last hour, an hour in the last 14 days. A test that begins
  within a piece changes the whole piece.
- Two of ten readings are always outside a band of 80 %. When a run has fewer
  than six readings and most are a little outside, the page says "too short to
  tell".
- **Look closer** shows the time around the run that left the band. Readings
  far away are cut off there, so that you see the band.
- A run and a slow service in the same time is no proof of a cause. The page
  says when another test ran at that time.

The numbers are defined in the files `service_*.yaml` of the metrics folder.
When you upgrade a server that has a metrics folder of its own, copy them there.

## Read the impact

The panel begins with what the run measured, and compares after that.

![The panel Impact: the database was back in time, and what each check read before the fault, at its highest and at the end](../images/3.1.4/screenshots/story-impact.png)

1. **The guard.** For a test that takes its target down by design: after how
   many seconds the target was back, of how many it had. Both count from the
   start of the fault.
2. **The checks.** For how long the checks of the steady state failed. This is
   the recovery time that every other page, `tumult analyze` and the reports
   show.
3. **The values.** What each check read before the fault, the highest since,
   and the last, with the unit. A check has the time it took to answer, in
   `ms`. For
   requests it is the lowest value, since a fault makes them fall.

| Check | Before the fault | Highest since | Last | Reads that failed |
|---|---|---|---|---|
| `query-scalar-is-healthy` | 84 ms | 3,214 ms | 82 ms | 1 of 12 |

Below that, a chart of each check. It draws the usual range only when there
are readings enough to know one.

| `comparison` | Meaning |
|---|---|
| `usable` | At least 8 steady readings that differ: the chart shows the range, and how much of the fault lay outside it |
| `too_few_samples` | Fewer than 8. A run stops to read when its checks pass again, so a short run has one or two |
| `flat` | The range of the readings is next to nothing, as when each took the same time |

`comparison_reason` says why in words. Without a usable range no number is
compared with it: `impact_peak`, `during_peak`, `during_mean`, `post_mean` and
`during_outside_ratio` are `null`. With one, they count how far a reading is
from the usual value, in half band widths:

```text
impact = (reading − usual value) / ((upper − lower) / 2)
```

## Read the recovery

`recovery_time_s` runs from the first failed check to the first good one after
the last failure.

| `recovery_status` | Meaning |
|---|---|
| `recovered` | The checks failed and passed again. The time says how long it took |
| `no_outage` | No check failed |
| `unrecovered` | The checks did not pass again while the run watched |
| `undetermined` | They did, but an action of the run failed, so the time measures nothing |
| `not_measurable` | An older run, and no probe could be compared |

`recovery_from` is `checks`. A run stored before 3.0.4 did not keep what its
checks saw. Its recovery is read from the usual range, `recovery_from` is
`usual_range`, and the time runs from the end of the fault to the first of
three readings in a row inside the range. The same rule gives each probe its
own `recovery` block.

`planned_outages` holds what each guard with
[`back_within_s`](experiment-format.md#guards-and-controls) measured. It is
empty for a run stored before 3.1.4.

The usual range comes from the samples before the fault. A run with no
samples before the fault uses its settled samples after it instead
(`reference: post_backcast`). If the system had not recovered by
the end of the run, that view understates the impact.

## The forecast API

| Parameter | Default | Meaning |
|---|---|---|
| `metric` | required | A metric name from `/api/metrics` |
| `target` | all | One target system |
| `service` | none | One service, for the three metrics above |
| `route` | all | One route of that service, such as `GET /orders` |
| `env` | your scopes | One environment; `403` outside your scopes |
| `range` | `24h` | History to learn from: `1h`, `6h`, `24h`, `7d`, `14d`, `30d`, `90d` |
| `horizon` | `24` | Steps to forecast, 1 to 1024. For a service: a quarter of the range, and 0 for the readings alone |

Both endpoints need the Viewer role. `404` means the metric or run is
unknown or has no samples. Forecasts are cached in the lake, so asking
again within one step costs nothing.

## Add the sidecar

`tumult-forecastd` runs a larger model beside the daemon. Start with the built-in
one. Try the sidecar when your series have patterns it cannot follow:
[The forecast sidecar](forecast-sidecar.md).

## Limits

- Under eight points of history the forecast is flat and marked
  `insufficient_history: true`. Short runs often show this.
- The built-in model follows a climb only when it is clear against the noise.
  One that began a short while ago can read as "about the same".
- The band learns from the recent past. A deploy or an incident in that
  window counts as normal.
- Impact is not a cause. Anything else that happened during the fault
  counts too.
- Recovery is measured to one read of the checks, one second as a rule.
- The window of `GET /api/forecast` ends at the last whole minute, or the
  last whole hour for `30d` and `90d`. A point newer than that counts once
  its minute or hour is over, though `GET /api/timeseries` already shows
  it. So right after a run the forecast can answer 404 `no points ... up
  to the last whole minute`. The window stays put this way, so a chart
  that polls reuses the cached forecast and never fits a part of a step.

## Next

- [Performance verdicts](performance-regression.md): is a new version slower?
- [Star Map](star-map.md): where the evidence sits.
