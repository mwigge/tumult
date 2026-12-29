---
title: Forecasting and run impact
parent: Read the evidence
grand_parent: Guides
nav_order: 4
summary: "Expected ranges and how far a run pushed them"
---

# Forecasting and run impact

Tumult forecasts two things from the telemetry in the lake:

- **Where a metric is heading.** `GET /api/forecast` returns the recent
  series of a metric with a band for the next steps.
- **What a run did to the system.** `GET /api/runs/{id}/impact` compares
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

## Read the impact

The panel begins with what the run measured, and compares after that.

1. **The guard.** For a test that takes its target down by design: after how
   many seconds the target was back, of how many it had. Both count from the
   start of the fault.
2. **The checks.** For how long the checks of the steady state failed. This is
   the recovery time that every other page, `tumult analyze` and the reports
   show.
3. **The values.** What each check read before the fault, the highest since,
   and the last, with the unit. A check has the time it took to answer, in
   `ms`. For requests the lowest value is shown, for a fault makes them fall.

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
| `env` | your scopes | One environment; `403` outside your scopes |
| `range` | `24h` | History to learn from: `1h`, `6h`, `24h`, `7d`, `14d`, `30d`, `90d` |
| `horizon` | `24` | Steps to forecast, 1 to 1024 |

Both endpoints need the Viewer role. `404` means the metric or run is
unknown or has no samples. Forecasts are cached in the lake, so asking
again within one step costs nothing.

## Add the sidecar

The sidecar `tumult-forecastd` runs Mistral's Timestral model. Point the
daemon at it:

```sh
TUMULTD_FORECAST_URL=http://forecastd:8700 \
  docker compose -f docker/docker-compose.kronika.yml --profile forecast up
```

In the demo, write `TUMULTD_FORECAST_URL=http://forecastd:8700` into `.env` and
run `COMPOSE_PROFILES=forecast make demo`. `.env` keeps the profile too, so a
plain `make demo` starts the sidecar again. To switch it off, take the address
out of `.env` and run `COMPOSE_PROFILES= make demo`. The container goes, and the
weights stay in their volume.

On Kubernetes, apply `deploy/k8s/tumult-forecastd.yaml` and set
`TUMULTD_FORECAST_URL=http://tumult-forecastd:8700` on `tumultd`.

When the sidecar is unset, down or busy, the daemon answers with the
built-in Holt-Winters model and says why in
`provenance.fallback_reason` (`unreachable`, `timeout`, `bad_response`,
`rejected`, `busy` or `circuit_open`). After a failure the daemon skips
the sidecar for `TUMULTD_FORECAST_COOLDOWN_S` seconds (default `30`).

Start with the built-in model. Try the sidecar when your series have
patterns Holt-Winters cannot follow, and compare both on your own data:
the `provenance` of each answer makes that easy.

Install, weights, offline hosts and logs are in the
[sidecar README](https://github.com/mwigge/tumult/blob/main/forecastd/README.md).

### Size the sidecar

Measured with `Timestral-5M` on a CPU with four threads
(`FORECASTD_THREADS`), one forecast inside the sidecar:

| Context steps | Horizon | Median time |
|---|---|---|
| 512 | 24 | 25 ms |
| 4,096 | 96 | 105 ms |
| 32,768 | 24 | 508 ms |

The model loads in about two seconds and holds about 300 MB, so a 1 GB
memory limit is enough. At start the sidecar copies the weights to its
temporary directory to check them. Size the `emptyDir` of the Kubernetes
manifest to the model: 512Mi for `5M` and `28M`, 1Gi for `123M`, 2Gi for
`209M`. Only the 5M model was measured.

## Limits

- Under eight points of history the forecast is flat and marked
  `insufficient_history: true`. Short runs often show this.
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
