---
title: Take the tour
parent: Learn labs
nav_order: 2
summary: "Run your first experiment through the MCP server, open it in Krönika, and walk the next four lessons of the tour"
---

# Take the tour

The tour is the first lab of the demo stack. Each lesson calls the tools of
tumult-mcp, the MCP server of Tumult, as an AI agent does. This page runs
the first lesson and opens the run in Krönika, the web UI of Tumult. Then
it walks lessons 2 to 5, one short part each. Lesson 6 has a page of its
own.

```mermaid
flowchart LR
  accTitle: From the labs shell to a run in Krönika
  accDescr: The home page of the labs shell starts with the tour. The first lesson of the tour calls three tools of tumult-mcp in turn, discover, validate and run. tumult-mcp runs the experiment against the demo app and sends its journal to Krönika. The lesson page says Saved in Krönika and links to the run.
  home["Labs shell<br/>localhost:8088"] --> tour["Tour<br/>localhost:8088/tour/"]
  tour -->|discover, validate, run| mcp["tumult-mcp"]
  mcp -->|the experiment| app["demo app"]
  mcp -->|the journal| kronika["Krönika<br/>localhost:14318"]
  tour -->|Saved in Krönika| kronika
```

You need the demo stack of
[Your first hour with Tumult](first-hour.md#1-start-the-stack):
`make demo`, or an install that started it.

## 1. Open the tour

Open <http://localhost:8088/>. The page has three parts: **The tour**, **The
labs** and **Krönika**. Under **The tour**, select **Take the tour**. The
tour opens at <http://localhost:8088/tour/>.

![The home page of the labs shell with the tour, the labs and Krönika](../images/3.0/screenshots/labs-home-tour.png)

The **Your tour** box says whether tumult-mcp is ready and whether the runs
are saved in Krönika.

## 2. Read the first lesson

The tour opens on **Run your first experiment**. The lesson lists its three
calls to tumult-mcp, in turn:

1. **Discover**, `tumult_discover`: what Tumult can do here.
2. **Validate**, `tumult_validate`: the check of the experiment before any
   step runs.
3. **Run**, `tumult_run_experiment`: the run itself.

The experiment is **Kill database connections**, `demo-postgres.toon` of
`demo/experiments`. It ends every connection to the database of the demo
app, then checks that the database takes new ones.

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-lesson.png, the
first lesson with its three calls and its experiment. -->

## 3. Run the lesson

1. Tick **I understand this breaks a part of the demo app of this stack**.
2. Select **Run the lesson**.

The run takes up to a minute. One experiment runs at a time, in any lab of
the shell.

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-running.png, the
lesson while it runs. -->

## 4. Read what happened

**What happened** lists each call with **Pass** or **Fail** and what
tumult-mcp said, such as `completed in 3.2 seconds` for the run. The line
below says whether the run went as planned.

![The three calls of the lesson, each with Pass](../images/3.0/screenshots/tour-result.png)

A call that fails stops the lesson, and the line says why:

| The page says | What to do |
|---|---|
| tumult-mcp did not answer at http://tumult-mcp:3100 | Run `make demo`: it starts what is not running |
| tumult-mcp refused the token of the labs | Run `make demo` again: it gives the tour a new token |
| The labs have no token for tumult-mcp, or cannot read it | The same |
| The labs have a viewer token of tumult-mcp | Run `make demo` again: it makes the user `demo-tour` an operator again |
| The chaos lab is running an experiment | Wait until it ends, or stop it there |

## 5. Open the run in Krönika

Below the calls, **Saved in Krönika** says that Krönika holds the run.
Select **Open the run in Krönika**, and sign in as `admin` with the password
that `make demo` printed. The run is in the environment `demo`, under Demo
Firm. At the top of the page of the run, **Back to the lab** opens the tour
again.

![Saved in Krönika with its link](../images/3.0/screenshots/tour-saved.png)

When it says **Not saved in Krönika**, the line below says why:

| The page says | What to do |
|---|---|
| tumult-mcp did not store the run: ... | The rest of the line is what tumult-mcp said |
| Krönika has no record of this run | Run `make demo` again: it sends the runs of tumult-mcp to Krönika |
| Krönika did not answer at http://tumultd:4318 | Run `make demo`: it starts what is not running |

The user `learner` sees the environment `lab` only, so sign in as `admin`
to see the runs of the tour.

## 6. Read your run in Krönika

Select **Next lesson: Read your run in Krönika**. This lesson runs
nothing. Under **Open in Krönika** it has two links:

- **Open Experiments in Krönika**: every run, newest first. Your run is at
  the top, with its steps and its journal.
- **Open DORA in Krönika**: what the runs prove for the DORA rules of Demo
  Firm.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/tour-analyze.png, the
tour lesson Read your run in Krönika with its two links. -->

## 7. Find what to test next

Select **Next lesson: Find what to test next**. Select **Open Star Map in
Krönika**. The Star Map shows the services, what the runs tested and the
risks they found. A risk on the map says what to test next.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/tour-recommend.png,
the tour lesson Find what to test next with its link to the Star Map. -->

## 8. Break one part of the demo

Select **Next lesson: Break one part of the demo**. This lesson has one
call, **Run**, and nine experiments, one for each part of the demo system,
such as **Slow the network** or **Pause a container**.

1. Under **The experiment**, pick one.
2. Tick **I understand this breaks a part of the demo app of this stack**.
3. Select **Run the lesson**.

Each fault checks that the system comes back. **What happened** says
whether the run went as planned, and **Saved in Krönika** links to it.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/tour-domains.png, the
tour lesson Break one part of the demo with its nine experiments. -->

## 9. Watch a guardrail halt a run

Select **Next lesson: Watch a guardrail halt a run**. The experiment
**Halt on an unhealthy app** stops the database while a guard watches
demo-app.

1. Tick **I understand this breaks a part of the demo app of this stack**.
2. Select **Run the lesson**.

When demo-app turns unhealthy, the guard halts the run, and the rollback
brings the database back at once. The line below the call says **The run
went as planned: its journal says halted.** Halted is the result to
expect.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/tour-guardrail.png,
the tour lesson Watch a guardrail halt a run, with the run halted as
planned. -->

## 10. From SLO to DORA

The last lesson reads the error budget of two SLOs, tests the one that
can afford it, and follows the run to the DORA evidence. See
[From SLO to DORA in the tour](tour-slo-to-dora.md).

## Next

After the last lesson, **Back to all labs** opens the labs shell. Then
[open the chaos lab](chaos-lab.md).
