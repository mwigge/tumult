---
title: Execution bindings
parent: Operate
nav_order: 3
summary: "Allow a test in an environment with one click, and what that changes"
---

# Execution bindings

An admin allows one test in one environment with one click. Krönika calls
these **allowed tests**. The API and the files call the same thing an
execution binding.

You need none to ask for a run. Without one, an admin approves each run of the
test, and a user who may use only some environments can not start it. Outside
production, a run of an allowed test starts at once.

## Allow a test

1. Open **Runs**, **New run**. Pick the test, type the environment and the
   target, and fill in the values.
2. Select **Dry run**. It shows each step, and says what a run waits for now
   and once the test is allowed.
3. Read the plan. Then select **Allow this test in dev**. The button names
   your environment.
4. The dry run comes back and says that the test is allowed.

Only an admin who may use every environment has the button. Anyone else reads
whom to ask. An agent can not allow a test, also not for its user.

| You want to | Go to |
|---|---|
| Allow the steps of a GameDay | The page of the GameDay: type the environment, select **Look at the steps**, read each step, then allow the rest with one button |
| Allow a test for a schedule | **Schedules**: when the runs would wait, the page says so before it makes the schedule |
| See or remove what is allowed | **Approvals**, **Allowed tests**: the test, its environment and target, who allowed it and when |

## What it changes

It depends on the test and on the place. The dry run says it for your plan.

| The allowed test | On a test server | In production, or where the operator says nothing |
|---|---|---|
| It only measures | Each run starts at once | Another admin approves each run |
| One kind of fault, with a rollback | Each run starts at once | Another admin approves each run |
| No rollback, or more kinds of fault | An admin approves each run | Another admin approves each run |
| An agent asks for a fault | A person approves each run | Another admin approves each run |

- The runs of a schedule and the steps of a GameDay follow the same table.
- In each case an operator who may use only some environments can now start the
  test in theirs.
- A run that nobody approved says why, on its page, in its audit trail, in the
  DORA view and in the evidence pack, such as
  `started without an approval: root allowed this test in dev, on 2026-12-25`.

**Your click does not tell Tumult that a place is a test server.** Only the
operator of the server says that, with one setting of `tumultd`:

```bash
TUMULT_ENVIRONMENT=dev
```

Then start `tumultd` again. Without it each run waits for another admin, so
nobody gains anything by allowing a test alone. See
[who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run).

```mermaid
flowchart TD
  accTitle: What a run waits for
  accDescr: The daemon looks for the test, its values, the environment and the target in the list of allowed tests. When it is not there, an admin approves the run, and a user with environment scopes is refused. When it is there and the operator does not say that the server is a test server, another admin approves the run. On a test server a test that only measures, or whose one kind of fault has a rollback, starts at once. Any other fault waits for an admin.
  req["You ask for a run"] --> bound{"Is this test allowed in this<br/>environment, on this target?"}
  bound -->|no| t3["An admin approves it.<br/>A user with environment<br/>scopes is refused."]
  bound -->|yes| place{"Does the operator say that<br/>it is not production?"}
  place -->|no| other["Another admin approves it"]
  place -->|yes| undone{"Can the fault<br/>be undone?"}
  undone -->|"yes, or it has none"| alone["It starts at once"]
  undone -->|no| admin["An admin approves it"]
```

A test only measures when it has no action in the method, the rollbacks or the
controls, and no load. A control always counts as an action. See
[risk tiers](../architecture/runs-and-approvals.md#risk-tiers).

### It counts for one plan

| The request | Answer |
|---|---|
| The same test, values, environment and target | Allowed |
| Another environment or target | Nobody allowed it there, so an admin approves each run. An admin can allow it there too |
| Another value, or a changed test, configuration or secret | Another plan, so nobody allowed it yet. Make a dry run and allow it again |

When you remove a test, its next run waits for an admin again. A run that still
waits in the queue does not start.

When an admin approves a run, that approval counts for this run only. The next
run waits again. See
[what an approval binds](../architecture/runs-and-approvals.md#what-an-approval-binds).

Schedules and GameDays follow the same rules. A scheduled run keeps the
identity of its author. Each fire checks again that the author is enabled,
is still an operator and may use the environment.

## The same over the API

```bash
curl -X POST http://127.0.0.1:4318/api/bindings \
  -H "Authorization: Bearer $TUMULT_TOKEN" -H "Content-Type: application/json" \
  -d '{"registry_id": "<registry id>", "env": "dev", "vars": {"hold_s": "30"}}'
```

The daemon makes the plan itself, and binds that. A plan that could not start
is a 422 with its `refusals`. See the
[HTTP API](../reference/http-api.md#runs-and-approvals). The seed of the demo
does this for its GameDay: `demo/kronika/gamedays/seed-gameday.sh`.

## For operators: keep the list in a file

The daemon keeps the list in a file, and you can write it yourself.

| `TUMULTD_EXECUTION_BINDINGS` | The file | Who changes it | When it is missing |
|---|---|---|---|
| Not set | Next to the database: `/var/lib/tumult/lake.duckdb` uses `/var/lib/tumult/lake.execution-bindings.json` | The daemon, by a click. It keeps the lines you wrote, and nobody can remove those in Krönika | No test is allowed |
| Set | The file it names | Only you. The daemon reads it and never writes it, and Krönika says so | The daemon refuses runs until you fix it |

A file that cannot be read or parsed also makes the daemon refuse runs.

A line needs three fields:

```json
[
  {
    "sha256": "<the fingerprint of the plan>",
    "env": "staging",
    "target": "database-a"
  }
]
```

1. Make a dry run as an admin with no environment scopes. Open **For an
   operator who keeps the bindings file: the fingerprint**, and copy it. It is
   the `binding_hash` field of the answer.
2. Add the line. `target` is `null` when no target is picked.
3. Replace the file in one step: write a new file, then rename it. Only the
   admin may write it; the daemon must read it.

**A line that you write is your word on the place.** With it, the environment
counts as no production, unless its name says so: the runs of the plan start at
once when the fault can be undone, and people may approve the others they asked
for. A line of a click has
`bound_by` and says nothing of the place. Do not copy one without it.

## Keep it safe

| Risk | What to know |
|---|---|
| A changed plan | The fingerprint covers the resolved experiment and every injected configuration and secret value. A change needs a new review |
| A leaked fingerprint | Treat it as a secret: with the rest of the run known, it can help guess a weak secret value. Do not publish binding files. The list in Krönika and the log hold none |
| Who changed the list | The log of the daemon has `binding.changed` with who, the test and the environment, and `binding.refused` |
| Other clients | They get only an `execution_hash` preview token. Send it back unchanged with the run request. It stops working when the daemon restarts; run the dry run again |
| What it is not | It does not sandbox a script, freeze a remote service or prove who a target is. Control the scripts, credentials and network yourself, and run with as few privileges as you can |
