---
title: From SLO to DORA in the tour
parent: Learn labs
nav_order: 2.5
summary: "Read the error budget of two SLOs, test the one that can afford it, and follow the run to the page of the SLO and to the DORA evidence of Demo Firm"
---

# From SLO to DORA in the tour

The last lesson of [the tour](take-the-tour.md) follows one test from the
error budget of an SLO to the DORA evidence of Demo Firm. You read the test
advice of two SLOs, test the one that has budget to spend, and find the run
on the page of the SLO and in the DORA view. The same path, one step a page
and with more detail, is [From SLI to DORA](../sli-to-dora/index.md).

```mermaid
flowchart LR
  accTitle: From the error budget of an SLO to the DORA evidence
  accDescr: The lesson reads the test advice of two SLOs in Krönika. Jobs are accepted reads care and Jobs are accepted within 300 ms reads protect, so the lesson asks for a test of availability. You approve it, and the daemon of Krönika runs it and keeps the band at the start of the run. The page of the SLO lists the run, and the DORA view of Demo Firm lists it as evidence of Art. 25.
  advice["Test advice<br/>care and protect"] --> ask["The tour asks for<br/>api-worker-jobs-slo.toon"]
  ask -->|you approve| kronika["Krönika<br/>its daemon runs it"]
  kronika --> slo["The page of the SLO<br/>lists the run"]
  kronika --> dora["DORA view<br/>Art. 25(1) lists the run"]
```

You need the demo stack of
[Your first hour with Tumult](first-hour.md#1-start-the-stack):
`make demo`, or an install that started it. The seed of the stack saves the
SLOs of api-worker in Krönika, with 14 days of requests, so the advice has
a budget to read.

## 1. Open the lesson

Open <http://localhost:8088/tour/> and select **From SLO to DORA**. The
lesson has three calls to tumult-mcp, **Validate**, **Dry run** and **Ask**,
and one experiment: **Freeze the job worker for 3 seconds**.

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-lesson.png, the
lesson From SLO to DORA with its three calls and its experiment. -->

## 2. Read the test advice

Under **Read the test advice**, the tour asks Krönika for the band of each
SLO and shows it as a word:

- **Jobs are accepted** (`api-worker-jobs-availability`) reads care:
  about a quarter of the budget is left.
- **Jobs are accepted within 300 ms** (`api-worker-jobs-latency`) reads
  protect: almost no budget is left.

Each line has the reason in plain words and a link to the page of the SLO.
What each band allows is in
[3. Test it](../sli-to-dora/3-test-it.md#the-test-advice).

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-advice.png, the
two SLOs with care and protect, each with its reason. -->

When the tour cannot read the advice, the line says why:

| The page says | What to do |
|---|---|
| This stack has no Krönika | Run `make demo`: it starts the whole stack |
| Krönika has no SLO api-worker-jobs-availability | Run `make demo` again: its seed saves the SLOs |
| Krönika refused the token of the labs | Run `make demo` again: the service lab-setup makes a new token |
| No advice yet, with the reason that the window holds no event | Wait until the seed is done, then open the lesson again |

## 3. Decide what to test

Availability still has budget to spend, so a small fault on it fits now.
Latency has almost none left, so a test of latency now would spend the
rest. So the lesson tests availability, and leaves latency until its budget
recovers.

## 4. Run the lesson

1. Tick **I understand this breaks a part of the demo app of this stack**.
2. Select **Run the lesson**.
3. Select **Open the request in Krönika**, sign in as `admin` and select
   **Approve**. See [Approve the run](take-the-tour.md#4-approve-the-run).

The daemon has the SLOs of Krönika, so the tour sends no file of an SLO.
Other ways to run a test that names an SLO are in
[3. Test it](../sli-to-dora/3-test-it.md). The experiment freezes a simulated
api-worker for 3 seconds while its probe reads the jobs it accepts on
`/jobs`. Its
objective names the SLO with `slo: api-worker-jobs-availability`, so the
run reads its own jobs as the events of the SLO. The run takes about 10
seconds.

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-run.png, the
three calls of the lesson, each with Pass. -->

## 5. Read what the run cost

Below the calls, one line per SLO says the band at the start of the run
and what the run cost, such as `Band at start: care. Bad events: 2. Budget
burned: 0.02 %.` The objective of the run is the promise of the SLO,
99.5 % of the jobs accepted. The freeze breaks it on purpose, so its
verdict is breached, and it only informs: the run is completed.

A line that says **The run kept no band at its start** means the daemon
could not read the budget when the run started. The run ran all the same,
and the log of `tumultd` says why. How to read the evidence of the run
is in [4. Read the evidence](../sli-to-dora/4-read-the-evidence.md).

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-slo-cost.png, the
band at the start and the budget burned of the run. -->

## 6. Open the page of the SLO

Under **Follow the run**, select **Open the page of the SLO in Krönika**,
and sign in as `admin` with the password that `make demo` showed. The page
of **Jobs are accepted** lists the runs that named it, with the band at the
start of each and the budget it burned. Your run is at the top.

![The page of the SLO with the run of the lesson](../images/3.0/screenshots/tour-slo-page.png)

## 7. Find the run in the DORA view

Select **Open DORA in Krönika**. The DORA view of Demo Firm opens. Open
the row **Art. 25(1)** of the function Order processing (`cif-0001`): its
evidence lists your run, with the SLO it named, the band at its start and
the budget it burned. The experiment cites `dora.art25.1` in its
`regulatory` block. More in
[5. See the budget and the score move](../sli-to-dora/5-see-budget-and-score-move.md).

![The evidence of Art. 25(1) with the run of the lesson](../images/3.0/screenshots/tour-slo-dora.png)

## How the demo check walks the same path

`make demo-check` asks for the same run through tumult-mcp as `demo-tour`,
approves it as `admin`, and prints both names. It checks each link of the
path on the live stack: the advice of both SLOs, the band at the start of
the run, the run in the environment `demo` with the
budget it burned, the page of the SLO and the evidence of Art. 25(1). See
`scripts/slo-dora-check.py`.

## Next

- [6. Export for DORA](../sli-to-dora/6-export-for-dora.md): get the
  register, the OSCAL results and the testing year report with your run.
- [The chaos lab](chaos-lab.md): the next lab after the tour.
