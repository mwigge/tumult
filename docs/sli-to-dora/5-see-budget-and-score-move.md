---
title: 5. See the budget and the score move
parent: From SLI to DORA
nav_order: 5
summary: "Find the run on the page of the SLO and in the DORA view, and read the score and its history"
---

# 5. See the budget and the score move

## What you get

The run in two more places: on the page of the SLO, and as DORA evidence
of Demo Firm under Art. 24 and 25.

```mermaid
flowchart LR
  accTitle: Step 5 of 6: see the budget and the score move
  accDescr: Step 5 takes the run of step 3, which names an active SLO. It shows the run in two places: in the panel Tests of this SLO on the page of the SLO, and as an evidence line under Art. 24 and 25 in the DORA view. Step 6 exports the files.
  prev["Step 3: test it"] --> input["A run that names<br/>an active SLO"]
  input --> step["Step 5: see the budget<br/>and the score move"]
  step --> page["The page of the SLO:<br/>Tests of this SLO"]
  step --> dora["The DORA view:<br/>evidence of Art. 24 and 25"]
  dora --> next["Step 6: export for DORA"]
  classDef here stroke-width:3px,font-weight:bold
  class step here
```

| Place | Where on the page | What it shows of the run |
|---|---|---|
| The page of the SLO | The panel **Tests of this SLO** | Date, experiment, verdict, **Band at start**, **Budget burned** |
| The DORA view | The evidence of **Art. 25(1)** and of the rows of Art. 24 | One line: the SLO, the band at start, the budget burned |

## Before you start

- You ran a test that names an active SLO, as in [3. Test it](3-test-it.md).
- In the demo: the run of the tour lesson **From SLO to DORA**.

## The steps

1. Open <http://localhost:14318/slos/api-worker-jobs-availability>, the
   page of **Jobs are accepted**. In the tour, **Open the page of the SLO
   in Krönika** opens it too.
2. Find the panel **Tests of this SLO**. Your run is at the top, with its
   date, the experiment, the verdict, the **Band at start** and the
   **Budget burned**. Select the date to open the run.

   ![The page of the SLO with the run of the lesson](../images/3.0/screenshots/tour-slo-page.png)

3. Select **Test this SLI** under **Test advice**. It opens the
   experiments whose objectives named the SLO.
4. Open <http://localhost:14318/scores?view=dora&lei=529900T8BM49AURSDO55>,
   the DORA view of Demo Firm. In the tour, **Open DORA in Krönika** opens
   it too.
5. Open the evidence of the row **Art. 25(1)** (`dora.art25.1`). Under
   Order processing (`cif-0001`), your run has one more line:

   ```text
   SLO Jobs are accepted · band at start care · budget burned 0.02 %
   ```

   ![The evidence of Art. 25(1) with the run of the lesson](../images/3.0/screenshots/tour-slo-dora.png)

6. Open the evidence of a row of Art. 24, such as Art. 24(6). A run that
   names an active SLO has the same line there.

   ![The evidence drawer of Art. 24(6) with a run that named an SLO](../images/3.0/screenshots/dora-slo-cost.png)

## What you see

![The page of one SLO with its test advice, Test this SLI and Tests of this SLO](../images/3.0/screenshots/slo-tests.png)

- **Tests of this SLO** lists every run that named the SLO, newest first.
  You see only the runs of the environments of your scopes.
- An SLO that no run named yet says so, and says how to name it in an
  objective.

  ![The page of an SLO that no run named, with the panel that says how to name it](../images/3.0/screenshots/slo-no-tests.png)

- The budget burned of each run is the cost of that run alone. The budget
  left of the SLO is counted from the telemetry of the service, day by
  day. A fault that hurts real users shows there too, the next time the
  daemon counts the day.
- The DORA view cites the run with the SLO, the band at its start and the
  budget it burned. Only an active SLO is cited. The citation is evidence:
  it does not change the value of a row.

## The score and its history

The run is evidence for the testing rows of Art. 24 and 25. The DORA view
shows the level, the coverage of each article and a heatmap of article by
function.

![The DORA view: level, coverage and the article by function heatmap](../images/3.0/screenshots/scores-dora.png)

The DORA view also has a history. It shows the level and the index of each quarter, and
the register version each quarter was scored with.

![The DORA history: level and index per quarter, and the register version each quarter was scored with](../images/3.0/screenshots/dora-history.png)

The SLO also counts on its own. An active SLO with a burn rate alert
feeds the rows Art. 10(2) and Art. 17(3)(a), and pillar S of the maturity
reads how each active SLO met its target. See
[SLO rows and pillar S](../guides/dora-slo-rows.md#slo-rows-and-pillar-s).

## In the lab

Step 6 of [From budget to evidence](../get-started/resilience-lesson-budget-to-evidence.md#6-find-the-run-in-the-dora-view)
finds a lab run under Art. 25 of Tumult Learning Lab. A lab run never
counts for Demo Firm.

![The evidence of Art. 25 with the run of the small test](../images/3.0/screenshots/kronika-budget-art25.png)

## On your system

- `GET /api/slos/{id}/runs` lists the runs that named an SLO.
- `GET /api/dora/24` and `GET /api/dora/25` give `slos` in the evidence
  row of each run: `slo_id`, `name`, `band_at_start` and `budget_burned`.
- More in [What a test cost an SLO](../guides/dora-slo-rows.md#what-a-test-cost-an-slo).

## What next

[6. Export for DORA](6-export-for-dora.md).
