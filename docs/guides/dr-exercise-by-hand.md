---
title: Record a DR exercise by hand
parent: Run experiments
grand_parent: Guides
nav_order: 7.2
summary: "Plan a restore, failover or drill that people run, record it, attach its files and have it signed off"
---

# Record a DR exercise by hand

A restore test, a failover drill or a tabletop that people run is a
manual record. You plan it, record what happened, attach files, and one
other user signs it off. Once it is submitted, a record of a DR type is a
DR test like a run: see [Disaster recovery](disaster-recovery.md).

## How a plan and a record move

```mermaid
stateDiagram-v2
  accTitle: The life of a plan and of a record
  accDescr: A plan is planned until a verified record fulfils it or someone cancels it. A record starts as a draft, is submitted, and is then verified or rejected by another user. When a verified record fulfils a plan that has an interval, a new plan comes back, due one interval after the exercise ran.
  state "Plan" as plan {
    planned --> fulfilled: a verified record names it
    planned --> cancelled: someone cancels it
  }
  state "Record" as record {
    draft --> submitted: the author submits it
    submitted --> verified: another user approves
    submitted --> rejected: another user rejects, with a note
  }
```

| Thing | Table | Its states |
|---|---|---|
| Plan | `manual_exercise_plans` | `planned`, `fulfilled`, `cancelled` |
| Record | `manual_experiments` | `draft`, `submitted`, `verified`, `rejected` |
| Step of the timeline | `manual_exercise_steps` | `done`, `failed`, `skipped` |
| File or link | `evidence_attachments` | kind `file`, `url` or `ticket` |
| Sign-off | `manual_signoffs` | `approved`, `rejected` |
| Audit trail | `manual_experiment_audit`, `manual_plan_audit` | one row a change, each linked by hash to the one before |

How these tables link is drawn on [Disaster recovery](disaster-recovery.md#the-data-model).

## The steps

1. **Plan** the exercise with an owner and a due date:
   `tumult manual plans create --file plan.json`, or **Manual > Plans** in
   Krönika.
2. **Record** it once it ran: `tumult manual create --file drill.json`. It
   is a draft, and you can change it.
3. **Attach** files as evidence, such as a runbook log:
   `tumult manual attach <id> failover-log.txt`. Tumult keeps each file by
   its SHA-256. A file is a PDF, PNG, JPEG, text, CSV or JSON file of at
   most 25 MB. `--link <url>` attaches a link instead.
4. **Submit** it: `tumult manual submit <id>`. Now nobody can change it.
5. **Sign off**: one user who did not enter, edit, submit or attach to the
   record runs `tumult manual sign-off <id> --approve`, or
   `--reject --note "<why>"`. One approval verifies the record.
6. **Verify** it at any time: `tumult manual verify <id>` checks the seal,
   the audit trail, the sign-offs and the files. It exits `1` when one of
   them is changed, moved or deleted.

An agent over MCP may draft a record. Only a person submits and signs it.
The pages of Krönika are in [Manual](../reference/kronika-pages.md#manual).

<!-- Screenshot to come: docs/images/3.1.2/screenshots/manual-plans.png, the plans of the Manual page, with config-db yearly failover fulfilled and checkout database backup planned, with its due date. -->

## The plan

| Field | Type | What it means | Example |
|---|---|---|---|
| `name` | text | Required | `config-db yearly failover` |
| `exercise_type` | text | `backup`, `drill`, `failover` and `restore` count as DR. Also `gameday`, `tabletop`, `pentest`, `tlpt`, `other` | `failover` |
| `target_system`, `target_environment` | text | The target it covers | `config-db`, `demo` |
| `function_id` | text | The function of the register it tests | |
| `scope` | text | What it will test | `Promote the standby config database by the runbook` |
| `owner` | text | Required: who makes sure it runs | `admin` |
| `planned_at_ns` | time | When it is set to run. Not after `due_at_ns` | |
| `due_at_ns` | time | Required: when it must have run | |
| `interval_days` | days | 1 to 3650. When a record fulfils the plan, a new plan comes back, due this many days after the exercise ran. Without it, no plan comes back | `365` |
| `rto_target_s`, `rpo_target_s` | seconds | The targets of the exercise | `900`, `60` |

A plan of a DR type also sets the interval of the due register of its
target: see [The DR page](disaster-recovery.md#the-dr-page).

## The record

| Field | Type | What it means | Example |
|---|---|---|---|
| `experiment_name` | text | Required | `config-db failover drill` |
| `exercise_type` | text | As for a plan. A record that fulfils a plan has its type | `failover` |
| `executed_at_ns` | time | Required: when it ran | |
| `hypothesis`, `method` | text | Required: what you expected, and what you did | |
| `outcome_status` | text | `passed`, `failed`, `partial` or `inconclusive` | `passed` |
| `hypothesis_met` | boolean | | `true` |
| `findings`, `findings_severity` | text | What you found; `low`, `medium`, `high` or `critical` | `medium` |
| `target_system`, `target_environment` | text | | `config-db`, `demo` |
| `recovery_time_s` | seconds | The RTO it measured | `420` |
| `duration_s` | seconds | How long the exercise took | `1800` |
| `rto_target_s`, `rpo_target_s` | seconds | The targets | `900`, `60` |
| `rpo_measured_s` | seconds | The writes lost from before the outage | `10` |
| `data_verified` | boolean | `true` the data was checked and complete, `false` a loss was found, empty not checked | `true` |
| `plan_id` | text | The plan it fulfils once it is verified | |
| `participants` | list | `name` and `role` of each person | |
| `steps` | list | The timeline: `title`, `actor`, `started_at_ns`, `ended_at_ns`, `result`, `note` | |
| `actions` | list | `title`, `owner`, `due_at_ns`, `ticket`, `severity` | |
| `tester` | object | `name`, and `kind` `internal` or `external` | `external` |
| `framework_refs` | list | Requirements it gives evidence for. A DORA one must be known to the registry | `dora.art11.6.switchover` |
| `scenarios` | list | Plan scenarios of RTS 2024/1774 | `backup_restore` |
| `attestation` | text | Required: the statement the author stands by | |

A field the API does not know is refused.

## Worked example: the failover drill of config-db

The docs demo plans a yearly failover of `config-db`, then records the
drill that fulfils it. The plan, `plan.json`:

```json
{
  "name": "config-db yearly failover",
  "exercise_type": "failover",
  "target_system": "config-db",
  "target_environment": "demo",
  "scope": "Promote the standby config database by the runbook",
  "owner": "admin",
  "due_at_ns": 1795000000000000000,
  "rto_target_s": 900,
  "rpo_target_s": 60
}
```

The record, `drill.json`, cut short to the DR facts and one step:

```json
{
  "experiment_name": "config-db failover drill",
  "exercise_type": "failover",
  "executed_at_ns": 1794900000000000000,
  "hypothesis": "The standby takes over within 15 minutes and loses at most a minute of changes",
  "method": "Stop the primary config database, promote the standby by the runbook and check the last changes",
  "outcome_status": "passed",
  "hypothesis_met": true,
  "findings": "The promote waited 4 minutes on a stale lock. No change was lost.",
  "findings_severity": "medium",
  "target_system": "config-db",
  "target_environment": "demo",
  "recovery_time_s": 420,
  "duration_s": 1800,
  "rto_target_s": 900,
  "rpo_target_s": 60,
  "rpo_measured_s": 10,
  "data_verified": true,
  "plan_id": "<the id of the plan>",
  "participants": [
    {"name": "admin", "role": "DR owner"},
    {"name": "erin", "role": "operator"}
  ],
  "steps": [
    {"title": "Promote the standby", "actor": "erin", "result": "done",
     "note": "waited 4 minutes on a stale lock"}
  ],
  "actions": [
    {"title": "Clear the stale lock before a promote", "owner": "erin",
     "ticket": "OPS-1042", "severity": "medium"}
  ],
  "tester": {"name": "Recovery Partners Ltd", "kind": "external"},
  "framework_refs": ["dora.art11.6.switchover"],
  "attestation": "I attest this record reflects the exercise as run."
}
```

What happens next:

| Step | Result |
|---|---|
| `tumult manual attach <id> failover-log.txt` | One row of `evidence_attachments`, kind `file`, with the SHA-256 of the log |
| `tumult manual submit <id>` | The record is `submitted`, and a row of `dr_tests` with origin `manual` |
| `bob` runs `tumult manual sign-off <id> --approve` | The record is `verified`. The plan is `fulfilled` |
| `dr_tests` | 420 s against 900 s, and 10 s against 60 s: the verdict is `met` |

![A manual failover drill: the plan it fulfils, its recovery against its targets, steps, actions, the file it holds and its sign-off](../images/3.0/screenshots/manual.png)

The plan has no `interval_days`, so no new plan comes back. The due
register then counts 365 days from the drill, unless the function of
`config-db` has a DR test plan with its own interval.

## Next

- [Disaster recovery](disaster-recovery.md): the verdict, the DR page and the reports.
- [Write a DR test](dr-write-a-test.md): a DR test that Tumult runs.
