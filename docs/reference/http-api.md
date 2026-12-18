---
title: HTTP API
parent: Reference
nav_order: 2.5
summary: "Every route of the tumultd API with its role, the bodies of the write routes, and what a webhook sends"
---

# HTTP API

`tumultd` serves a JSON API on its HTTP listener, `:4318` by default. The
web UI, the CLI and your scripts use it. This page lists every route, the
role it needs and the body each write takes.

## The objects and how they link

![The objects of the HTTP API: a token acts as a user; a run runs a definition, has an approval request, its decisions and an audit trail; a run stores an experiment; an SLO impact links an experiment to an SLO](../images/3.0/diagrams/erd-http-api-objects.svg)

| Object | Route | Key | What it is |
|---|---|---|---|
| user | `/api/users` | `id` | A person with one role and, maybe, environment scopes |
| token | `/api/tokens` | `id` | A `kro_` secret that acts as its user |
| definition | `/api/registry` | `id` | An experiment file, stored once by its `content_hash` |
| run | `/api/runs` | `id` | One request to run a definition, with its `state` |
| approval request | `/api/approvals` | `run_id` | Why a run waits, its `tier` and when the request expires |
| audit event | `/api/events` | `run_id`, `at_ns` | One step in the life of a run, chained by hash. Webhooks send these |
| schedule | `/api/schedules` | `id` | A definition that runs every `interval_s` seconds |
| experiment | `/api/experiments` | `experiment_id` | The evidence a run left: journal, spans, logs, verdicts |
| SLO | `/api/slos` | `slo_id`, `version` | A service level objective, kept in versions |
| SLO impact | `evidence.slos` of an experiment | `experiment_id`, `slo_id` | What one run cost one SLO |

A run gets its `experiment_id` when it starts. Until then the field is
`null`. The ids are UUIDs, except `slo_id`, which you choose.

## Calling the API

| Topic | Rule |
|---|---|
| Auth | While the lake has no user, every route answers anyone. Once a user exists, send a session cookie from `POST /api/auth/login`, or a token as `Authorization: Bearer kro_...` |
| Roles | From low to high: `viewer`, `operator`, `approver`, `admin`. A higher role may do all a lower one may. See [Roles and sign-in](../architecture/runs-and-approvals.md#roles-and-sign-in) |
| Environment scopes | A user with scopes sees and starts only runs and telemetry of those environments. Routes for every environment at once, such as users, the org file and incidents, answer such a user `403` |
| Bodies | JSON, except where a route says other |
| Errors | One shape: `{"error": "<reason>"}`. The codes are in [Errors of the API](kronika-pages.md#errors-of-the-api) |
| Ranges | A `range` is `15m`, `1h`, `6h`, `24h`, `7d`, `14d` or `30d`. See [Time ranges](kronika-pages.md#time-ranges) |

## Worked calls

The calls below use the values of the live tests of the web UI. Set the
daemon and a token first:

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

The answer sets a session cookie for 12 hours. With it, an admin makes a
token for a deploy script:

```bash
curl -b jar -X POST "$TUMULT_DAEMON_URL/api/tokens" \
  -H 'content-type: application/json' -d '{"name": "deploy script"}'
```

```json
{"id": "5f0c...", "token": "kro_3a9e...", "expires_at_ns": null}
```

The status is `201`. `token` is `kro_` and 64 hex characters. It is shown
this once: the lake keeps only its SHA-256.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/users-token-created.png, the Users page right after a new token is made, with its secret shown once. -->

![The Users page with its users and their roles](../images/3.0/screenshots/users.png)

### Register a definition, start a run, approve it

```mermaid
stateDiagram-v2
  accTitle: The states of a run
  accDescr: A T0 run is queued at once. Any other tier waits in pending_approval until one approval queues it, a rejection ends it rejected, the request expires, or a stop aborts it. A queued run is validated and runs. A run ends passed, deviated, failed or aborted, by the status of its journal. A stop aborts a run that has not started, and moves a running run to stopping.
  [*] --> queued: tier T0
  [*] --> pending_approval: tier T1 to T3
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

A run that a restart of the daemon left behind becomes `orphaned`. The
daemon then rolls it back and ends it `aborted`, or leaves it
`rollback_pending` when the rollback failed.

1. Register the definition. The body is the experiment as TOON text:

   ```bash
   curl -X POST "$TUMULT_DAEMON_URL/api/runs/validate" \
     -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
     -H 'content-type: application/json' \
     -d "$(jq -n --rawfile toon state.toon '{toon: $toon}')"
   ```

   ```json
   {"valid": true, "registry_id": "c1d2...", "name": "A step breaks the state file", "registered": true}
   ```

   `registered` is `false` when the lake held the same text already. A
   file that breaks a rule answers `{"valid": false, "error": "<reason>"}`.

2. Start a run of it:

   ```bash
   curl -X POST "$TUMULT_DAEMON_URL/api/runs" \
     -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
     -H 'content-type: application/json' \
     -d '{"registry_id": "c1d2...", "vars": {}, "env": "dev"}'
   ```

   ```json
   {"run_id": "8b7e...", "state": "pending_approval", "tier": "T3"}
   ```

   The status is `202`. The definition runs a command and has no
   execution binding, so it is tier T3 and waits for one admin. A T0 run
   answers `{"run_id", "state": "queued"}`.

   ![A run page that waits for approval](../images/3.0/screenshots/run-pending-approval.png)

3. Another admin approves it. `POST /api/runs/8b7e.../approve` with
   `{"note": "ok"}` answers `200` and `"state": "queued"`. Read the run
   with `GET /api/runs/8b7e...`: `run`, its `audit` trail and its
   `approval` (`request`, `decisions`, `cannot_approve`).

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

The status is `201`. The same body again answers `200` with
`"added": false`. A draft counts for DORA once an approver, not you,
activates it with `POST /api/slos/live-state/activate`.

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

The score is worked out from two runs of `database`: `pg-failover`
passed (100) and is critical, so it counts three times; `cache-stampede`
failed (50). (3 x 100 + 50) / 4 = 87.5. The score clears the floor of 70,
yet a failed experiment keeps the verdict at `warn`.

| `verdict` | When |
|---|---|
| `pass` | The score is at the floor or above, the newest run is younger than `max_age_days`, and no experiment failed on its latest run |
| `warn` | The evidence is stale, or an experiment failed on its latest run |
| `fail` | The score is below `min_score`, or the target has no run |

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

The status is `201`, and `secret` is shown this once. An event name the
daemon does not know is a `422` that lists the known names. The webhook
gets the events from now on, not the past ones.

![The Webhooks page](../images/3.0/screenshots/webhooks.png)

## Routes

The web pages that use a route are in the
[Krönika pages](kronika-pages.md) reference.

### Sign-in, users and tokens

| Route | Role | What it does |
|---|---|---|
| `POST /api/auth/login` | viewer | Sign in with `username` and `password`. Needs no token. Sets a session cookie for 12 hours. |
| `POST /api/auth/logout` | viewer | End the session. |
| `POST /api/auth/change-password` | viewer | Change your own password. Ends every session of the user, and every token too, except at the first change of a one-time password, which keeps the tokens. |
| `GET /api/me` | viewer | Who you are: your user name, role and scopes, and whether sign-in is on. |
| `GET /api/users` | admin | The users. |
| `POST /api/users` | admin | Make a user. |
| `POST /api/users/{id}/role` | admin | Change the role of a user. |
| `POST /api/users/{id}/password` | admin | Set a one-time password. Ends every session and token of the user. |
| `POST /api/users/{id}/disable` | admin | Turn a user off or on. You cannot turn off yourself. |
| `POST /api/users/{id}/scopes` | admin | Replace the environment scopes of a user. |
| `GET /api/tokens` | admin | The API tokens, without their secret. |
| `POST /api/tokens` | admin | Make a token. The answer holds its secret once. |
| `POST /api/tokens/{id}/revoke` | admin | Revoke a token. An unknown id is a 404. |

### Runs, approvals and schedules

| Route | Role | What it does |
|---|---|---|
| `GET /api/registry` | viewer | The experiment definitions the run queue can run, newest first. GameDays are not on it. |
| `GET /api/registry/{id}` | viewer | One definition. |
| `POST /api/runs/validate` | operator | Check a definition and register it. Answers its `registry_id`. |
| `POST /api/runs/dry-run` | operator | The plan of a registered definition, with nothing run. Secret values are masked. |
| `POST /api/runs` | operator | Start a run. A T0 run goes in the queue, any other tier waits for approval. A full queue is a 429. |
| `GET /api/runs` | viewer | The runs, newest first. Query: `state`, `limit`, `gameday_id`, `registry_id`. |
| `GET /api/runs/{id}` | viewer | One run with its audit trail, its approval and `cannot_approve`. |
| `GET /api/runs/{id}/audit/verify` | viewer | Check the hash chain of the audit trail of a run. |
| `GET /api/runs/{id}/impact` | viewer | What each probe of a run did, against a forecast without the fault. |
| `POST /api/runs/{id}/stop` | operator | Stop a run. Its rollbacks run. |
| `POST /api/runs/stop-all` | operator | Stop every active run. |
| `GET /api/approvals` | viewer | The runs that wait for approval. |
| `POST /api/runs/{id}/approve` | approver | Approve a run, and start it: one approval is enough. Tier T3 needs the admin role. You cannot approve your own run. |
| `POST /api/runs/{id}/reject` | approver | Reject a run. |
| `POST /api/runs/{id}/break-glass` | admin | Start a waiting run without an approval. |
| `GET /api/events` | viewer | The audit events of every run, newest first. Query: `run_id`, `event`, `limit`, `before`. |
| `GET /api/schedules` | viewer | The schedules. |
| `POST /api/schedules` | operator | Make a schedule. |
| `POST /api/schedules/{id}/enable` | operator | Turn a schedule on or off. |
| `POST /api/schedules/{id}/delete` | operator | Delete a schedule. |
| `GET /api/gamedays` | viewer | The GameDays, newest first. |
| `GET /api/gamedays/{id}` | viewer | One GameDay and its plan. |
| `GET /api/gamedays/{id}/scoreboard` | viewer | The campaigns of one GameDay, newest first, with their score, medal and steps. See [GameDay scores](#gameday-scores). The answer also lists every achievement, earned or not. |
| `GET /api/gamedays/board` | viewer | Every GameDay with its latest and best score and the `sources` of its campaigns, the teams ranked by points, and every achievement a campaign can earn. See [GameDay scores](#gameday-scores). |
| `POST /api/gamedays/validate` | operator | Check a GameDay and its experiments, and register them. |
| `POST /api/gamedays/{id}/runs` | operator | Start a GameDay campaign. A second campaign of the same GameDay while one runs is a 409. |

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
| `GET /api/experiments` | viewer | The runs in the lake, newest first. Query: `range`, `outcome`, `target`, `fault`, `q`, `name`, `slo`. `slo` keeps the runs whose objectives named that SLO, and no manual record. |
| `GET /api/experiments/{id}` | viewer | One run: its spans, logs, metric points and journal. Each entry of `evidence.slos` has `band_at_start`: the band of the test advice of the SLO when the run started, `null` when the run kept none. |
| `GET /api/experiments/windows` | viewer | The start and end of the runs in a time window. Query: `from`, `to`. |
| `GET /api/dimensions` | viewer | The values the filters offer. |
| `POST /api/import/journal` | operator | Store a journal, as `tumult run` does with `TUMULT_DAEMON_URL`. |
| `POST /api/import/gameday` | operator | Store a GameDay that `tumult gameday run` ran, after the journals of its runs, as a campaign of the GameDays page. It joins a GameDay of the same text, or registers it. Answers `imported` (`false` for a campaign the lake has), `gameday_registry_id` and `campaign_id`. Not for a user with environment scopes. |
| `POST /api/roi/imports` | operator | Import the register of information in the body: a report package as a zip, or one table file. Query: `name` (the file name), `lei` (needed for a table file). At most 64 MiB. Answers `outcome` (`created` or `duplicate`), the rows of each template, the warnings and the register in force (`in_force`); a refused file is a 400. Not for a user with environment scopes. See [Import the register of information](../guides/dora-score.md#import-the-register-of-information). |
| `DELETE /api/roi/imports/{id}` | operator | Remove an import of the register of information with each of its rows. Answers the register in force after it (`in_force`); an unknown id is a 404. Not for a user with environment scopes. See [The register in force](../guides/dora-score.md#the-register-in-force). |
| `GET /api/traces` | viewer | The traces. Query: `range`, `service`, `min_duration_ms`, `outcome`. |
| `GET /api/traces/durations` | viewer | Root span durations with p50, p95 and p99. |
| `GET /api/traces/{id}` | viewer | Every span and log of one trace. |
| `GET /api/logs` | viewer | Log records, newest first. Query: `range`, `severity`, `service`, `q`, `limit`. |
| `GET /api/logs/volume` | viewer | Log counts per bucket and severity. |
| `GET /api/metrics` | viewer | The metric definitions of the metrics folder. With none, an empty list and a `notice`. |
| `GET /api/timeseries` | viewer | One metric of the metrics folder as a series. Query: `metric`, `range`, `interval`. |
| `GET /api/metrics/catalog` | viewer | Every raw metric name, with its attribute keys. |
| `GET /api/metrics/query` | viewer | A series of one raw metric. Query: `name`, `group_by`, `range`, `interval`. |
| `GET /api/forecast` | viewer | A forecast of a metric with a band. Query: `metric`, `target`, `env`, `range`, `horizon`. |
| `GET /api/otel/conformance` | viewer | Which naming attributes the spans of each service carry. |
| `GET /api/slo/suggest` | viewer | The SLIs the entry spans or the request histogram of each service propose, each as an SLO to review. Query: `service`, `range` (default `7d`). Scoped to the environments of the caller. Stores nothing. See [SLIs and SLOs](../guides/slis-and-slos.md#let-tumult-propose-slis). |
| `GET /api/slos` | viewer | The newest version of each SLO, with the attainment, the error budget left and the burn rate of its window, and `test_advice`: `{"band", "reason", "budget_left", "burn_rate"}`, with `band` room, care, protect or freeze, and `null` when the window holds no event. Only the SLOs of the environments of the caller. See [Define and follow SLOs in Krönika](../guides/slis-and-slos.md#define-and-follow-slos-in-krönika). |
| `GET /api/slos/{id}` | viewer | One SLO: how it stands with its `test_advice`, its file, the days of its window, its alerts and every version. Each alert has `firing` (`null` when daily counts cannot settle it) and `long_burn_rate`, the burn rate of its long window (`null` with no event or under a day). `unmatched_operations` is `{"operations", "service_valid"}` when the SLO names operations and no event of its window has one, with the valid events of the service with any operation; else `null`. An SLO outside the environments of the caller is a 404. |
| `GET /api/slos/{id}/runs` | viewer | The tests of one SLO: the runs that named it, newest first. Query: `limit` (default 50, at most 500). Each run has `run_id`, `experiment`, `started_at_ns`, `status`, `verdict` (`pass`, `fail` or `no_evidence`), `band_at_start` (`null` when the run kept none), `budget_burned` and `bad_events`. Only the runs of the environments of the caller. An SLO outside the environments of the caller is a 404. See [Follow an SLO](../guides/slis-and-slos.md#follow-an-slo). |
| `POST /api/slo/check` | viewer | The file of the SLO in the body as YAML, or a 400 that names the first rule it breaks. Stores nothing. |
| `POST /api/slos` | operator | Save the SLO in the body as a draft: a 201 when it adds a version, a 200 when the SLO did not change. An SLO that breaks a rule is a 400. |
| `POST /api/slos/{id}/activate` | approver | Activate a draft, so it counts for DORA. The person who saved the draft may not (403). A retired SLO is a 409. |
| `POST /api/slos/{id}/retire` | approver | Retire an SLO: it is no longer counted. Its versions stay. |
| `GET /api/entities` | viewer | The entities that [entity events](../guides/entity-events.md) report. |
| `GET /api/entities/{key}/history` | viewer | The stored rows of one entity. |
| `DELETE /api/entities` | admin | Remove the entities of one environment, with their history. |

### Star Map, scores and risks

| Route | Role | What it does |
|---|---|---|
| `GET /api/starmap` | viewer | The Star Map graph. See [Star Map data](../guides/star-map-data.md). |
| `GET /api/topology` | viewer | The older call graph of services and targets, kept beside the Star Map. Query: `range`. |
| `GET /api/topology/suggest` | operator | The declared topology with the calls it does not declare, as a TOML file to review. Stores nothing. |
| `GET /api/scores` | viewer | The [compliance score](kronika-pages.md#the-scores) of each experiment and target, and `portfolio`, the company score. Query: `range`. |
| `GET /api/scores/tree` | viewer | The compliance score of each unit of `org.yaml`. Query: `node`, `range`. |
| `GET /api/gate/{target}` | viewer | The gate of a target: `pass`, `warn` or `fail`, with reasons. Query: `min_score`, `max_age_days`, `env`, `retest` (`off`, `warn` or `fail`, default `warn`: what an open re-test after a change does to the verdict), `version` (a new version of the target: whether it would ask for a re-test). Blocks `functions`, `dora` (the evidence status of the DORA rows of those functions) and `retest` (`setting`, `state`, `open`, `unknown`, `preview`). See [`tumult gate`](../guides/cli-reference.md#tumult-gate). |
| `GET /api/risks` | viewer | The risk scan: findings, ranked. A re-test after a change that no test answered yet is the finding `retest_after_change`. Query: `env`. |
| `POST /api/risks/{id}/suppress` | operator | Accept a finding for a while. |
| `POST /api/risks/{id}/recommend` | operator | Turn a finding into a registered experiment and an autopilot candidate. |
| `GET /api/posture` | viewer | The resilience score, the risk summary and the top findings. Query: `env`. |
| `GET /api/dr` | viewer | The DR register and the DR tests. See [Disaster recovery](kronika-pages.md#disaster-recovery). |
| `GET /api/changes` | viewer | The recorded changes of services, newest first. Query: `service`, `environment`, `from`, `to` (unix nanoseconds, both included), `limit` (100, at most 1000). `truncated` says more match. |
| `POST /api/changes` | operator | Record a change of a service, such as a new version deployed. See [`tumult change`](../guides/cli-reference.md#tumult-change). |
| `GET /api/dora` | viewer | The DORA score. See [DORA score](../guides/dora-score.md#the-api). |
| `GET /api/dora/{article}` | viewer | The evidence rows behind one article. |
| `GET /api/maturity` | viewer | The maturity level, its pillars and gates. |
| `GET /api/roi/b_06.01.csv` | viewer | The functions of the org file as template B_06.01 of the register of information, as CSV. Query: `lei`. A register the authority would reject is a 409 with the list of `faults`. Not for a user with environment scopes. See [Export template B_06.01](../guides/dora-score.md#export-template-b_0601). |
| `GET /api/roi/imports` | viewer | Each time a register of information was sent, oldest first: import ids, the reference date, the module, the time it was sent and the rows of each template. A file sent again is listed again under the id of its first import. Query: `lei`. Not for a user with environment scopes. |
| `GET /api/roi/reconciliation` | viewer | The register in force of each legal entity set against the external peers its functions reached in the last 7 days. Each peer has its `cover`: `provider`, `own` or `not_in_register`, with the `risk_id` of the finding. Query: `lei`. Not for a user with environment scopes. See [Reconcile the register](../guides/dora-score.md#reconcile-the-register-with-what-tumult-sees). |
| `GET /api/dora/export/catalog` | viewer | The DORA catalogue as Tumult JSON, a file to save. See [Exports for auditors and authorities](../guides/dora-exports.md). |
| `GET /api/dora/export/oscal` | viewer | The DORA catalogue as an OSCAL 1.2.1 catalog, a file to save. Query: `profile` (`core` or `full`) for that profile instead. |
| `GET /api/dora/export/results` | viewer | The DORA view of one legal entity as OSCAL 1.2.1 assessment results, a file to save. Query: `lei`, `profile`, `env`, `year`, as for `GET /api/dora`. |
| `GET /api/dora/export/roi` | viewer | The same file as `GET /api/roi/b_06.01.csv`. Not for a user with environment scopes. |
| `POST /api/org` | admin | Check an org file and put it in force at once. The body is the YAML file. The answer has the counts and the `warnings` of the check. |
| `POST /api/topology` | admin | Check a topology file and put it in place of the declared topology at once. The body is the TOML file of `tumult topology import`. The answer has the counts of `services` and `dependencies`. A caller with environment scopes gets `403`. |

### Incidents

The major ICT-related incidents of a legal entity, from the reports it sent
to its authority. The file formats are in
[Incident files](../schemas/incidents.md).

| Route | Role | What it does |
|---|---|---|
| `POST /api/incidents/import` | operator | Import a file of incident reports. The answer says per incident `created`, `updated` or `duplicate`, and has `warnings`. |
| `GET /api/incidents` | viewer | The incidents of a legal entity, each as its newest reports give it, with its links and its `state`, and the incident `feed`. Query: `lei`, by default the first legal entity of the register. |
| `GET /api/incidents/{lei}/{ref}` | viewer | One incident with its `state` and its `history`: each report, in the order it was sent, with `time_given`. |
| `POST /api/incidents/{lei}/{ref}/links` | operator | Link an incident to a function, service, workload or test. The answer is `{"added", "warnings"}`. |
| `DELETE /api/incidents/{lei}/{ref}/links` | operator | Remove a link. Query: `kind`, `target`. The answer is `{"removed"}`. |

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

An incident the lake does not keep is a `404`.

The `state` of an incident is what the
[DORA score](../guides/dora-score.md#loop-closure) reads of it now, for
every role:

| Key of `state` | Value |
|---|---|
| `closed` | `true` when every linked test passed after the incident was over |
| `tested_before` | `true` when a linked test ran before the incident occurred |
| `late` | A sentence for each report sent, or due, after its deadline |
| `time_not_given` | A sentence for each report that counts as sent after its deadline by a time its file does not give, so it is not called late |

`state` is `null` for an incident the score does not read, and
`not_scored` says why. In the `history`, `time_given` is `false` for a
report whose file gives only the latest time it was sent by.

The `feed` of the list has `connected`, the `reason` when it is not, and
the `last_import` of the legal entity: its time, user, format, period and
number of incidents. `state` and `feed` are `null` for a legal entity
that is not in the register.

### Performance and authoring

| Route | Role | What it does |
|---|---|---|
| `GET /api/perf` | viewer | The targets with runs in a range. Query: `range`. |
| `GET /api/perf/{target}` | viewer | The performance verdict of a target between two versions. |
| `GET /api/perf/{target}/version` | viewer | Which version of a target served a window of at most 24 hours. Query: `env`, `namespace`, `from_ns`, `to_ns`. |
| `POST /api/perf/{target}/verdicts` | operator | Work out the verdict and store it. It takes the query of the read. |
| `GET /api/authoring/catalog` | viewer | The fault catalog of the plugins. |
| `POST /api/authoring/scaffold` | viewer | Write an experiment from a catalog action. Stores nothing. |
| `POST /api/ask` | viewer | Answer a question with SQL. See [Ask](kronika-pages.md#ask). |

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
| `POST /api/reports/v2/generate` | operator | Make a compliance report. See [Reports](kronika-pages.md#reports). |
| `GET /api/reports/v2/{id}/pdf` | viewer | The PDF of a report. |
| `GET /api/reports/v2/{id}/html` | viewer | The HTML of a report. |
| `GET /api/reports` | viewer | The quick digests, newest first. |
| `POST /api/reports/generate` | operator | Make a digest of one metric. Body: `{"metric": "<name>"}`. |
| `GET /api/reports/{name}` | viewer | One digest, by its file name. |
| `GET /report` | viewer | A digest of one metric of the metrics folder, made now. Query: `metric`. |

A user with environment scopes sees only the reports and digests made for
environments inside those scopes. A report or digest made by a user with no
scopes, a scheduled digest among them, covers every environment, so a
scoped user does not see it: its link is a 404.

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

The OTLP routes (`/v1/traces`, `/v1/metrics` and `/v1/logs`) take the
ingest token, not a user token. See
[Observability setup](../guides/observability-setup.md#send-your-services-to-the-daemon).

## Request bodies

The bodies of the write routes. A field with `?` may be left out.

### Users and tokens

| Route | Body |
|---|---|
| `POST /api/auth/login` | `{"username", "password"}` |
| `POST /api/auth/change-password` | `{"current_password", "new_password"}` |
| `POST /api/users` | `{"username", "password"?, "role", "env_scopes"?}`. The role is `viewer`, `operator`, `approver` or `admin`. Without a password, the answer holds a one-time password. The new user must change it at the first sign-in. |
| `POST /api/users/{id}/role` | `{"role"}` |
| `POST /api/users/{id}/password` | `{"password"}`, 12 characters or more |
| `POST /api/users/{id}/disable` | `{"disabled": true}`, or `false` to turn the user on again |
| `POST /api/users/{id}/scopes` | `{"environments": ["staging"]}`. An empty list means every environment. |
| `POST /api/tokens` | `{"name", "user_id"?, "expires_at_ns"?}`. By default the token is yours and does not expire. |

`POST /api/users` and `POST /api/users/{id}/scopes` both take the scopes as
`env_scopes` or as `environments`.

### Runs and approvals

| Route | Body |
|---|---|
| `POST /api/runs/validate` | `{"toon", "vars"?}`: the definition as TOON text, and values for its placeholders |
| `POST /api/runs/dry-run` | `{"registry_id", "vars"?, "env"?, "target"?}` |
| `POST /api/runs` | `{"registry_id", "vars"?, "env"?, "target"?, "execution_hash"?}`. `env` is `dev` by default. `execution_hash` is the preview token of the dry run: when the inputs changed since, the run is a 409. |
| `POST /api/runs/{id}/approve` | `{"note"?}`. Any other field is a 422. |
| `POST /api/runs/{id}/reject` | `{"note"?}`. Any other field is a 422. |
| `POST /api/runs/{id}/break-glass` | `{"justification"}`, 10 characters or more |
| `POST /api/runs/{id}/stop`, `POST /api/runs/stop-all` | none |
| `POST /api/schedules` | `{"name", "registry_id", "interval_s", "vars"?, "env"?, "target"?}`. `interval_s` is 60 or more. |
| `POST /api/schedules/{id}/enable` | `{"enabled": true}` or `false` |
| `POST /api/gamedays/validate` | `{"toon", "experiments"?}`: the GameDay as TOON text, and the TOON text of each experiment it names, by the path the GameDay uses |
| `POST /api/gamedays/{id}/runs` | `{"env"?}`, `dev` by default |
| `POST /api/import/journal` | `{"journal", "experiment"?}`: the journal as JSON, and its definition |
| `POST /api/import/gameday` | `{"toon", "experiments", "campaign"}`: the GameDay and its experiments as for `POST /api/gamedays/validate`, and what ran: `{"id", "started_at_ns", "ended_at_ns", "stopped"?, "load_impact_tolerance"?, "runs"}`, with `id` the id of the GameDay journal and each run `{"experiment_id", "status", "started_at_ns", "ended_at_ns"}` in the order of the GameDay |

A definition whose objective names a retired SLO, or an SLO the lake does
not keep, is refused before anything is registered or queued. Validate and
the dry run answer `valid: false` with the reason. `POST /api/runs` and
`POST /api/gamedays/validate` answer `400`. See
[which runs take an SLO](../guides/slis-and-slos.md#which-runs-take-an-slo).

One person approves a run. The request of a run, in `GET /api/runs/{id}` and
in each row of `GET /api/approvals`, says which role with `approver_role`:
`admin` for tier T3, else `approver`. `quorum_required` is 1, and a run that
ended before version 3.1.2 may show 2. Read
[Runs and approvals](../architecture/runs-and-approvals.md) for the tiers,
what can hold a T3 approval and when no approval can release a run.

| Answer of `approve` | Why |
|---|---|
| 200, `"state": "queued"` | The run starts. |
| 403 | You asked for the run, you lack the role or the environment, or the run has no execution binding and your access has environment scopes. Nothing is recorded. |
| 409 | The run does not wait for approval, or its request changed or expired. |
| 422 with `rule` and `reason` | A rule of a tier T3 run holds it. The run keeps waiting. |
| 422 without a `rule` | The autopilot policy file of the daemon did not load, so no T3 run can be approved. |
| 429 | The run queue is full. Approve again later. |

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
| `POST /api/risks/{id}/suppress` | `{"reason", "expires_in_days"?}` |
| `POST /api/risks/{id}/recommend` | none. The answer holds the experiment it registered and, when the daemon has an autopilot policy, the decision of the gate. A finding no experiment fits is a 422. |
| `POST /api/changes` | `{"service", "version", "source", "environment"?, "previous_version"?, "changed_at_ns"?, "reference"?, "substantive"?, "by"?}`. `source` is `ci`, `deploy`, `manual` or `webhook`. `changed_at_ns` is when the change went live, the time of the request by default. `substantive` is `true` or `false`; left out, the house rule decides. Any other field is a 422. The answer is the stored change with its `id`, `recorded_by` and `recorded_at_ns`. |
| `POST /api/slos`, `POST /api/slo/check` | The SLO file as JSON, with the keys of [the SLO file](../guides/slis-and-slos.md#the-slo-file). Any other key is a 400. |
| `POST /api/slos/{id}/activate`, `POST /api/slos/{id}/retire` | none. The answer is `{"id", "version", "status", "added"}`. |
| `POST /api/reports/v2/generate` | `{"type", ...}`. The fields of each type are in [Reports](kronika-pages.md#reports). |
| `POST /api/webhooks` | `{"name", "url", "events"?}`. An empty `events` sends every event. |
| `POST /api/webhooks/{id}/enable` | `{"enabled": true}` or `false` |

While the daemon has no user, the writes of manual records, risks and
changes name who acts: `by`, `reviewer`, `added_by`, or `actor` on a
suppress. With users, the user of the token acts.

## What a webhook sends

A webhook gets one signed JSON `POST` for each run event. The body, the
event names, how to check the signature, the retries and the address rule
are in [Webhooks](../operate/daemon-settings.md#webhooks).

## Next

- [Krönika pages](kronika-pages.md): which page calls which route.
- [Runs and approvals](../architecture/runs-and-approvals.md): tiers,
  approvals and roles.
- [Daemon settings and health](../operate/daemon-settings.md): the settings
  of the daemon.
