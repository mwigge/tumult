---
title: Experiment scheduling
parent: Run experiments
grand_parent: Guides
nav_order: 5
summary: "Run experiments on a timer"
---

# Experiment scheduling

A schedule runs a registered experiment again and again, on a fixed interval.
The daemon `tumultd` fires it, so fresh evidence arrives without anyone
starting a run.

![The Schedules page: two schedules and the form for a new one](../images/3.0/screenshots/schedules.png)

## Create a schedule

On the **Schedules** page (operator role), pick a registered definition, an
interval (every 15 minutes up to weekly), an environment, and variables if the
experiment needs them. The page lists each schedule with its next fire, last
run and status, and can disable or delete it.

The page fills in the environment: the one the experiment names, else the one
this server runs in. You can type another one.

When the runs would wait for an approval, the page says so before it makes the
schedule, and an admin can [allow the test](execution-bindings.md) there.
On a test server its runs then start by themselves, when the fault ends by
itself or the test undoes it.

The same through the API:

```bash
curl -X POST http://127.0.0.1:4318/api/schedules \
  -H "Authorization: Bearer $TUMULT_TOKEN" -H "Content-Type: application/json" \
  -d '{"name": "hourly-latency", "registry_id": "<registry id>",
       "interval_s": 3600, "vars": {"duration_s": "30"}, "env": "dev"}'
```

| Call | Does |
|---|---|
| `GET /api/schedules` | Lists the schedules of your environments |
| `POST /api/schedules` | Creates an enabled schedule. `vars`, `env` (default `dev`) and `target` are optional |
| `POST /api/schedules/{id}/enable` with `{"enabled": false}` | Disables it (`true` enables it again) |
| `POST /api/schedules/{id}/delete` | Deletes it. Runs it already fired stay |

The interval is 60 seconds to 30 days. Creation checks that the definition
resolves with the given variables, so a broken schedule fails at once with a
400.

## How a schedule fires

A schedule is one of two ways the daemon starts runs by itself. The other
is the GameDay supervisor: an operator starts a campaign, and the
supervisor starts each of its experiments. The approval sweep and the
recovery at start start no run. The sweep ends the requests whose time is
up, and the recovery ends the runs that a previous process left active.

```mermaid
flowchart TD
    accTitle: Runs the daemon starts by itself
    accDescr: When tumultd starts, it marks the runs a previous process left active as orphaned and runs their rollbacks. Then three timers run. Every 30 seconds the schedule tick fires each schedule that is due and on, as the person who made it, and stores its next fire. Every 15 seconds the GameDay supervisor starts the next experiment of each campaign whose child has ended, or ends the parent run when every child has ended. Every 60 seconds the approval sweep marks the requests whose time is up as expired. A fired schedule and a GameDay child get a risk tier as any run does. A T0 run and an allowed test outside production go to the queue, and any other run waits for approval. The worker then runs it as any daemon run and writes the run rows.
    start["tumultd starts"] --> orphans["Runs left active: orphaned,<br/>their rollbacks run"]
    orphans --> tick["Schedule tick, every 30 s"]
    orphans --> sup["GameDay supervisor, every 15 s"]
    orphans --> sweep["Approval sweep, every 60 s"]
    tick -->|"a schedule is due and on,<br/>as its author"| tier{"Risk tier,<br/>as for POST /api/runs"}
    sup -->|"the next experiment<br/>of a campaign"| tier
    sup -->|"every child ended"| parent["Parent run: passed,<br/>deviated or failed"]
    sweep --> expired["Requests whose time is up:<br/>expired"]
    tier -->|"T0, or allowed<br/>outside production"| queue["Run queue"]
    tier -->|"any other"| wait["pending_approval"]
    wait -->|"approved"| queue
    queue --> worker["Worker: a run in the daemon"]
    worker -->|"run rows"| lake[("Lake")]
    tick -->|"run_schedules:<br/>last run, next fire"| lake
    parent --> lake
```

The worker and the states of a run are in
[runs, approvals and roles](../architecture/runs-and-approvals.md).

| Case | What happens |
|---|---|
| The first fire | One interval after creation |
| Tier and approval | A scheduled run goes through the same tier check and approval as any run, so a production run still waits for approval. Outside production a run of an [allowed test](execution-bindings.md) does not |
| The actor | The person who made the schedule. It shows in the audit trail. In production that person can not approve the run: see [who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run) |
| The daemon was down | A schedule fires once on the first tick back. Missed fires do not pile up |
| The run queue is full | The schedule tries again on the next tick |
| The definition no longer resolves | The schedule moves on to its next fire, so it does not fail every tick |
| The daemon could not run the plan | It gets no schedule: the request is a 422 with each step and its rule |
| The tool policy refuses the plan later | The fire makes a run that has failed at once. Its error names the step and the rule, no step starts, and no one is asked to approve it. **Last run** on the Schedules page leads to it, and the daemon logs `schedule.run.refused` |
| An SLO holds the fire | It makes no run, so **Last run** stays the one before |
| The last run waits for an approval | The next fires ask for no other one. **Last run** says `waits for approval` and leads to it, and the page **Approvals** names the schedule |
| A client that says it is an agent | It makes no schedule of a test with a fault, and turns none on: its runs could start with nobody who looks at them |
| `TUMULTD_SCHEDULE_TICK_S` | Sets the tick (default 30, at least 1) |

## Without the daemon

Use cron or a systemd timer. This also works for a GameDay, which schedules do
not run:

```cron
# Every weekday at 10:00
0 10 * * 1-5 /usr/local/bin/tumult run /etc/tumult/experiments/api-latency.toon
0 11 * * 1   /usr/local/bin/tumult gameday run /etc/tumult/gamedays/weekly.toon
```

## Next

- [Production deployment](production-deployment.md): run the daemon.
- [Variables and secrets](variables-and-secrets.md): the values a schedule
  sends.
