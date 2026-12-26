---
title: Set an SLO and spend its budget
parent: The performance lab
grand_parent: Learn labs
nav_order: 7
summary: "Pick the journey users care about, find its SLI with RED on your own baseline, and see what a load past the queue costs the SLO of the shop"
---

# Set an SLO and spend its budget

The seventh lesson of [the performance lab](performance-lab.md). You set
the SLO of the shop as the [SLI and SLO guide](../guides/slis-and-slos.md)
does: pick the journey users care about, find its SLI with RED on your own
baseline, and read the SLO file. Then 48 users buy at once, more than the
shop holds, and `tumult slo check` says what the run did to the SLO.

The same steps on your own system are in the series From SLI to DORA:
[1. Pick an SLI](../sli-to-dora/1-pick-an-sli.md),
[2. Set an SLO and its budget](../sli-to-dora/2-set-an-slo.md) and
[4. Read the evidence](../sli-to-dora/4-read-the-evidence.md).

```mermaid
flowchart LR
  accTitle: From a journey to what a run cost the SLO
  accDescr: Pick the journey users care about, the checkout. RED on your baseline gives the candidate SLIs. The SLO file of the shop holds the SLI and its target. The run puts 48 users on the shop. tumult slo check reads the samples of the probe checkout of the run and says whether the run met the target.
  journey["Journey<br/>buy in the shop"] --> red["RED on<br/>your baseline"]
  red --> slo["SLO file<br/>99.5 % over 30 days"]
  slo --> run["Run<br/>48 users"]
  run --> check["tumult slo check"]
```

You need the lesson
[Catch a regression between builds](perf-lesson-regression.md) done. The
candidate SLIs come from your run of
[Measure a baseline](perf-lesson-baseline.md).

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Set an SLO and spend its
budget**. The run promises that at most 0.5 % of the checkouts of the
probe fail, at most 1 % of the checkouts of the load fail, and at least
300 checkouts a second. The panel **Set the SLO first** comes before the
prediction.

![The lesson Set an SLO and spend its budget with its promises and the panel Set the SLO first](../images/3.0/screenshots/perf-slo.png)

## 2. Pick the journey

Under **Which journey of the shop do its users care about?**, choose one.
Users buy, so the SLO is for the checkout. Users never call `/health` or
the control API. A wrong choice says why, and the run waits until you pick
the checkout.

![The journey Buy in the shop picked, with why it is right](../images/3.0/screenshots/perf-slo-journey.png)

## 3. Read the candidate SLIs

**Candidate SLIs from your baseline, with RED** reads your newest run of
Measure a baseline:

| RED | Your baseline | What it gives |
|---|---|---|
| Rate | About 200 checkouts a second | No SLI: it says how many events the budget holds |
| Errors | 0 % failed | An availability SLI: a checkout works, no 5xx |
| Duration | p95 about 20 ms | A latency SLI: a checkout takes at most 100 ms, the p95 rounded up |

USE explains the numbers: the 8 workers are the utilisation, the queue of
32 is the saturation, and a full queue gives the errors.

![The three cards of rate, errors and duration from your baseline](../images/3.0/screenshots/perf-slo-red.png)

## 4. Read the SLO file

**The SLO the run checks** shows the one SLO file of the shop,
`perf-lab/perflab/slos/checkout.slo.yaml`. It takes the availability SLI:
99.5 % of the checkouts work over 30 days. That is an error budget of 216
minutes of full outage. Each sample of the probe `checkout` of a run is
one event: one checkout, as a user buys.

![The SLO file of the shop as the lesson shows it](../images/3.0/screenshots/perf-slo-file.png)

## 5. Predict

Under **Predict first**: what do 48 users do to the SLO? Choose one.

## 6. Run the lesson

Select **Run the lesson**. The run sets the shop to build 1.0.0 and sends
48 users for 30 seconds. The run gets the SLO file
(`tumult run --slo`), so its journal says what the run cost the budget.

![The SLO lesson run in progress under load, with your prediction](../images/3.0/screenshots/perf-slo-run.png)

## 7. Read what the run cost the SLO

The 8 workers and the 32 places of the queue hold 40 users. The other 8
get 503 at once and ask again at once, so the queue stays full. In a run
on a laptop:

| Number | 48 users |
|---|---|
| Checkouts of the load that failed | 96 % |
| Checkouts of the probe that failed | About 8 or 9 of 10 |
| tumult slo check | Missed: far below 99.5 % good, such as 12 % or 20 % |
| Burn rate | About 160 to 175: at that pace the budget of 30 days is gone in less than 5 hours |

**The SLO lab-checkout-availability** says the result in words, and the
command that gave it. Its line **Test advice of this run alone** reads
freeze: the events of the run alone spent the whole budget. The lesson
breaks the SLO on purpose, so the run deviated; the checks of the lesson
decide whether it is done. Every other lesson of the lab keeps the SLO: a
slow checkout still works.

![The line of the SLO check, missed, and the journal checks](../images/3.0/screenshots/perf-slo-check.png)

## 8. Check the SLO yourself

1. Select **Tumult journal** to save the journal of the run. Your browser
   saves it as `tumult-<run id>.toon`, with the id of your run, most often
   in your Downloads folder. The SLO line of the run shows the same name in
   its command.
2. From the root of your clone of Tumult, run the check that the lab ran.
   Give the path of the file you saved:

   ```sh
   tumult slo check perf-lab/perflab/slos/checkout.slo.yaml --journal ~/Downloads/tumult-<run id>.toon
   ```

It exits 1 because the run missed the target. Open your run of Measure a
baseline under **Your runs**, save its journal too, and check it the same
way: each checkout of the probe worked, so it exits 0. The SLO is a target
the shop meets on a normal day, and a load past its capacity breaks it.

![The output of tumult slo check in a terminal](../images/3.0/screenshots/perf-slo-cli.png)

## 9. Open the run and the SLO in Krönika

Under **Saved in Krönika**, select **Open the run in Krönika**. Its panel
**SLO budget** shows the share of the budget the run spent. The page
**SLOs** of Krönika lists `lab-checkout-availability` as active in the
environment `lab`, for Checkout, lab-0001, of Tumult Learning Lab, next
to the SLOs of the DR lab and the chaos lab. The demo stack makes them
active at its start: admin saves each SLO, and the user `reviewer`
activates it, as the one who saves an SLO may not activate it. So they
count for the DORA view of Tumult Learning Lab. The user `learner` sees
them; Demo Firm counts none of them. The numbers of each SLO come from 14
days of made-up traffic that the stack sends before it saves the SLO, with
one bad day. A run of a lab does not change them.

![The SLOs page of Krönika as learner, with the SLO of the shop next to those of the DR lab and the chaos lab](../images/3.0/screenshots/perf-slo-kronika.png)

## Next

Select **Next lesson: Read your runs as DORA evidence**, or read
[Read your runs as DORA evidence](perf-lesson-art9.md). To set SLOs for
your own services, read [SLIs and SLOs](../guides/slis-and-slos.md).
