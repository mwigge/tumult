---
title: 4. Read the evidence
parent: From SLI to DORA
nav_order: 4
summary: "Read the band at start and the budget a run burned on the run page, and check an SLO against a journal"
---

# 4. Read the evidence

## What you get

The facts the run keeps about the SLO: the band at its start, the bad
events it saw, and the share of the error budget it burned.

## Before you start

- You ran a test that names the SLO, as in [3. Test it](3-test-it.md).
- In the demo: the run of the tour lesson **From SLO to DORA**.

## The steps

1. In the tour, read the line of the SLO below the calls. It says the band
   at the start of the run and what the run cost.

   <!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-cost.png, the
   band at the start and the budget burned of the run. -->

2. Under **Saved in Krönika**, select **Open the run in Krönika**.
3. On the page of the run, find the panel **SLO budget**. It has one row
   for each SLO the objectives name:

   | Column | What it says |
   |---|---|
   | **SLO** | The id of the SLO |
   | **Objectives** | The objectives of the run that name it |
   | **Bad events** | The samples the run read, and how many were bad |
   | **Budget burned** | The share of the budget of one window the run spent |
   | **Downtime seen** | From the first bad sample to the first good one after the last bad one |
   | **Band at start** | The test advice of the SLO when the run started |

   ![The panel SLO budget of a run page with the column Band at start](../images/3.0/screenshots/run-slo-band.png)

4. Read the objectives of the run. Each has its metric, its target, the
   value the run saw and a verdict.

   ![A run page with one objective: its metric, target, observed value and verdict](../images/3.0/screenshots/experiment-evidence.png)

## What you see

The run lasts seconds and the SLO weeks. So a run never shows that an SLO
is met. It shows what a fault costs.

- In the demo the band at start reads `care`: the advice of the SLO when the test started.
- The budget burned is small, such as `0.02 %`. Two decimals keep a small
  cost from reading as `0 %`.
- The band is empty when the run could not read the budget at its start.
  The run ran all the same, and said why in a notice.

Below the panel, a run that names an SLO also reads each outage it saw
against RTS 2024/1772. See
[Read an outage against RTS 2024/1772](../guides/slis-and-slos.md#read-an-outage-against-rts-20241772).

## Check an SLO yourself

`tumult slo check` judges the target of an SLO file on the probe samples
of one run. It needs no daemon and opens no lake, so it works in a CI job.

```sh
tumult slo check orders.slo.yaml --journal run.journal.toon
```

It prints the attainment, the budget left, the burn rate, the test advice
of this run alone and the alerts. It exits `0` when the run meets the
target, `1` when it misses it, and `4` when the run has no sample to
judge. More in
[Check an SLO against a run](../guides/slis-and-slos.md#check-an-slo-against-a-run).

## In the lab

Step 8 of [Set an SLO and spend its budget](../get-started/perf-lesson-slo.md#8-check-the-slo-yourself)
saves the journal of a run of the performance lab and checks the SLO of
the shop on it.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-slo-cli.png,
the output of tumult slo check in a terminal. -->

## On your system

- The report of a run has a section "SLO budget", the same as the panel.
  See [tumult report](../guides/cli-reference.md#tumult-report).
- The fields of `slo_impacts` in the journal are in
  [What the run cost the SLO](../guides/slis-and-slos.md#what-the-run-cost-the-slo).

## What next

[5. See the budget and the score move](5-see-budget-and-score-move.md).
