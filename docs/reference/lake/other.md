---
title: Analysis, access and the schema
parent: Lake column reference
grand_parent: Reference
nav_order: 7
summary: "The columns of performance verdicts, forecasts, the autopilot, accepted risks, users, tokens, sessions and the schema version"
---

# Analysis, access and the schema

What Tumult works out from the evidence, who may sign in, and which schema the lake has.

![Users with their tokens, sessions and environment scopes, the autopilot decisions with their events, and the schema ledger](../../images/3.0/diagrams/erd-lake-access.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `perf_verdicts`

One row per performance verdict: one probe of a target, compared between two versions. A new verdict adds a row. The same evidence again adds none.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `target` | `VARCHAR` | no | The target compared. | `checkout` |
| `probe` | `VARCHAR` | no | The series compared, probe_samples.probe_name. | `load.latency_p95_ms` |
| `baseline_version` | `VARCHAR` | no | The version compared against. | `1.4.0` |
| `candidate_version` | `VARCHAR` | no | The new version. | `1.5.0` |
| `quantile` | `VARCHAR` | no | The quantile the verdict is on: p50, p95 or p99. | `p95` |
| `baseline_n` | `BIGINT` | no | How many samples the baseline had. | `120` |
| `candidate_n` | `BIGINT` | no | How many samples the candidate had. | `118` |
| `baseline_p50` | `DOUBLE` | yes | The median of the baseline, in the unit of the samples. NULL with no samples. | `40.0` |
| `baseline_p95` | `DOUBLE` | yes | The 95th percentile of the baseline. | `180.0` |
| `baseline_p99` | `DOUBLE` | yes | The 99th percentile of the baseline. | `260.0` |
| `candidate_p50` | `DOUBLE` | yes | The median of the candidate. | `42.0` |
| `candidate_p95` | `DOUBLE` | yes | The 95th percentile of the candidate. | `230.0` |
| `candidate_p99` | `DOUBLE` | yes | The 99th percentile of the candidate. | `300.0` |
| `delta` | `DOUBLE` | yes | Candidate minus baseline at the quantile, in the unit of the samples. | `50.0` |
| `delta_pct` | `DOUBLE` | yes | delta as a percent of the baseline. | `27.8` |
| `ci_low` | `DOUBLE` | yes | The low end of the bootstrap interval on delta. NULL when there were too few samples. | `31.0` |
| `ci_high` | `DOUBLE` | yes | The high end of the bootstrap interval on delta. | `70.0` |
| `confidence` | `DOUBLE` | no | The confidence level of the interval. | `0.95` |
| `margin` | `DOUBLE` | no | The noise band, in the unit of the samples. A change inside it counts as unchanged. | `9.0` |
| `verdict` | `VARCHAR` | no | improved, unchanged, regressed or inconclusive. | `regressed` |
| `reasons` | `JSON` | no | Why the verdict is what it is, as a JSON array of sentences. | `["p95 difference interval lies above the margin"]` |
| `computed_at_ns` | `BIGINT` | no | When the verdict was made, in ns since 1970 UTC. | `1767225700000000000` |
| `envs` | `JSON` | yes | The environments the samples came from, as a JSON array. NULL when every environment was read. | `["prod"]` |

## `forecasts`

One row per forecast of a series, with what made it. Rows are not changed. Rows older than 30 days are deleted.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `series_key` | `VARCHAR` | no | The series, as a JSON array of the metric, the target and the environments. | `["mttr","checkout",["prod"]]` |
| `model` | `VARCHAR` | no | The model family, such as holt-winters. | `holt-winters` |
| `model_version` | `VARCHAR` | no | The version of the model. | `3.1.1` |
| `weights_hash` | `VARCHAR` | no | The hash of the weights of the model. none for a model with no weights. | `none` |
| `context_start_ns` | `BIGINT` | no | The start of the history the model read, in ns since 1970 UTC. | `1767139200000000000` |
| `context_end_ns` | `BIGINT` | no | The end of that history, in ns since 1970 UTC. | `1767225600000000000` |
| `context_points` | `BIGINT` | no | How many points of the history had a value. | `24` |
| `insufficient_history` | `BOOLEAN` | no | True when the model had fewer than 8 points. The band is then a guess. | `false` |
| `horizon` | `BIGINT` | no | How many steps ahead the forecast goes. | `12` |
| `step_ns` | `BIGINT` | no | The length of one step, in ns. | `3600000000000` |
| `quantile_levels` | `DOUBLE[]` | no | The quantile levels of the band. | `[0.1, 0.5, 0.9]` |
| `quantiles` | `DOUBLE[][]` | no | The values, one list per step, one value per level. NULL is a gap. | `[[1.2, 1.5, 1.9], ...]` |
| `created_at_ns` | `BIGINT` | no | When the forecast was made, in ns since 1970 UTC. | `1767225600000000000` |
| `degenerate_band` | `BOOLEAN` | yes | True when the band of the model was too narrow and was widened to a floor. The width is then not measured. Default `false`. | `false` |

## `autopilot_decisions`

One row per decision of the autopilot on a fault to inject. Rows are written before the decision acts and are never changed.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the decision. | `d-1` |
| `decided_at_ns` | `BIGINT` | no | When it decided, in ns since 1970 UTC. | `1767225600000000000` |
| `trigger` | `VARCHAR` | no | What started it: staleness, broken_control, manual, change_event or risk. | `staleness` |
| `service_id` | `VARCHAR` | no | The service the fault would target. | `svc:db` |
| `tier` | `VARCHAR` | yes | The tier of the service, when the topology names one. | `data` |
| `plugin` | `VARCHAR` | no | The plugin of the fault action. | `tumult-db` |
| `action` | `VARCHAR` | no | The fault action. | `kill-primary` |
| `article_id` | `VARCHAR` | no | The article the test would give evidence for. For a risk trigger, the id of the risk. | `compliance:DORA/Art. 25` |
| `score` | `DOUBLE` | no | The score of the recommendation: the product of its factors. | `1.5` |
| `reasons` | `JSON` | no | One reason per factor of the score, as a JSON array. | `["seeded"]` |
| `confidence` | `VARCHAR` | no | high or directional. Only high may act alone. | `high` |
| `playbook` | `VARCHAR` | yes | The experiment file of the playbook. NULL with no playbook. | `NULL` |
| `validator` | `JSON` | no | What the check of the experiment found, as JSON: hollow, blockers and enactable. | `{"hollow": false, "blockers": [], "enactable": true}` |
| `verdict` | `VARCHAR` | no | What the gate decided: enact, downgrade, propose or veto. | `propose` |
| `gate_rules` | `JSON` | no | The rules of the policy the gate read, as a JSON array. | `[]` |
| `gate_detail` | `JSON` | no | Why the gate decided so, as JSON: the reasons, or the rule that vetoed. | `{}` |
| `policy_hash` | `VARCHAR` | no | The SHA-256 of the policy text, so the decision can be made again. | `test-hash` |
| `autonomy_score` | `DOUBLE` | yes | The share of earlier runs of this kind of fault that ended clean. NULL when there were none. | `NULL` |

## `autopilot_events`

One row per thing that happened to a decision after it was made.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `decision_id` | `VARCHAR` | no | The decision, autopilot_decisions.id. | `d-1` |
| `at_ns` | `BIGINT` | no | When it happened, in ns since 1970 UTC. | `1767225700000000000` |
| `kind` | `VARCHAR` | no | What happened, such as run_started, run_completed, run_failed, human_approved, human_denied, re_gate_passed or re_gate_refused. | `human_approved` |
| `detail` | `JSON` | no | More about it, as JSON. | `{"detail": null, "rules_evaluated": []}` |

## `autopilot_change_events`

One row per change of a service the autopilot was told of, such as a deploy. The next pass treats the evidence of the service as old.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `service_id` | `VARCHAR` | no | The service that changed. | `db` |
| `at_ns` | `BIGINT` | no | When it was told, in ns since 1970 UTC. | `1767225600000000000` |
| `source` | `VARCHAR` | no | What kind of change it was. | `deploy` |
| `detail` | `VARCHAR` | yes | More about the change. | `v2 rollout` |

## `risk_suppressions`

One row per time an operator accepted a finding of the passive scan, for a while or for good, or put a suggested test from alerts away. Rows are only added, and each holds the hash of the row before it for the same finding.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the row. | `s1` |
| `risk_id` | `VARCHAR` | no | The id the scanner gives the finding, or the one of a suggestion, which starts with `sug-`. | `r_abc` |
| `reason` | `VARCHAR` | no | Why the operator accepted it. | `accepted until Q1` |
| `actor` | `VARCHAR` | no | The user who accepted it. | `op` |
| `at_ns` | `BIGINT` | no | When, in ns since 1970 UTC. | `1767225600000000000` |
| `expires_at_ns` | `BIGINT` | yes | When the acceptance ends, in ns since 1970 UTC. NULL for no end. | `NULL` |
| `prev_hash` | `VARCHAR` | yes | The new_hash of the row before it for the same finding. NULL on the first. | `NULL` |
| `new_hash` | `VARCHAR` | no | The SHA-256 of this row and prev_hash, as hex. | `5e1a...77b0` |

## `users`

One row per user of Krönika.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the user, a UUID. The first user of an old lake has the id legacy. | `user-seed` |
| `username` | `VARCHAR` | no | The name the user signs in with. No two users share one. | `alice` |
| `password_hash` | `VARCHAR` | no | The argon2id hash of the password. The password is never stored. ! can never match. | `$argon2id$v=19$seed` |
| `role` | `VARCHAR` | no | viewer, operator, approver or admin. | `admin` |
| `must_change` | `BOOLEAN` | no | True when the user must set a new password at the next sign in. | `false` |
| `disabled` | `BOOLEAN` | no | True when the user may not sign in. | `false` |
| `created_at_ns` | `BIGINT` | no | When the user was made, in ns since 1970 UTC. | `1767225500000000000` |

## `user_env_scopes`

One row per environment a user may see. A user with no rows may see every environment.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `user_id` | `VARCHAR` | no | The user, users.id. | `user-seed-2` |
| `environment` | `VARCHAR` | no | An environment the user may see. | `staging` |

## `tokens`

One row per token, for the API, for MCP or for alerts. The token is never stored, only its hash.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the token, a UUID. It is used to revoke the token. | `token-seed` |
| `user_id` | `VARCHAR` | no | The user the token acts as, users.id. | `user-seed` |
| `name` | `VARCHAR` | no | A label for the token. | `deploy script` |
| `token_hash` | `VARCHAR` | no | The SHA-256 of the token, as hex. A token is kro_ and 64 hex characters. | `token-hash` |
| `created_at_ns` | `BIGINT` | no | When the token was made, in ns since 1970 UTC. | `1767225500000000000` |
| `last_used_at_ns` | `BIGINT` | yes | When the token was last used, in ns since 1970 UTC. | `NULL` |
| `revoked` | `BOOLEAN` | no | True when the token was revoked. | `false` |
| `expires_at_ns` | `BIGINT` | yes | When the token stops working, in ns since 1970 UTC. NULL for never. | `NULL` |
| `kind` | `VARCHAR` | yes | `api`: the token opens the API. `mcp`: it names its user to the MCP server. In the API it opens only `GET /api/mcp/principal`, the reads an agent has, and the routes that make a draft, check a run and ask for one. It cannot approve, reject or stop a run. `alerts`: it only sends the alerts of one environment. `api` on the rows stored before schema v35. Default `'api'`. | `api` |
| `environment` | `VARCHAR` | yes | The one environment of a token for alerts. NULL for every other kind. | `NULL` |

## `sessions`

One row per browser session. The session id in the cookie is never stored, only its hash.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id_hash` | `VARCHAR` | no | The SHA-256 of the session id, as hex. | `session-hash` |
| `user_id` | `VARCHAR` | no | The user of the session, users.id. | `user-seed` |
| `created_at_ns` | `BIGINT` | no | When the session started, in ns since 1970 UTC. | `1767225500000000000` |
| `expires_at_ns` | `BIGINT` | no | When the session ends, in ns since 1970 UTC. | `1767311900000000000` |

## `schema_meta`

One row per setting of the lake. Today the only key is version, the schema version. Every build reads it, older builds too.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `key` | `VARCHAR` | no | The name of the setting. | `version` |
| `value` | `BIGINT` | no | Its value. | `34` |

## `schema_ledger`

One row per schema step that ran on this lake, from step 26 on.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `step` | `BIGINT` | no | The number of the step. The lake is at that schema version once it ran. | `34` |
| `name` | `VARCHAR` | no | The name of the step. | `slo band at start` |
| `checksum` | `VARCHAR` | no | The SHA-256 of the SQL of the step, as hex. An open refuses a lake whose step ran other SQL. | `c0ffee...1234` |
| `applied_at_ns` | `BIGINT` | no | When the step ran, in ns since 1970 UTC. | `1767225600000000000` |
| `tumult_version` | `VARCHAR` | no | The Tumult that ran it. | `3.1.1` |

<!-- lake-columns: end -->
