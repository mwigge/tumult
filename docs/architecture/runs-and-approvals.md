---
title: Runs, approvals and roles
parent: Concepts
nav_order: 3
summary: "How the daemon runs experiments, who may approve them, and how sign-in works"
---

# Runs, approvals and roles

The daemon runs experiments itself. Each run gets a risk tier, may wait for
a second person, and leaves an audit trail that shows any change. This page
says how.

```mermaid
flowchart TD
    accTitle: The life of a daemon run
    accDescr: A definition is checked and registered. A run request gets a risk tier. A T0 run goes to the queue. A T1, T2 or T3 run waits for approval first. A worker checks the pin again and runs the experiment. Every step goes into the audit trail.
    reg[Check and register] --> ask[Ask for a run]
    ask --> tier{Risk tier}
    tier -->|T0| queue[Queue]
    tier -->|T1 to T3| wait[Wait for approval]
    wait -->|approved| queue
    queue --> pin[Check the pin again]
    pin --> run[Run, with rollbacks]
    run --> audit[(Audit trail)]
```

## A run, step by step

1. **Register.** `POST /api/runs/validate` checks a definition as the CLI
   does, and stores it once in the registry.
2. **Dry run.** `POST /api/runs/dry-run` shows the steps with every value
   filled in.
3. **Ask.** `POST /api/runs` gives the run a risk tier. A T0 run goes to the
   queue; any other run waits for approval. A GameDay is not one run: a run,
   a dry run or a schedule of it gets HTTP 422, and it starts on its own
   page (`POST /api/gamedays/{id}/runs`).
4. **Run.** A worker runs the experiment with the same code as the CLI. The
   telemetry of the run goes to the daemon's own ingest, so it shows like a
   run from the CLI.
5. **Stop.** `POST /api/runs/{id}/stop` stops the run, and its rollbacks run.

![The Run page: pick a registered definition, dry-run it, start it](../images/3.0/screenshots/runs-new.png)

The queue runs 2 runs at a time and holds 32 more (`TUMULTD_RUN_CONCURRENCY`,
`TUMULTD_RUN_QUEUE_DEPTH`). When it is full, a new run gets HTTP 429.

When the daemon starts, a run that was still active is marked `orphaned`,
and its rollbacks run again. If one fails, the run shows `rollback_pending`
for an operator to check.

## Risk tiers

The highest rule that matches sets the tier.

| Tier | When | Approvers | Approval ends after |
|---|---|---|---|
| T0 | The run only reads: no action in it. | none | |
| T1 | Any other run. | 1 | 72 hours |
| T2 | A staging environment, or a fault with a destructive name. | 1 | 24 hours |
| T3 | A production environment, a fault without a rollback, more than one kind of fault, or no [execution binding](../guides/execution-bindings.md). | 2 | 4 hours |

- Nobody can approve their own run, and each approver decides once.
- An approval is used once. It pins a SHA-256 of the definition, its
  values, the environment and the target. Just before the run starts, the
  worker checks the pin again and refuses the run when anything changed.
- A T3 approval also asks the autopilot policy (`KRONIKA_AUTOPILOT_POLICY`).
  Without a policy, or when the policy says no, the approval is refused.
- Break-glass lets an admin start a run without the approvals. It needs a
  reason, still checks the pin, and opens a manual evidence record to fill
  in afterwards.

![A run waiting for approval](../images/3.0/screenshots/run-pending-approval.png)

![The approver reviews the request](../images/3.0/screenshots/approvals.png)

### When no approval can release a run

The queue releases a run when its approvals are in before the request
expires. An approval counts when it comes from an approver or an admin who
may act in the environment of the run and who did not ask for it. So no
approval can release a run when:

- its request expired;
- it is tier T3, and the daemon has no autopilot policy;
- fewer people may approve it than the approvals it still needs, for
  example a T3 run with no second approver.

The API says so in `cannot_approve`: in each row of `GET /api/approvals`, in
`approval` of `GET /api/runs/{id}`, and in `execution_context` of the dry
run. It holds a `reason` and a `hint` that says what to do. The pages show
the hint and no **Approve** button. **Reject** and break-glass still work.
The hint names no person.

| `reason` | What to do |
|---|---|
| `expired` | Start the run again. |
| `execution_binding` | An admin adds the [execution binding](../guides/execution-bindings.md). Reject the request and start the run again. |
| `autopilot_policy` | An admin sets `KRONIKA_AUTOPILOT_POLICY`. |
| `approvers` | An admin gives the approver role to more users who may act in that environment. |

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
| `approver` | Also approve or reject runs, and verify manual records. |
| `admin` | Also manage users, tokens and webhooks, and use break-glass. |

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
  `prod`. A run whose definition names no environment is in the
  environment of the process that ran it.
- Set `deployment.environment.name` or `resilience.target.environment`
  on the resource of each service, so a user with scopes sees its
  metrics and logs. Tumult reads its own from `TUMULT_ENVIRONMENT` (see
  [logging](../guides/logging.md)).

More for a real install: [production deployment](../guides/production-deployment.md).
