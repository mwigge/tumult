---
title: "How-to: see where a service is heading"
parent: Read the evidence
grand_parent: Guides
nav_order: 4.1
summary: "Seven steps in the demo: read a forecast, start a test, and see the service leave the expected band"
---

# See where a service is heading

In the demo a small shop, `demo-app`, gets about three requests a second. You read
its forecast, pause its database, and see the shop leave the expected band.
Once the demo is up, this takes about ten minutes.

```mermaid
flowchart LR
    accTitle: The seven steps
    accDescr: Start the demo, open Metrics, choose the shop, read the forecast, start a test and approve it, see the line leave the band, and read who made the forecast.
    start[1. Start<br/>the demo] --> open[2. Open<br/>Metrics]
    open --> choose[3. Choose<br/>the shop]
    choose --> read[4. Read the<br/>forecast]
    read --> test[5. Start<br/>a test]
    test --> left[6. See it leave<br/>the band]
    left --> who[7. Read who<br/>made it]
```

## 1. Start the demo

You need [what the install needs](../get-started/index.md). In the `tumult`
folder:

```bash
make demo
```

The first build takes a long time. The last lines show the addresses.

**You should see:** `Start here: open http://localhost:8088/ and select Take
the tour.`

## 2. Open the page

Open <http://localhost:14318/metrics>. Sign in as `admin` with the password
`admin`.

**You should see:** three panels, **Odd behaviour and limits**, **Your
services** and **All metrics**. This page is about the second one.

## 3. Choose the shop

In **Your services**, choose:

| Control | Choose |
|---|---|
| Service | `demo-app` |
| Route | all routes |
| Number | **Answer time** |
| Time | **1h** |
| **Show forecast** | On. It is on when you open the page |

**You should see:** a solid line up to a line "now", and after it a dashed line
in a shaded band. The solid line is **measured**. The rest is **predicted**.

![The panel Your services with demo-app: the measured line, the dashed line and the band](../images/3.2.0/screenshots/metrics-forecast-built-in.png)

## 4. Read the line, the dashes and the band

| In the chart | It says |
|---|---|
| Solid line | Measured. Each reading covers 10 seconds |
| Dashed line | Predicted: what is expected in the next 15 minutes |
| Shaded band | Predicted: where 8 of 10 readings should be |

**You should see** the same in words under the chart. First what was measured,
such as a last reading of 112 ms. Then what is predicted, such as about 117 ms
in 15 minutes, and 8 of 10 readings from 104 to 131 ms.

`make demo` has run some tests already, so there may be a peak and a bold
sentence about it. Your own test comes next.

## 5. Start a test

The test freezes the database of the shop for 3 seconds. Nothing starts before
you approve it.

1. Open <http://localhost:8088/tour/> in a second tab.
2. Choose the lesson **Break one part of the demo**.
3. Under **The experiment**, choose **Pause a container**.
4. Tick **I understand this breaks a part of the demo app of this stack**.
5. Select **Run the lesson**. The page says **A person approves this run**.
6. Select **Open the request in Krönika**, and there select **Approve**.

**You should see:** the run start. It takes less than a minute, and the page
of the tour then says that it went as planned.

![The tour lesson Break one part of the demo with its experiments](../images/3.1.2/screenshots/tour-domains.png)

## 6. See the line leave the band

Wait one minute after the run is over, as the chart shows whole minutes only.
Then load **Metrics** again.

**You should see:** a bold sentence above the chart, such as "demo-app
answered in 748 ms during the test ... 96.6 to 133 ms was expected."

One high peak makes the band look like a thin line. Select **Look closer**.

![Look closer at one test: the line goes far above the band while the test runs, and comes back into it](../images/3.2.0/screenshots/metrics-left-the-band.png)

The table under the chart has the same facts for up to five tests:

| Column | What it says |
|---|---|
| How it did | **slower than expected**, **as expected**, or **too short to tell** |
| Farthest reading | The reading that was farthest from the band |
| Expected then | The band at that moment. It is predicted, and a badge says by which model |
| Readings outside | How many readings of the test were outside, of how many |

It may add "2 other tests ran at that time". Then any of them can be the cause.

## 7. Read who made the forecast

**You should see** the badge **predicted by the built-in model** beside the
prediction, and "Forecast by the built-in model" in the chart after the line
"now".

That is the default. To use the larger model, [turn on Timestral](turn-on-timestral.md).

## It looks different

| You see | Why | Do this |
|---|---|---|
| No service answered a request | The demo has just started, or its traffic stopped | Wait two minutes and load the page again. Then run `make demo`: it starts what is not running |
| Too little history for a forecast | It needs 8 readings of 10 seconds | Wait two minutes |
| Your test is not in the table | Its last minute is not over, or five others come first | Wait a minute. The tests that left the band are first, then the newest |
| **too little history before it** beside your test | It needs 20 readings before the test, more than 3 minutes | Start the test again later |
| **as expected** beside your test | The pause hit few requests | Start the test again. That is a real answer too |
| Nothing at port 14318 | Another program had the port | Use the address that `make demo` prints |

## Next

- [Forecasting](forecasting.md): the band and the two models, explained.
- [Send telemetry](send-telemetry.md): see the same for a service of yours.
- [The impact of a run](run-impact.md): what the checks of a test read.
