---
title: Platform walkthrough
parent: Get started
nav_order: 3
---

# Platform walkthrough

A picture tour of Krönika, the Tumult web UI: what the evidence says, how to
run an experiment safely, and daily work. The pictures show the demo data.

## Start the demo

Start [the whole platform](../get-started/other-ways-to-run.md#the-whole-platform-in-the-web-ui)
and sign in as `admin` with the password `admin`. The demo runs eight
experiments for real, adds three manual records, runs one GameDay and
defines SLOs. It also makes `bob`, who may approve runs. Everyone in
the demo has
[the same password](../get-started/see-lab-runs-in-kronika.md#the-people-of-the-demo-and-their-password).

You need no second user here. The demo is not production, so `admin` may ask
for a run and approve it. In
[production](../architecture/runs-and-approvals.md#who-may-approve-a-run)
another person approves. To see that, take the
[first lesson of the tour](../get-started/take-the-tour.md). Then ask as
`admin` for a run of its experiment in `prod`, and approve it as
`second-admin`.

![Login page](../images/3.0/screenshots/login.png)

## Part 1: what does the evidence say?

The Overview shows the pass rate, deviations, time to recover and the mix
of faults, for the time range you pick.

![Overview dashboard](../images/3.0/screenshots/overview.png)

### Star Map

Everything in one graph: organisation, systems, services, the databases
and other external peers they call, workloads and experiments. Switch the lens to colour the nodes by evidence, by risk or by
telemetry quality. Double-click a node to focus on it; the drawer shows its
evidence. More in the [Star Map guide](star-map.md).

![Star Map](../images/3.0/screenshots/starmap.png)

![Star Map focused on one system](../images/3.0/screenshots/starmap-focus.png)

![How the Star Map is built](../images/3.0/diagrams/flow-star-map.svg)

### Alerts and incidents

What went wrong in the tools you already have, and the test each of them leads
to. In the demo, add `COMPOSE_PROFILES=incident-stand-ins` to see made-up
incidents. [From an alert to a passed test](alert-to-passed-test.md) walks it in
six steps.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/alerts.png, the page Alerts: a line for the receiver and for each connector, then the alerts with the run they came during and the test they lead to. -->

### Resilience

| Part | What it says |
|---|---|
| Suggested tests | What to test after an alert or an incident |
| Top risks | Found without running any fault: the last run failed, a service was never tested, a workload has one replica. You can accept one for a while |
| Coverage gaps | Which kinds of test each target has had, with a word and a sign |

![Resilience page with ranked risks and coverage](../images/3.0/screenshots/posture.png)

### Scores and DORA

Scores roll up from single experiments to teams to the whole company. The
DORA view shows which articles and business functions have evidence, and a
maturity level from 1 to 5. It shows what evidence exists. It does not say
that you comply. More in the [DORA score guide](dora-score.md).

![Scores page](../images/3.0/screenshots/scores.png)

![DORA coverage and maturity](../images/3.0/screenshots/scores-dora.png)

![From evidence to a DORA score](../images/3.0/diagrams/flow-dora-score.svg)

### Performance

Two questions, one page.

**Is a service not as usual?** The panel at the top names each service that
answered slower than at the same hour of the weeks before, and each one that
will reach its limit in the next seven days. In the demo these are
`made-up-shop` and `made-up-search`. Their numbers are made up, and the page
says so. More in [See odd behaviour early](odd-behaviour.md).

**Did the new version get slower?** Pick a target below. Tumult compares two
versions and gives a verdict: better, worse, the same, or not enough data. More
in the [performance guide](performance-regression.md).

![Performance page with a version verdict](../images/3.0/screenshots/performance.png)

![From a load run to a verdict](../images/3.0/diagrams/flow-performance-verdict.svg)

## Part 2: run an experiment safely

```mermaid
flowchart TD
    accTitle: A governed run
    accDescr: Pick a fault, do a dry run, wait for approval if the risk tier needs it, run, and read the result. A run can be stopped at any time.
    pick[Pick a fault] --> dry[Dry run]
    dry --> approve{Approval needed?}
    approve -->|yes| wait["One person approves,<br/>in production another one"]
    approve -->|no| run[Run]
    wait --> run
    run --> result[Read the result]
    run -.->|any time| stop[Stop]
```

**1. Pick a fault.** The Author page lists every fault and probe of your
plugins. Pick one, and a wizard writes the experiment file.

![Author page with the fault catalog](../images/3.0/screenshots/author.png)

**2. Dry run, then start.** Choose the experiment and fill in its values.
The dry run shows the exact steps and rollbacks.

![New run with a dry-run preview](../images/3.0/screenshots/runs-new.png)

**3. Approval.** Every run gets a risk tier, T0 to T3. A run that injects a
fault waits for one person to approve it, in production another person than the
one who asked. For tier T3 that person is an administrator, and the approval binds the plan to its environment and target for that run.
An admin can also [allow a test](execution-bindings.md) in one environment:
the page New run has a button, and says what it changes for that test. More in
[runs, approvals and roles](../architecture/runs-and-approvals.md).

![The approver reviews the request](../images/3.0/screenshots/approvals.png)

**4. Read the result.** Each step on a timeline, who approved, and an audit
trail that cannot be changed quietly. The panel Impact says after how many seconds
the target was back, and what each check read. More:
[forecasting and run impact](forecasting.md).

![Run detail with the timeline](../images/3.0/screenshots/run-detail.png)

**5. Stop.** Stopping takes two clicks, so it cannot happen by accident. A
stopped run rolls back. **Halt all** on the Runs page stops every run.

![A stopped run](../images/3.0/screenshots/run-stopped.png)

## Part 3: reports

| Report | For | Content |
|---|---|---|
| R1 | Management | A short resilience digest |
| R2 | Audit and risk | An evidence pack for DORA, NIS2, ISO 27001 and SOC 2, with the approval chain |
| R3 | The team | One run in detail |
| R4 | Audit and the DR owner | The DR tests of one target over a period, against their RTO and RPO |
| R5 | Audit and the DR owner | One manual DR exercise, with its steps, people, files and sign-offs |
| R6 | Management | The tests of one critical or important function in one calendar year. Made by the API and `tumultd report` |

Reports summarise evidence. They do not certify compliance.

![Reports page](../images/3.0/screenshots/reports.png)

## Part 4: daily work

| Page | What it is for | Picture |
|---|---|---|
| Runs | All runs, with filters and **Halt all** | ![Runs](../images/3.0/screenshots/runs.png) |
| Manual | Records of exercises that telemetry cannot see. A second person verifies each one. | ![Manual evidence](../images/3.0/screenshots/manual.png) |
| GameDays | Groups of experiments run as one scored campaign | ![GameDays](../images/3.0/screenshots/gamedays.png) |
| Schedules | Run experiments on a timer | ![Schedules](../images/3.0/screenshots/schedules.png) |
| Events | Who did what, newest first | ![Events](../images/3.0/screenshots/events.png) |
| Webhooks | Send events to other tools, signed | ![Webhooks](../images/3.0/screenshots/webhooks.png) |
| Users | Accounts, roles and API tokens | ![Users](../images/3.0/screenshots/users.png) |

Each page reads the lake through the API and stores nothing of its own.
Its charts and API routes are in the [page reference](../reference/kronika-pages.md).

## Next

- [Architecture](../architecture/kronika-architecture.md): how it works behind the screens.
- [Production deployment](production-deployment.md): run it for real.
- [CLI reference](cli-reference.md): the same work from a terminal.
