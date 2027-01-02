---
title: A run and its evidence
parent: Lake column reference
grand_parent: Reference
nav_order: 1
summary: "The columns of a run, its steps, probe samples, objectives, load tests, graph and AI agent tests"
---

# A run and its evidence

A run of `tumult run` or of the daemon lands in these tables. They link by `experiment_id`.

![The tables of a run: experiments with its steps, probe samples, verdicts and load results, the spans of its trace and its node in the graph](../../images/3.0/diagrams/erd-lake-runs.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `experiments`

One row per run of an experiment, from its journal.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The id of the run. Every other table of a run links to it. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `title` | `VARCHAR` | no | The title of the experiment. | `Lake tour` |
| `status` | `VARCHAR` | no | How the run ended: completed, deviated, aborted, failed, interrupted or halted. | `completed` |
| `started_at_ns` | `BIGINT` | no | When the run started, in ns since 1970 UTC. | `1797611217688391000` |
| `ended_at_ns` | `BIGINT` | no | When the run ended, in ns since 1970 UTC. | `1797611218694391000` |
| `duration_ms` | `UBIGINT` | no | How long the run took, in ms. | `1006` |
| `method_step_count` | `BIGINT` | no | The number of method steps that ran. | `1` |
| `rollback_count` | `BIGINT` | no | The number of rollback steps that ran. | `0` |
| `hypothesis_before_met` | `BOOLEAN` | yes | Whether the steady state held before the method. NULL when the run had no hypothesis. | `true` |
| `hypothesis_after_met` | `BOOLEAN` | yes | Whether the steady state held after the method. NULL when that check did not run. | `true` |
| `estimate_accuracy` | `DOUBLE` | yes | 1.0 when the estimate of the run named the outcome it measured, else 0.0. NULL when the experiment has no estimate, and when the run has no such outcome. | `1.0` |
| `resilience_score` | `DOUBLE` | yes | The score of the run: 1.0 when it completed, 0.0 when it did not. NULL when the experiment has no estimate. | `1.0` |
| `test_kind` | `VARCHAR` | yes | The kind of test: chaos, performance, robustness, dr or security. | `dr` |
| `rto_target_s` | `DOUBLE` | yes | The recovery time objective of the run, in seconds. | `5.0` |
| `rpo_target_s` | `DOUBLE` | yes | The recovery point objective of the run, in seconds of data loss. | `NULL` |
| `rto_measured_s` | `DOUBLE` | yes | The recovery time the run measured, in seconds. NULL when it saw no outage or did not recover. | `NULL` |
| `rpo_measured_s` | `DOUBLE` | yes | The seconds of written data the run lost, as the rpo objective read it back. NULL when no such objective ran. | `NULL` |
| `target_version` | `VARCHAR` | yes | The version of the target the run recorded. | `1.5.1` |
| `version_source` | `VARCHAR` | yes | Where the version came from: declared, observed or mixed. | `declared` |
| `version_shares` | `VARCHAR` | yes | When the telemetry named more than one version: a JSON list of each version and its requests, most served first. | `[{"version":"1.5.1","requests":60},{"version":"1.6.0","requests":40}]` |
| `impact_observed` | `BOOLEAN` | yes | Whether a steady state probe failed after the method started, so the run saw an outage. | `false` |
| `outage_started_at_ns` | `BIGINT` | yes | When the first failing probe sample after the method started, in ns since 1970 UTC. NULL when the run saw no outage. | `NULL` |
| `recovered_at_ns` | `BIGINT` | yes | When the first passing sample after the last failure started, in ns since 1970 UTC. NULL when there was no outage or no full recovery. | `NULL` |
| `mttr_s` | `DOUBLE` | yes | The time to recovery, in seconds, from the outage seen to the recovery seen. | `NULL` |
| `dora_scenarios` | `VARCHAR` | yes | The plan scenarios of RTS 2024/1774 the run tests, as a JSON list of ids. NULL when it names none. | `["power_outage"]` |
| `requested_by` | `VARCHAR` | yes | Who asked the daemon for the run. NULL on a run the daemon did not run, and on rows stored before schema v36. | `olga` |
| `approved_by` | `VARCHAR` | yes | Who approved the run. The same name as requested_by when the person who asked approved it, outside production. NULL when it needed no approval, and when an admin started it by break-glass. | `root` |
| `break_glass_by` | `VARCHAR` | yes | The admin who started the run without an approval. | `NULL` |
| `planned_outages` | `VARCHAR` | yes | What each guard with back_within_s measured, as a JSON list: the guard, how long it gave the target, and after how many seconds it was down and back. NULL when no guard waited for an outage, and on rows stored before schema v43. | `[{"guard":"db-guard","allowed_s":10.0,"down_after_s":1.0,"back_after_s":5.1}]` |
| `looks` | `VARCHAR` | yes | Where each check that ran looked from, as a JSON list: the step, its layer (black, grey, white or none), and by when the test itself said it. A check without a layer did not say it. An empty list when no check ran. NULL for a run of a Tumult older than 3.2.0, and on rows stored before schema v44. | `[{"step":"checkout-answers","layer":"black"},{"step":"my-script"}]` |

## `activity_results`

One row per step of a run: a probe of the hypothesis, an action of the method, or a rollback.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The run the step belongs to. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `name` | `VARCHAR` | no | The name of the step. | `restart` |
| `activity_type` | `VARCHAR` | no | The kind of step: action or probe. | `action` |
| `status` | `VARCHAR` | no | How the step ended: succeeded, failed or skipped. | `succeeded` |
| `started_at_ns` | `BIGINT` | no | When the step started, in ns since 1970 UTC. | `1797611217689000000` |
| `duration_ms` | `UBIGINT` | no | How long the step took, in ms. | `1001` |
| `output` | `VARCHAR` | yes | What the step printed or returned. | `ok` |
| `error` | `VARCHAR` | yes | The error of a failed step. NULL when it did not fail. | `NULL` |
| `phase` | `VARCHAR` | no | Where the step ran: hypothesis_before, method, hypothesis_after or rollback. | `method` |

## `probe_samples`

One row per raw reading of a probe, or per window of a load test.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The run the sample belongs to. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `probe_name` | `VARCHAR` | no | The name of the probe, or of a load series such as load.latency_p95_ms. | `answers` |
| `phase` | `VARCHAR` | no | When the sample was taken: baseline, during or post. | `during` |
| `ts_ns` | `BIGINT` | no | When the sample started, in ns since 1970 UTC. | `1797611217700000000` |
| `value` | `DOUBLE` | no | For a probe, how long it ran, in ms. For a load series, the value of the window. | `1.0` |
| `ok` | `BOOLEAN` | no | Whether the sample was within tolerance. For a load window, whether no request failed. | `true` |
| `reading` | `DOUBLE` | yes | The number the probe printed, when its tolerance reads a number or a range. NULL for other probes and for load windows. | `NULL` |

## `nfr_verdicts`

One row per objective of a run, with what the run measured and the verdict.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The run the objective was checked on. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `nfr_id` | `VARCHAR` | no | The id of the objective, unique in its experiment. | `rto` |
| `kind` | `VARCHAR` | no | What the objective limits: latency, availability, throughput, error_rate, rto, rpo, capacity, recovery or data_integrity. | `rto` |
| `metric` | `VARCHAR` | no | The measurement the objective reads. | `recovery.mttr_s` |
| `operator` | `VARCHAR` | no | How the measurement is compared with the threshold: lte, gte or eq. | `lte` |
| `threshold` | `DOUBLE` | no | The value the measurement is compared with. | `5.0` |
| `observed` | `DOUBLE` | yes | The value the run measured. NULL when the metric was not measured. | `NULL` |
| `state` | `VARCHAR` | no | The verdict: met, breached or inconclusive. | `inconclusive` |
| `margin` | `DOUBLE` | yes | The headroom: positive when met, negative when breached. NULL when inconclusive or not recovered. | `NULL` |
| `criticality` | `VARCHAR` | no | How much a breach matters: blocking, major or minor. | `major` |
| `recovered` | `BOOLEAN` | yes | For a recovery objective, whether the run recovered while it watched. NULL for other objectives. | `NULL` |
| `reason` | `VARCHAR` | yes | Why the verdict is what it is, when the numbers do not say. | `no outage observed` |
| `slo_id` | `VARCHAR` | yes | The SLO the objective checks. NULL when it names none. | `NULL` |

## `load_results`

One row per load test of a run: what the load tool measured and how the plan ran.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The run the load test belongs to. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `tool` | `VARCHAR` | no | The load tool: k6, jmeter or oha. | `oha` |
| `started_at_ns` | `BIGINT` | no | When the load started, in ns since 1970 UTC. | `1797611217700000000` |
| `ended_at_ns` | `BIGINT` | no | When the load ended, in ns since 1970 UTC. | `1797611247700000000` |
| `duration_s` | `DOUBLE` | no | How long the load ran, in seconds. | `30.0` |
| `vus` | `INTEGER` | no | The virtual users of the load tool. | `4` |
| `throughput_rps` | `DOUBLE` | no | Requests per second. | `120.5` |
| `latency_p50_ms` | `DOUBLE` | no | The median latency, in ms. | `12.0` |
| `latency_p95_ms` | `DOUBLE` | no | The 95th percentile latency, in ms. | `48.0` |
| `latency_p99_ms` | `DOUBLE` | no | The 99th percentile latency, in ms. | `95.0` |
| `error_rate` | `DOUBLE` | no | The share of requests that failed, from 0.0 to 1.0. | `0.0` |
| `total_requests` | `UBIGINT` | no | The number of requests the tool counted. | `3615` |
| `thresholds_met` | `BOOLEAN` | no | Whether every threshold of the load held. | `true` |
| `aborted` | `BOOLEAN` | yes | Whether a halt or an interrupt ended the load. | `false` |
| `truncated` | `BOOLEAN` | yes | Whether fewer windows ran than the plan called for. Always false for a tool that does not count windows. | `false` |
| `planned_windows` | `INTEGER` | yes | The windows the plan called for. NULL for a tool that does not count windows. | `6` |
| `completed_windows` | `INTEGER` | yes | The windows that ran to their end. NULL for a tool that does not count windows. | `6` |
| `unanswered_windows` | `INTEGER` | yes | The windows in which no request was answered. | `0` |
| `lost_to_unanswered` | `INTEGER` | yes | The windows that never ran because an unanswered window before them still waited for its requests. | `0` |
| `sampled_duration_s` | `DOUBLE` | yes | The time the streamed windows cover, in seconds. NULL when the tool streamed none. | `30.0` |
| `requests_sent` | `BIGINT` | yes | The requests sent. NULL when the tool does not say. | `3615` |
| `requests_ok` | `BIGINT` | yes | The requests answered with a 2xx or 3xx status. | `3615` |
| `requests_timed_out` | `BIGINT` | yes | The requests never answered within the request timeout. | `0` |
| `requests_transport` | `BIGINT` | yes | The requests that failed in transport for another reason, such as refused or reset. | `0` |
| `requests_http_4xx` | `BIGINT` | yes | The requests answered with a 4xx status. | `0` |
| `requests_http_5xx` | `BIGINT` | yes | The requests answered with a 5xx status. | `0` |
| `requests_http_other` | `BIGINT` | yes | The requests answered with a status outside 200 to 599. | `0` |
| `requests_unclassified` | `BIGINT` | yes | The requests that failed in a way the tool does not say. | `0` |
| `censored_windows` | `INTEGER` | yes | The windows whose p99 fell among the requests that timed out. | `0` |

## `graph_nodes`

One row per node of the ChaosGraph, such as an experiment, a run, a fault or a service.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The stable id of the node, such as `exp:` and the title, `run:` and the run id, or `fault:` and the plugin and function. | `run:b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `kind` | `VARCHAR` | no | The kind of node, such as experiment, fault, service, journal, deviation, compliance_article, coverage_gap, fault_domain, recommendation, org_unit, ict_entity, system, component, workload, external or slo. | `journal` |
| `label` | `VARCHAR` | no | A short name to show. A run node shows its status. | `completed` |
| `attrs` | `JSON` | yes | More facts about the node, as JSON. | `{"status":"completed","started_at_ns":1797611217688391000,"duration_ms":1006,...}` |

## `graph_edges`

One row per edge of the ChaosGraph: a link from one node to another, written by one run.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `src` | `VARCHAR` | no | The id of the node the edge starts at. | `exp:Lake tour` |
| `rel` | `VARCHAR` | no | The relation, such as targets, injects, yielded, observed_on, exhibited, evidences, maps_to_compliance, gap_in, depends_on, caused_by, enacted, owns, implements, runs_on or measures. | `yielded` |
| `dst` | `VARCHAR` | no | The id of the node the edge ends at. | `run:b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `run_id` | `VARCHAR` | no | The run that wrote the edge. A fixed id such as `__coverage_gaps__` or `__topology__` for edges no run wrote. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `ts` | `BIGINT` | no | When the run that wrote the edge started, in ns since 1970 UTC. 0 for coverage gap edges. | `1797611217688391000` |
| `attrs` | `JSON` | yes | More facts about the edge, as JSON, such as the strength of an evidences edge. | `{}` |

## `topology_services`

One row per service that one source of the declared topology declares. A service of two sources has two rows, and one node in graph_nodes.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `source` | `VARCHAR` | no | Who declares it: file for an import that names no source, else the name the import gave. | `team-shop` |
| `service` | `VARCHAR` | no | The name of the service. Its node is `svc:` and this name. | `checkout` |
| `owner` | `VARCHAR` | yes | The owner this source names. NULL when it names none. | `team-shop` |
| `tier` | `VARCHAR` | yes | The tier this source names. NULL when it names none. | `service` |
| `position` | `BIGINT` | no | The place of the service in the file of the source. | `0` |
| `imported_at_ns` | `BIGINT` | yes | When the source was imported last, in ns since 1970 UTC. NULL for an import before 3.1.4. | `1798383845000000000` |

## `topology_dependencies`

One row per dependency that one source of the declared topology declares. It is one depends_on edge in graph_edges, whatever the number of its sources.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `source` | `VARCHAR` | no | Who declares it, as in topology_services. | `team-shop` |
| `service` | `VARCHAR` | no | The service that needs the other one. | `checkout` |
| `depends_on` | `VARCHAR` | no | The service it needs. | `ledger` |
| `position` | `BIGINT` | no | The place of the dependency in the file of the source. | `0` |
| `imported_at_ns` | `BIGINT` | yes | When the source was imported last, in ns since 1970 UTC. NULL for an import before 3.1.4. | `1798383845000000000` |

## `agentic_runs`

One row per run of an AI agent test.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The id of the agent test run. | `agentic-run-1` |
| `experiment_id` | `VARCHAR` | no | The experiment id of its journal. | `agentic-exp-1` |
| `target_type` | `VARCHAR` | no | The kind of target the test ran against. | `http` |
| `scenario` | `VARCHAR` | no | The first scenario of the run. | `malformed-json-recovery` |
| `resilience_score` | `DOUBLE` | no | The severity of the contracts that passed divided by the severity of all contracts. 1.0 when there are none. | `0.0` |
| `trace_id` | `VARCHAR` | yes | The trace id of the run. NULL when it has none. | `trace-agentic-1` |
| `replay_id` | `VARCHAR` | yes | The id of the replay the run used. NULL when none. | `replay-agentic-1` |

## `agentic_contract_outcomes`

One row per contract an agent test run checked.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The agent test run, as in agentic_runs. | `agentic-run-1` |
| `scenario` | `VARCHAR` | no | The scenario the contract was checked in. | `malformed-json-recovery` |
| `contract_type` | `VARCHAR` | no | The contract, such as valid_json, max_latency, retry_budget, max_tool_calls, max_token_usage, fallback_used, graceful_error, required_citation, no_pii or no_secret_leakage. | `valid_json` |
| `passed` | `BOOLEAN` | no | Whether the contract held. | `false` |
| `reason` | `VARCHAR` | yes | Why the contract failed. NULL when it passed. | `invalid_json` |
| `severity` | `DOUBLE` | no | The weight of the contract in the score. 1.0 unless the test sets it. | `1.0` |

## `agentic_fault_applications`

One row per fault an agent test run applied.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The agent test run, as in agentic_runs. | `agentic-run-1` |
| `scenario` | `VARCHAR` | no | The scenario the fault was applied in. | `malformed-json-recovery` |
| `fault_type` | `VARCHAR` | no | The fault, such as model_latency, model_timeout, provider_error, rate_limit, malformed_output, output_truncation, hallucinated_tool_call, tool_latency, tool_failure, retrieval_poisoning, context_truncation, token_budget_exhaustion or retry_loop_pressure. | `malformed_output` |
| `applied` | `BOOLEAN` | no | Whether the fault was applied. | `true` |

## `agentic_replay_outcomes`

One row per agent test run that used a replay.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `run_id` | `VARCHAR` | no | The agent test run, as in agentic_runs. | `agentic-run-1` |
| `replay_id` | `VARCHAR` | no | The id of the replay. | `replay-agentic-1` |
| `scenario` | `VARCHAR` | no | The scenario of the run. | `malformed-json-recovery` |
| `passed` | `BOOLEAN` | no | Whether every contract of the run passed. | `false` |

<!-- lake-columns: end -->
