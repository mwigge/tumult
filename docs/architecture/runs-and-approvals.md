---
title: Runs, approvals and roles
parent: Concepts
nav_order: 3
summary: "How the daemon runs experiments, who may approve them, and how sign-in works"
---

# Runs, approvals and roles

The daemon runs experiments itself. Each run gets a risk tier, may wait for
one approval, and leaves an audit trail that shows any change. This page
says how.

```mermaid
sequenceDiagram
    accTitle: A run in the daemon
    accDescr: An operator in Krönika, or a script with a token, dry-runs a registered definition and gets the plan, the risk tier and a hash. POST /api/runs checks the environment scope, the definition, the hash and the tier. A T0 run, and outside production a run of an allowed test, is queued. Any other run waits for approval. A worker checks that the approval is unused and in time, and marks the run validating. It checks the plugins, then what the approval binds: the plan, the environment, the target and the tools. When one of them changed, the run waits for a new approval. It checks the binding, the hash and the tier again. When an objective names an SLO, it reads the SLOs in use from the lake, a draft or active, and a run that names any other SLO fails. It marks the run running with its recovery plan, and runs the engine with those SLOs. The run rows go into the lake first, then the final state, in a second commit. No journal file is written. The spans and logs of the run go to the daemon's own ingest.
    actor P as Operator in Krönika, or a script
    participant A as tumultd API
    participant W as Queue and worker
    participant E as Engine
    participant L as Lake, one writer
    P->>A: POST /api/runs/dry-run
    A-->>P: plan, risk tier, hash
    P->>A: POST /api/runs, with the hash
    A->>A: scope, definition, check, hash, tier
    alt T0, or an allowed test outside production
        A->>L: runs row, queued, and its audit
        A-->>P: 202 queued
    else Any other run
        A->>L: runs row, pending_approval, and the approval request
        A-->>P: 202 pending_approval
        Note over P,L: One person decides, in production another one. See the states of a run below.
    end
    W->>W: the approval, unused and in time
    W->>L: validating
    W->>W: plugins, then the plan and the tools
    opt The plan or a tool changed
        W->>L: pending_approval again, the approval is void
    end
    W->>W: binding, hash and tier again
    opt An objective names an SLO
        L-->>W: the SLOs in use, a draft or active
        W->>W: each SLO named is one of them
    end
    W->>L: running, with the recovery plan
    W->>E: run the experiment, with the SLOs
    E-->>W: the journal, in memory
    W->>L: run rows
    W->>L: the final state
    E-)L: spans and logs, through the daemon's own ingest
```

A schedule and a daemon GameDay ask for their runs in the same way. See
[runs the daemon starts by itself](../guides/scheduling.md#how-a-schedule-fires).
Every way to start a run is in
[How a run starts](../guides/how-a-run-starts.md).

## A run, step by step

1. **Register.** `POST /api/runs/validate` checks a definition as the CLI
   does, judges its steps and looks for their programs. It stores a
   definition that could start, once, in the registry.
2. **Dry run.** `POST /api/runs/dry-run` shows the steps, the tier, who
   approves the run and each rule that would refuse it. See
   [what a dry run tells you](#what-a-dry-run-tells-you).
3. **Ask.** `POST /api/runs` gives the run a risk tier. A T0 run goes to the
   queue, and so does an [allowed test](#risk-tiers) outside production. Any
   other run waits for approval. A run that could not start gets
   HTTP 422 with each refusal, so nobody is asked to approve it. A GameDay is not one run: a run,
   a dry run or a schedule of it gets HTTP 422, and it starts on its own
   page (`POST /api/gamedays/{id}/runs`), once each of its experiments
   could start.
4. **Run.** A worker runs the experiment with the same code as the CLI. The
   telemetry of the run goes to the daemon's own ingest, so it shows like a
   run from the CLI.
5. **Stop.** `POST /api/runs/{id}/stop` stops the run, and its rollbacks run.

![The Run page: pick a registered definition, dry-run it, start it](../images/3.0/screenshots/runs-new.png)

The queue runs 2 runs at a time and holds 32 more (`TUMULTD_RUN_CONCURRENCY`,
`TUMULTD_RUN_QUEUE_DEPTH`). When it is full, a new run gets HTTP 429.

## When a run says that it is done

Every end of a run takes the same steps: the normal end, a stop, a timeout, a
halt of a guard, the recovery after a crash, and a retry that a person asks
for.

1. Tumult ends the processes the run claimed, and looks for what is left, for
   up to 5 seconds. Only two looks in a row that find nothing count, 50
   milliseconds apart: a program that starts another and ends can be between
   two pids in one look. So each of these steps takes at least that long, also
   for a run that left nothing, and it reads the processes of the host twice:
   with 5000 processes that is one or two seconds more.
2. It runs the rollback, when one is due.
3. It looks again. A process that was there before the rollback and is gone
   now may have made its fault after it. So the rollback runs once more, and
   then comes a last look.

```mermaid
flowchart TD
    accTitle: When a run says that it is done
    accDescr: Tumult ends the processes the run claimed and looks for what is left, then runs the rollback and looks again. When a process was there before the rollback and is gone after it, the rollback runs once more with a last look. A last look that finds nothing ends the run. Any other last look leaves it in rollback_pending.
    first[End what the run claimed, and look] --> undo[Run the rollback]
    undo --> second[Look again]
    second -->|something ended in the meantime| again[Run the rollback once more, and look]
    second -->|nothing is left, before and after| done[The run ends]
    second -->|something is left, or nothing tells| waits[rollback_pending]
    again -->|nothing is left| done
    again -->|something is left| waits
```

The run ends only when the last look finds nothing. Else it waits in
`rollback_pending`, with an error that starts with "a fault may still be
active". The verdict of the experiment stays in its journal, also when the run
waits. The rollbacks of the journal then have an entry for it:

```text
name: processes left behind
status: failed
error: a process that a step of the run started still runs on the host of the service; the log of the service names it
```

On the CLI, `tumult run` and `tumult gameday run` say it on stderr with the pid
and the program, and exit `1`. An answer of MCP or of the API names no process
and no folder: the log of the service does.

## Recovery after a crash

When the daemon starts, a run that was still active is marked `orphaned`.
The daemon then takes the steps above:

1. It ends what the run left on its host, such as a k6 or an oha that still
   sends load. Each run keeps the folder where its steps and its load
   claimed their
   [sessions](../security/what-an-experiment-may-run.md#processes-a-run-started-end-with-the-run)
   in its recovery plan. A recovery adds the folder of its own steps, so the
   next start also finds what a killed recovery left.
2. It runs the rollback steps, and once more when a process ended in the
   meantime. When the tool policy refuses one, the others still run.
3. It ends the run `aborted`, but only when it knows that nothing is left.
   Else the run waits in `rollback_pending`. Its error starts with "a fault
   may still be active", and its audit trail has `rollback_failed` with the
   reason.

A start of the daemon never says that a rollback is complete when it can not
tell. It tries again at each start for every run in `rollback_pending`.

### Finish a run that waits

Fix the cause, then ask for a retry. Only an admin may:

```bash
tumult rollback retry <run-id>
```

The retry looks again, runs the rollback steps, and ends the run when it can.

| What you see in the error of the run | Why | What to do |
|---|---|---|
| "a process that a step of the run started still runs" | A process of the run lives, and no claim lets the daemon end it. The claims are gone, for example with the temp folder, or the process belongs to no claimed session | End the process. The log line `run.left_behind` gives its pid. Then retry |
| "the service can not tell whether a process ... still runs" | One of these: the run ran on the host or in a container that may still live; the folder of the run has another owner or mode; a process in a claimed session does not show that it comes from the run; the environment of a process can not be read; this system has no `/proc` | Look for the process on the host where the run ran. The log line `run.left_behind` names the processes in doubt. Then retry: the retry ends the run |
| "the stored traces of the run can not be read" | The recovery plan is damaged | Look for a k6, an oha or a script of the run. Then retry: the retry ends the run |
| "an earlier version of Tumult started the run" | A run of 3.1.1 or older was active during the upgrade. It stored nothing to find its processes by | The same |
| "the stored rollback can not run", with a step and a rule | The tool policy refuses the step, or can not be taken | Allow the step with the command in the log, then retry |
| "the stored rollback can not run", with a variable or "configuration changed" | A listed variable is unset, or its value changed since the run | Set the variable again as it was, then retry |
| "the stored rollback can not run", with "definition unparseable" or "invalid persisted recovery plan" | The stored plan or definition can not be read | Undo the fault by hand, then retry with `--close` |
| "rollback activities failed", with the steps | A rollback step ran and failed | Fix what it needs, then retry |

When nobody can tell, the retry of a person ends the run. The run and its
audit then say that the rollback steps ran, that nobody could check for
processes left behind, and who asked.

No run waits for good. When the cause can not be fixed, undo the fault by
hand and close the run:

```bash
tumult rollback retry <run-id> --close
```

This tries once more. When the rollback still can not complete, the run ends
`aborted` with the rollback status `failed`. Its error and the audit event
`rollback_closed` say who closed it and what may still be active.

A container takes the processes of a run with it, but only when its process 1
ended with the daemon. The daemon looks at process 1 when the run starts:

| Process 1 when the run started | After a restart of the container |
|---|---|
| The daemon | The run is recovered |
| `tini`, `docker-init`, `dumb-init` or `catatonit`, and the daemon is the child it started. Our image is this case | The run is recovered |
| One of these, with a shell or another program between it and the daemon | The run waits for a person |
| A shell, systemd, the pause of a pod or any other program | The run waits for a person |

A daemon that comes into a container with `docker exec`, or shares the pids of
the host, is never such a child.

The claims of a run are in its private folder, in the temp folder of the
daemon. Its name starts with `tumult-run-plugins-`.

| When | The private folder |
|---|---|
| The run ends and nothing is left | It is removed |
| The run waits | Its claims stay: at most 1025 files of 32 bytes for the run, and as many for each retry that left something. All else is removed |
| A later look finds nothing, or a person closes the run | It is removed |
| It, or one of its claims, is gone while the run waits | "Can not tell": the run waits for a person. Keep a cleaner of the temp folder away from it |
| It is gone after a crash, as with `PrivateTmp` under systemd | No reason to wait by itself. The daemon looks for a process with that folder in its environment, which every program of a step inherits. When it finds none, the run ends |
| A step mounted something in it, or left a part that can not be removed | That part stays, and all else goes. Tumult never enters a mount. The event `run.folder.not_removed` in the log of the daemon names the folder and says why. Unmount it, then remove the folder by hand |
| The daemon starts with another `TMPDIR` | "Can not tell": it reads and removes only folders in its own temp folder. Start it with the old one, then retry the rollback |

A lake on a shared disk can move to another host. When both hosts have an
`/etc/machine-id` and the two differ, the daemon can not tell what still runs
on the first host, and the run waits for a person.

Both commands call `POST /api/runs/{id}/retry-rollback`. An operator, a
viewer or an approver gets 403, and MCP has no tool for it. The daemon runs
one retry at a time. The audit trail of the run gets
`rollback_retry_requested` with who asked. The answer names no value and no
path of the host; the log of the service says more. A run that is not in
`rollback_pending` gets 409. So does a stop of a run in `rollback_pending`: it
has ended, and a retry is what it needs.

The retry is an action of the daemon, not a new part of it, so it adds no
row to platform health: a pending rollback already shows there as a run in
`rollback_pending`.

### Settle a failed rollback in Krönika

Open the page of a run in `rollback_pending`. The panel **Failed rollback**
has two buttons for an admin. Each asks first and says what it does.

| Button | What it does |
|---|---|
| **Retry the rollback** | Runs the rollback steps once more. When they complete, the run ends `aborted`. When they fail, the run waits as before |
| **Close the run** | Tries the rollback one last time. When it fails again, the run ends `aborted` without it. The fault may still be active, so undo it by hand first |

The page then shows the new state and what the daemon answered. Any other
user sees the state and that an admin can act.

![The page of a run whose rollback failed, as admin, with Close the run open and what the button does](../images/3.1.2/screenshots/run-rollback-close.png)

The worker takes the tool policy for each run it starts. When the file can
not be taken, every run fails before its first step, and the log of the
service says why.

## The states of a run

The state is in `runs.state`, and each change is in the audit trail.

```mermaid
stateDiagram-v2
    accTitle: The states of a daemon run
    accDescr: A T0 run, and outside production a run of an allowed test, starts queued. Any other run starts in pending_approval. It goes to queued when one person approves it or an admin uses break-glass. A reject makes it rejected, the end of its approval time makes it expired, and a stop makes it aborted. A worker takes a queued run to validating, then to running. A queued run whose approval was used or ran out, or that the worker cannot claim, fails. A run in validating whose plan or tool changed after the approval goes back to pending_approval. A check that fails makes it failed. A run ends passed, deviated, failed or aborted, as its journal says. A stop moves a running run to stopping, then to aborted. A run that ended before it saw the stop keeps the end its journal says. A rollback or a runner that fails leaves rollback_pending. When the daemon starts, a run that was queued, validating, running or stopping becomes orphaned. The rollbacks of a run that started run again, and it ends aborted, or rollback_pending when a rollback fails or a process of the run may be left. A run that had not started ends aborted. A retry by an admin ends a run in rollback_pending as aborted when it completes, and closes it when asked to.
    [*] --> queued: T0, or allowed outside production
    [*] --> pending_approval: any other
    pending_approval --> queued: approved, or break-glass
    pending_approval --> rejected: reject
    pending_approval --> expired: approval time ends
    pending_approval --> aborted: stop
    queued --> validating: a worker takes it
    queued --> failed: the approval was used or ran out, or the claim fails
    queued --> aborted: stop
    validating --> running: the checks pass
    validating --> pending_approval: the plan or a tool changed
    validating --> failed: a check fails
    validating --> aborted: stop
    running --> passed: journal completed
    running --> deviated: journal deviated
    running --> failed: journal failed
    running --> aborted: journal aborted, interrupted or halted
    running --> stopping: stop
    stopping --> aborted: the run stops
    stopping --> passed: it ended before the stop
    stopping --> deviated: it ended before the stop
    stopping --> failed: it ended before the stop
    running --> rollback_pending: a rollback or the runner fails
    stopping --> rollback_pending: a rollback or the runner fails
    queued --> orphaned: daemon start
    validating --> orphaned: daemon start
    running --> orphaned: daemon start
    stopping --> orphaned: daemon start
    rollback_pending --> orphaned: daemon start
    orphaned --> aborted: nothing ran, or the rollbacks are done
    orphaned --> rollback_pending: a rollback fails, or a process may be left
    rollback_pending --> aborted: a retry completes it, or an admin closes it
```

- `passed`, `deviated`, `failed`, `aborted`, `rejected` and `expired` are
  final.
- A run that was `queued` or `validating` when the daemon stopped is
  `orphaned` at the next start, then ends `aborted`. No step ran, so no
  rollback runs.
- A run in `pending_approval` keeps waiting across a restart.
- A run whose plan or tool changed after its approval runs no step. It waits
  for a new approval.

## Risk tiers

The highest rule that matches sets the tier.

| Tier | When | Who approves | Approval ends after |
|---|---|---|---|
| T0 | The run only measures: see below. | no one | |
| T1 | Any other run. | one approver. Outside production no one, see below | 72 hours |
| T2 | A staging environment, or a fault with a destructive name. | one approver. Outside production no one, see below | 24 hours |
| T3 | A production environment, a fault without a rollback, more than one kind of fault, or no [execution binding](../guides/execution-bindings.md). | one admin | 4 hours |

**Outside production an allowed test starts without an approval.** A run of tier
T1 or T2 is a test that an admin
[allowed](../guides/execution-bindings.md) in the environment. It starts at
once, also from a schedule or a GameDay, when `TUMULT_ENVIRONMENT` of the daemon
is set, nothing says [production](#who-may-approve-a-run), and its fault ends by
itself or the test undoes it. The dry run names
[what stops it](../guides/execution-bindings.md#what-stops-a-start-without-an-approval).
For such a start a step of `tumult-hold` is no fault, and
[an undo in the method](../guides/execution-bindings.md#when-the-undo-is-a-step-of-the-method)
is no other kind of fault. The tier of an approval still counts both.
When an agent asks for it, a person approves it. A plan that no admin allowed is
tier T3, also when it only measures.

A run only measures when nothing in its plan can act: no action in the method,
the rollbacks, the steady state or the guards, no control, and no load. A plan
of probes with one of these gets the tier of its environment: T1, T2 in
staging, T3 in production.

#### Which names count as production

Tumult splits the name of an environment at `-`, `_`, `.` and spaces, and
reads each part in any case. A part may end with a number.

| A part of the name | Counts as | Examples |
|---|---|---|
| `prod`, `production`, `prd` or `live` | Production | `prod`, `eu-prod`, `prod1`, `staging-prod` |
| One of these after the part `pre` | Staging | `pre-prod` |
| One of these after the part `non` | Nothing | `non-prod` |
| `staging`, `stage`, `stg`, `preprod` or `uat` | Staging | `eu-staging`, `uat2` |

A word inside a part does not count for the tier: `devprod` and `nonprod` are
neither. When one part is production, the name is. A name in
`TUMULT_PRODUCTION_ENVIRONMENTS` is production too.

- One approval starts a run. An admin can approve every tier, and an approver
  can reject every tier.
- In production you can not approve a run you asked for. Elsewhere you may:
  see [who may approve a run](#who-may-approve-a-run).
- An approval is used once, and it binds what the approver saw. See
  [what an approval binds](#what-an-approval-binds).
- The approval of a run with no binding binds that plan to the environment
  and the target, [for that run only](#what-an-approval-binds).
- Break-glass lets an admin start a run without an approval, their own
  request too. It needs a reason, still starts only the plan and the tools
  of the request, and opens a manual evidence record to fill in afterwards.
  The audit trail and the evidence name the admin.
- A run with an approval that still counts takes no break-glass when that
  approval can start it: approve it again. When a rule holds the run,
  break-glass is open.
- A run that a version before 3.1.2 asked two approvers for is released by
  one. Its page keeps the approvals it got.

![A run waiting for approval](../images/3.0/screenshots/run-pending-approval.png)

![A run in production that admin asked for, on the page of second-admin, who can approve it](../images/3.1.2/screenshots/run-pending-approval-prod.png)

![The approver reviews the request](../images/3.0/screenshots/approvals.png)

### Who may approve a run

One person with the role of the tier. The question is only whether that may be
the person who asked.

| Where the run goes | May the one who asked approve it? | Examples |
|---|---|---|
| Production | No, another person does | `prod`, `eu-prod`, `live`, and also `devprod`, `prodeu` |
| A place the operator says is not production | Yes, with the role of the tier | `demo`, `lab`, `dev`, `test`, `staging`, `nonprod`, `preprod` |
| The operator says nothing | No, another person does | A daemon with no `TUMULT_ENVIRONMENT`, and a plan with no binding |

```mermaid
flowchart TD
  accTitle: May the person who asked approve the run?
  accDescr: The daemon looks at five things. When the environment of the request, the environment in the plan, a binding of the plan or the environment of the daemon says production, or the operator lists the name as production, another person approves. Else, when a binding or the environment of the daemon says where the run goes, the person who asked may approve. When neither says it, another person approves. A binding that an admin made in Krönika does not say it.
  ask["You asked for the run"] --> prod{"Does anything<br/>say production?"}
  prod -->|yes| other["Another person approves"]
  prod -->|no| word{"Does the bindings file or<br/>TUMULT_ENVIRONMENT<br/>say where it runs?"}
  word -->|no| other
  word -->|yes| own["You may approve it"]
```

**What says production.** One of these is enough:

- the environment of the request
- `environment` under `target` of the plan, for a GameDay of each experiment
- the environment of a [binding](../guides/execution-bindings.md) of the plan
- `TUMULT_ENVIRONMENT` of the daemon

What you type proves nothing, so a request for `dev` is not enough. The
operator has to say that the place is no production: with
`TUMULT_ENVIRONMENT`, or with a line for the plan in the
[bindings file](../guides/execution-bindings.md#for-operators-keep-the-list-in-a-file).
A binding that an admin made in Krönika does not say it: that admin may be the
one who asks. Until the operator says it, a run of such a plan stays tier T3.
A request that names no
environment goes to `dev`, and its page says `not stated`.

This rule is stricter than the one for the tiers. A part that holds `prod`,
`production`, `prd` or `live` counts as production, as in `devprod` and also in
`delivery`. After `non` or `pre` it does not: `nonprod`, `pre-prod`.

**Tumult can not know every name.** A name such as `customer-a` counts as not
production. When it is production, the operator lists it:

```bash
TUMULT_PRODUCTION_ENVIRONMENTS=customer-a,customer-b
```

The daemon warns at its start of each name, its own or one in a binding, that
has no production word and no test word such as `dev`, `test`, `demo`, `lab`,
`staging` or `qa`. An admin reads the same on the page **Approvals**. List the
name when it is production, or give the place a name that says what it is.

| You want to | Set on `tumultd`, then start it again |
|---|---|
| Approve your own runs on a test server | `TUMULT_ENVIRONMENT=dev` |
| Need another person for each run | `TUMULT_ENVIRONMENT=production` |
| Name your own production | `TUMULT_PRODUCTION_ENVIRONMENTS=customer-a` |

The demo sets `TUMULT_ENVIRONMENT=demo`: change it in `.env`.

Approving is always a second step. It shows the plan, and a person does it in
Krönika or with a token for the API. No token for MCP approves, also not for
its own user. A client that says it is an agent decides on no run either,
whatever token it holds: the answer is a 403, and the trail gets
`agent_refused`.

| The records say of the approver | When |
|---|---|
| Nothing more than the names | Another person approved it, or it needed no approval |
| `approved by the person who asked for it` | Nobody else approved it. While sign-in is off there is one user, who counts as the one who asked |
| `an admin let it start without an approval (break-glass)` | An admin used break-glass, so nobody approved it |
| `started without an approval: root allowed this test in dev, on 2026-12-25` | It needed no approval: the test is [allowed](../guides/execution-bindings.md) there. For a line in the bindings file it names `the operator of the server` |
| `not known whether another person approved it` | A name is missing, or the run was asked for while sign-in was off and approved later by a user |

The page of the run, its audit trail, the evidence pack, the DORA view and the
OSCAL results use the same words.

**A run that waits while you turn sign-in on.** Nobody knows who asked for it.
For production it can not be approved any more: ask for it again, signed in.

The sign-off of a [manual record](../reference/kronika-manual.md) and the
activation of an SLO still need another person everywhere: they review
evidence and start no run.

### What an approval binds

| Part | What counts as a change |
|---|---|
| The plan | The definition, a parameter, or a configuration or secret value |
| The environment and the target | Another name in the request |
| A script plugin | Its manifest or any of its scripts: the digest of its files |
| A native plugin | Another build of the daemon: the digest of its binary |
| A k6 script of an admin folder | Any file of that folder: k6 starts from a [private copy](../security/tool-policy-file.md#load_scripts) of the files that were read |
| A `process` step | Its program file, and each file its arguments name |
| The packages the run installs | One more, or another one. A package that is there by now is no change. See [Install the programs of a tool](../security/install-programs.md#in-a-run) |
| The tool policy | The lists `step_path`, `step_env` and `images`. They choose what starts. Another list changes no approval, and each step is still judged by it |

The daemon reads them three times: when the run is asked for, when a person
approves it or uses break-glass, and when the run starts. The request of the
run lists each tool with its digest, in `approval.request.tools` of
`GET /api/runs/{id}`.

| When it changed | What happens |
|---|---|
| Before the approval | The approval answers 409 with the `reason` `changed` and the list `changed`. Nothing is approved. The audit trail gets `request_changed`. |
| Between the approval and the start | No step starts. The approval is void, its row reads `voided`, and the audit trail gets `approval_voided`. |

In both cases the run waits for a new approval of the plan and the tools as
they are now. The time of the request does not start again.

A release says which state of the request the approver read. Its body holds
`pin`, which is the `pin_hash` of `approval.request`, and the number `binding`
of `approval.request`. The number goes up each time a
change binds the request again, also when the pin stays, as after a changed
secret. Without them, or with those of an old page, the release answers 409
with the `reason` `read_again` and the values of now. Krönika sends what its
page showed, and says when the request changed and what changed.

```json
{
  "error": "this request changed after you read it, ...",
  "reason": "read_again",
  "pin": "5b1c...",
  "binding": 2,
  "tools": {"acme-queue": "9c1f..."}
}
```

**Example.** An admin changes the plugin `acme-queue` while a run waits:

```json
{
  "error": "the tool acme-queue changed since this run was asked for, so nothing was approved and no step ran. The run waits for a new approval: read it as it is now, then approve it",
  "reason": "changed",
  "changed": ["the tool acme-queue"],
  "state": "pending_approval"
}
```

#### A file that keeps changing

An approval holds what runs to what was approved, so a `process` step that
names a growing log or a state file can not be approved: the 409 names the
step and the argument each time. Do one of these:

- let the program open the file itself, and leave it out of the arguments
- name a file that stands still

Break-glass does start such a run. It binds each such file as it is at that
moment, and once more when the run starts. The 200 lists the files that
changed since the request in `changed`, and the audit trail gets
`files_bound_again` with the argument. Any other change still stops it.

**The file can be the script itself.** For `sh fault.sh`, the script is an
argument like any other. Break-glass runs the text that `fault.sh` has when
the run starts, also when no one read it. Read the file before you break the
glass, and let only an admin write to it.

#### What an approval does not see

| Not seen | More |
|---|---|
| A change of a file between the start of the run and the step that names it | |
| A file that a program or a script of a `process` step opens itself | |
| The bytes of a file over 256 MiB that a `process` step names | Its size and the time it changed are bound |
| A module that a k6 script loads from an `https` address | |
| A file of the host that a k6 script opens through another name for `open` | The check finds mistakes and is no wall. Only an admin of the host can write such a script, so list a folder only when you trust its scripts |
| A program that a plugin starts, such as `psql` | A new version of it starts under the old approval |

A rollback after a restart, or a retry of one, does not wait for an
approval: a fault may be active. It uses the tools of that moment. When one
is not as approved, the audit trail gets `rollback_tools_changed` with its
name.

- A request that an older version stored binds its plan. Its approval adds
  the tools as they are then.

### Who asked and who approved

`GET /api/runs/{id}` names them in `run`, and the lake keeps them with the
evidence, in [`experiments`](../reference/lake/runs.md#experiments):

| Field | Who |
|---|---|
| `requested_by` | The user who asked for the run. An agent asks as its user. |
| `approved_by` | The user who approved it. Empty for a T0 run, a rejected run and after break-glass. |
| `approved_by_requester` | `true` when both are the same person, so no other person looked at the run. `approval.note` says it in words. Only in the answer of the API; in the lake, compare the two names. |
| `break_glass_by` | The admin who started it without an approval. |
| `allowed` | Who allowed the test, where and when, for a run that needed no approval. Only in the answer of the API; the audit trail keeps it as `allowed_test`. |

An imported journal keeps none of these names: a name in a file proves
nothing. The daemon refuses the import of a journal with the id of one of
its own runs with a 409, also while the run is going.

### What a dry run tells you

`POST /api/runs/dry-run` with `registry_id` and `env` starts nothing. It
writes one line to the log of the daemon, `api.run.dry_run`, with who asked
and the answer.

| Field | What it says |
|---|---|
| `allowed` | Whether the daemon would run the plan |
| `refusals` | Each rule that says no: its `rule`, the `reason`, and what it `stops`: `run`, or `approval` for a rule that holds the approval as things are now |
| `warnings` | What a fault of the plan lacks, for a person. For an agent the same are `refusals`. See [What an agent has to give a fault](#what-an-agent-has-to-give-a-fault) |
| `operator_steps` | A line for each step that runs under an entry of the operator, not as a tool Tumult provides |
| `tier`, `needs_approval`, `approver_role` | The risk tier, and who has to approve the run. For `dev` when the request has no `env` |
| `tools` | Each tool of the plan with its digest. Empty when a rule refuses or holds the plan |
| `plan` | The steps in order, with secret and configuration values masked. `plan.scope` is its [blast radius](#the-blast-radius-of-a-plan) |
| `execution_hash` | What `POST /api/runs` takes to ask for the plan you saw. It is good for the same `env` and `target` only |

**Example.** A plan with a step that the tool policy does not allow:

```json
{
  "valid": true,
  "allowed": false,
  "tier": "T3",
  "needs_approval": true,
  "approver_role": "admin",
  "refusals": [
    {
      "rule": "tool.process_not_listed",
      "reason": "step 'free-step': ...",
      "stops": "run"
    }
  ]
}
```

| `rule` | What refuses |
|---|---|
| `definition` | A check of `tumult validate` |
| `tool.not_ready` | A step or the load needs a program that is not on the machine of the daemon, or the tool policy could not be taken |
| `tool.docker_socket_needed` | A step gives the Docker socket to a container, as a Pumba fault does, and the steps of the daemon reach Docker another way |
| `tool.docker_context_unknown` | Such a step, and the Docker context of the steps can not be read |
| Any other `tool.<name>` | A rule of the [tool policy](../security/what-an-experiment-may-run.md) |
| `agent.guard`, `agent.rollback`, `agent.environment`, `agent.blast_radius` | An agent asks, and the fault [lacks it](#what-an-agent-has-to-give-a-fault) |
| `slo.not_in_use` | An objective names an SLO that is retired or not in the lake |
| `execution.not_bound` | You may use only some environments, and no admin [allowed the test](../guides/execution-bindings.md) there |
| `autopilot_policy` and the names of its rules | [What can still hold a T3 approval](#what-can-still-hold-a-t3-approval) |

No answer holds a secret value or a folder of the host.

#### What an agent has to give a fault

An agent may not ask for a fault without what keeps it in bounds. The daemon
refuses the run and names each part that is missing, before a person is
asked.

| Rule | The plan has |
|---|---|
| `agent.guard` | A guard whose probe looks at the target and that stops the run after 1 to 10 failed looks in a row (`min_breaches`), and that waits at most 30 seconds for a planned outage to end (`back_within_s`). A step of `tumult-hold` looks at nothing |
| `agent.rollback` | An action that undoes the fault under `rollbacks`, when the fault does not end by itself. A probe, a step of `tumult-hold` and another fault undo nothing |
| `agent.environment` | `target.environment`, and it is the environment the run is asked for |
| `agent.blast_radius` | A `blast_radius` note |

- A fault that ends by itself, such as `cpu-stress` with its duration, needs
  no rollback.
- A plan that only measures, waits or undoes something has no fault and
  needs none of the four.
- A fault counts wherever it stands: in the method, the background, the
  steady state, a guard, a control or the rollbacks.
- The manifest of a tool says whether a function acts, not the type of the
  step. A request with `send` and a command over SSH always act. Only for a
  program, which has no manifest, the type of the step counts.
- In the rollbacks a request, a command over SSH and a program count as the
  undo. A `load:` block is no fault.
- A guard looks each second. The most patient guard that ships with Tumult
  waits for 10 failed looks, so a guard that waits longer does not count.

**Tumult can not judge a tolerance.** A guard whose tolerance takes every
answer passes these rules and stops nothing. Nor can it know that a rollback
undoes this fault. The person who approves reads both.

A person is warned of the same and may ask for the run: **New run** and
`tumult validate` show it. A draft of the generator has all four.

#### Steps the operator allowed

A step under an entry of the [tool policy](../security/what-an-experiment-may-run.md)
is no tool that Tumult provides. Krönika says which steps are:

| When | Where | From |
|---|---|---|
| Before the run | **New run**, the page of the run, and an open row of **Approvals** | The dry run |
| Once it started | The page of the run | The audit trail: the event `under_operator_entries`, written before the first step. Its detail is `none` for a run with no such step |

The page says so when it does not know: when the plan can not be read, and
for a run of an earlier version, which keeps no such record.

#### The blast radius of a plan

The page of a run and **New run** show the same blast radius, so the person
who asks and the person who approves see the same.

| Part | Where it comes from |
|---|---|
| The target of each step | `plan.scope.actions`: the arguments that name a target, such as `container_id` |
| The declared target | `plan.scope.target`: the `target` of the definition |
| How many targets | `plan.scope.affects.targets`: different targets, not steps. A pause and an unpause of one container affect one target |
| Steps that name no target | `plan.scope.affects.steps_without_target`. The page then says that there may be more, or that the target is not known |
| Whether it can act at all | `plan.scope.only_measures` |
| What may feel it | The [Star Map](../guides/star-map.md#what-depends-on-a-target): the systems that depend on the target, nearest first, with a link to the map |

It is a plan, not a measure of what the run did. The Star Map part loads on
its own: when the map is slow or fails, the rest of the page still works.

![The planned blast radius of a run that pauses demo-postgres: the target, what depends on it and the link to the Star Map](../images/3.1.2/screenshots/run-blast-radius.png)

The same refusals, with the same rules, end a validate, a request, an
approval and a break-glass with the list `refusals`. The approval looks
again because the policy or a program may have changed while the run
waited. The run then keeps waiting.

### What can still hold a T3 approval

The approval of a tier T3 run is checked against the rules below. When one
of them holds the run, **Approve** answers 422 with the `rule` and a
`reason`, and the run keeps waiting.

| Rule | When it holds the run |
|---|---|
| An SLO in freeze | An active SLO that the run names is in freeze, and its policy sets `freeze_holds: true`. It holds with and without an autopilot policy. |
| The [autopilot policy](../guides/autopilot.md), where `KRONIKA_AUTOPILOT_POLICY` names one | The policy is off. The target is not enrolled. The runs of the day or the runs at one time are used up. It is outside business hours, and the policy asks for them. |

A daemon with no autopilot policy has no rules of that kind, so the approval
of the admin starts the run. A policy file that is set but does not load
holds every T3 approval until it is mended.

The other rules of the policy limit what the autopilot may start on its own:
its tier, its confidence, its telemetry and its playbook. They do not hold a
run that a person asked for and an admin approved.

### When no approval can release a run

The queue releases a run when one person approves it before the request
expires. That person has the approver role, or the admin role for tier T3,
may act in the environment of the run, and in production did not ask for it.
So no approval
can release a run when:

- its request expired;
- no such person exists, for example a T3 run in production that the only
  admin asked for;
- it is tier T3, and the autopilot policy that the daemon is told to use does
  not load.

The API says so in `cannot_approve`: in each row of `GET /api/approvals`, in
`approval` of `GET /api/runs/{id}`, and in `execution_context` of the dry
run. It holds a `reason` and a `hint` that says what to do. The pages show
the hint and no **Approve** button. **Reject** and break-glass still work.
The hint names no person.

| `reason` | What to do |
|---|---|
| `expired` | Start the run again. |
| `autopilot_policy` | An admin mends the file that `KRONIKA_AUTOPILOT_POLICY` names and restarts the daemon. |
| `approvers` | An admin gives one more user the role the hint names, with access to that environment. For a run with no binding, the approver is an admin with access to every environment. |

An admin can also use break-glass for each of them.

Each change of a run goes into `run_audit` with the user who made it, in a
hash chain. `GET /api/runs/{id}/audit/verify` checks the chain.

![The stop asks you to confirm](../images/3.0/screenshots/run-stop-confirm.png)

![Run detail after a stop: the rollback status and the span timeline](../images/3.0/screenshots/run-stopped.png)

## Roles and sign-in

The API asks for a login once the first user exists.

| Role | May |
|---|---|
| `viewer` | Read the evidence, the runs and the reports. |
| `operator` | Also register, start, stop and schedule runs, and enter manual records. |
| `approver` | Also approve runs of tier T1 and T2, reject runs, and verify manual records. |
| `admin` | Also approve runs of tier T3, manage users, tokens and webhooks, and use break-glass. |

- `tumultd create-admin` makes the first admin, with a one-time password
  that must be changed at the first login.
- A browser session lasts 12 hours. Scripts use API tokens that start with
  `kro_`. Passwords are hashed with argon2id; sessions and tokens are stored
  only as hashes.
- An admin can limit a user to some environments. See
  [environment scopes](#environment-scopes).
- A route that is missing from the route table needs `admin`.
- On an address other than localhost, the daemon does not start without
  sign-in, and it needs `KRONIKA_INGEST_TOKEN` for telemetry.

### Environment scopes

A user with environment scopes sees only the data of those environments.
A user with no scopes sees the data of every environment.

| Data | Its environment |
|---|---|
| A span | Its `resilience.target.environment`, else the one of its resource, else the `deployment.environment.name` of its resource, else the older `deployment.environment` |
| A metric point | Its own `resilience.target.environment`, else the one of its resource, else the `deployment.environment.name` of its resource, else the older `deployment.environment` |
| A log record | The same keys as a metric point |

- Data that names no environment is hidden from a user with scopes.
- A user also sees the logs of a trace or a run that has a span in one
  of their environments.
- The run counters of Tumult (`tumult.experiments.total`,
  `tumult.hypothesis.deviations.total` and `tumult.experiment.duration`)
  carry the `resilience.target.environment` of the run on each point.
  So a run from a CI host in `dev` against a target in `prod` is in
  `prod`. A run of the daemon whose definition names no environment is in
  the one it was asked for in, also when only its journal was stored. A run
  of the CLI is then in the environment of its process.
- Set `deployment.environment.name` or `resilience.target.environment`
  on the resource of each service, so a user with scopes sees its
  metrics and logs. The CLI takes its own from `TUMULT_ENVIRONMENT`. The
  daemon runs in many environments, so its metrics and logs in the lake name
  none and only a user with no scopes sees them (see
  [logging](../guides/logging.md)).

More for a real install: [production deployment](../guides/production-deployment.md).
