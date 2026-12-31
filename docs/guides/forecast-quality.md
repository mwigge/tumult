---
title: How good are the forecasts?
parent: Read the evidence
grand_parent: Guides
nav_order: 4.4
summary: "Both models on the same numbers of a small shop: how far off they were, and how often a harmless test is blamed"
---

# How good are the forecasts?

On steady numbers both models were two to five percent off, and equally good. On
numbers with jumps neither was good, and Timestral was a little closer.

This rests on **less than five hours of one small shop**. It is a first look, not a
proof. The recording goes on until 2027-01-29, and the numbers of all four
weeks come after that.

![The same readings with the forecast of both models: two dashed lines, each in its band](../images/3.2.0/screenshots/forecast-two-models.png)

The upper row is a usual forecast: half of the 35 were better, and half were
worse. The lower row is the worst one we saw. The report had just jumped, and
it was back at 6 ms two minutes later. No model could know that, so both bands
are wide.

## How we measured

```mermaid
flowchart LR
    accTitle: How the models were compared
    accDescr: The shop was recorded for 277 minutes, one reading a minute. Each model got 90 minutes of readings and made a forecast of the next 15 or 30 minutes. The forecast was compared with what then happened. The start moved on by 5 minutes, and it was done again.
    record[277 minutes<br/>of one shop] --> give[Give each model<br/>90 minutes]
    give --> ask[Ask for the next<br/>15 or 30 minutes]
    ask --> compare[Compare with what<br/>then happened]
    compare -->|5 minutes later| give
```

- We measured on 2026-12-31. The shop runs in Docker on one machine. We
  designed the rhythm of its traffic and two waits in its checkout. Each time was
  measured at the client.
- No fault was planned in this time.
- "The last value" is no model. It says that everything stays as it is now. A model
  that is not better than that is of no use for that number.

## Fifteen minutes ahead

Each row has 35 forecasts. The error is in percent of the usual value: 2.1 %
of 130.9 ms is 2.7 ms.

| Number | Usual value | Last value: error | Built-in: error | Timestral: error |
|---|---|---|---|---|
| Checkout, answer time (p95) | 130.9 ms | 2.7 % | **2.1 %** | **2.1 %** |
| Requests in a minute | 304 | 7.0 % | **5.1 %** | 5.2 % |
| List of orders, answer time (p95) | 1.2 ms | 44.1 % | 44.0 % | **39.8 %** |
| Report over all orders | 4.0 ms | 56.0 % | 54.5 % | **53.7 %** |

The band should hold 80 % of the readings. A narrow band says more than a wide
one. Its width is in percent of the usual value too:

| Number | Built-in: held | Built-in: width | Timestral: held | Timestral: width |
|---|---|---|---|---|
| Checkout, answer time (p95) | 79 % | 7 % | 83 % | 7 % |
| Requests in a minute | 81 % | 21 % | 81 % | 18 % |
| List of orders, answer time (p95) | 86 % | 109 % | 81 % | 81 % |
| Report over all orders | 84 % | 133 % | 80 % | 116 % |

## Thirty minutes ahead

Each row has 32 forecasts.

| Number | Last value: error | Built-in: error | Timestral: error | Built-in: held | Timestral: held |
|---|---|---|---|---|---|
| Checkout, answer time (p95) | 2.6 % | 2.2 % | **2.1 %** | 79 % | 84 % |
| Requests in a minute | 7.2 % | **5.3 %** | 5.4 % | 83 % | 85 % |
| List of orders, answer time (p95) | 51.7 % | 51.5 % | **43.9 %** | 83 % | 78 % |
| Report over all orders | 67.5 % | 64.2 % | **61.1 %** | 82 % | 79 % |

## What it means

| We saw | So |
|---|---|
| On steady numbers both models beat the last value, and are equal | The built-in model is enough there |
| On the report both models are hardly better than the last value | Do not trust the line for a number that is often calm and then jumps. Look at the band |
| There the band of both is wider than the usual value itself | They say honestly that they do not know |
| Both bands held 78 to 86 % of the readings | Read "8 of 10" as "about 8 of 10" |

Mind the limits. The forecasts overlap, as each begins 5 minutes after the last.
So 35 of them say less than 35 separate ones would. The two numbers with large
errors are also very small, a few milliseconds. And one shop is not your shop.

The built-in model is new in 3.2.0. On the same readings, the one of 3.1.4 was
further off in every row above, such as 3.6 % where the new one has 2.1 %.

## How often is a harmless test blamed?

**Metrics** says when a service left its band during a test. This can be wrong.
We let the built-in model judge tests that changed nothing, 2,000 for each
value. Here the readings are **made up**: noise from a generator, not a real
service. Timestral was not measured.

| Readings during the test | 20 readings before it | 60 before it | 300 before it |
|---|---|---|---|
| 1 | 0.35 % | 0.15 % | 0.05 % |
| 2 | 0.55 % | 0.25 % | 0.05 % |
| 3 | 0.75 % | 0.35 % | 0.1 % |
| 6 | 5.3 % | 1.55 % | 0.65 % |

So with 300 readings before it, a test of 6 readings was blamed wrongly 13 times
in 2,000. With noise that has a long slow side the values were up to 5.65 %.

A real service has peaks of its own, so expect more false alarms than here. And
there is a price: a small slowdown in a short test reads "too short to tell".

## Do it yourself

Compare both models on your own service:

1. [Turn on Timestral](turn-on-timestral.md). Open **Metrics**, choose the
   service, and write down what is predicted under the chart: the expected
   value, and the range of 8 of 10 readings. The badge says by which model.
2. Turn it off, load the page again, and write down the same.
3. Wait until that time is over. Read on the chart what really came.
4. Do it for a calm hour and for a busy one. One try says little: do ten or
   more.

To repeat our test, take one reading a minute. Give each model 90 of them, ask
for the next 15, move on by 5 minutes, and do it again. The error is the mean
distance between the expected value and the reading, divided by the median of
all readings.

## Next

- [Forecasting](forecasting.md): how to read the band, and which model to use
- [The forecast service, all settings](forecast-sidecar.md)
