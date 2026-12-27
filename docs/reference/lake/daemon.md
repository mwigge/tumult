---
title: Runs the daemon starts
parent: Lake column reference
grand_parent: Reference
nav_order: 2
summary: "The columns of the run registry, queued runs, their audit trail, approvals, schedules and webhooks"
---

# Runs the daemon starts

The daemon keeps the experiments it may run, each run it queues and every event of it. They link by `runs.id`.

![run_registry, runs and run_audit of the daemon, and the experiments row a run writes when it ends](../../images/3.0/diagrams/erd-lake-runs.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

## From a draft to a run

How a draft, an approval and a token hang together with a run in 3.1.2.
The links are columns with the same value, not keys of the database.

```mermaid
erDiagram
    accTitle: Drafts, approvals and tokens around a run
    accDescr: A user has tokens, each of the kind api or mcp. A draft version names the user it was drafted for and the entry of run_registry with its text. A run runs one entry of run_registry. A run that needs an approval has one row in approval_requests, with the hash of the plan, the tools of the plan and the number of the binding, and one row in approval_decisions for each decision. Once the run ran, runs.experiment_id names its row in experiments, which keeps who asked for it and who approved it.
    users ||--o{ tokens : "acts through"
    users ||--o{ experiment_drafts : "drafted for"
    run_registry ||--o{ experiment_drafts : "text of a version"
    run_registry ||--o{ runs : "is run by"
    runs ||--o| approval_requests : "waits for"
    approval_requests ||--o{ approval_decisions : "is decided by"
    runs ||--o| experiments : "becomes, once it ran"
    users {
        varchar id
        varchar username
        varchar role
    }
    tokens {
        varchar id
        varchar user_id
        varchar kind "api or mcp"
        boolean revoked
    }
    experiment_drafts {
        varchar id
        bigint version
        varchar registry_id
        varchar environment
        varchar drafted_by_id
        varchar client "the agent, as stated"
    }
    run_registry {
        varchar id
        varchar content_hash
        varchar kind "draft, gameday or NULL"
    }
    runs {
        varchar id
        varchar registry_id
        varchar state
        varchar experiment_id
    }
    approval_requests {
        varchar run_id
        varchar tier
        varchar pin_hash "hash of the plan"
        json tools "tool and digest"
        bigint binding
        varchar requested_by
    }
    approval_decisions {
        varchar run_id
        varchar approver
        varchar decision
    }
    experiments {
        varchar experiment_id
        varchar requested_by
        varchar approved_by
        varchar break_glass_by
    }
```

| Link | Columns |
|---|---|
| A token to its user | `tokens.user_id` = `users.id` |
| A draft to its user and its text | `experiment_drafts.drafted_by_id` = `users.id`, `experiment_drafts.registry_id` = `run_registry.id` |
| A run to what it runs | `runs.registry_id` = `run_registry.id` |
| An approval to its run | `approval_requests.run_id` = `approval_decisions.run_id` = `runs.id` |
| A run to its evidence | `runs.experiment_id` = `experiments.experiment_id` |

The plan an approval binds is `pin_hash` with `tools`. When the plan or a
tool changes after an approval, `binding` goes up by one, the old decision
becomes `voided`, and the run waits for a new one.

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `run_registry`

One row per experiment file the daemon may run, or per GameDay campaign. A file that is sent again with the same text keeps its row.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the entry: reg- and the first 12 characters of the content hash. A draft has an id of its own, made from that hash. | `reg-seed` |
| `name` | `VARCHAR` | no | The name the file was registered under. | `seed drill` |
| `definition_toon` | `VARCHAR` | no | The text of the experiment file. For a GameDay, a JSON envelope with the campaign and the ids of its experiments. | `title: seed drill` |
| `content_hash` | `VARCHAR` | no | The SHA-256 of the text, as hex. The daemon finds a file it already holds by this hash. | `hash-seed` |
| `registered_at_ns` | `BIGINT` | no | When the file was registered, in ns since 1970 UTC. | `1767225600000000000` |
| `registered_by` | `VARCHAR` | yes | The user who registered it. NULL when no user was signed in. | `alice` |
| `kind` | `VARCHAR` | yes | gameday for a GameDay campaign, draft for the text of a draft. NULL for an experiment. | `NULL` |

## `experiment_drafts`

One row per time a version of a draft was asked for. Rows are only added: another text is another version, and an older text that is asked for again adds a row of its version. The newest row of a draft names the version it is now.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the draft: the same for the same user and candidate. | `draft-4f0c1d2e3a4b5c6d` |
| `version` | `BIGINT` | no | The version, from 1. | `1` |
| `kind` | `VARCHAR` | no | What it is a draft of. | `experiment` |
| `registry_id` | `VARCHAR` | no | The entry of run_registry with its text and its hash. | `reg-2fb1f1b0a0c3` |
| `environment` | `VARCHAR` | no | The one environment it may run in. Only those who see it see the draft. | `staging` |
| `candidate` | `VARCHAR` | no | The suggestion of the generator it came from. | `cand-9a8b7c6d5e4f3a2b` |
| `drafted_by` | `VARCHAR` | no | The user it was drafted for. | `olga` |
| `drafted_by_id` | `VARCHAR` | no | The id of that user, users.id. | `u-olga` |
| `client` | `VARCHAR` | yes | The name the client of the agent gave itself; nothing checks it. NULL when no agent asked. | `claude-code` |
| `reasons_json` | `VARCHAR` | no | Why it was suggested, what it would prove and where each value came from, as JSON. | `{"why":[{"rule":"never-tested"}]}` |
| `drafted_at_ns` | `BIGINT` | no | When this version was asked for, in ns since 1970 UTC. | `1798034400000000000` |

## `runs`

One row per run the daemon queued, with the state it is in now.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the run. | `run-seed-1` |
| `registry_id` | `VARCHAR` | no | The entry of run_registry that the run runs. | `reg-seed` |
| `state` | `VARCHAR` | no | Where the run is: queued, validating, running, stopping, pending_approval, passed, deviated, failed, aborted, rejected, expired, orphaned or rollback_pending. | `passed` |
| `params_json` | `JSON` | yes | The template variables the run was started with, as a JSON object. | `{"rate": 2}` |
| `experiment_id` | `VARCHAR` | yes | The id of the journal of the run, set once it runs. It links the run to experiments and to its telemetry. | `exp-seed` |
| `rollback_status` | `VARCHAR` | yes | What became of the rollbacks: not_needed, completed or failed. | `not_needed` |
| `error` | `VARCHAR` | yes | Why the run failed, when it failed. | `NULL` |
| `queued_at_ns` | `BIGINT` | no | When the run was queued, in ns since 1970 UTC. | `1767225601000000000` |
| `started_at_ns` | `BIGINT` | yes | When the run started its first step, in ns since 1970 UTC. | `1767225602000000000` |
| `ended_at_ns` | `BIGINT` | yes | When the run ended, in ns since 1970 UTC. NULL while it runs. | `1767225662000000000` |
| `gameday_id` | `VARCHAR` | yes | The run of the GameDay campaign this run is a step of. NULL for a run on its own. | `NULL` |

## `run_audit`

One row per event of a run. Rows are only added. Each row holds the hash of the row before it, so a change shows.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The run, runs.id. | `run-seed-1` |
| `at_ns` | `BIGINT` | no | When the event happened, in ns since 1970 UTC. | `1767225601000000000` |
| `event` | `VARCHAR` | no | What happened, such as enqueued, validating, started, stop_requested, requested, approved, consumed, orphan_detected or the state the run ended in. | `enqueued` |
| `detail` | `VARCHAR` | yes | More about the event, as text or JSON. | `NULL` |
| `actor` | `VARCHAR` | yes | The user behind the event. NULL for an event of the system. | `alice` |
| `prev_hash` | `VARCHAR` | yes | The new_hash of the event before it in the same run. NULL on the first event. | `audit-hash-1` |
| `new_hash` | `VARCHAR` | yes | The SHA-256 of this event and prev_hash, as hex. NULL on rows stored before schema v7. | `audit-hash-2` |

## `approval_requests`

One row per run that waits for, or got, an approval. A run of tier T0 never asks for one.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The run that needs the approval, runs.id. | `run-seed-1` |
| `tier` | `VARCHAR` | no | The risk tier of the run: T1, T2 or T3. | `T2` |
| `pin_hash` | `VARCHAR` | no | The SHA-256 of what is approved: the experiment text, its variables, the environment, the target and the tools. A change after the approval voids it, and the run waits for a new one. | `abc123` |
| `env` | `VARCHAR` | no | The environment the run is for. | `staging` |
| `target` | `VARCHAR` | yes | The target the run is for, when it names one. | `NULL` |
| `quorum_required` | `INTEGER` | no | How many approvals release the run. New requests store 1. Requests of T3 from before 3.1.2 may store 2. | `1` |
| `requested_by` | `VARCHAR` | no | The user who asked for the run. | `alice` |
| `requested_at_ns` | `BIGINT` | no | When the run was asked for, in ns since 1970 UTC. | `1767225601000000000` |
| `expires_at_ns` | `BIGINT` | no | When the request runs out, in ns since 1970 UTC. After that the run is expired. | `1767229201000000000` |
| `consumed_at_ns` | `BIGINT` | yes | When the approval was used to start the run, in ns since 1970 UTC. An approval starts one run only. | `NULL` |
| `break_glass` | `BOOLEAN` | no | True when an admin started the run without the approval. Default `false`. | `false` |
| `break_glass_by` | `VARCHAR` | yes | The admin who did so. | `NULL` |
| `break_glass_justification` | `VARCHAR` | yes | The reason the admin gave. | `NULL` |
| `tools` | `JSON` | yes | The tools of the plan, as a JSON object: the digest of each script plugin, k6 folder, program and file, or of the daemon for a native plugin. NULL on requests stored before schema v36, until their approval. | `{"tumult-process":"9c1f..."}` |
| `binding` | `BIGINT` | yes | The number of what the request binds: 1 at first, one more each time a change bound it again. A release names the number its reader saw. Default `1`. | `1` |

## `approval_decisions`

One row per decision of an approver on a request.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The run the decision is on, runs.id. | `run-seed-1` |
| `approver` | `VARCHAR` | no | The user who decided. In production never the one who asked for the run. | `bob` |
| `decision` | `VARCHAR` | no | approved, rejected, or voided: an approval that no longer counts, since the plan or a tool changed after it. | `approved` |
| `note` | `VARCHAR` | yes | What the approver wrote with the decision. | `NULL` |
| `decided_at_ns` | `BIGINT` | no | When the decision was made, in ns since 1970 UTC. | `1767225650000000000` |

## `run_schedules`

One row per schedule that starts a run of an experiment again and again.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the schedule, a UUID. | `s-1` |
| `name` | `VARCHAR` | no | The name of the schedule. | `schedule s-1` |
| `registry_id` | `VARCHAR` | no | The experiment it starts, run_registry.id. | `reg-1` |
| `interval_s` | `BIGINT` | no | Seconds between two runs. Runs missed while the daemon was down start once, not once each. | `3600` |
| `vars_json` | `VARCHAR` | yes | The template variables of each run, as a JSON object. | `NULL` |
| `env` | `VARCHAR` | no | The environment each run is for. It sets the tier when the run starts. Empty when the one who made the schedule named none: its runs go to dev. | `dev` |
| `target` | `VARCHAR` | yes | The target each run is for, when it names one. | `NULL` |
| `enabled` | `BOOLEAN` | no | False when the schedule is paused. | `true` |
| `next_run_at_ns` | `BIGINT` | no | When it starts the next run, in ns since 1970 UTC. | `1767229200000000000` |
| `last_run_at_ns` | `BIGINT` | yes | When it last started a run, in ns since 1970 UTC. | `NULL` |
| `last_run_id` | `VARCHAR` | yes | The run it last started, runs.id. | `NULL` |
| `created_by` | `VARCHAR` | yes | The user who made the schedule. | `alice` |
| `created_at_ns` | `BIGINT` | no | When the schedule was made, in ns since 1970 UTC. | `1767225600000000000` |

## `run_recovery_plans`

One row per run: what a cleanup after a crash may run. It keeps references to secrets, never their values.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The run, runs.id. | `run-seed-1` |
| `plan_json` | `JSON` | no | The parsed experiment, its variables, a hash of its resolved configuration and, `traces`: the folders of its steps, the boot of the host and the space of its pids. A cleanup refuses when the configuration changed since. With `traces` it ends the processes the run left. | `{"definition": {...}, "vars": {}, "config_hash": "..."}` |

## `run_execution_pins`

One row per run: the fingerprint of what ran. It is kept apart from the audit, because it can verify a credential.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The run, runs.id. | `run-seed-1` |
| `execution_hash` | `VARCHAR` | no | The SHA-256 of the resolved experiment and the variables put into it, as hex. | `3b7d...9c02` |

## `webhooks`

One row per webhook an admin set up: a URL that gets the events of runs.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the webhook, a UUID. | `w-1` |
| `name` | `VARCHAR` | no | The name of the webhook. | `hook w-1` |
| `url` | `VARCHAR` | no | Where the events are sent. | `https://hooks.example.com/endpoint` |
| `secret` | `VARCHAR` | no | The key that signs each delivery with HMAC-SHA256, in the X-Tumult-Signature headers. The API never shows it after it is made. | `secret-w-1` |
| `events` | `VARCHAR` | no | The run events to send, as a JSON array of names. An empty array sends every event. | `["stop_requested", "aborted"]` |
| `enabled` | `BOOLEAN` | no | False when the webhook is paused. | `true` |
| `created_by` | `VARCHAR` | yes | The user who made it. | `alice` |
| `created_at_ns` | `BIGINT` | no | When it was made, in ns since 1970 UTC. | `1767225600000000000` |

## `webhook_cursors`

One row per webhook: how far it has sent the run events.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `webhook_id` | `VARCHAR` | no | The webhook, webhooks.id. | `w-1` |
| `last_at_ns` | `BIGINT` | no | The at_ns of the last event of run_audit it handled, in ns since 1970 UTC. | `1767225662000000000` |

## `webhook_dead_letters`

One row per event a webhook gave up on after its retries. The row is written before the webhook moves on, so no event is lost without a trace.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `webhook_id` | `VARCHAR` | no | The webhook, webhooks.id. | `w-1` |
| `run_id` | `VARCHAR` | no | The run of the event, runs.id. | `run-seed-1` |
| `at_ns` | `BIGINT` | no | When the event happened, as in run_audit, in ns since 1970 UTC. | `1767225662000000000` |
| `event` | `VARCHAR` | no | The event, as in run_audit. | `passed` |
| `detail` | `VARCHAR` | yes | The detail of the event, as in run_audit. | `ok` |
| `actor` | `VARCHAR` | yes | The user behind the event, as in run_audit. | `NULL` |
| `error` | `VARCHAR` | yes | The error of the last try. | `rejected: HTTP 503 Service Unavailable` |
| `attempts` | `INTEGER` | no | How many tries in a row failed. | `5` |
| `dead_at_ns` | `BIGINT` | no | When the webhook gave up, in ns since 1970 UTC. | `1767225700000000000` |

<!-- lake-columns: end -->
