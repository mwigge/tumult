---
title: Take the tour
parent: Learn labs
nav_order: 2
summary: "Ask for your first run as an AI agent does, approve it in Krönika, and walk the next four lessons of the tour"
---

# Take the tour

The tour is the first lab of the demo stack. Each lesson calls the tools of
tumult-mcp, the MCP server of Tumult, as an AI agent does, and asks for a
run. You approve the run in Krönika, the web UI of Tumult. This page walks
the first lesson, then lessons 2 to 5. Lesson 6 has a page of its own.

```mermaid
flowchart LR
  accTitle: Ask, judge, approve and run, with the containers
  accDescr: The tour in the container labs asks tumult-mcp for a run as the user demo-tour. tumult-mcp starts no step and has no Docker socket. It asks tumultd, the daemon of Krönika. tumultd judges the run against its tool policy and gives it a tier, and the run waits. You sign in to Krönika as admin, another user, and approve it. tumultd runs the steps on the demo app and its database, and reaches Docker through a proxy that passes only the calls of the demo steps. The tour follows the run and links to it.
  tour["labs<br/>the tour, as demo-tour"] -->|1. ask| mcp["tumult-mcp<br/>starts no step"]
  mcp -->|2. ask| daemon["tumultd, Krönika<br/>judges, then runs"]
  you["You, as admin"] -->|3. approve| daemon
  daemon -->|4. run| app["demo-app<br/>demo-postgres"]
  daemon -.->|how it went| tour
```

You need the demo stack of
[Your first hour with Tumult](first-hour.md#1-start-the-stack):
`make demo`, or an install that started it.

## 1. Open the tour

Open <http://localhost:8088/>. The page has four parts: **The tour**, **The
labs**, **Krönika** and **Test your own service**. Under **The tour**, select **Take the tour**. The
tour opens at <http://localhost:8088/tour/>.

![The home page of the labs shell with the tour, the labs and Krönika](../images/3.0/screenshots/labs-home-tour.png)

The **Your tour** box says whether tumult-mcp is ready and whether the runs
are saved in Krönika.

You need Krönika too, to approve your runs. Sign in there with:

| User | Password |
|---|---|
| `admin` | `admin` |

The box **Your tour** says it as well. The password is
[the same for everyone in the demo](see-lab-runs-in-kronika.md#the-people-of-the-demo-and-their-password).

## 2. Read the first lesson

The tour opens on **Run your first experiment**. The lesson lists its four
calls to tumult-mcp, in turn:

1. **Discover**, `tumult_discover`: what Tumult can do here.
2. **Validate**, `tumult_validate`: the check of the experiment before any
   step runs.
3. **Dry run**, `tumult_dry_run`: what the daemon says to the run. It gives
   the risk tier and who approves it.
4. **Ask**, `tumult_submit_run`: the request for exactly that run.

The experiment is **Kill database connections**, `demo-postgres.toon` of
`demo/experiments`. It ends every connection to the database of the demo
app, then checks that the database takes new ones.

![The first lesson with its four calls and its experiment](../images/3.0/screenshots/tour-lesson.png)

## 3. Ask for the run

1. Tick **I understand this breaks a part of the demo app of this stack**.
2. Select **Run the lesson**.

**What happened** lists each call with **Pass** or **Fail** and what it
said, such as `Tier T3. One person with the role admin approves it`. Every
experiment of the demo is tier T3, as no admin
[allowed it](../guides/execution-bindings.md) there.

![The four calls of the lesson and the panel A person approves this run](../images/3.1.2/screenshots/tour-asked.png)

## 4. Approve the run

No step ran yet. The page says **A person approves this run**:

1. Select **Open the request in Krönika**, and sign in as `admin` with the
   password `admin`. The page says it above the button.
2. Read what the run does. Then select **Approve**.
3. Go back to the tour. It follows the run, which takes up to a minute.

The tour asked as the user `demo-tour`, who may ask and not approve. You
approve as `admin`. The tour never approves for you.

| You | What happens |
|---|---|
| Leave the page | The request waits in Krönika for 4 hours. The same tab of the tour shows it again. Other labs can run |
| Select **Ask for another run** | The tour stops following. The request waits in Krönika until its time ends |
| **Reject** the run in Krönika | No step runs. The tour says who said no, and why |
| Do nothing for 4 hours | The request expires. No step runs. Run the lesson again |
| Leave the page open and nothing changes for 30 minutes | The tour stops looking. Select **Look again** |
| Ask for a run on a system where a run of the tour waits or goes on | The tour refuses, with the link to the first run. Two runs there would spoil each other. A run on `demo-app` also needs `demo-postgres`, since the health of the app asks the database |
| Ask for a run on a system where the rollback of a run failed | The tour refuses until an admin settles that rollback. The fault may still be active |

When a call fails, the line says why, and nothing is asked for:

| The page says | What to do |
|---|---|
| The daemon refuses this run: ... | The rest of the line is the rule. The demo runs only what `docker/policies/demo.toon` lists |
| No one can approve this run now. ... | Do what the line says |
| tumult-mcp did not answer at http://tumult-mcp:3100 | Run `make demo`: it starts what is not running |
| tumult-mcp refused the token of the labs | Run `make demo` again: it gives the tour a new token |
| The labs have no token for tumult-mcp, or cannot read it | The same |
| The labs have a viewer token of tumult-mcp | Run `make demo` again: it makes the user `demo-tour` an operator again |
| The chaos lab is running an experiment | Wait until it ends, or stop it there |

## 5. Open the run in Krönika

When the run ends, the page says whether it went as planned. Below, **Saved
in Krönika** says that Krönika holds the run. Select **Open the run in
Krönika**. The run is in the environment `demo`, under Demo Firm. At the top
of the page of the run, **Back to the lab** opens the tour again.

![Saved in Krönika with its link](../images/3.0/screenshots/tour-saved.png)

When the rollback of a run failed, the fault may still be active, and the
page says so. Select **Open the failed rollback in Krönika**, sign in as
`admin`, and select **Retry the rollback**. See
[a failed rollback](../architecture/runs-and-approvals.md#settle-a-failed-rollback-in-krönika).
Krönika still holds the run, so the page says **Saved in Krönika** too.

![The tour after a run whose rollback failed: the button to its page in Krönika, and Saved in Krönika below](../images/3.1.2/screenshots/tour-rollback-failed.png)

When it says **Not saved in Krönika**, the line below says why:

| The page says | What to do |
|---|---|
| Krönika has the request and no evidence of its run | The line above says how the run ended, such as after a restart of the daemon. Run the lesson again |
| The same, and the line above names a failed rollback | The daemon restarted during the run, and the rollback after the restart failed. Settle the rollback as above |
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

![The tour lesson Read your run in Krönika with its two links](../images/3.1.2/screenshots/tour-analyze.png)

## 7. Find what to test next

Select **Next lesson: Find what to test next**. Select **Open Star Map in
Krönika**. The Star Map shows the services, what the runs tested and the
risks they found. A risk on the map says what to test next.

![The tour lesson Find what to test next with its link to the Star Map](../images/3.1.2/screenshots/tour-recommend.png)

## 8. Break one part of the demo

Select **Next lesson: Break one part of the demo**. This lesson has two
calls, **Dry run** and **Ask**, and nine experiments, one for each part of
the demo system, such as **Slow the network** or **Pause a container**.

1. Under **The experiment**, pick one.
2. Tick **I understand this breaks a part of the demo app of this stack**.
3. Select **Run the lesson**, and [approve the run](#4-approve-the-run).

Each fault checks that the system comes back. The page says
whether the run went as planned, and **Saved in Krönika** links to it.

![The tour lesson Break one part of the demo with its nine experiments](../images/3.1.2/screenshots/tour-domains.png)

## 9. Watch a guardrail halt a run

Select **Next lesson: Watch a guardrail halt a run**. The experiment
**Halt on an unhealthy app** stops the database while a guard watches
demo-app.

1. Tick **I understand this breaks a part of the demo app of this stack**.
2. Select **Run the lesson**, and [approve the run](#4-approve-the-run).

When demo-app turns unhealthy, the guard halts the run, and the rollback
brings the database back at once. The line below the call says **The run
went as planned: its journal says halted.** Halted is the result to
expect.

![The tour lesson Watch a guardrail halt a run, with the run halted as planned](../images/3.1.2/screenshots/tour-guardrail.png)

## 10. From SLO to DORA

The last lesson reads the error budget of two SLOs, tests the one that
can afford it, and follows the run to the DORA evidence. See
[From SLO to DORA in the tour](tour-slo-to-dora.md).

## Next

After the last lesson, **Back to all labs** opens the labs shell. Then
[open the chaos lab](chaos-lab.md), or test your own service on
[your own server](your-own-server.md).
