---
title: From budget to evidence
parent: The resilience lab
grand_parent: Get started
nav_order: 5
summary: "Read the test advice of the SLO of the checkout, pick the test it allows, run it, and find the run under Art. 25 of the DORA view"
---

# From budget to evidence

The sixth lesson of [the resilience lab](resilience-lab.md). The error
budget of an SLO says how hard you may test now. You read the test advice
of the SLO of the checkout in Krönika. You pick the test it allows, and
run it. The run names the SLO, so Krönika keeps what it cost. Then you
find the run in the DORA view of Tumult Learning Lab, under Art. 25.

```mermaid
flowchart LR
  accTitle: From the error budget to the DORA view
  accDescr: The SLO lab-checkout-availability has an error budget. Its test advice gives a band, or no band when the budget cannot be read. You pick the test the band allows. The lab reads the same advice when the run starts and starts only a test it allows. The run names the SLO, so Krönika keeps what it cost. The DORA view of Tumult Learning Lab lists the run under Art. 25.
  slo["SLO and<br/>error budget"] --> advice["Test advice<br/>a band"]
  advice --> pick["Pick the test<br/>it allows"]
  pick --> run["Run it"]
  run --> cost["Krönika keeps<br/>what it cost"]
  cost --> dora["DORA view<br/>Art. 25"]
```

You need [Read the evidence](resilience-lesson-read-the-evidence.md) done:
it opens this lesson.

## The two tests

| Test | What it does | The advice allows it in |
|---|---|---|
| The heavy test | 4 users buy for 30 seconds on build 1.5.0. After 4 seconds the payment provider gets 400 ms slower. | room |
| The small test | 1 user buys for 20 seconds on build 1.5.0, with no fault. | room, care, protect, freeze, and no band |

Both tests name the SLO `lab-checkout-availability` in an objective. Each
sample of the probe `checkout` is one event of the SLO. The bands are
those of [Test advice](../guides/slis-and-slos.md#test-advice): room allows
chaos and load, care asks for a small blast radius, protect for safe tests
only, and freeze for no fault at all.

## 1. Open the lesson

On <http://localhost:8088/resilience/>, select **From budget to
evidence**. Under the title the page shows **4 users for 30 s, or 1 user
for 20 s** and **Shop build 1.5.0**. The panel **Read the test advice
first** lists the two tests, with the bands that allow each.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-budget.png,
the lesson with the panel Read the test advice first. -->

## 2. Read the test advice in Krönika

Select **Open the SLO in Krönika**. Krönika opens in a new tab. Sign in
as `learner`, as in
[See your lab runs in Krönika](see-lab-runs-in-kronika.md#3-sign-in-as-learner).

The page of `lab-checkout-availability` shows the SLO as active in the
environment `lab`. The demo stack makes it so at its start: admin saves the
SLO, and reviewer activates it. The shop of the lab sends no telemetry of
its own. So before it saves the SLO, the stack sends 14 days of made-up
shop traffic: one checkout every five minutes, with one bad day 3 days ago
when 12 checkouts failed. Read the test advice of the SLO. It reads care:
about 40 % of the error budget is left, under 50 %. Care asks for a small
blast radius, so only room would allow the heavy test.

A stack that could not send that traffic gives the SLO no band: "The window
holds no event yet, so its error budget cannot be read." With no band,
nothing shows room either.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-budget-slo.png,
the page of the SLO lab-checkout-availability with its test advice. -->

## 3. Pick a test

Under **Pick the test the advice allows**, choose a test, then select
**Run the lesson**. When the run starts, the lab reads the same advice in
Krönika. It starts only a test the advice allows. Pick the heavy test in
care, and the page says why the lab does not start it. The share of the
budget left depends on the day you run it:

```text
The test advice of the SLO lab-checkout-availability does not allow this test now. Krönika gives the band care: 40.48 % of the error budget is left, under 50 %: test with care, with a small blast radius and off peak. This test runs only in room. Pick a test the advice allows.
```

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-budget-refused.png,
the lesson that says why the lab does not start the heavy test. -->

## 4. Run the small test

Choose **The small test: 1 user for 20 seconds, with no fault**, then
select **Run the lesson**. The lab ends any fault of the payment provider
and has the shop pay there on build 1.5.0. Above the numbers of the run,
**The test advice when the run started** says the band, care, and why.
The run takes under a minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-budget-run.png,
the run with the test advice at its start. -->

## 5. Read what the run cost the SLO

When the run ends, **The SLO lab-checkout-availability** says what
`tumult slo check` found: met, as every checkout of the probe worked. Its
line **Test advice of this run alone** reads room: the run left the whole
budget. **Journal checks** shows the eight checks of the lesson. Two of them
read the SLO: the run counted events of the SLO, and it burned at most 1 %
of the budget.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-budget-checks.png,
the journal checks of the run. -->

## 6. Find the run in the DORA view

Under **Saved in Krönika**, select **Open the DORA view**. It opens the
DORA view of Tumult Learning Lab. In the table, open the evidence of
`dora.art25.1`: a testing programme with more than one kind of test. Under
**Checkout, lab-0001** you find your run, `lab resilience the small test
of the checkout`. The evidence says why the test ran then and what it cost:
the SLO it named, the band at its start, care, and the share of the budget
it burned. `tumult run` read that band from Krönika before its first step,
and its journal keeps it. Demo Firm does not list it: a lab run counts for
Tumult Learning Lab only.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-budget-art25.png,
the evidence of Art. 25 with the run of the small test. -->

## When the lab does not start your test

| What you see | Why | What to do |
|---|---|---|
| The lab does not allow this test now | The advice of the SLO does not allow the test you picked | Pick the small test: every band allows it |
| Krönika gives no band | The stack did not send the made-up traffic of the shop. The log of `lab-setup` says why | Run `make demo-reset`: it starts Krönika from nothing, and the stack sends the traffic again |
| The lab cannot read the advice | The lab runs alone, or Krönika did not answer | Start the stack with `make demo`, then run the lesson again |
| No Open the DORA view | The run was not saved in Krönika | Run `make demo` again, then run the lesson again |

## Next

Select **Back to all labs**, or read [SLIs and SLOs](../guides/slis-and-slos.md)
and the [DORA score guide](../guides/dora-score.md).
