---
title: The impact of a run
parent: Read the evidence
grand_parent: Guides
nav_order: 4.5
summary: "What a run did to your system: how long it was down, what each check read, and how that compares with the usual range"
---

# The impact of a run

You ran a test. How long was the target down, and what did your checks see?
The panel **Impact** on the page of the run answers that.

```mermaid
flowchart LR
    accTitle: How the impact of a run is made
    accDescr: The checks of a run take readings. With 8 or more steady readings before the fault, or after it when there are none before, a model makes a usual range. Tumult compares the readings since the fault with that range. With fewer readings there is no range, and the panel shows the times and the values alone.
    checks[Readings of<br/>the checks] --> enough{8 or more<br/>steady ones?}
    enough -->|yes| range[The usual range]
    enough -->|no| alone[Times and values<br/>alone]
    range --> compare[Compared with the<br/>readings since the fault]
    compare --> panel[The panel Impact]
    alone --> panel
```

## Read the panel

It begins with what the run measured, and compares after that.

![The panel Impact: the database was back in time, and what each check read before the fault, at its highest and at the end](../images/3.1.4/screenshots/story-impact.png)

1. **The guard.** For a test that takes its target down by design: after how
   many seconds the target was back, of how many it had. Both count from the
   start of the fault.
2. **The checks.** For how long the checks failed, from the first failed one
   to the first good one after the last failure. This is the recovery time
   that every other page, `tumult analyze` and the reports show.
3. **The values.** What each check read before the fault, the highest since,
   and the last. For a check the value is the time it took to answer. For
   requests it shows the lowest value, since a fault makes them fall.

| Check | Before the fault | Highest since | Last | Reads that failed |
|---|---|---|---|---|
| `query-scalar-is-healthy` | 84 ms | 3,214 ms | 82 ms | 1 of 12 |

In this example the check took 84 ms before the fault and up to 3,214 ms
since. One of 12 reads failed. At the end it was as fast as before.

## Read the chart

Below the values there is a chart of each check. The dashed line is the usual
value, and the band is the usual range. It is a [forecast](forecasting.md):
what the check would have read without the fault. A line under the charts
names the model that made it.

| You see | Why |
|---|---|
| A line and a band | There were at least 8 steady readings, and they differ |
| A line without a band | There were fewer than 8. A run stops to read when its checks pass again, so a short run has one or two |
| A band that is nearly a line | The readings were nearly the same, so Tumult gives no number for how far off the fault was |

The band comes from the readings before the fault. A run with none before it
uses the settled readings after it. When the system had not recovered by the
end of such a run, the chart shows less impact than there was.

## Limits

- Impact is not a cause. Anything else that happened during the fault
  counts too.
- Recovery is measured to one read of the checks, one second as a rule.

## The fields of the API

`GET /api/runs/{id}/impact` needs the Viewer role. `404` means that the run is
unknown or has no readings of checks.

| `recovery_status` | Meaning |
|---|---|
| `recovered` | The checks failed and passed again. `recovery_time_s` says how long it took |
| `no_outage` | No check failed |
| `unrecovered` | The checks did not pass again while the run watched |
| `undetermined` | They did, but an action of the run failed, so the time measures nothing |
| `not_measurable` | An older run, and no probe could be compared |

| `comparison` | Meaning |
|---|---|
| `usable` | There is a range, and the numbers below count from it |
| `too_few_samples` | Fewer than 8 steady readings |
| `flat` | The range is next to nothing |

`comparison_reason` says why in words. With a usable range, `impact_peak`,
`during_peak`, `during_mean` and `post_mean` count how far a reading is from
the usual value, in half band widths:

```text
impact = (reading − usual value) / ((upper − lower) / 2)
```

`during_outside_ratio` is the share of the readings in the fault that were
outside the range. Without a usable range all five are `null`.

| Field | What it holds |
|---|---|
| `recovery_from` | `checks`. For a run stored before 3.0.4, which did not keep what its checks saw, it is `usual_range`: the time then runs from the end of the fault to the first of three readings in a row inside the range. The same rule gives each probe its own `recovery` block |
| `planned_outages` | What each guard with [`back_within_s`](experiment-format.md#guards-and-controls) measured. Empty for a run stored before 3.1.4 |
| `reference` | `baseline`: the range comes from the readings before the fault. `post_backcast`: from those after it |
| `provenance` | [Who made the forecast](forecasting.md#the-forecast-api), and why the built-in model stepped in |

## Next

- [Forecasting](forecasting.md): how to read a band, and which model makes it.
- [Run detail](../reference/kronika-runs.md#run-detail): the whole page of a run.
- [Disaster recovery](disaster-recovery.md): test that a system comes back in
  time.
