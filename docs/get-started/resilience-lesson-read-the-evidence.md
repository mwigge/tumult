---
title: Read the evidence
parent: The resilience lab
grand_parent: Get started
nav_order: 4
summary: "Read in Krönika what the resilience lessons left there: the failovers on the DR page, the SLO budget, the slow third party, the GameDay and the DORA rows"
---

# Read the evidence

The fifth lesson of [the resilience lab](resilience-lab.md).
Nothing runs. Evidence is the output of a test: the four lessons before
left their runs in Krönika, under Tumult Learning Lab. You open the pages
of Krönika that the lesson links to, read what each run left there, and
answer seven questions on the lesson page.

```mermaid
flowchart LR
  accTitle: Where the runs of the resilience lab show in Krönika
  accDescr: The four lessons that run send their runs and the GameDay to Krönika, in the environment lab. The DR page of the shop shows the failovers with their RTO and RPO, and the page of each run shows its SLO budget or its p95. The GameDays page shows the score of the GameDay. The DORA view of Tumult Learning Lab counts the runs for Art. 11(6), second subparagraph, RTS 2024/1774 Art. 9 and the plan scenarios of Art. 26. The lesson page asks seven questions about these pages.
  runs["Your runs<br/>and the GameDay"] --> dr["DR page<br/>of the shop"]
  runs --> run["Page of a run<br/>SLO budget, p95"]
  runs --> gamedays["GameDays page<br/>score"]
  runs --> dora["DORA view<br/>Tumult Learning Lab"]
  dr --> questions["Seven questions<br/>on the lesson page"]
  run --> questions
  gamedays --> questions
  dora --> questions
```

You need [The GameDay](resilience-lesson-gameday.md) done, so Krönika
holds a run of Payday failover, of each slow third party lesson, and the
GameDay with its two runs.

## 1. Open the lesson

On <http://localhost:8088/resilience/>, select **Read the evidence**. Its
card says **Read and answer. Nothing runs.** The panel **Read and answer**
lists four pages of Krönika to read, then the seven questions.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-evidence.png,
the lesson with what to read and its questions. -->

## 2. Open the DR page of the shop

Under **Read**, select **Open the DR page of the shop in Krönika**.
Krönika opens in a new tab. Sign in as `learner`, as in
[See your lab runs in Krönika](see-lab-runs-in-kronika.md#3-sign-in-as-learner).
As `learner` you see the environment `lab` only.

**DR tests in the period** lists each failover of the shop: the run of
Payday failover, `lab resilience payday failover of the checkout`, and the
failover run of the GameDay. Each has the verdict **met**, an RTO of about
11 s against the target of 30 s, and an RPO under a second against the
target of 5 s. The runs of a slow third party are not here: a DR test is a
run of kind `dr`.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-dr.png,
the DR page of the shop with the two failovers. -->

## 3. Read what the outage cost the SLO

Select the run of Payday failover in the list. Its page has the panel
**SLO budget**: the SLO `lab-checkout-availability` and the share of its
error budget the outage burned, under 0.1 %. Below it, the RTS 2024/1772
reading says that handled as fast as in this run, the outage would not
meet the duration and downtime criterion.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-slo.png,
the SLO budget of Payday failover and its RTS 2024/1772 reading. -->

## 4. Read the p95 of a slow third party

Back in the lab, select **Open the runs of a slow third party in
Krönika**. The Experiments page lists the runs of the shop whose name
has `slow third party`. Select `lab resilience a slow third party on
build 1.0.0`. In **Objectives**, `p95-at-most-50ms` is **breached**, at
over 100 ms, and `no-errors` is **met**.

The Performance page of Krönika compares two builds by the version each
run names, as the runs of the performance lab do. The runs of this lab
name no version, so read their p95 on the page of each run.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-p95.png,
the objectives of the slow third party on build 1.0.0. -->

## 5. Read the score of the GameDay

Select **Open the GameDays page in Krönika**, then `lab resilience the
GameDay`. Its scoreboard shows your campaign: a score of 0.90 or more and
**gold**, the source **CLI**, the environment `lab`, and its two runs.
The parts of the score include the load impact of the shared load, about
0.90.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-gameday.png,
the GameDay of the lab with its campaign. -->

## 6. Find the failovers in the DORA view

Select **Open the DORA view of Tumult Learning Lab in Krönika**. In the
table **Expected and actual evidence status, largest gap first**, find the
row **Art. 11(6), second subparagraph**, id `dora.art11.6.sub2`, and
select the id in its column **Evidence**. Under **lab-0001**, Checkout,
the panel lists both failovers: each promoted the standby with the
promote step of the Postgres plugin, and the register of Tumult Learning
Lab binds the shop to Checkout.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-switchover.png,
the evidence of Art. 11(6), second subparagraph, with the two failovers. -->

## 7. Find the slow third party in the row `rts1774.art9`

Close the panel. Find the row **RTS 2024/1774 Art. 9**, id
`rts1774.art9`, and open its evidence. Under **lab-0001** it lists the two
runs of a slow third party:

| Run | Outcome | Counts for |
|---|---|---|
| `lab resilience a slow third party on build 1.0.0` | failed | 50 % |
| `lab resilience a slow third party on build 1.5.0` | passed | 100 % |

The row counts a run whose load ran its whole plan and judged a promise
on latency, throughput or capacity. Payday failover had a load too, but
judged its RTO, its RPO and availability, so it is not in this row.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-art9.png,
the evidence of Art. 9 with the two runs of a slow third party. -->

## 8. Read the plan scenarios

Close the panel. Scroll to **Plan scenarios per function**. In the column
**Checkout**, three scenarios of RTS 2024/1774 say **passed**:
`switchover` and `ict_asset_failure`, which the failovers name, and
`third_party_failure`, which the runs of a slow third party name. No run
named the other scenarios, so they say **missing**.

<!-- Screenshot to come: docs/images/3.0/screenshots/kronika-evidence-scenarios.png,
the plan scenarios of Checkout. -->

## 9. Answer the questions

Go back to the tab of the lab. Answer the seven questions from what you
read, then select **Check my answers**. A right answer shows why it is
right. A wrong one says **Not yet**: read the page again, and change it.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-evidence-answers.png,
the questions with one answer not yet right. -->

## 10. Finish the lab

When each answer is right, the page says **Lesson done. Every answer is
right.**, and the card of the lesson says **Done**. **Next lesson: From
budget to evidence** opens the last lesson of the lab.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-evidence-done.png,
the lesson done, with Next lesson: From budget to evidence. -->

## When a page does not show your runs

| What you see | Why | What to do |
|---|---|---|
| Krönika asks you to sign in | The link opens Krönika, which has its own sign-in | Sign in as `learner` or as `admin` |
| The DR page lists no failover | Krönika holds no run of Payday failover, or the period is too short | Run Payday failover again, or choose a longer period |
| The Experiments page is empty | The link shows the runs of the last 7 days | Run the lessons again, or choose a longer range |
| No GameDay on the GameDays page | The GameDay did not run, or says **Not saved in Krönika** | Run The GameDay again |
| The legal entity is Demo Firm | Lab runs count for Tumult Learning Lab only, never for Demo Firm | Choose **Tumult Learning Lab** in **Legal entity**, or open the link of the lesson again |

Reset the lab and `make lab-reset LAB=resilience` keep your runs in
Krönika. `make demo-reset` deletes them: then run the lessons again. See
[Reset a lab](reset-a-lab.md).

## Next

Run the last lesson, [From budget to evidence](resilience-lesson-budget-to-evidence.md):
the test advice of the SLO decides which test you run. Or read
[GameDays](../guides/gamedays.md) and the
[DORA score guide](../guides/dora-score.md).
