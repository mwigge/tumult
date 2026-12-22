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
  bound -->|yes| tier["Normal tier rules:<br/>probe only T0, production faults T3"]
  t3 --> queue["One admin approves it.<br/>The approval binds this plan to the<br/>environment and target, for this run."]
```

## What a binding changes

| The run | What holds |
|---|---|
| Unbound | Tier T3, also for a `dev` label or a run that says it only has probes. One admin who did not ask for the run approves it. See [an approval is a binding for one run](#an-approval-is-a-binding-for-one-run). |
| Bound | The normal tier rules. A probe-only plan can be T0; faults in production stay T3, and the other risk rules still count. A request for another environment or target than its binding is refused. |
| Asked for or approved by a user with environment scopes | They cannot start an unbound run at all, and an admin with scopes cannot approve one. The environment of an unbound run is only what the request says, so it proves no limit. Both can use a bound plan in their environments. |

Schedules and GameDays follow the same rules. A scheduled run keeps the
identity of its author, and each fire checks again that the author is
enabled, is still an operator and may use the environment.

## An approval is a binding for one run

When an admin approves an unbound run, the approval binds that plan to the
environment and the target of the request. No one edits a file.

- It holds for **that run only**. The next run of the same plan waits again.
- It holds for **that plan only**. The plan is the definition with every value,
  configuration and secret filled in, and the tools and files it uses. When any of
  it changes after the request, no step starts and the run
  [waits for a new approval](../architecture/runs-and-approvals.md#what-an-approval-binds).
- It is written to the audit trail of the run, with the name of the admin.

Add a binding to the file when the same plan runs again and again, when a
schedule or a GameDay starts it, or when a user with environment scopes
needs it.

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

`TUMULTD_EXECUTION_BINDINGS` names the file. Without it the daemon reads the
file next to the database: `/var/lib/tumult/lake.duckdb` uses
`/var/lib/tumult/lake.execution-bindings.json`. A missing default file means
no bindings. A file that cannot be read or parsed, or a named file that is
missing, makes the daemon refuse runs until you fix it.

## Keep it safe

- The fingerprint covers the resolved experiment and every injected
  configuration and secret value. A change to a parameter, a destination or a
  secret needs a new review and a new binding.
- Treat the fingerprint as a secret: with the rest of the run known, it can
  help guess a weak secret value. Do not publish binding files.
- Other clients get only an `execution_hash` preview token. Send it back
  unchanged with the run request. It stops working when the daemon restarts;
  run the dry run again.
- A binding does not sandbox a script, freeze a remote service or prove who
  a target is. Control the scripts, credentials and network yourself, and
  run with as few privileges as you can.
