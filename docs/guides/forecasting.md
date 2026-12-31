---
title: Forecasting
parent: Read the evidence
grand_parent: Guides
nav_order: 4
summary: "What a forecast in Tumult says, how to read its band, and which of the two models makes it"
---

# Forecasting

A forecast says where a number of your service is heading, and how far off a
reading may be. With it you see two things: what comes next, and when a test
pushed the service out of what was expected.

Some numbers in Tumult are measured, and some are predicted by a model. A badge
tells you which:

| You see | Badge | Which model |
|---|---|---|
| The solid line on **Metrics**, left of the line "now" | measured | None |
| The dashed line and its band, right of "now" | predicted by the built-in model, or predicted by Timestral | Timestral when you [turned it on](turn-on-timestral.md) and it answered. Else the built-in model |
| "Expected then" and the band of a past test | The same two | The same rule, for each test on its own |
| The usual range on [the page of a run](run-impact.md) | None. A line under the charts names the model | As for the dashed line |
| "Will reach its limit", on **Metrics** and **Overview** | predicted by the built-in model | Always the built-in model |
| "Usual at this hour", in **Odd behaviour and limits** | None. It is a comparison with the same hour of the four weeks before | None |

Tumult names Timestral only where Timestral made the number.

![The page Metrics: the measured line of demo-app ends at the line now, and goes on as predicted dashes inside a band](../images/3.2.0/screenshots/metrics-forecast-built-in.png)

You need to set up nothing. Tumult has a model built in. A larger one, the
forecast service with the model Timestral, is optional.

| You want to | Go to |
|---|---|
| See a forecast in the demo, in ten minutes | [See where a service is heading](see-where-a-service-is-heading.md) |
| Use the larger model | [Turn on Timestral](turn-on-timestral.md) |
| Know how far to trust it | [How good are the forecasts?](forecast-quality.md) |
| Read what a run did to its target | [The impact of a run](run-impact.md) |

## Read the band

| In the chart | It says |
|---|---|
| Solid line | What was measured |
| Line "now" | Here the measured part ends. What comes after it is predicted |
| Dashed line | What is expected. Half of the readings should be above it, and half below |
| Shaded band | Where 8 of 10 readings should be. It is called an 80 % band |

An example, from the demo:

| Part | In words |
|---|---|
| Measured | The last reading is 112 ms |
| Predicted | In 15 minutes about 117 ms, and 8 of 10 readings from 104 to 131 ms |

- A reading of 125 ms is as expected.
- A reading of 135 ms is a little outside. That is nothing yet: 2 of 10
  readings are outside on a normal day.
- A reading of 2,000 ms is far outside. Something happened.

The band is no promise and no SLO. It says what comes next if the service goes
on as it did. A narrow band means that the service was steady. A wide band
means that it was not, or that the forecast looks far ahead.

## How a forecast is made

```mermaid
flowchart TD
    accTitle: From a page to a forecast
    accDescr: You open the page Metrics or the page of a run. Tumult reads the readings from the lake. When the forecast service is turned on and answers, Timestral makes the forecast. When it is off, or does not answer, the built-in model makes it. The page draws the band, and a badge says who made it.
    open[You open Metrics<br/>or the page of a run] --> read[Tumult reads the<br/>readings in the lake]
    read --> on{Is the forecast<br/>service turned on?}
    on -->|no| built[Built-in model]
    on -->|yes| answers{Does it answer?}
    answers -->|yes| timestral[Timestral]
    answers -->|no| built
    built --> page[The band, and a badge<br/>that says who made it]
    timestral --> page
```

So there is always a forecast, and the page always says who made it:

| Badge on the page Metrics | It means |
|---|---|
| predicted by the built-in model | The forecast service is not turned on. This is the default |
| predicted by Timestral | It is on, and it answered |
| predicted by the built-in model, with the sentence "The forecast service did not answer, so the built-in model made this forecast." | It is on, and it is away or busy. See [what to do](turn-on-timestral.md#it-does-not-work) |

## The two models

| | Built-in model | Timestral |
|---|---|---|
| What it is | A few formulas (Holt-Winters). It takes the one that fits your readings best: a level, a level that drifts, a straight line, or a pattern that repeats | A neural network of Mistral AI, trained on many series before you got it |
| Setup | None. It is in `tumultd` | One more container |
| Network | None | One download, then only between `tumultd` and the service |
| Memory | Part of `tumultd` | About 220 MB in the demo |
| Licence | Apache-2.0, as Tumult | [A licence of its own](forecast-sidecar.md#the-licence-of-the-model), with a limit for large companies |
| Learns from your data | It fits each forecast anew | It reads your numbers for each forecast and keeps nothing |

Which model makes which forecast:

| Forecast | Service off | Service on |
|---|---|---|
| The line ahead on **Metrics** | Built-in | Timestral |
| The band of each test on **Metrics** | Built-in | Timestral |
| The usual range in the [impact of a run](run-impact.md) | Built-in | Timestral |
| [Will reach its limit](odd-behaviour.md#the-next-seven-days), on **Metrics** and **Overview** | Built-in | Built-in |

## Which one to use

Start with the built-in model.

| Your numbers | Use |
|---|---|
| Steady, with some noise | The built-in model. In our [comparison](forecast-quality.md) both were as good |
| Often calm, with jumps now and then | Either. Timestral was a little closer there, and neither was good |
| You may not run one more container, or the licence does not fit | The built-in model |

The comparison is five hours of one shop. Your numbers are others, so look at
both on your own.

## The numbers of a service

The page **Metrics** shows three numbers of each service that sends its server
spans to Tumult:

| Number | Metric | What it says |
|---|---|---|
| Answer time | `service_answer_time_p95` | 95 of 100 requests were answered within this time |
| Requests | `service_requests_per_second` | The requests the service answered each second |
| Errors | `service_error_share` | How many of 100 requests ended in an error |

The range you choose decides what the model learns from and how far it looks:

| Range | One reading covers | It looks ahead |
|---|---|---|
| 1 hour | 10 seconds | 15 minutes |
| 6 hours | 1 minute | 1.5 hours |
| 24 hours | 5 minutes | 6 hours |
| 7 days | 30 minutes | 42 hours |
| 14 days | 1 hour | 3.5 days |

A model knows only the range you chose. Does your traffic have a rhythm of
day and night? Choose 7 or 14 days: the built-in model must see a pattern
three times before it uses it.

The line is made of level pieces. Each piece is one reading, over the time it
covers. A test that begins within a piece changes the whole piece, so the line
can rise a little before the mark of the test.

How a test is compared:

| Question | Answer |
|---|---|
| Which tests? | Five: those in whose time the service left the band, then the newest |
| Compared with what? | A band of its own, from the readings before the test began. It needs 20 of them |
| When did the service leave the band? | When one reading was farther out than the band is wide, or when more than half of six or more were outside on one side |
| And in a short test? | With fewer than six readings, most of them a little outside, the page says "too short to tell" |
| And one failed request? | It is no problem. The band of the errors has room for at least one request more than usual in each step: with 50 requests in 10 seconds, that is 2 % |
| Does the forecast learn from the time of a test? | No, unless fewer than eight readings would be left |
| What does **Look closer** show? | The time around the test that left the band. Readings far away are cut off there, so that you see the band |
| Was the test the cause? | The page cannot know. It says when another test ran at that time |

The spans of Tumult itself do not count. The numbers are defined in the files
`service_*.yaml` of the metrics folder. When you upgrade a server that has a
metrics folder of its own, copy them there.

## Read the impact

The page of a run compares what its checks read with a forecast too. It has a
page of its own: [The impact of a run](run-impact.md).

## Limits

- A forecast knows the past only. It does not see a deploy or a campaign that
  comes tomorrow.
- An incident in the range counts as normal. Choose a range without it.
- With fewer than eight readings there is no real forecast. The page
  **Metrics** says so and draws none.
- The built-in model follows a climb only when it is clear against the noise.
  One that began a short while ago reads as "about the same": it must have
  held for about half of the range.
- After a jump the band is wide for a while, as the number can go back or jump
  again.
- Leaving the band is a sign and not a verdict. Your test passes or fails by
  its own checks.

## The forecast API

`GET /api/forecast` returns the readings of a metric with a band for the next
steps. It needs the Viewer role.

| Parameter | Default | Meaning |
|---|---|---|
| `metric` | required | A metric name from `/api/metrics` |
| `target` | all | One target system |
| `service` | none | One service, for the three metrics above |
| `route` | all | One route of that service, such as `GET /orders` |
| `env` | your scopes | One environment; `403` outside your scopes |
| `range` | `24h` | History to learn from: `1h`, `6h`, `24h`, `7d`, `14d`, `30d`, `90d` |
| `horizon` | `24` | Steps to forecast, 1 to 1024. For a service: a quarter of the range, and 0 for the readings alone |

| Field of the answer | Meaning |
|---|---|
| `forecast.quantiles` | Three values for each step: the 10th, 50th and 90th percentile. The first and the last are the edges of the band |
| `forecast.insufficient_history` | `true` with fewer than eight readings. The forecast is then flat |
| `forecast.degenerate_band` | `true` when the readings hardly differ, and the band was made a little wider than they give |
| `provenance.model` | `holt-winters`, the built-in model, or `timestral` |
| `provenance.weights_hash` | The [fingerprint](forecast-sidecar.md#the-fingerprint-of-the-model-files) of the model files. `none` for the built-in model |
| `provenance.fallback_reason` | [Why the forecast service did not answer](forecast-sidecar.md#when-the-service-is-away). `null` when nothing went wrong |
| `cached` | `true` when Tumult answered with a stored forecast |

`404` means that the metric is unknown or has no readings. Answers are stored,
so asking again within one step costs nothing.

The history ends at the last whole minute. With steps longer than a minute it
ends at the last whole step. A newer reading counts once its step is over,
though `GET /api/timeseries` shows it already. So right after a run the answer
can be `404` with `no points ... up to the last whole minute`.

## Next

- [See where a service is heading](see-where-a-service-is-heading.md): the demo, step by step.
- [See odd behaviour early](odd-behaviour.md): each hour, compared with the
  weeks before.
- [Performance verdicts](performance-regression.md): is a new version slower?
