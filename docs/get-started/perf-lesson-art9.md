---
title: Read your runs as DORA evidence
parent: The performance lab
grand_parent: Learn labs
nav_order: 8
summary: "Find your runs of the shop in the row of RTS 2024/1774 Art. 9, in the DORA view of Tumult Learning Lab"
---

# Read your runs as DORA evidence

The eighth and last lesson of [the performance lab](performance-lab.md).
Nothing runs. You open the DORA view of Tumult Learning Lab in Krönika,
find the row of RTS 2024/1774 Art. 9, and read which of your runs count
as evidence of capacity and performance. Then you answer five questions
on the lesson page.

```mermaid
flowchart LR
  accTitle: Where the runs of the lab count for Art. 9
  accDescr: Each lesson of the performance lab sends its run to Krönika, in the environment lab. The register of Tumult Learning Lab binds the shop to the function Checkout, lab-0001. The row of RTS 2024/1774 Art. 9 counts each run whose load ran its whole plan and judged a promise on latency, throughput or capacity. The lesson page asks five questions about that row.
  runs["Your seven runs<br/>of the shop"] --> kronika["Krönika<br/>environment lab"]
  kronika --> checkout["Checkout, lab-0001<br/>Tumult Learning Lab"]
  checkout --> row["Row of<br/>RTS 2024/1774 Art. 9"]
  row --> questions["Five questions<br/>on the lesson page"]
```

You need the lesson
[Set an SLO and spend its budget](perf-lesson-slo.md) done, so Krönika
holds a run of each of the seven lessons before it.

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Read your runs as DORA
evidence**. Its card says **Read and answer. Nothing runs.** The panel
**Read and answer** shows what to read and the five questions.

![The lesson Read your runs as DORA evidence with what to read and its five questions](../images/3.0/screenshots/perf-art9.png)

## 2. Open the DORA view of the lab

Under **Read**, select **Open the DORA view of Tumult Learning Lab in
Krönika**. Krönika opens in a new tab, on **Scores**, view **DORA and
maturity**, for the legal entity Tumult Learning Lab. Sign in as
`learner` or as `admin`, as in
[See your lab runs in Krönika](see-lab-runs-in-kronika.md#3-sign-in-as-learner).
As `learner`, Tumult Learning Lab is the one legal entity of this view.

![The DORA view of Tumult Learning Lab in Krönika, profile full](../images/3.0/screenshots/kronika-art9-view.png)

## 3. Find the row `rts1774.art9`

In the table **Expected and actual evidence status, largest gap first**,
find the row **RTS 2024/1774 Art. 9**, *Capacity and performance of the
ICT systems tested under load*. Its id is `rts1774.art9`, and it has the
badge **house scope**: Art. 9 binds every ICT system, and the house checks
it on the critical and important functions.

Its column **Actual** reads **insufficient**, and its column **Gap** names
`lab-0002, lab-0003`. A row takes the weakest of its functions: your runs
count for Checkout, and Lab orders and Teaching API have no load test.

![The row of RTS 2024/1774 Art. 9 in the table, insufficient with a gap for lab-0002 and lab-0003](../images/3.0/screenshots/kronika-art9-row.png)

## 4. Open the evidence of the row

In the column **Evidence** of the row, select the id. A panel opens. At
its top is the note of the row: which runs count, and what no run shows.
The line under it says **window 90 days**. Then comes each function of
the row:

- **lab-0001**, Checkout, the shop: your runs, one line each.
- **lab-0002** and **lab-0003**: **No record on file for this function.**

Each line names the run and its title, such as `lab perf baseline at 4
users on build 1.0.0`, with **Source** `run · performance`, the date, the
**Outcome**, and what it **Counts for**. The run with a fault has the
source `run · robustness`. Runs of the resilience lab on the shop show
here too, once you did that lab:

| Lesson | Outcome | Counts for |
|---|---|---|
| Measure a baseline | passed | 100 % |
| Find the slow tail with p99 | failed | 50 % |
| Find a leak with a soak | failed | 50 % |
| Find the capacity of the shop | failed | 50 % |
| Load the shop during a fault | failed | 50 % |
| Catch a regression between builds | passed | 100 % |
| Set an SLO and spend its budget | failed | 50 % |

Five lessons break a promise on purpose, so their runs deviated. A run
that deviated is a failed test, and a failed test still counts for half:
it shows that the shop was tested under load, and what broke.

![The evidence panel of the Art. 9 row with the runs of the shop under lab-0001](../images/3.0/screenshots/kronika-art9-panel.png)

## 5. Answer the questions

Go back to the tab of the lab. Answer the five questions from what the
panel shows, then select **Check my answers**. A right answer shows why
it is right. A wrong one says **Not yet**: look at the panel again, and
change it.

![The questions after Check my answers, four answers right and one not yet](../images/3.0/screenshots/perf-art9-answers.png)

## 6. Finish the lab

When each answer is right, the page says **Lesson done. Every answer is
right.**, and the card of the lesson says **Done**. This is the last
lesson: **Back to all labs** takes you to the labs shell.

![The lesson done, every answer right, with Back to all labs](../images/3.0/screenshots/perf-art9-done.png)

## When the row does not show your runs

| What you see | Why | What to do |
|---|---|---|
| The legal entity is Demo Firm | Demo Firm is under the simplified framework, and Art. 9 is not part of it: the view lists the row as not applicable | Choose **Tumult Learning Lab** in **Legal entity**, or open the link of the lesson again |
| **No record on file** for lab-0001 | Krönika holds no run of the shop | Run the lessons in the demo stack: `make demo`, then <http://localhost:8088/perf/> |
| Fewer runs than you made | A run you stopped, or one that says **Not saved in Krönika**, is not evidence | Run that lesson again |
| A run counts for less than 50 % | It is older than the window of 90 days | Run the lessons again |

## Next

- Put load on your own service: [Your own server](your-own-server.md),
  then [Load testing](../guides/load-testing-guide.md).
- Open your runs one by one in Krönika, or go to another lab from
  <http://localhost:8088/>.
