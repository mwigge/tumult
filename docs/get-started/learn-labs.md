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

**Who approves?** In the tour you approve each run, as on a real server. In
the other four labs nobody does: a lesson only touches the small system of
its lab. On your own server a person approves a test before it runs.

**How do you sign in to Krönika?** As `admin` with the password `admin`. The
other people of the demo have
[the same password](see-lab-runs-in-kronika.md#the-people-of-the-demo-and-their-password).

## What each lab gives you

| Lab | What you get | How long | First lesson |
|---|---|---|---|
| Tour | Runs of Demo Firm in Krönika. An AI agent has the same tools: each lesson calls tumult-mcp, the MCP server of Tumult | A few minutes a lesson | Run your first experiment, in [Take the tour](take-the-tour.md) |
| Chaos lab | A verdict, your prediction judged by Tumult, and the SLO check of the teaching API | Under a minute a run | [Slow responses](chaos-lesson-slow.md) |
| Performance lab | The numbers of the load and of each window, and a performance verdict. Lesson 8 finds the runs under Art. 9 of RTS 2024/1774 | 1 to 5 minutes a lesson | [Measure a baseline](perf-lesson-baseline.md) |
| DR lab | The RTO and the RPO against their targets, and a drill by hand that a second person verifies. The runs feed the DR page and the rows of Art. 11 and 12 | 1 minute a run, 10 to 15 minutes for the last two lessons | [Back up and restore](dr-lesson-backup-restore.md) |
| Resilience lab | What the users saw, a GameDay score, and the cost of a run to an SLO. Lesson 6 finds the run under Art. 25 | 1 to 3 minutes a run | [Payday failover](resilience-lesson-payday-failover.md) |

### The tour

An AI agent asks for a run with the tools the tour uses. You approve it.

![The tour with its first lesson open](../images/3.0/screenshots/light-1440-02-tour.png)

### The chaos lab

A fast error is still an error, and a slow answer can still say 200.

![The chaos lab with its four lesson cards and the progress of each](../images/3.0/screenshots/labs-chaos.png)

### The performance lab

An average hides the slow tail, and a slow leak shows only in a long run.

![The performance lab with its eight lessons, the first one open and the others locked](../images/3.0/screenshots/perf-lab.png)

### The DR lab

A backup counts once a restore proves it.

![The DR lab with its first lesson open](../images/3.0/screenshots/dr-lab.png)

![The RTO of 2.4 s and the RPO of 4.3 s of the run with their targets](../images/3.0/screenshots/dr-numbers.png)

### The resilience lab

A fault under load is not a fault at idle. This lab uses the targets of the
other labs together.

![The score of the day with its four parts](../images/3.0/screenshots/resilience-gameday-score.png)

## How the labs fit the platform

A lab is not a toy copy of Tumult. A lesson runs `tumult run`, the same
engine you use on your own system. The journal goes to Krönika, so the
run shows on the pages you use every day.

![How the labs fit the platform](../images/3.0/diagrams/flow-labs-platform.svg)

### Where a lab run goes

| You run | Tumult runs it with | Environment | It counts for |
|---|---|---|---|
| A lesson of the tour | The daemon of Krönika. The tour asks for the run through tumult-mcp, as an AI agent does, and you approve it | `demo` | Demo Firm |
| A lesson of any other lab | `tumult run`, which sends the journal to Krönika with the token of the user `lab-runner` | `lab` | Tumult Learning Lab, never Demo Firm |
| The chaos lab alone, without the demo stack | `tumult run` | None in Krönika | Nothing: it keeps its runs to itself. See [Run it alone](chaos-lab.md#run-it-alone) |

`admin` sees every run. The user `learner` sees the environment `lab` only:
see [See your lab runs in Krönika](see-lab-runs-in-kronika.md). The SLOs of
the labs are active in the environment `lab`, so a run that names one
reaches the DORA view of Tumult Learning Lab.

For every other way a run starts, see
[How a run starts](../guides/how-a-run-starts.md).

## Where to start

| You | Go to |
|---|---|
| Are new to Tumult | [Take the tour](take-the-tour.md) |
| Ask what one fault does | [The chaos lab](chaos-lab.md) |
| Ask how much load a service takes | [The performance lab](performance-lab.md) |
| Ask if a restore works | [The DR lab](dr-lab.md) |
| Ask what a fault does under load | [The resilience lab](resilience-lab.md) |
| Did a lab and want to test your own service | [Your own server](your-own-server.md) |
| Want the path from a number to DORA | [From SLI to DORA](../sli-to-dora/index.md) |

## Reset and fixes

| You want to | Read |
|---|---|
| Set one lab back to its start, from its page or with `make lab-reset LAB=<lab>` | [Reset a lab](reset-a-lab.md) |
| Know what a message means | [When a lab does not work](fix-a-lab.md) |

`make lab-check` starts the stack from nothing, runs the lessons that
`labs/labs.json` lists for each lab, resets each lab and checks that the
lab runs stay apart from Demo Firm.

## Next

- [What the install starts](https://github.com/mwigge/tumult#what-the-install-starts):
  each service of the stack, its address and its memory.
- [Other ways to run](other-ways-to-run.md): the demo, the web UI and the
  Docker bundles.
