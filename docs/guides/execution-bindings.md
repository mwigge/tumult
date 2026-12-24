---
title: Execution bindings
parent: Operate
nav_order: 3
summary: "Which targets the daemon may touch"
---

# Execution bindings

A binding says that one reviewed experiment, with its resolved inputs, may run
in one environment and on one target. The daemon does not trust the `env`
label of a request: without a binding a run is tier T3, and one admin
approves it. You need no binding to start a run. A binding saves the admin
the approval of each run.

```mermaid
flowchart TD
  accTitle: How a binding sets the tier of a run
  accDescr: The daemon fingerprints the resolved run. Without a binding for that fingerprint, environment and target the run is tier T3, and a scoped user is refused. One admin approves the T3 run, and the approval binds the plan to the environment and the target for that run only. With a binding the normal tier rules apply.
  req["Run request: definition, env, target"] --> fp["Fingerprint of the resolved run"]
  fp --> bound{"A binding with this<br/>fingerprint, env and target?"}
  bound -->|no| t3["Tier T3.<br/>A user with environment scopes is refused."]
  bound -->|yes| tier["Normal tier rules:<br/>only measures T0, production T3"]
  t3 --> queue["One admin approves it.<br/>The approval binds this plan to the<br/>environment and target, for this run."]
```

## What a binding changes

| | Without a binding | With a binding |
|---|---|---|
| Tier | T3, also for a `dev` label or a run that says it only has probes | The normal rules. A plan that only measures is T0, any other plan in production stays T3, and the other risk rules still count |
| Who approves | One admin | Whoever [the tier](../architecture/runs-and-approvals.md) asks for |
| May that be the one who asked? | Only when `TUMULT_ENVIRONMENT` of the daemon says it is not production | Also when the binding names an environment that is not production. See [who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run) |
| A user with environment scopes | Cannot start it | Can start it in their environments |
| An admin with environment scopes | Cannot approve it | Can approve it in their environments |

A plan only measures when it has no action in the method, the rollbacks or the
controls, and no load. A control always counts as an action. See
[risk tiers](../architecture/runs-and-approvals.md#risk-tiers).

The environment of an unbound run is only what the request says, so it
proves no limit of a scoped user.

Schedules and GameDays follow the same rules. A scheduled run keeps the
identity of its author. Each fire checks again that the author is enabled,
is still an operator and may use the environment.

### One binding, five requests

The bindings file binds one plan to `staging` and `database-a`:

```json
[
  {
    "sha256": "9f2c4e7a1b8d3056c4aa97e21f60d8b35e7c1294fa0b6d83e5172c9048ab6f1d",
    "env": "staging",
    "target": "database-a"
  }
]
```

| The request | Answer |
|---|---|
| The plan, in `staging`, on `database-a` | Bound. One fault with a rollback in staging is T2 |
| The plan, in `production`, on `database-a` | Refused: it is bound to another environment |
| The plan, in `staging`, with no target | Refused: the target must match too |
| The plan with another parameter, in `staging`, on `database-a` | Another fingerprint, so unbound: T3 |
| The same, by a user with environment scopes | Refused |

## An approval is a binding for one run

When an admin approves an unbound run, the approval binds that plan to the
environment and the target of the request. No one edits a file.

| | An approval | A binding in the file |
|---|---|---|
| Holds for | That run. The next run of the same plan waits again | Every run of the plan, until you remove it |
| When a value, a configuration, a secret, a tool or a file of the plan changes | No step starts and the run [waits for a new approval](../architecture/runs-and-approvals.md#what-an-approval-binds) | The new plan is unbound. Review it and add its fingerprint |
| Where it is kept | The audit trail of the run, with the name of the admin | The bindings file |
| Use it for | A plan you run now and then | A plan that runs again and again, a schedule, a GameDay, or a user with environment scopes |

## Add a binding to the file

1. Register the experiment, then open **Runs**, **New run**. Pick the
   environment and target, fill in the parameters and run a dry run. The
   preview masks configuration and secret values.
2. Review the definition and where its connections, configuration and
   secrets come from. Open **Execution fingerprint for administrator review**
   to copy its SHA-256. Only an admin without environment scopes sees it (the
   `binding_hash` field of the dry-run answer).
3. Add the fingerprint, the environment and the target to the bindings file.
   `target` is `null` when no target is picked; it must match the request
   exactly.

   ```json
   [
     {
       "sha256": "<binding_hash from the reviewed dry run>",
       "env": "staging",
       "target": "database-a"
     }
   ]
   ```

4. Replace the file in one step (write a new file, then rename it). Only the
   admin may write it; the daemon must read it.

![New run: the dry run, with the fingerprint for the admin](../images/3.0/screenshots/runs-new.png)

The Krönika demo binds its GameDay experiments the same way:
`demo/kronika/gamedays/seed-gameday.sh`.

## Where the file is

| `TUMULTD_EXECUTION_BINDINGS` | The file | When it is missing |
|---|---|---|
| Not set | Next to the database: `/var/lib/tumult/lake.duckdb` uses `/var/lib/tumult/lake.execution-bindings.json` | No bindings |
| Set | The file it names | The daemon refuses runs until you fix it |

A file that cannot be read or parsed also makes the daemon refuse runs.

## Keep it safe

| Risk | What to know |
|---|---|
| A changed plan | The fingerprint covers the resolved experiment and every injected configuration and secret value. A change needs a new review and a new binding |
| A leaked fingerprint | Treat it as a secret: with the rest of the run known, it can help guess a weak secret value. Do not publish binding files |
| Other clients | They get only an `execution_hash` preview token. Send it back unchanged with the run request. It stops working when the daemon restarts; run the dry run again |
| What a binding is not | It does not sandbox a script, freeze a remote service or prove who a target is. Control the scripts, credentials and network yourself, and run with as few privileges as you can |
