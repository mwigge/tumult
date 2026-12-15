---
title: Learn labs
nav_order: 1.5
has_children: true
# The page links its child pages, so no list of them at the end.
has_toc: false
summary: "Learn resilience testing in your browser: the tour and four labs in the demo stack, and where each lab run goes"
---

# Learn labs

A learn lab teaches resilience testing in your browser, with the real
Tumult engine, against a small system made to be broken. Each lesson asks
you to predict what a test does, runs it, and shows what Tumult measured.
Each run lands in Krönika as evidence, next to the runs of the demo.

## Start the labs

One command starts every lab, in the demo stack. From the root of a clone:

```bash
make demo
```

Then open <http://localhost:8088/>, the labs shell, and take the tour
first. [Open the learn labs](open-the-learn-labs.md) walks it step by
step, and [Your first hour with Tumult](first-hour.md) is the whole path
for a new learner.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-home.png, the
home page of the labs shell: the tour first, a card for each lab, and
Krönika. -->

## The labs

| Lab | What it teaches | Lessons | Open it | Its page |
|---|---|---|---|---|
| Tour | Your first experiment through the MCP server, your run in Krönika, what to test next, a guardrail that halts a run, and one test from the error budget of an SLO to the DORA evidence | 6 | <http://localhost:8088/tour/> | [Take the tour](take-the-tour.md) |
| Chaos lab | Predict what one fault of a small API does, run it, and see if you were right: slow responses, HTTP failures, a lost cache and a slow database | 4 | <http://localhost:8088/chaos/> | [The chaos lab](chaos-lab.md) |
| Performance lab | Put a small shop under load: a baseline, the slow tail, a leak, the capacity, a fault under load, a regression between builds, an SLO, and the DORA evidence of Art. 9 | 8 | <http://localhost:8088/perf/> | [The performance lab](performance-lab.md) |
| DR lab | Back up, lose and restore a Postgres pair: the RTO and the RPO, a missed target, a switchover, a failover, a drill by hand, and the evidence as an auditor reads it | 7 | <http://localhost:8088/dr/> | [The DR lab](dr-lab.md) |
| Resilience lab | Faults under load, on the targets of the other labs: a failover on payday, a slow third party, a timeout and a fallback, a GameDay, the evidence, and the test the error budget allows | 6 | <http://localhost:8088/resilience/> | [The resilience lab](resilience-lab.md) |

Each lab page lists its lessons, with a how-to for each: one task, in
numbered steps. Each lesson card in a lab says how far you got, and a
locked card names the lesson to do first. One experiment runs at a time,
in any lab of the shell.

## Where a lab run goes

```mermaid
flowchart LR
  accTitle: Where a lab run goes
  accDescr: You open the labs shell on port 8088. The tour runs its experiments through tumult-mcp, and its runs count for Demo Firm in the environment demo. The chaos, performance, DR and resilience labs run tumult run with the token of lab-runner, and their runs count for Tumult Learning Lab in the environment lab. The user learner sees the lab runs only. The chaos lab alone, on port 8089, saves no run.
  you["You, in a browser"] --> shell["Labs shell<br/>127.0.0.1:8088"]
  shell --> tour["Tour"]
  shell --> labs["Chaos, performance,<br/>DR and resilience labs"]
  tour -->|"tumult_run_experiment"| mcp["tumult-mcp"]
  mcp -->|"journal"| demo["Krönika: Demo Firm<br/>environment demo"]
  labs -->|"tumult run,<br/>token of lab-runner"| lab["Krönika: Tumult Learning Lab<br/>environment lab"]
  learner["User learner"] -.->|"sees only"| lab
  alone["Chaos lab alone<br/>127.0.0.1:8089"] -.->|"--no-ingest"| none["No run saved"]
```

- **The tour** runs each experiment through tumult-mcp, the MCP server of
  Tumult, as an AI agent does. Its runs are runs of the demo: they count
  for Demo Firm.
- **The other labs** run `tumult run`, which sends the journal to Krönika
  with the token of the user `lab-runner`. Each run names the environment
  `lab`, so it counts for the legal entity Tumult Learning Lab, never for
  Demo Firm. The lesson page says **Saved in Krönika**, with a link.
- **Who sees what.** `admin` sees every run. The user `learner` sees the
  environment `lab` only. See
  [See your lab runs in Krönika](see-lab-runs-in-kronika.md).
- **The SLOs of the labs** are active in the environment `lab`, so a lab
  run that names one reaches the DORA view of Tumult Learning Lab. See
  [From SLO to DORA evidence](../concepts/slo-to-dora-evidence.md).
- **The chaos lab alone**, without the demo stack, keeps its runs to
  itself: see [The chaos lab](chaos-lab.md#run-it-alone).

For every other way a run starts, see
[How a run starts](../guides/how-a-run-starts.md).

## Reset and troubleshooting

- [Reset a lab](reset-a-lab.md): set one lab back to its start, from its
  page or with `make lab-reset LAB=<lab>`.
- [When a lab does not work](fix-a-lab.md): what each message means, and
  what to do.
- `make lab-check` starts the stack from nothing, runs the lessons that
  `labs/labs.json` lists for each lab, resets each lab and checks that the
  lab runs stay apart from Demo Firm.

## Next

- [What the install starts](https://github.com/mwigge/tumult#what-the-install-starts):
  each service of the stack, its address and its memory.
- [Other ways to run](other-ways-to-run.md): the demo, the web UI and the
  Docker bundles.
