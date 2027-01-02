---
title: HTTP API
parent: Reference
nav_order: 2.5
summary: "Every route of the tumultd API with its role, the bodies of the write routes, and what a webhook sends"
---

# HTTP API

`tumultd` serves a JSON API on `:4318` by default: every route, its role
and the body of each write.

## The objects and how they link

![The objects of the HTTP API: a token acts as a user; a run runs a definition, has an approval request, its decisions and an audit trail; a run stores an experiment; an SLO impact links an experiment to an SLO](../images/3.0/diagrams/erd-http-api-objects.svg)

| Object | Route | Key | What it is |
|---|---|---|---|
| user | `/api/users` | `id` | A person with one role and, maybe, environment scopes |
| token | `/api/tokens` | `id` | A `kro_` secret that acts as its user, for the API or for MCP, or that only sends alerts |
| definition | `/api/registry` | `id` | An experiment file, stored once by its `content_hash` |
| run | `/api/runs` | `id` | One request to run a definition, with its `state` |
| approval request | `/api/approvals` | `run_id` | Why a run waits, its `tier` and when the request expires |
| audit event | `/api/events` | `run_id`, `at_ns` | One step in the life of a run, chained by hash. Webhooks send these |
| schedule | `/api/schedules` | `id` | A definition that runs every `interval_s` seconds |
| experiment | `/api/experiments` | `experiment_id` | The evidence a run left: journal, spans, logs, verdicts |
| SLO | `/api/slos` | `slo_id`, `version` | A service level objective, kept in versions |
| SLO impact | `evidence.slos` of an experiment | `experiment_id`, `slo_id` | What one run cost one SLO |

Ids are UUIDs, with two exceptions. The `id` of a definition is `reg-` and
the first 12 characters of its `content_hash`. You choose the `slo_id`.
`experiment_id` is `null` until a run starts.

## Calling the API

| Topic | Rule |
|---|---|
| Auth | While the lake has no user, every route answers anyone. Once a user exists, send a session cookie from `POST /api/auth/login`, or a token as `Authorization: Bearer kro_...` |
| Roles | From low to high: `viewer`, `operator`, `approver`, `admin`. A higher role may do all a lower one may. See [Roles and sign-in](../architecture/runs-and-approvals.md#roles-and-sign-in) |
| Environment scopes | A user with scopes sees and starts only runs and telemetry of those environments. Routes for every environment at once, such as users, the org file and incidents, answer such a user `403` |
| Bodies | JSON, except where a route says other |
| Errors | One shape: `{"error": "<reason>"}`. The codes are in [Errors of the API](kronika-shared.md#errors-of-the-api) |
| Ranges | A `range` is `15m`, `1h`, `6h`, `24h`, `7d`, `14d` or `30d`. See [Time ranges](kronika-shared.md#time-ranges) |

## Worked calls

Values from the live tests of the web UI:

```bash
export TUMULT_DAEMON_URL=http://localhost:4318
export TUMULT_DAEMON_TOKEN=kro_...   # from the Users page or POST /api/tokens
```

### Sign in and make a token

```bash
curl -c jar -X POST "$TUMULT_DAEMON_URL/api/auth/login" \
  -H 'content-type: application/json' \
  -d '{"username": "admin", "password": "..."}'
```

```json
{"username": "admin", "role": "admin", "must_change": false}
```

A 12-hour session cookie. Then an admin makes a token:

```bash
curl -b jar -X POST "$TUMULT_DAEMON_URL/api/tokens" \
  -H 'content-type: application/json' -d '{"name": "deploy script"}'
```

```json
{"id": "5f0c...", "token": "kro_3a9e...", "expires_at_ns": null, "kind": "api"}
```

`201`. `token` (`kro_` and 64 hex) is shown once; the lake keeps its
SHA-256.

![The Users page right after a new token is made, with its secret shown once](../images/3.1.2/screenshots/users-token-created.png)

![The Users page with its users and their roles](../images/3.0/screenshots/users.png)

### Register a definition, start a run, approve it

```mermaid
stateDiagram-v2
  accTitle: The states of a run
  accDescr: A T0 run, and outside production a run of an allowed test, is queued at once. Any other run waits in pending_approval until one approval queues it, a rejection ends it rejected, the request expires, or a stop aborts it. A queued run is validated and runs. A run ends passed, deviated, failed or aborted, by the status of its journal. A stop aborts a run that has not started, and moves a running run to stopping.
  [*] --> queued: T0, or allowed outside production
  [*] --> pending_approval: any other run
  pending_approval --> queued: approved
  pending_approval --> rejected
  pending_approval --> expired
  pending_approval --> aborted: stop
  queued --> validating
  queued --> aborted: stop
  validating --> running
  running --> stopping: stop
  running --> passed: completed
  running --> deviated: deviated
  running --> failed: failed
  running --> aborted: aborted, halted
  stopping --> aborted: interrupted
```

| Journal status | Run `state` |
|---|---|
| `completed` | `passed` |
| `deviated` | `deviated` |
| `failed` | `failed` |
| `aborted`, `interrupted`, `halted` | `aborted` |

After a daemon restart a left-behind run is `orphaned`, then `aborted`
once rolled back, or `rollback_pending` when the rollback failed or a
process of the run may still run on the host of the daemon.

1. Register the definition (the TOON text):

   ```bash
   curl -X POST "$TUMULT_DAEMON_URL/api/runs/validate" \
     -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
     -H 'content-type: application/json' \
     -d "$(jq -n --rawfile toon state.toon '{toon: $toon}')"
   ```

   ```json
   {"valid": true, "registry_id": "reg-c1d2...", "name": "A step breaks the state file", "registered": true, "warnings": []}
   ```

   `registered` is `false` for text already held. A bad file answers
   `{"valid": false, "error": "<reason>"}`.

2. Start a run:

   ```bash
   curl -X POST "$TUMULT_DAEMON_URL/api/runs" \
     -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
     -H 'content-type: application/json' \
     -d '{"registry_id": "reg-c1d2...", "vars": {}, "env": "dev"}'
   ```

   ```json
   {"run_id": "8b7e...", "state": "pending_approval", "tier": "T3"}
   ```

   `202`. A command with no execution binding is tier T3: one admin
   approves. A T0 run answers `"state": "queued"`.

   ![A run page that waits for approval](../images/3.0/screenshots/run-pending-approval.png)

3. An admin reads `GET /api/runs/8b7e...`: `run`, `audit` and
   `approval`, whose `request` has a `pin_hash` and a `binding`. Then
   `POST /api/runs/8b7e.../approve` with
   `{"note": "ok", "pin": "5b1c...", "binding": 1}` gives `200`,
   `"state": "queued"`. Outside production the admin who asked may approve.
   In production it has to be another person.

### Save an SLO

```bash
curl -X POST "$TUMULT_DAEMON_URL/api/slos" \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  -H 'content-type: application/json' \
  -d '{"id": "live-state", "name": "The state file answers ok", "service": "live-state",
       "sli": {"kind": "availability", "source": "spans"},
       "objective": {"target": 0.99, "window_days": 28}}'
```

```json
{"id": "live-state", "version": 1, "status": "draft", "added": true}
```

`201`; the same body again gives `200`, `"added": false`. Another
approver activates it: `POST /api/slos/live-state/activate`.

### Ask the gate of a target

```bash
curl -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/gate/database"
```

Cut short, without the blocks `functions`, `dora` and `retest`:

```json
{
  "target": "database",
  "score": 87.5,
  "band": "good",
  "verdict": "warn",
  "reasons": ["1 experiment(s) failed on the latest run: cache-stampede"],
  "thresholds": {"min_score": 70.0, "max_age_days": 30},
  "evidence": {"runs": 2, "last_run_id": "exp-fail"}
}
```

`pg-failover` passed (100, critical, weight 3); `cache-stampede` failed
(50). (3 x 100 + 50) / 4 = 87.5: over the floor of 70, but a failure keeps
the verdict at `warn`.

| Answer | When |
|---|---|
| `pass` | The score is at `min_score` or above, the newest run is younger than `max_age_days`, no experiment failed on its latest run, and no re-test after a change is open |
| `warn` | The evidence is stale, or an experiment failed on its latest run, or a re-test is open and `retest` is `warn` |
| `fail` | The score is below `min_score`, or a re-test is open and `retest` is `fail` |
| `404` | Nothing names the target: no run that ended with a verdict and no verified manual record, in the environment of `env`, or in the ones you may see. The error is `no evidence for target <name>` |

A target with no run is a `404`, never a `fail`: the gate has no score to
judge. An aborted or interrupted run is no evidence. With `retest=off` an
open re-test changes nothing.

### Make a webhook

```bash
curl -X POST "$TUMULT_DAEMON_URL/api/webhooks" \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  -H 'content-type: application/json' \
  -d '{"name": "chat", "url": "https://hooks.example.com/tumult", "events": ["started", "rollback_failed"]}'
```

```json
{"id": "e41a...", "name": "chat", "url": "https://hooks.example.com/tumult",
 "events": ["started", "rollback_failed"], "enabled": true,
 "created_by": "admin", "created_at_ns": 1765000000000000000, "secret": "..."}
```

`201`; `secret` is shown once. An unknown event name is a `422`. Only
new events are sent.

![The Webhooks page](../images/3.0/screenshots/webhooks.png)

## Routes


### Sign-in, users and tokens

| Route | Role | What it does |
|---|---|---|
| `POST /api/auth/login` | viewer | Sign in with `username` and `password`. Needs no token. Sets a session cookie for 12 hours. |
| `POST /api/auth/logout` | viewer | End the session. |
| `POST /api/auth/change-password` | viewer | Change your own password. Ends every session of the user, and every token too, except at the first change of a one-time password, which keeps the tokens. |
| `GET /api/me` | viewer | Who you are: your user name, role and scopes, and whether sign-in is on. A [demo](../security-assessment.md#the-sign-in-of-the-demo) adds `demo_sign_in`: `true` while `admin` has the known password. |
| `GET /api/users` | admin | The users. |
| `POST /api/users` | admin | Make a user. |
| `POST /api/users/{id}/role` | admin | Change the role of a user. |
| `POST /api/users/{id}/password` | admin | Set a one-time password. Ends every session and token of the user. |
| `POST /api/users/{id}/disable` | admin | Turn a user off or on. You cannot turn off yourself. |
| `POST /api/users/{id}/scopes` | admin | Replace the environment scopes of a user. |
| `GET /api/tokens` | admin | The tokens, without their secret, each with its `kind`: `api`, `mcp` or `alerts`, and the `environment` of a token for alerts. |
| `POST /api/tokens` | viewer | Make a token. The answer holds its secret once. An admin makes any token for any user. Any other user makes only a token for MCP of their own. A token for alerts opens [one route](#a-token-for-alerts) and no other. A name has 1 to 128 characters, with no control or format character (else 400). A user holds at most 20 live tokens for MCP (else 409). At most 10 tokens for MCP are made for one user in a minute (else 429 with `Retry-After`). |
| `GET /api/tokens/mine` | viewer | Your own tokens, without their secret. A session or a token for the API only. |
| `POST /api/tokens/{id}/revoke` | viewer | Revoke a token. An admin revokes any token. Any other user revokes only a token for MCP of their own; one revoked before answers 200 again, as it is theirs. Any other id is the same 404 as an unknown one. |
| `GET /api/mcp/principal` | viewer | Who a token for MCP names: `user_id`, `username`, `role` and `environments`. Only a token for MCP opens it. The MCP server asks it for each caller. See [Tokens for agents](../guides/mcp-guide.md#tokens-for-agents). |

#### A token for alerts

A token of the kind `alerts` opens `POST /api/alerts/alertmanager` for one
environment, and no other route. No other token and no session opens that
route. See [Receive alerts](../guides/receive-alerts.md).

#### Routes for a token for MCP

A token for MCP opens these routes and no other. Each keeps the role and the
environments of its user. No such token approves, rejects or stops a run, or
breaks the glass.

| Route | For |
|---|---|
| `GET /api/mcp/principal` | Who the token names |
| `GET /api/candidates` | `tumult_suggest_experiments` |
| `GET /api/backlog` | `tumult_backlog` |
| `POST /api/drafts`, `GET /api/drafts/{id}` | `tumult_draft_experiment`, and a dry run or a run of a draft |
| `POST /api/runs/validate`, `POST /api/runs/dry-run` | `tumult_dry_run` |
| `POST /api/runs` | `tumult_submit_run`: a run, with its user as the requester |
| `GET /api/runs/{id}` | `tumult_run_status` |
| `GET /api/risks`, `GET /api/dr`, `GET /api/slos`, `GET /api/slos/{id}/runs` | `tumult_risks`, `tumult_due` |
| `GET /api/experiments`, `GET /api/experiments/{id}` | `tumult_run_findings`, `tumult_compare_runs` |
| `GET /api/dora/{article}` | `tumult_evidence` |
| `GET /api/starmap`, `GET /api/gamedays/board`, `GET /api/gamedays/{id}/scoreboard` | The [resources](../guides/mcp-guide.md#resources) |

### Runs, approvals and schedules

| Route | Role | What it does |
|---|---|---|
| `GET /api/candidates` | viewer | The faults worth a run on the targets of the registered definitions, the most urgent first, in the environments of the caller. Query: `env`, `limit` (1 to 50, 10 by default). See [How Tumult suggests an experiment](../concepts/suggested-experiments.md). |
| `GET /api/candidates/{id}` | viewer | One of them as its draft would be: its text, its reasons with the `summary`, its tier, the secrets it `reads`, and the `drafts` that were made of it. It keeps nothing. |
| `GET /api/backlog` | viewer | Each draft with its candidate, its runs, the open risks that rest on them and the re-test, the newest first. Query: `env`, `target`, `draft`, `candidate`, `run` (its id or that of its evidence), `risk`, `limit` (1 to 100, 20 by default). See [What came of a draft](#what-came-of-a-draft). |
| `POST /api/drafts` | operator | Make a draft of a candidate. It passes the checks of `validate`, starts nothing and approves nothing. See [Drafts](#drafts). |
| `GET /api/drafts/{id}` | viewer | One draft: its text, its reasons, its versions, what a person has to do, and what came of it. Query: `version`; without it, the version asked for last. An unknown version is a 404. |
| `GET /api/registry` | viewer | The experiment definitions the run queue can run, newest first. GameDays are not on it. At most 500 files, and beside them at most 500 drafts. A draft has `draft` with its `id`, `version` and `environment`, and only those who see that environment get it. |
| `GET /api/registry/{id}` | viewer | One definition. |
| `POST /api/runs/validate` | operator | Check a definition and register it. Answers its `registry_id`, and `warnings` when the file is in a form that a later release will not read. |
| `POST /api/runs/dry-run` | operator | The plan of a registered definition, or of a `candidate` that has no draft yet, its tier, who approves it and each rule that refuses it, with nothing run. Secret values are masked. `plan.scope` is its [blast radius](../architecture/runs-and-approvals.md#the-blast-radius-of-a-plan). |
| `POST /api/runs` | operator | Start a run. A T0 run goes in the queue, and so does a run of an [allowed test](../guides/execution-bindings.md) outside production. Any other run waits for approval. A full queue is a 429. A token for MCP may start a run too, within the role and environments of its user: its user is the requester, the trail has the event `through_agent` with the client name the caller stated, marked `(as stated)`, and the daemon logs `api.run.through_agent`. Such a run starts at once only at tier T0. Any other waits for a person, a run of an allowed test too. |
| `GET /api/runs` | viewer | The runs, newest first, each with who asked for it (`requested_by`). Query: `state`, `limit`, `gameday_id`, `registry_id`. |
| `GET /api/runs/{id}` | viewer | One run with its audit trail, its approval, `cannot_approve` and the `draft` it is a run of. `run.approved_by_requester` is `true` when one person asked for it and approved it. `approval.note` says so in words, or that an admin used break-glass, or that it is not known; it is `null` when another person approved it. |
| `GET /api/runs/{id}/audit/verify` | viewer | Check the hash chain of the audit trail of a run. |
| `GET /api/runs/{id}/impact` | viewer | How long the target of a run was down and what each check read, with the usual range where there is one. See [Read the impact](../guides/forecasting.md#read-the-impact). |
| `POST /api/runs/{id}/stop` | operator | Stop a run. Its rollbacks run. A run that ended, or waits for its rollback, is a 409 with its `state`. |
| `POST /api/runs/stop-all` | operator | Stop every active run. |
| `POST /api/runs/{id}/retry-rollback` | admin | Run the stored rollback of a run in `rollback_pending` once more, after you fixed what kept it from running. See [Retry a rollback](#retry-a-rollback). |
| `GET /api/approvals` | viewer | The runs that wait for approval, and `daemon_environment`. `environment_notes` tells an admin of names that do not say whether they are production. In each row, `asked_by_you` says that you asked, and `needs_another_person` why the one who asked cannot approve it, or `null`. |
| `POST /api/runs/{id}/approve` | approver | Approve a run, and start it: one approval is enough. Tier T3 needs the admin role. In production you cannot approve your own run: see [who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run). A plan or a tool that changed since the request, or since you read it, is a 409. |
| `POST /api/runs/{id}/reject` | approver | Reject a run. |
| `POST /api/runs/{id}/break-glass` | admin | Start a waiting run without an approval. The answer lists in `changed` the files that changed since the request, which the run takes as they are. A run that an approval on record can start already is a 409. |
| `GET /api/bindings` | viewer | The [allowed tests](../guides/execution-bindings.md) of your environments, without fingerprints. `vars` holds the values a test is allowed with. `kept_by_operator` says that the list is a file only the operator changes. `you_may_change` is for you. A line with no `id` is one the operator wrote. |
| `POST /api/bindings` | admin | Allow a test in one environment and on one target: a 201 with the `binding`. A plan that could not start is a 422 with its `refusals`. A list that the operator keeps is a 409. An admin with environment scopes and an agent get a 403. |
| `POST /api/bindings/{id}/delete` | admin | Take it back. A line that the operator wrote is a 409. |
| `GET /api/events` | viewer | The audit events of every run, newest first. Query: `run_id`, `event`, `limit`, `before`. |
| `GET /api/schedules` | viewer | The schedules, each with the state of its last run in `last_run_state`. |
| `POST /api/schedules` | operator | Make a schedule. A plan the daemon could not run is a 422 with each refusal. |
| `POST /api/schedules/{id}/enable` | operator | Turn a schedule on or off. |
| `POST /api/schedules/{id}/delete` | operator | Delete a schedule. |
| `GET /api/gamedays` | viewer | The GameDays, newest first. |
| `GET /api/gamedays/{id}` | viewer | One GameDay and its plan. |
| `GET /api/gamedays/{id}/scoreboard` | viewer | The campaigns of one GameDay, newest first, with their score, medal and steps. See [GameDay scores](#gameday-scores). The answer also lists every achievement, earned or not. |
| `GET /api/gamedays/board` | viewer | Every GameDay with its latest and best score and the `sources` of its campaigns, the teams ranked by points, and every achievement a campaign can earn. See [GameDay scores](#gameday-scores). |
| `POST /api/gamedays/validate` | operator | Check a GameDay and its experiments, and register them. `warnings` has each file in a form that a later release will not read. |
| `POST /api/gamedays/{id}/runs` | operator | Start a GameDay campaign. A second campaign of the same GameDay while one runs is a 409. |

#### Drafts

| Question | Answer |
|---|---|
| What does a caller send? | The id of a candidate, and `values` for the names in its `may_set`. No text, path, address or program |
| Who sees a draft? | Those who see its environment. To anyone else its id, its `registry_id` and its candidate are a 404 |
| Asked twice? | One draft: a 200 with `made: false`. Another value makes the next version, with another hash |
| An older value again? | The older version, with its text and its `registry_id`. It is the one asked for last, so it is what the draft is now. `newest_version` names the newest |
| What when someone registers the same text? | A file with a `registry_id` of its own. The draft stays as it is, and the answer is that of any file |
| Where may it run? | In its own environment only. Elsewhere it is a 422 |
| Which tier? | T3 until an admin [binds](../guides/execution-bindings.md) it. Then the tier of its shape |
| How many? | 50 a user in 24 hours, and 64 kB each. A new version counts, and so does asking for an older value again. More is a 409 |
| Which secrets does it read? | `reads` has each one: `secret`, `from` (`variable` or `file`), its `name`, and `listed`, whether the tool policy lists it. `says` and `what_to_do` are the words of the page. It never says whether the variable is set. The candidates and the suggestions from alerts have it too |
| What when the daemon would not run it? | A 200 with `valid: false` and each refusal, as `validate` answers. Nothing is kept |

#### What came of a draft

`came_of_it` is in `GET /api/drafts/{id}` and in each row of
`GET /api/backlog`. The links go both ways:

```mermaid
flowchart LR
    accTitle: From a candidate to its re-test, and back
    accDescr: A candidate names its drafts. A draft names its candidate and its runs. A run names its draft, and its evidence. A risk names the runs it rests on, and the backlog finds the draft of a risk. A later run is the re-test.
    candidate[Candidate] <--> draft[Draft]
    draft <--> run[Run]
    run <--> risk[Open risk]
    run --> retest[Re-test: the next verdict]
```

| Field | What it says |
|---|---|
| `says` | The answer in one sentence, such as `Tested: it held in the run ...` |
| `runs` | Each run of the text of a version in the environment of the draft, the oldest first, with its `state` and `experiment_id`. Also a run of a file with the same text. A run in another environment does not count |
| `risks` | The open risks whose evidence names one of these runs |
| `retest` | For the last run that broke something: `due`, or `held` with the run that showed it. `null` when nothing broke |

#### GameDay scores

| Field of a campaign | What it says |
|---|---|
| `source` | `cli` for `tumult gameday run`, else `daemon` |
| `reached` | The share of the plan whose steps ran: 1 for a campaign that ran whole |
| `score.overall` | The weighted mean of the parts, times `reached` |
| medal | `gold` from 0.90, `silver` from 0.75, `bronze` from 0.50. The bar is 0.90 |
| change, best | The change since the campaign before, and whether this is the best one. Both use `score.overall` |
| `stopped` | Why a campaign ended early, such as `stopped after 2 of 3 steps`. `null` for one that ran whole |
| `load_impact_tolerance` | `null` for a declared load, which the daemon does not run, unless `tumult gameday run` measured it |

| Team points on the board | Points |
|---|---|
| A step that came to a verdict | 1 |
| The step passed | 2 more |
| It recovered within its target | 1 more |
| In a campaign that stopped | The pass points times `reached`, rounded down |

### Evidence and telemetry

| Route | Role | What it does |
|---|---|---|
| `GET /api/overview` | viewer | The cards and charts of the Overview. Query: `range`. |
| `GET /api/experiments` | viewer | The runs in the lake, newest first. Query: `range`, `outcome`, `target`, `fault`, `q`, `name`, `slo`, `env`. `env` keeps one environment, one of yours, else 403. `slo` keeps the runs whose objectives named that SLO, and no manual record. At most the newest 500 that match. |
| `GET /api/experiments/{id}` | viewer | One run: its spans, logs, metric points and journal. Each entry of `evidence.slos` has `band_at_start`: the band of the test advice of the SLO when the run started, `null` when the run kept none. `looks` stands beside `evidence`: see [the fields of `looks`](#what-a-run-looked-at). |
| `GET /api/experiments/windows` | viewer | The start, the end and the environment of the runs in a time window. Query: `from`, `to`. |
| `GET /api/dimensions` | viewer | The values the filters offer. |
| `POST /api/import/journal` | operator | Store a journal, as `tumult run` does with `TUMULT_DAEMON_URL`. The id of a run of the daemon itself is a 409. |
| `POST /api/import/gameday` | operator | Store a GameDay that `tumult gameday run` ran, after the journals of its runs, as a campaign of the GameDays page. It joins a GameDay of the same text, or registers it. Answers `imported` (`false` for a campaign the lake has), `gameday_registry_id` and `campaign_id`. Not for a user with environment scopes. |
| `POST /api/roi/imports` | operator | Import the register of information in the body: a report package as a zip, or one table file. Query: `name` (the file name), `lei` (needed for a table file). At most 64 MiB. Answers `outcome` (`created` or `duplicate`), the rows of each template, the warnings and the register in force (`in_force`); a refused file is a 400. Not for a user with environment scopes. See [Import the register of information](../guides/dora-register.md#import-the-register-of-information). |
| `DELETE /api/roi/imports/{id}` | operator | Remove an import of the register of information with each of its rows. Answers the register in force after it (`in_force`); an unknown id is a 404. Not for a user with environment scopes. See [The register in force](../guides/dora-register.md#the-register-in-force). |
| `GET /api/traces` | viewer | The traces. Query: `range`, `service`, `min_duration_ms`, `outcome`. |
| `GET /api/traces/durations` | viewer | Root span durations with p50, p95 and p99. |
| `GET /api/traces/{id}` | viewer | Every span and log of one trace. |
| `GET /api/logs` | viewer | Log records, newest first. Query: `range`, `severity`, `service`, `q`, `limit`. |
| `GET /api/logs/volume` | viewer | Log counts per bucket and severity. |
| `GET /api/metrics` | viewer | The metric definitions of the metrics folder. With none, an empty list and a `notice`. |
| `GET /api/timeseries` | viewer | One metric of the metrics folder as a series. Query: `metric`, `range`, `interval`. |
| `GET /api/metrics/catalog` | viewer | Every raw metric name, with its attribute keys. |
| `GET /api/metrics/query` | viewer | A series of one raw metric. Query: `name`, `group_by`, `range`, `interval`. |
| `GET /api/metrics/services` | viewer | The services that answered requests, each with its environments and routes. Query: `range`. Without the definitions of the numbers, an empty list and a `notice`. |
| `GET /api/forecast` | viewer | A forecast of a metric with a band. Query: `metric`, `target`, `env`, `range`, `horizon`. With `service` and `route` it is [a number of a service](../guides/forecasting.md#the-numbers-of-a-service), and `horizon=0` gives its readings alone. |
| `GET /api/forecast/runs` | viewer | Five runs in the time of a number of a service, each with the `band` expected from the readings before it. Those that left the band are first, then the newest. `went` is `above`, `below`, `stayed`, `too_short`, `no_readings` or `too_little_history`. `other_runs` of the `farthest` reading counts the other runs at that time. Query: `metric`, `service`, `route`, `env`, `range`. |
| `GET /api/otel/conformance` | viewer | Which naming attributes the spans of each service carry. |
| `GET /api/slo/suggest` | viewer | The SLIs the entry spans or the request histogram of each service propose, each as an SLO to review. Query: `service`, `range` (default `7d`). Scoped to the environments of the caller. Stores nothing. See [SLIs and SLOs](../guides/slo-propose-slis.md). |
| `GET /api/slos` | viewer | The newest version of each SLO, with the attainment, the error budget left and the burn rate of its window, and `test_advice`: `{"band", "reason", "budget_left", "burn_rate"}`, with `band` room, care, protect or freeze, and `null` when the window holds no event. Only the SLOs of the environments of the caller. See [Define and follow SLOs in Krönika](../guides/slo-define.md). |
| `GET /api/slos/{id}` | viewer | One SLO: how it stands with its `test_advice`, its file, the days of its window, its alerts and every version. Each alert has `firing` (`null` when daily counts cannot settle it) and `long_burn_rate`, the burn rate of its long window (`null` with no event or under a day). `unmatched_operations` is `{"operations", "service_valid"}` when the SLO names operations and no event of its window has one, with the valid events of the service with any operation; else `null`. An SLO outside the environments of the caller is a 404. |
| `GET /api/slos/{id}/runs` | viewer | The tests of one SLO: the runs that named it, newest first. Query: `limit` (default 50, at most 500). Each run has `run_id`, `experiment`, `started_at_ns`, `status`, `verdict` (`pass`, `fail` or `no_evidence`), `band_at_start` (`null` when the run kept none), `budget_burned` and `bad_events`. Only the runs of the environments of the caller. An SLO outside the environments of the caller is a 404. See [Follow an SLO](../guides/slo-define.md#follow-an-slo). |
| `POST /api/slo/check` | viewer | The file of the SLO in the body as YAML, or a 400 that names the first rule it breaks. Stores nothing. |
| `POST /api/slos` | operator | Save the SLO in the body as a draft: a 201 when it adds a version, a 200 when the SLO did not change. An SLO that breaks a rule is a 400. |
| `POST /api/slos/{id}/activate` | approver | Activate a draft, so it counts for DORA. The person who saved the draft may not (403). A retired SLO is a 409. |
| `POST /api/slos/{id}/retire` | approver | Retire an SLO: it is no longer counted. Its versions stay. |
| `GET /api/entities` | viewer | The entities that [entity events](../guides/entity-events.md) report. |
| `GET /api/entities/{key}/history` | viewer | The stored rows of one entity. |
| `DELETE /api/entities` | admin | Remove the entities of one environment, with their history. |

#### What a run looked at

`looks` of `GET /api/experiments/{id}`:

| Field | Meaning |
|---|---|
| `checks` | Each check that ran, [as the journal has it](../guides/execution-flow.md#where-the-checks-looked-from). `null` for a run older than 3.2.0, and for one the lake has no journal of |
| `load` | Whether a load test used the target. It looks from outside |
| `signals` | What the lake has of the `target` in its `environment`, from the start to the end of the run: how many `spans`, `logs` and `metrics` (points). Counted now, so it can grow while late signals arrive. Only of environments you may see, and never what Tumult itself sent. `null` when the test names no target |
| `gaps` | The gaps of the target today, as [the coverage by layer](#from-where-a-service-was-looked-at) has them. Empty for a run older than 30 days. `nothing_says_why` is only on a run that failed |
| `acts_on` | Each action of the method that ran: its `step`, its `function` and the `place` it acts on, such as `container`. They come from the trace of the run, and from its plan when it started in Krönika. Both are `null` for a program of yours, and when there is no trace and no plan. A wait is not in it |

### Star Map, scores and risks

| Route | Role | What it does |
|---|---|---|
| `GET /api/starmap` | viewer | The Star Map graph. See [Star Map data](../guides/star-map-data.md). |
| `GET /api/starmap/dependants` | viewer | What depends on a target, by its name on the Star Map. Query: `target` (1 to 10 times), `env`, `range`. An environment outside your scopes is a `403`. See [What depends on a target](../guides/star-map.md#what-depends-on-a-target). |
| `GET /api/topology` | viewer | The older call graph of services and targets, kept beside the Star Map. Query: `range`. |
| `GET /api/topology/suggest` | operator | What one source declares, with the calls that no source declares, as a TOML file to review. Query: `range`, `source` (default `file`). Stores nothing. |
| `GET /api/topology/sources` | viewer | Who declared what: each source with its counts and time, each service with its sources, owners and tiers, and each dependency with its sources. A caller with environment scopes gets `403`. |
| `GET /api/scores` | viewer | The [compliance score](kronika-shared.md#the-scores) of each experiment and target, and `portfolio`, the company score. Query: `range`. |
| `GET /api/scores/tree` | viewer | The compliance score of each unit of `org.yaml`. Query: `node`, `range`. |
| `GET /api/gate/{target}` | viewer | The gate of a target: `pass`, `warn` or `fail`, with reasons. Query: `min_score`, `max_age_days`, `env`, `retest` (`off`, `warn` or `fail`, default `warn`: what an open re-test after a change does to the verdict), `version` (a new version of the target: whether it would ask for a re-test). Blocks `functions`, `dora` (the evidence status of the DORA rows of those functions) and `retest` (`setting`, `state`, `open`, `unknown`, `preview`). See [`tumult gate`](../guides/cli-reference.md#tumult-gate). |
| `GET /api/risks` | viewer | The risk scan: findings, ranked. A re-test after a change that no test answered yet is the finding `retest_after_change`. Query: `env`. For an operator each finding has [`test`](#the-test-of-a-finding). |
| `POST /api/risks/{id}/suppress` | operator | Accept a finding for a while. |
| `POST /api/risks/{id}/recommend` | operator | Turn a finding into a draft that fits its target, or the experiment to run again, and an autopilot candidate. |
| `GET /api/posture` | viewer | The resilience score, the risk summary and the top findings. Query: `env`. |
| `GET /api/coverage/layers` | viewer | From where each tested service was looked at in the last 30 days, and the gaps. Query: `env`. See [the fields](#from-where-a-service-was-looked-at). |
| `GET /api/dr` | viewer | The DR register and the DR tests. See [Disaster recovery](kronika-recovery.md#disaster-recovery). |
| `GET /api/changes` | viewer | The recorded changes of services, newest first. Query: `service`, `environment`, `from`, `to` (unix nanoseconds, both included), `limit` (100, at most 1000). `truncated` says more match. |
| `POST /api/changes` | operator | Record a change of a service, such as a new version deployed. See [`tumult change`](../guides/cli-reference.md#tumult-change). |
| `GET /api/alerts` | viewer | The [alerts](../guides/receive-alerts.md) of other tools, the one that started last first, each with the `run` it was noticed in. `state` of an alert is `open`, `past`, or `unknown` when [no connector reads it any more](../operate/what-connectors-read.md#when-an-alert-ends): it was open at `confirmed_ns`, and nobody can tell if it ended. Query: `state` (`open`, or `past` for every other one), `environment`, `service`, `source` (`alertmanager`, `grafana`, `signoz` or `dynatrace`), `range` (an open alert is listed whenever it started), `run`, `limit` (100, at most 1000). `sent`, what the source sent, is `null` for a viewer. `receiver` has the `state` and `last_notice_ns` of the receiver. `test` says whether an alert that came during no run leads to a [test](../guides/alert-to-test.md) (`can_make`, `suggestion`, `candidate`, `summary`), and else `why_not` and `what_to_do`. `truncated` says more match. |
| `GET /api/alerts/suggestions` | viewer | The [tests that alerts and incidents lead to](../guides/alert-to-test.md), the newest first, at most 20 of the `total`. Each has its `alerts` (how many, when, `names`, which are text from outside, and `incidents`) and its `test` with a `summary` of what it does and the `candidate` for `GET /api/candidates/{id}` and `POST /api/drafts`. `put_away` lists the ones a person put away. Query: `environment`. |
| `GET /api/alerts/expected` | viewer | The services that are [expected to pass their limit](../guides/odd-behaviour.md#the-test-to-run-before-that) in 7 days, the soonest first. Query: `environment`, `service`. Each of `expected` is a row of `ahead` of `GET /api/odd-behaviour` with a `test`: `can_make` with its `candidate` and `summary`, or `why_not` and `what_to_do`, and `run_again` when a run did it already. `with_limit`, `without_limit` and `past` count the services with a forecast. `has_hours` says whether a tool sent hourly numbers. |
| `POST /api/alerts/suggestions/{id}/put-away` | operator | Put a suggestion away with a reason. It comes back when it happens again. |
| `POST /api/alerts/alertmanager` | viewer | Take the alerts of Alertmanager or Grafana. Only a [token for alerts](#a-token-for-alerts) opens it. Busy is a 503 with `Retry-After`. |
| `GET /api/connectors` | viewer | How each [connector](../operate/what-connectors-read.md#watch-a-connector) of your environments is: `file` (`none`, `taken` or `not_taken`), and each connector with its `state` (`unknown`, `degraded`, `up`) and its `feeds`: `read_to_ns`, `last_good_ns`, `next_try_ns`, `facts`, `note`. `problem` says why a feed fails, for Operator and up. No address and no key is in it. |
| `GET /api/odd-behaviour` | viewer | Which services are [not as usual](../guides/odd-behaviour.md) or on their way to a limit, from the hourly series of the connectors. Query: `environment`. `odd` has hours of the last 7 days with the `value`, the `usual` one, the `spread` and the `runs` of the same time. `ahead` has 7 days of each series with their range, and the `reach` of its `limit`. `too_little` says how many `hours_missing`. `compared` counts what was judged. `made_up` marks the numbers that a demo makes up. |
| `GET /api/dora` | viewer | The DORA score. See [DORA score](../guides/dora-score.md#the-api). |
| `GET /api/dora/{article}` | viewer | The evidence rows behind one article. |
| `GET /api/maturity` | viewer | The maturity level, its pillars and gates. |
| `GET /api/roi/b_06.01.csv` | viewer | The functions of the org file as template B_06.01 of the register of information, as CSV. Query: `lei`. A register the authority would reject is a 409 with the list of `faults`. Not for a user with environment scopes. See [Export template B_06.01](../guides/dora-register.md#export-template-b_0601). |
| `GET /api/roi/imports` | viewer | Each time a register of information was sent, oldest first: import ids, the reference date, the module, the time it was sent and the rows of each template. A file sent again is listed again under the id of its first import. Query: `lei`. Not for a user with environment scopes. |
| `GET /api/roi/reconciliation` | viewer | The register in force of each legal entity set against the external peers its functions reached in the last 7 days. Each peer has its `cover`: `provider`, `own` or `not_in_register`, with the `risk_id` of the finding. Query: `lei`. Not for a user with environment scopes. See [Reconcile the register](../guides/dora-register.md#reconcile-the-register-with-what-tumult-sees). |
| `GET /api/dora/export/catalog` | viewer | The DORA catalogue as Tumult JSON, a file to save. See [Exports for auditors and authorities](../guides/dora-exports.md). |
| `GET /api/dora/export/oscal` | viewer | The DORA catalogue as an OSCAL 1.2.1 catalog, a file to save. Query: `profile` (`core` or `full`) for that profile instead. |
| `GET /api/dora/export/results` | viewer | The DORA view of one legal entity as OSCAL 1.2.1 assessment results, a file to save. Query: `lei`, `profile`, `env`, `year`, as for `GET /api/dora`. |
| `GET /api/dora/export/roi` | viewer | The same file as `GET /api/roi/b_06.01.csv`. Not for a user with environment scopes. |
| `POST /api/org` | admin | Check an org file and put it in force at once. The body is the YAML file. The answer has the counts and the `warnings` of the check. |
| `POST /api/topology` | admin | Check a topology file and put it in place of what its source declared, at once. Query: `source` (default `file`). The body is the TOML file of `tumult topology import`. The answer has the `source` and the counts of `services` and `dependencies`. A file over 2 MiB gets `413`. A caller with environment scopes gets `403`. |
| `DELETE /api/topology/sources/{source}` | admin | Take away what one source declared. The answer has the `source` and the counts of what is gone. A source that declares nothing gets `404`. A caller with environment scopes gets `403`. |

#### From where a service was looked at

`GET /api/coverage/layers` gives `days` (30), `as_of_ns` and `targets`, those
with most gaps first. Each target has its `target` and `environment`, and:

| Field | Meaning |
|---|---|
| `places` | Three: `layer` `black` (outside), `grey` (told) and `white` (inside), each with its `state` |
| `state` | `checked`, `recorded`, `stale` (the last check is older), `gap`, `not_said`, `not_recorded` or `none`. See [what each means](../guides/read-the-evidence.md#from-where-each-service-was-looked-at) |
| `checked_ns`, `recorded_ns` | When the last run with such a check started, and when the last signal came. `null` when there is none |
| `gaps` | Each with its `rule` (`never_from_outside` or `nothing_says_why`), a `text`, `what_to_do` and the `guide` that shows how |

Only your environments are in it. A signal that names no environment is then
left out.

#### The test of a finding

`GET /api/risks` tells an operator, an approver and an admin of each finding
whether Tumult can make a test of it. A viewer and an agent do not get the
field.

| Field of `test` | What it says |
|---|---|
| `can_make` | Whether `POST /api/risks/{id}/recommend` can make the test |
| `why_not` | Only when it cannot: what is missing |
| `what_to_do` | Only when it cannot: what a person does about that, in one short line. The error of `recommend` has both |

The list drafts and keeps nothing. So `recommend` can still refuse a test for a
reason that only a draft shows, such as a program that is missing.

### Incidents

Major ICT incidents of a legal entity. Formats:
[Incident files](../schemas/incidents.md).

| Route | Role | What it does |
|---|---|---|
| `POST /api/incidents/import` | operator | Import a file of incident reports. The answer says per incident `created`, `updated` or `duplicate`, and has `warnings`. |
| `GET /api/incidents` | viewer | The incidents of a legal entity, each as its newest reports give it, with its links and its `state`, and the incident `feed`. `from_tools` has the 200 newest [incidents of your tools](../operate/incidents-of-your-tools.md#from-an-incident-to-a-test), each with its `test` and its `status`: `open`, `over`, `withdrawn`, or `unknown` when no connector reads it any more (`is_read`, `last_read_at`). Query: `lei`, by default the first legal entity of the register. |
| `GET /api/incidents/{lei}/{ref}` | viewer | One incident with its `state` and its `history`: each report, in the order it was sent, with `time_given`. For an incident of a tool `{lei}` is `tool:<connector>`, and the answer has `tool_incident`, with its `post_mortem`. |
| `POST /api/incidents/{lei}/{ref}/links` | operator | Link an incident to a function, service, workload or test. The answer is `{"added", "warnings"}`. |
| `DELETE /api/incidents/{lei}/{ref}/links` | operator | Remove a link. Query: `kind`, `target`. The answer is `{"removed"}`. |
| `GET /api/incidents/{lei}/{ref}/causes` | viewer | The confirmed `causes`, and the `tests` of each on each linked service: `tested`, `missing`, `run_again` or `no_test`. A missing one has its `summary` and the `candidate` for `GET /api/candidates/{id}`. `no_test` says why no test is looked for: an incident of a tool is `unknown` or was taken back. `symptoms` lists the ones to choose from. |
| `POST /api/incidents/{lei}/{ref}/causes/read` | operator | Read a text such as a [post-mortem](../guides/odd-behaviour.md#read-the-cause-from-a-post-mortem). Without `text` it reads the post-mortem that Tumult keeps of an incident of a tool. The answer has `proposals` and the `text_sha256`. Nothing is stored. |
| `POST /api/incidents/{lei}/{ref}/causes` | operator | Confirm a symptom. The answer is `{"confirmed"}`. A 409 when the tool took the incident back, for this route and the read. |
| `DELETE /api/incidents/{lei}/{ref}/causes` | operator | Take a symptom back. Query: `symptom`. The answer is `{"withdrawn"}`. |

| Who reads | `view` | What the answer holds |
|---|---|---|
| operator and up | `full` | Every field and record of each report |
| viewer | `outline` | The ids, stages, dates and links |

| Check on a write | When it fails |
|---|---|
| The legal entity is in `legal_entities` of the org file | `400`, nothing stored |
| No report is sent after now, by the time its file or `submitted_at` gives | `400`, nothing stored |
| A `function` link names a function of the legal entity in the register | `400` that names the functions it has |
| A `test` link names an experiment by its title | Kept with a line in `warnings` when no run or manual record has that title yet. It closes the incident once a run of that title passes |
| A removal of a link | Not checked: any kept link can go |

An unknown incident is a `404`. `state` is what the
[DORA score](../guides/dora-incidents.md#loop-closure) reads:

| Key of `state` | Value |
|---|---|
| `closed` | `true` when every linked test passed after the incident was over |
| `tested_before` | `true` when a linked test ran before the incident occurred |
| `late` | A sentence for each report sent, or due, after its deadline |
| `time_not_given` | A sentence for each report that counts as sent after its deadline by a time its file does not give, so it is not called late |

| Other key | Value |
|---|---|
| `not_scored` | Why `state` is `null` |
| `history[].time_given` | `false` when the file gives only a latest time |
| `feed` | `connected`, `reason`, `last_import` (time, user, format, period, count); `null` with `state` for a legal entity not in the register |

### Performance and authoring

| Route | Role | What it does |
|---|---|---|
| `GET /api/perf` | viewer | The targets with runs in a range. Query: `range`. |
| `GET /api/perf/{target}` | viewer | The performance verdict of a target between two versions. |
| `GET /api/perf/{target}/version` | viewer | Which version of a target served a window of at most 24 hours. Query: `env`, `namespace`, `from_ns`, `to_ns`. |
| `POST /api/perf/{target}/verdicts` | operator | Work out the verdict and store it. It takes the query of the read. |
| `GET /api/authoring/catalog` | viewer | The fault catalog of the plugins. |
| `POST /api/authoring/scaffold` | viewer | Write an experiment from a catalog action. Stores nothing. |
| `POST /api/ask` | viewer | Answer a question with SQL. See [Ask](kronika-telemetry.md#ask). |

### Manual records

| Route | Role | What it does |
|---|---|---|
| `GET /api/manual/experiments` | viewer | The records, newest first. Query: `status`. |
| `POST /api/manual/experiments` | operator | Make a draft record. |
| `GET /api/manual/experiments/{id}` | viewer | One record. |
| `PUT /api/manual/experiments/{id}` | operator | Change a draft. |
| `POST /api/manual/experiments/{id}/submit` | operator | Submit a draft for sign-off. |
| `POST /api/manual/experiments/{id}/verify` | approver | An approving sign-off. |
| `POST /api/manual/experiments/{id}/reject` | approver | A rejecting sign-off. |
| `POST /api/manual/experiments/{id}/attachments` | operator | Attach a link or a file. |
| `GET /api/manual/experiments/{id}/attachments/{attachment_id}/file` | viewer | Download an attached file. |
| `GET /api/manual/experiments/{id}/audit/verify` | viewer | Check the seal, the audit trail, the sign-offs and the files of a record. |
| `POST /api/manual/import` | operator | Make many drafts at once. |
| `GET /api/manual/plans` | viewer | The plans, the soonest due first. Query: `status`, `target`, `due_before`. |
| `POST /api/manual/plans` | operator | Plan an exercise. |
| `GET /api/manual/plans/{id}` | viewer | One plan. |
| `PATCH /api/manual/plans/{id}` | operator | Change a plan. |
| `POST /api/manual/plans/{id}/cancel` | operator | Cancel a plan. |
| `GET /api/manual/plans/{id}/audit/verify` | viewer | Check the audit trail of a plan. |

### Reports

| Route | Role | What it does |
|---|---|---|
| `GET /api/reports/v2` | viewer | The compliance reports R1 to R6 made so far, newest first. |
| `POST /api/reports/v2/generate` | operator | Make a compliance report. See [Reports](kronika-reports.md#the-six-reports). |
| `GET /api/reports/v2/{id}/pdf` | viewer | The PDF of a report. |
| `GET /api/reports/v2/{id}/html` | viewer | The HTML of a report. |
| `GET /api/reports` | viewer | The quick digests, newest first. |
| `POST /api/reports/generate` | operator | Make a digest of one metric. Body: `{"metric": "<name>"}`. |
| `GET /api/reports/{name}` | viewer | One digest, by its file name. |
| `GET /report` | viewer | A digest of one metric of the metrics folder, made now. Query: `metric`. |

A scoped user sees only reports made inside the scopes. A report of an
unscoped user (a scheduled digest too) covers all environments, so it is a
404 to a scoped user.

### Webhooks, the lake and health

| Route | Role | What it does |
|---|---|---|
| `GET /api/webhooks` | admin | The webhooks, without their secret. |
| `POST /api/webhooks` | admin | Make a webhook. The answer holds its secret once. |
| `POST /api/webhooks/{id}/enable` | admin | Turn a webhook on or off. Turning it on checks the [address rule](../operate/daemon-settings.md#webhook-addresses) again. |
| `POST /api/webhooks/{id}/delete` | admin | Delete a webhook. |
| `GET /api/lake/status` | viewer | The [portable archive](../guides/data-portability.md#portable-archive): its folder, `last_export_ns`, the time the snapshot of each table was last written (`watermarks`), and its files and bytes. |
| `POST /api/lake/export` | operator | Write the portable archive now. |
| `GET /healthz` | viewer | Liveness. See [Daemon settings and health](../operate/daemon-settings.md#health-endpoints). |
| `GET /readyz` | viewer | Readiness, with the schema version of the lake. |
| `GET /metrics` | viewer | The metrics of the daemon, in Prometheus text. |

`/v1/traces`, `/v1/metrics`, `/v1/logs` take the
[ingest token](../guides/observability-setup.md#send-your-services-to-the-daemon).

## Request bodies

A field with `?` is optional.

### Users and tokens

| Route | Body |
|---|---|
| `POST /api/auth/login` | `{"username", "password"}` |
| `POST /api/auth/change-password` | `{"current_password", "new_password"}` |
| `POST /api/users` | `{"username", "password"?, "role", "env_scopes"?}`. The role is `viewer`, `operator`, `approver` or `admin`. Without a password, the answer holds a one-time password. With or without, the new user must change the password at the first sign-in, except in a [demo](../security-assessment.md#the-sign-in-of-the-demo). |
| `POST /api/users/{id}/role` | `{"role"}` |
| `POST /api/users/{id}/password` | `{"password"}`, 12 characters or more. A demo takes a shorter one |
| `POST /api/users/{id}/disable` | `{"disabled": true}`, or `false` to turn the user on again |
| `POST /api/users/{id}/scopes` | `{"environments": ["staging"]}`. An empty list means every environment. |
| `POST /api/tokens` | `{"name", "user_id"?, "expires_at_ns"?, "kind"?, "environment"?}`. By default the token is yours, does not expire, and is for the API. `"kind": "mcp"` makes a token for MCP: it names its user to the MCP server. It opens [a few routes](#routes-for-a-token-for-mcp) and no other. A token for MCP expires in 30 days by default, and at most 90 days ahead. `"kind": "alerts"` with an `environment` makes a token that only sends the alerts of that environment. The name has 1 to 128 characters and no control or format character. |

Scopes are `env_scopes` or `environments`.

### Runs and approvals

| Route | Body |
|---|---|
| `POST /api/drafts` | `{"candidate", "values"?}`: the `id` of a candidate, and a text for each name in its `may_set` you want to set. Any other field is a 422. |
| `POST /api/runs/validate` | `{"toon", "vars"?}`: the definition as TOON text, and values for its placeholders |
| `POST /api/runs/dry-run` | `{"registry_id" or "candidate", "vars"?, "env"?, "target"?}` |
| `POST /api/runs` | `{"registry_id", "vars"?, "env"?, "target"?, "execution_hash"?, "request_key"?}`. `env` is `dev` by default. `execution_hash` is the preview token of the dry run, for its plan, `env` and `target`: when one of them changed, or the daemon restarted, the run is a 409. A dry run without an `env` gives a token that no run takes. `request_key`, 1 to 128 characters, names the request: a second one of the same user with the same key is a 200 with the first run and `already_asked`. With another definition, value, `env` or `target` it is a 409 that names the first run and its state. The key names that run for good: choose a new one to ask again. |
| `POST /api/bindings` | `{"registry_id", "vars"?, "env", "target"?, "execution_hash"?}`. With the `execution_hash` of a dry run, another plan than the one you saw is a 409. Any other field, such as a fingerprint, is a 422. |
| `POST /api/bindings/{id}/delete` | `{}` |
| `POST /api/runs/{id}/approve` | `{"note"?, "pin", "binding"}`: `pin_hash` and `binding` of the request you read, in `approval.request` of `GET /api/runs/{id}`. Any other field is a 422. |
| `POST /api/runs/{id}/reject` | `{"note"?}`. Any other field is a 422. |
| `POST /api/runs/{id}/break-glass` | `{"justification", "pin", "binding"}`: 10 characters or more, and what `approve` takes |
| `POST /api/runs/{id}/stop`, `POST /api/runs/stop-all`, `POST /api/runs/{id}/retry-rollback` | none |
| `POST /api/schedules` | `{"name", "registry_id", "interval_s", "vars"?, "env"?, "target"?}`. `interval_s` is 60 to 2592000 (30 days), else a 400. |
| `POST /api/schedules/{id}/enable` | `{"enabled": true}` or `false` |
| `POST /api/gamedays/validate` | `{"toon", "experiments"?}`: the GameDay as TOON text, and the TOON text of each experiment it names, by the path the GameDay uses |
| `POST /api/gamedays/{id}/runs` | `{"env"?}`, `dev` by default |
| `POST /api/import/journal` | `{"journal", "experiment"?}`: the journal as JSON, and its definition |
| `POST /api/import/gameday` | `{"toon", "experiments", "campaign"}`: the GameDay and its experiments as for `POST /api/gamedays/validate`, and what ran: `{"id", "started_at_ns", "ended_at_ns", "stopped"?, "load_impact_tolerance"?, "runs"}`, with `id` the id of the GameDay journal and each run `{"experiment_id", "status", "started_at_ns", "ended_at_ns"}` in the order of the GameDay |

An objective that names a retired or unknown SLO is refused: `valid: false`
from validate and the dry run, `400` from `POST /api/runs` and
`POST /api/gamedays/validate`. See
[which runs take an SLO](../guides/slo-in-a-run.md#which-runs-take-an-slo).

One person approves a run. `approver_role` is `admin` for T3, else
`approver`. `quorum_required` is 1 (2 on runs before 3.1.2). See
[Runs and approvals](../architecture/runs-and-approvals.md).

| Answer of `approve` | Why |
|---|---|
| 200, `"state": "queued"` | The run starts. |
| 403 | You asked for the run and it is, or may be, for production. Or the run was asked for while sign-in was off, you lack the role or the environment, or the run has no execution binding and your access has environment scopes. Nothing is recorded. |
| 409 | The run does not wait for approval, or its request expired. |
| 409, `reason` `changed` | The plan or a tool changed. The list `changed` names what. The request binds it as it is now: read it and approve again. |
| 409, `reason` `read_again` | `pin` or `binding` is missing, or is not the one of now. The answer has `pin`, `binding` and `tools` as they are. |
| 422 with `refusals` | The run could not start as things are now. The run keeps waiting. |
| 422 with `rule` and `reason` | A rule of a tier T3 run holds it. The run keeps waiting. |
| 422 without a `rule` | The autopilot policy file of the daemon did not load, so no T3 run can be approved. |
| 429 | The run queue is full. Approve again later. |

### Retry a rollback

```bash
curl -X POST "$TUMULT_DAEMON_URL/api/runs/8b7e.../retry-rollback" \
  -H "Authorization: Bearer $ADMIN_TOKEN"
```

| Status | Answer |
|---|---|
| `200` | `{"run_id": "8b7e...", "rollback": "completed"}`: the run is now `aborted` |
| `200` | `{"run_id": "8b7e...", "rollback": "completed", "note": "the rollback steps ran, on a retry by alice; nobody could check for processes left behind on the host"}`: the run is now `aborted` |
| `200` | `{"run_id": "8b7e...", "rollback": "still pending", "reason": "the stored rollback did not run to its end; the log of the service says why"}` |
| `200` | `{"run_id": "8b7e...", "rollback": "closed", "note": "closed by alice with its rollback not complete: a fault may still be active: ..."}`: the run is now `aborted` |
| `404` | `{"error": "unknown run id \"8b7e...\". Check it, ..."}` |
| `409` | `{"error": "the run has no pending rollback", "state": "passed"}` |

The body may be left out. With `{"close": true}` a run whose rollback can
still not complete ends as it is, and the audit trail gets `rollback_closed`.

The audit trail of the run gets `rollback_retry_requested` with your name.
The CLI does the same with `tumult rollback retry <RUN_ID>`, and with
`--close`. See
[Recovery after a crash](../architecture/runs-and-approvals.md#recovery-after-a-crash).

### Evidence, risks and reports

| Route | Body |
|---|---|
| `POST /api/manual/experiments`, `PUT /api/manual/experiments/{id}` | The record, as in [the record body](../guides/cli-reference.md#the-record-body). Any other field is a 422. |
| `POST /api/manual/import` | `{"label"?, "records": [...]}`, each record as above |
| `POST /api/manual/experiments/{id}/submit` | `{"by"?, "attestation"?}` |
| `POST /api/manual/experiments/{id}/verify` | `{"reviewer"?, "note"?}` |
| `POST /api/manual/experiments/{id}/reject` | `{"reviewer"?, "note"}` |
| `POST /api/manual/experiments/{id}/attachments` | A link: `{"kind": "url"` or `"ticket", "uri", "label"?, "added_by"?}`. The `uri` of a `url` is an absolute http or https address. A `ticket` is a key such as `OPS-7` or an http or https address. Any other address, such as `javascript:`, is a 422 that says why. A file: its bytes as `application/octet-stream`, with `?name=<file name>`. |
| `POST /api/manual/plans` | The plan, as in [the plan body](../guides/cli-reference.md#the-plan-body) |
| `PATCH /api/manual/plans/{id}` | The fields of the plan to change |
| `POST /api/manual/plans/{id}/cancel` | `{"by"?, "reason"?}` |
| `POST /api/incidents/import` | The file as `application/octet-stream`, at most 4 MiB. A larger one is a 413. Query: `format` (`tumult`, `fi-se-v2` or `cssf-dictir-v1`) and `link=<kind>=<target>`, once per link. For a report to an authority also `lei` (once per affected entity, one import each), `reference` (field 2.1) and `submitted_at` (RFC 3339). |
| `POST /api/incidents/{lei}/{ref}/links` | `{"kind", "target"}`. The kind is `function`, `service`, `workload` or `test`. Any other field is a 422. |
| `POST /api/incidents/{lei}/{ref}/causes/read` | `{"text"?}`, at most 200,000 characters. A body over 1 MiB is a 413. |
| `POST /api/incidents/{lei}/{ref}/causes` | `{"symptom", "words"?, "text_sha256"?}`. The words and the digest are those of the read. Any other text is a 400. |
| `POST /api/risks/{id}/suppress` | `{"reason", "expires_in_days"?}` |
| `POST /api/alerts/suggestions/{id}/put-away` | `{"reason"}`, at most 500 characters. One that is put away already is a 422. |
| `POST /api/risks/{id}/recommend` | none. The answer holds the experiment and, when the daemon has an autopilot policy, the decision of the gate. A new experiment is a [draft](../concepts/suggested-experiments.md) of a fault or a load that fits the target: `experiment.draft` has its id. When nothing fits, the answer is a 422 that says why, and nothing is kept. |
| `POST /api/changes` | `{"service", "version", "source", "environment"?, "previous_version"?, "changed_at_ns"?, "reference"?, "substantive"?, "by"?}`. `source` is `ci`, `deploy`, `manual` or `webhook`. `changed_at_ns` is when the change went live, the time of the request by default. `substantive` is `true` or `false`; left out, the house rule decides. Any other field is a 422. The answer is the stored change with its `id`, `recorded_by` and `recorded_at_ns`. |
| `POST /api/alerts/alertmanager` | The webhook message of Alertmanager (version 4) or Grafana (version 1), at most 4 MiB. The answer is `{"stored", "new", "skipped", "why", "truncated"}`: how many alerts were stored, how many of them are new, how many not and why the first of those, and how many the sender cut out. When no alert can be stored, it is a 400, or a 403 for another environment. |
| `POST /api/slos`, `POST /api/slo/check` | The SLO file as JSON, with the keys of [the SLO file](../guides/slo-define.md#the-slo-file). Any other key is a 400. |
| `POST /api/slos/{id}/activate`, `POST /api/slos/{id}/retire` | none. The answer is `{"id", "version", "status", "added"}`. |
| `POST /api/reports/v2/generate` | `{"type", ...}`. The fields of each type are in [Reports](kronika-reports.md#the-six-reports). |
| `POST /api/webhooks` | `{"name", "url", "events"?}`. An empty `events` sends every event. |
| `POST /api/webhooks/{id}/enable` | `{"enabled": true}` or `false` |

With no user on the daemon, these writes name who acts (`by`, `reviewer`,
`added_by`, `actor`); with users, the token's user acts.

## What a webhook sends

One signed JSON `POST` a run event. Body, signature and retries:
[Webhooks](../operate/daemon-settings.md#webhooks).

## Next

- [Krönika pages](kronika-pages.md): which page calls which route.
- [Runs and approvals](../architecture/runs-and-approvals.md): tiers,
  approvals and roles.
- [Daemon settings and health](../operate/daemon-settings.md): the settings
  of the daemon.
