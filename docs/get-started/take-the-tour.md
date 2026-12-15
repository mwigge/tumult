---
title: Take the tour
parent: Get started
nav_order: 5
summary: "Run your first experiment through the MCP server, step by step, and open it in Krönika"
---

# Take the tour

The tour is the first lab of the demo stack. Each lesson calls the tools of
tumult-mcp, the MCP server of Tumult, as an AI agent does. This page runs
the first lesson and opens the run in Krönika, the web UI of Tumult.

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
[Open the learn labs](open-the-learn-labs.md#1-start-the-demo-stack):
`make demo`, or an install that started it.

## 1. Open the tour

Open <http://localhost:8088/>. The page has three parts: **The tour**, **The
labs** and **Krönika**. Under **The tour**, select **Take the tour**. The
tour opens at <http://localhost:8088/tour/>.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-home-tour.png, the
home page of the labs shell with the tour, the labs and Krönika. -->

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

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-result.png, the
three calls of the lesson, each with Pass. -->

A call that fails stops the lesson, and the line says why:

| The page says | What to do |
|---|---|
| tumult-mcp did not answer at http://tumult-mcp:3100 | Run `make demo`: it starts what is not running |
| tumult-mcp refused the token of the labs | Run `make demo` again: it gives the labs and tumult-mcp the same token |
| The labs have a viewer token of tumult-mcp | Run `make demo` again: it gives the labs the operator token |
| The chaos lab is running an experiment | Wait until it ends, or stop it there |

## 5. Open the run in Krönika

Below the calls, **Saved in Krönika** says that Krönika holds the run.
Select **Open the run in Krönika**, and sign in as `admin` with the password
that `make demo` printed. The run is in the environment `demo`, under Demo
Firm. At the top of the page of the run, **Back to the lab** opens the tour
again.

<!-- Screenshot to come: docs/images/3.0/screenshots/tour-saved.png, Saved
in Krönika with its link. -->

When it says **Not saved in Krönika**, the line below says why:

| The page says | What to do |
|---|---|
| tumult-mcp did not store the run: ... | The rest of the line is what tumult-mcp said |
| Krönika has no record of this run | Run `make demo` again: it sends the runs of tumult-mcp to Krönika |
| Krönika did not answer at http://tumultd:4318 | Run `make demo`: it starts what is not running |

The user `learner` sees the environment `lab` only, so sign in as `admin`
to see the runs of the tour.

## Next

Select **Next lesson**: each lesson ends with one next step.

- **Read your run in Krönika**: the **Experiments** page lists your run,
  and the **DORA** view shows what the runs prove.
- **Find what to test next**: the **Star Map** shows what was tested and
  its risks.
- **Break one part of the demo**: one fault of each part of the demo
  system.
- **Watch a guardrail halt a run**: a guard halts the run on purpose.
- **From SLO to DORA**: read the error budget of two SLOs, test the one
  that can afford it, and follow the run to the DORA evidence. See
  [From SLO to DORA in the tour](tour-slo-to-dora.md).

After the last lesson, **Back to all labs** opens the labs shell. Then
[open the chaos lab](open-the-learn-labs.md#3-open-the-chaos-lab).
