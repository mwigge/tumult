---
# The title stays the name of the section in the sidebar: every lab page
# names it as its parent. The heading of the page says what the labs bring.
title: Learn labs
nav_order: 1.5
has_children: true
# The page links its child pages, so no list of them at the end.
has_toc: false
summary: "What the labs bring: learn resilience testing by breaking a small system in your browser, with the real Tumult engine, and keep each run as evidence"
---

# What the labs bring

A lab is a small system made to be broken. You break it with the real
Tumult engine, in your browser. Each run lands in Krönika as evidence,
next to the runs of the demo.

## Start

One command starts every lab, in the demo stack. From the root of a clone:

```bash
make demo
```

Then open <http://localhost:8088/>, the labs shell. The steps for a new
learner are in [Your first hour with Tumult](first-hour.md).

![The home page of the labs shell: the tour first, a card for each lab, and Krönika](../images/3.0/screenshots/labs-home.png)

## The labs

| Lab | What it teaches | Lessons | Open it | Its page |
|---|---|---|---|---|
| Tour | Run a test through an agent, read it, find what to test next, see a guardrail stop a run, follow one test from an SLO to DORA | 6 | <http://localhost:8088/tour/> | [Take the tour](take-the-tour.md) |
| Chaos lab | One fault at a time: slow, failing, a lost cache, a slow database. Predict, run, compare | 4 | <http://localhost:8088/chaos/> | [The chaos lab](chaos-lab.md) |
| Performance lab | A baseline, the slow tail, a leak, the capacity, load during a fault, a regression, an SLO, the Art. 9 evidence | 8 | <http://localhost:8088/perf/> | [The performance lab](performance-lab.md) |
| DR lab | Backup and restore, RTO and RPO, a missed target, a switchover, a failover, a drill by hand, the auditor's view | 7 | <http://localhost:8088/dr/> | [The DR lab](dr-lab.md) |
| Resilience lab | Faults under load, a slow third party, a timeout and a fallback, a GameDay, the evidence, the test the budget allows | 6 | <http://localhost:8088/resilience/> | [The resilience lab](resilience-lab.md) |

Each lesson asks you to predict what a test does, runs it, and shows what
Tumult measured. Each lesson card says how far you got. One experiment
runs at a time, in any lab of the shell.

## What each lab gives you

### The tour

- **What it teaches:** an AI agent drives Tumult with the same tools as
  the tour. Each lesson calls the tools of tumult-mcp, the MCP server of
  Tumult.
- **What you get:** runs of Demo Firm in Krönika, in the environment
  `demo`. The DORA view of Demo Firm counts them as evidence.
- **How long:** a few minutes a lesson.
- **First lesson:** Run your first experiment. See [Take the tour](take-the-tour.md).

![The home page of the labs shell with the tour, the labs and Krönika](../images/3.0/screenshots/labs-home-tour.png)

### The chaos lab

- **What it teaches:** one fault of a small API at a time. A fast error is
  still an error, and a slow answer can still say 200.
- **What you get:** a verdict, your prediction judged by Tumult, and the
  SLO check of the teaching API. The run counts for Tumult Learning Lab.
- **How long:** under a minute a run.
- **First lesson:** [Slow responses](chaos-lesson-slow.md).

![The chaos lab with its four lesson cards and the progress of each](../images/3.0/screenshots/labs-chaos.png)

### The performance lab

- **What it teaches:** read throughput, p95, p99, the capacity, a fault
  under load and a regression between builds.
- **What you get:** load numbers, the numbers of each window, and a
  performance verdict. Lesson 8 finds the runs under Art. 9 of RTS
  2024/1774.
- **How long:** 1 to 5 minutes a lesson.
- **First lesson:** [Measure a baseline](perf-lesson-baseline.md).

![The performance lab with its eight lessons, the first one open and the others locked](../images/3.0/screenshots/perf-lab.png)

### The DR lab

- **What it teaches:** back up, lose and restore a Postgres pair. Read the
  RTO and the RPO, and the evidence as an auditor reads it.
- **What you get:** the RTO and the RPO against their targets, and a
  record of a drill by hand that a second person verifies. The runs feed
  the DR page and the rows of Art. 11 and 12.
- **How long:** 1 minute a run, 10 to 15 minutes for the last two
  lessons.
- **First lesson:** [Back up and restore](dr-lesson-backup-restore.md).

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-lab.png, the DR lab
with its first lesson open. -->

![The RTO of 2.4 s and the RPO of 4.3 s of the run with their targets](../images/3.0/screenshots/dr-numbers.png)

### The resilience lab

- **What it teaches:** a fault under load is not a fault at idle. It uses
  the targets of the other labs together.
- **What you get:** what the users saw, a GameDay score, and the cost of a
  run to an SLO. Lesson 6 finds the run under Art. 25.
- **How long:** 1 to 3 minutes a run.
- **First lesson:** [Payday failover](resilience-lesson-payday-failover.md).

![The score of the day with its four parts](../images/3.0/screenshots/resilience-gameday-score.png)

## How the labs fit the platform

A lab is not a toy copy of Tumult. A lesson runs `tumult run`, the same
engine you use on your own system. The journal goes to Krönika, so the
run shows on the pages you use every day.

```mermaid
flowchart LR
  accTitle: How the labs fit the platform
  accDescr: You open the labs shell on port 8088 and pick a lesson. The lesson runs tumult run, which breaks one part of a small lab target. The journal goes to Krönika, in the environment lab. The SLO page says what the run cost, and the DORA view of Tumult Learning Lab cites the run.
  shell["Labs shell<br/>localhost:8088"] --> lesson["A lesson<br/>predict, then run"]
  lesson --> engine["tumult run"]
  engine -->|"one fault"| target["Lab target"]
  engine -->|"the journal"| kronika["Krönika<br/>environment lab"]
  kronika --> slo["SLO page"]
  kronika --> dora["DORA view<br/>Tumult Learning Lab"]
```

<!-- Diagram to come: docs/images/3.1.2/diagrams/flow-labs-platform.svg,
drawn from its source flow-labs-platform.json. It takes the place of the
mermaid block above. -->

### Where a lab run goes

- **The tour** runs each experiment through tumult-mcp, as an AI agent
  does. Its runs are runs of the demo: they count for Demo Firm.
- **The other labs** run `tumult run`, which sends the journal to Krönika
  with the token of the user `lab-runner`. Each run names the environment
  `lab`, so it counts for the legal entity Tumult Learning Lab, never for
  Demo Firm.
- **Who sees what.** `admin` sees every run. The user `learner` sees the
  environment `lab` only. See
  [See your lab runs in Krönika](see-lab-runs-in-kronika.md).
- **The SLOs of the labs** are active in the environment `lab`, so a lab
  run that names one reaches the DORA view of Tumult Learning Lab. See
  [From SLI to DORA](../sli-to-dora/index.md).
- **The chaos lab alone**, without the demo stack, keeps its runs to
  itself: see [The chaos lab](chaos-lab.md#run-it-alone).

For every other way a run starts, see
[How a run starts](../guides/how-a-run-starts.md).

## Where to start

- **New to Tumult?** Take the tour: [Take the tour](take-the-tour.md).
- **You know chaos testing?** Open the lab of your question: a fault in
  the chaos lab, load in the performance lab, a restore in the DR lab, a
  fault under load in the resilience lab.
- **You want the DORA path?** Read [From SLI to DORA](../sli-to-dora/index.md).

## Reset and fixes

- [Reset a lab](reset-a-lab.md): set one lab back to its start, from its
  page or with `make lab-reset LAB=<lab>`.
- [When a lab does not work](fix-a-lab.md): what each message means, and
  what to do.

`make lab-check` starts the stack from nothing, runs the lessons that
`labs/labs.json` lists for each lab, resets each lab and checks that the
lab runs stay apart from Demo Firm.

## Next

- [What the install starts](https://github.com/mwigge/tumult#what-the-install-starts):
  each service of the stack, its address and its memory.
- [Other ways to run](other-ways-to-run.md): the demo, the web UI and the
  Docker bundles.
