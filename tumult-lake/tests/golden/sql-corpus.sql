-- The SQL corpus of tumult-lake: every statement the crate runs, as its
-- code renders it, each under the file and the item that hold it. A test
-- of the crate prepares each statement on a fresh lake and keeps this
-- file; CI lints it with sqlfluff. Change the SQL in the code, then write
-- this file again and read the difference:
--   TUMULT_BLESS=1 cargo test -p tumult-lake -- sql_corpus

-- tumult-lake/src/schema/mod.rs:telemetry::DDL
CREATE TABLE IF NOT EXISTS spans (
    ts_ns BIGINT NOT NULL,
    trace_id VARCHAR NOT NULL,
    span_id VARCHAR NOT NULL,
    parent_span_id VARCHAR,
    span_name VARCHAR NOT NULL,
    span_kind VARCHAR NOT NULL,
    duration_ns BIGINT NOT NULL,
    status_code VARCHAR NOT NULL,
    status_message VARCHAR NOT NULL,
    service_name VARCHAR NOT NULL,
    service_version VARCHAR,
    experiment_id VARCHAR,
    experiment_name VARCHAR,
    outcome_status VARCHAR,
    fault_type VARCHAR,
    fault_subtype VARCHAR,
    fault_severity VARCHAR,
    blast_radius VARCHAR,
    target_system VARCHAR,
    target_technology VARCHAR,
    target_environment VARCHAR,
    plugin_name VARCHAR,
    hypothesis_met BOOLEAN,
    recovery_time_s DOUBLE,
    span_attrs MAP (VARCHAR, VARCHAR),
    resource_attrs MAP (VARCHAR, VARCHAR),
    events JSON
);
CREATE INDEX IF NOT EXISTS idx_spans_ts_ns ON spans (ts_ns);
CREATE INDEX IF NOT EXISTS idx_spans_experiment_id ON spans (experiment_id);
CREATE INDEX IF NOT EXISTS idx_spans_trace_id ON spans (trace_id);

CREATE TABLE IF NOT EXISTS logs (
    ts_ns BIGINT NOT NULL,
    severity_text VARCHAR NOT NULL,
    body VARCHAR NOT NULL,
    trace_id VARCHAR,
    span_id VARCHAR,
    service_name VARCHAR NOT NULL,
    log_attrs MAP (VARCHAR, VARCHAR),
    resource_attrs MAP (VARCHAR, VARCHAR),
    event_name VARCHAR,
    scope_attrs MAP (VARCHAR, VARCHAR)
);
-- v20 → v21: the OTLP EventName and the scope attributes of a record, for
-- pre-existing databases (a no-op on a table the CREATE above built).
ALTER TABLE logs ADD COLUMN IF NOT EXISTS event_name VARCHAR;
ALTER TABLE logs ADD COLUMN IF NOT EXISTS scope_attrs MAP (VARCHAR, VARCHAR);
CREATE INDEX IF NOT EXISTS idx_logs_ts_ns ON logs (ts_ns);

CREATE TABLE IF NOT EXISTS metric_sums (
    ts_ns BIGINT NOT NULL,
    metric_name VARCHAR NOT NULL,
    value DOUBLE NOT NULL,
    experiment_name VARCHAR,
    outcome_status VARCHAR,
    plugin_name VARCHAR,
    attrs MAP (VARCHAR, VARCHAR),
    resource_attrs MAP (VARCHAR, VARCHAR)
);
CREATE INDEX IF NOT EXISTS idx_metric_sums_name_ts ON metric_sums (metric_name, ts_ns);

CREATE TABLE IF NOT EXISTS metric_gauges (
    ts_ns BIGINT NOT NULL,
    metric_name VARCHAR NOT NULL,
    value DOUBLE NOT NULL,
    experiment_name VARCHAR,
    outcome_status VARCHAR,
    plugin_name VARCHAR,
    attrs MAP (VARCHAR, VARCHAR),
    resource_attrs MAP (VARCHAR, VARCHAR)
);
CREATE INDEX IF NOT EXISTS idx_metric_gauges_name_ts ON metric_gauges (metric_name, ts_ns);

CREATE TABLE IF NOT EXISTS metric_histograms (
    ts_ns BIGINT NOT NULL,
    metric_name VARCHAR NOT NULL,
    count UBIGINT NOT NULL,
    sum DOUBLE NOT NULL,
    min DOUBLE,
    max DOUBLE,
    bucket_counts BIGINT[],
    explicit_bounds DOUBLE[],
    attrs MAP (VARCHAR, VARCHAR),
    resource_attrs MAP (VARCHAR, VARCHAR),
    experiment_name VARCHAR,
    outcome_status VARCHAR,
    plugin_name VARCHAR
);
-- v1 → v1.1: promoted dim columns for pre-existing databases (the CREATE
-- above already includes them; ADD COLUMN IF NOT EXISTS makes this a no-op
-- there).
ALTER TABLE metric_histograms ADD COLUMN IF NOT EXISTS experiment_name VARCHAR;
ALTER TABLE metric_histograms ADD COLUMN IF NOT EXISTS outcome_status VARCHAR;
ALTER TABLE metric_histograms ADD COLUMN IF NOT EXISTS plugin_name VARCHAR;
CREATE INDEX IF NOT EXISTS idx_metric_histograms_name_ts
ON metric_histograms (metric_name, ts_ns);

CREATE TABLE IF NOT EXISTS import_batches (
    id VARCHAR NOT NULL,
    source VARCHAR NOT NULL,
    imported_at_ns BIGINT NOT NULL,
    rows INTEGER NOT NULL,
    label VARCHAR
);

CREATE TABLE IF NOT EXISTS schema_meta (
    key VARCHAR PRIMARY KEY,
    value BIGINT NOT NULL
);

-- tumult-lake/src/schema/mod.rs:manual::DDL
CREATE TABLE IF NOT EXISTS manual_experiments (
    id VARCHAR NOT NULL,
    experiment_name VARCHAR NOT NULL,
    exercise_type VARCHAR NOT NULL,
    executed_at_ns BIGINT NOT NULL,
    hypothesis VARCHAR NOT NULL,
    method VARCHAR NOT NULL,
    outcome_status VARCHAR NOT NULL,
    hypothesis_met BOOLEAN,
    findings VARCHAR,
    action_items JSON,
    target_system VARCHAR,
    target_environment VARCHAR,
    blast_radius VARCHAR,
    recovery_time_s DOUBLE,
    duration_s DOUBLE,
    origin VARCHAR NOT NULL DEFAULT 'manual',
    entered_by VARCHAR NOT NULL,
    entered_at_ns BIGINT NOT NULL,
    attestation VARCHAR NOT NULL,
    status VARCHAR NOT NULL DEFAULT 'draft',
    reviewed_by VARCHAR,
    reviewed_at_ns BIGINT,
    review_note VARCHAR,
    renewal_due_ns BIGINT,
    framework_refs VARCHAR[],
    batch_id VARCHAR,
    content_hash VARCHAR NOT NULL
);

CREATE TABLE IF NOT EXISTS manual_experiment_audit (
    id VARCHAR PRIMARY KEY,
    experiment_id VARCHAR NOT NULL,
    changed_by VARCHAR NOT NULL,
    changed_at_ns BIGINT NOT NULL,
    action VARCHAR NOT NULL,
    diff JSON,
    prev_hash VARCHAR,
    new_hash VARCHAR NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_manual_audit_experiment ON manual_experiment_audit (experiment_id);

CREATE TABLE IF NOT EXISTS evidence_attachments (
    id VARCHAR PRIMARY KEY,
    experiment_id VARCHAR NOT NULL,
    kind VARCHAR NOT NULL,
    uri VARCHAR NOT NULL,
    label VARCHAR,
    file_hash VARCHAR,
    added_by VARCHAR NOT NULL,
    added_at_ns BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_evidence_attachments_experiment ON evidence_attachments (
    experiment_id
);

CREATE TABLE IF NOT EXISTS manual_exercise_steps (
    experiment_id VARCHAR NOT NULL,
    ordinal INTEGER NOT NULL,
    title VARCHAR NOT NULL,
    actor VARCHAR,
    started_at_ns BIGINT,
    ended_at_ns BIGINT,
    result VARCHAR,
    note VARCHAR
);

CREATE TABLE IF NOT EXISTS manual_action_items (
    id VARCHAR NOT NULL,
    experiment_id VARCHAR NOT NULL,
    ordinal INTEGER NOT NULL,
    title VARCHAR NOT NULL,
    owner VARCHAR NOT NULL,
    due_at_ns BIGINT,
    ticket VARCHAR,
    status VARCHAR NOT NULL DEFAULT 'open',
    closed_at_ns BIGINT,
    closed_by VARCHAR
);

CREATE TABLE IF NOT EXISTS manual_experiment_links (
    experiment_id VARCHAR NOT NULL,
    ordinal INTEGER NOT NULL,
    kind VARCHAR NOT NULL,
    linked_id VARCHAR NOT NULL,
    label VARCHAR
);

CREATE TABLE IF NOT EXISTS manual_exercise_plans (
    id VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    exercise_type VARCHAR NOT NULL,
    target_system VARCHAR,
    target_environment VARCHAR,
    function_id VARCHAR,
    scope VARCHAR,
    owner VARCHAR NOT NULL,
    planned_at_ns BIGINT,
    due_at_ns BIGINT NOT NULL,
    interval_days INTEGER,
    rto_target_s DOUBLE,
    rpo_target_s DOUBLE,
    status VARCHAR NOT NULL DEFAULT 'planned',
    created_by VARCHAR NOT NULL,
    created_at_ns BIGINT NOT NULL,
    updated_by VARCHAR,
    updated_at_ns BIGINT,
    content_hash VARCHAR NOT NULL
);

CREATE TABLE IF NOT EXISTS manual_plan_audit (
    id VARCHAR NOT NULL,
    plan_id VARCHAR NOT NULL,
    changed_by VARCHAR NOT NULL,
    changed_at_ns BIGINT NOT NULL,
    action VARCHAR NOT NULL,
    diff JSON,
    prev_hash VARCHAR,
    new_hash VARCHAR NOT NULL
);

CREATE TABLE IF NOT EXISTS manual_signoffs (
    id VARCHAR NOT NULL,
    subject_id VARCHAR NOT NULL,
    subject_kind VARCHAR NOT NULL,
    role VARCHAR NOT NULL,
    signed_by VARCHAR NOT NULL,
    signed_at_ns BIGINT NOT NULL,
    decision VARCHAR NOT NULL,
    note VARCHAR,
    signed_hash VARCHAR NOT NULL,
    prev_hash VARCHAR,
    link_hash VARCHAR NOT NULL
);

-- tumult-lake/src/schema/mod.rs:analytics::DDL
CREATE TABLE IF NOT EXISTS experiments (
    experiment_id VARCHAR NOT NULL, title VARCHAR NOT NULL,
    status VARCHAR NOT NULL, started_at_ns BIGINT NOT NULL,
    ended_at_ns BIGINT NOT NULL, duration_ms UBIGINT NOT NULL,
    method_step_count BIGINT NOT NULL, rollback_count BIGINT NOT NULL,
    hypothesis_before_met BOOLEAN, hypothesis_after_met BOOLEAN,
    estimate_accuracy DOUBLE, resilience_score DOUBLE
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_experiments_id
ON experiments (experiment_id);
CREATE TABLE IF NOT EXISTS activity_results (
    experiment_id VARCHAR NOT NULL, name VARCHAR NOT NULL,
    activity_type VARCHAR NOT NULL, status VARCHAR NOT NULL,
    started_at_ns BIGINT NOT NULL, duration_ms UBIGINT NOT NULL,
    output VARCHAR, error VARCHAR, phase VARCHAR NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_activities_experiment_id
ON activity_results (experiment_id);
CREATE TABLE IF NOT EXISTS load_results (
    experiment_id VARCHAR NOT NULL, tool VARCHAR NOT NULL,
    started_at_ns BIGINT NOT NULL, ended_at_ns BIGINT NOT NULL,
    duration_s DOUBLE NOT NULL, vus INTEGER NOT NULL,
    throughput_rps DOUBLE NOT NULL, latency_p50_ms DOUBLE NOT NULL,
    latency_p95_ms DOUBLE NOT NULL, latency_p99_ms DOUBLE NOT NULL,
    error_rate DOUBLE NOT NULL, total_requests UBIGINT NOT NULL,
    thresholds_met BOOLEAN NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_load_experiment_id
ON load_results (experiment_id);
CREATE TABLE IF NOT EXISTS agentic_runs (
    run_id VARCHAR PRIMARY KEY, experiment_id VARCHAR NOT NULL,
    target_type VARCHAR NOT NULL, scenario VARCHAR NOT NULL,
    resilience_score DOUBLE NOT NULL, trace_id VARCHAR, replay_id VARCHAR
);
CREATE INDEX IF NOT EXISTS idx_agentic_runs_experiment_id
ON agentic_runs (experiment_id);
CREATE TABLE IF NOT EXISTS agentic_contract_outcomes (
    run_id VARCHAR NOT NULL, scenario VARCHAR NOT NULL,
    contract_type VARCHAR NOT NULL, passed BOOLEAN NOT NULL,
    reason VARCHAR, severity DOUBLE NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_agentic_contracts_run_id
ON agentic_contract_outcomes (run_id);
CREATE TABLE IF NOT EXISTS agentic_fault_applications (
    run_id VARCHAR NOT NULL, scenario VARCHAR NOT NULL,
    fault_type VARCHAR NOT NULL, applied BOOLEAN NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_agentic_faults_run_id
ON agentic_fault_applications (run_id);
CREATE TABLE IF NOT EXISTS agentic_replay_outcomes (
    run_id VARCHAR NOT NULL, replay_id VARCHAR NOT NULL,
    scenario VARCHAR NOT NULL, passed BOOLEAN NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_agentic_replay_run_id
ON agentic_replay_outcomes (run_id);

CREATE TABLE IF NOT EXISTS autopilot_decisions (
    id VARCHAR PRIMARY KEY,
    decided_at_ns BIGINT NOT NULL,
    trigger VARCHAR NOT NULL,
    service_id VARCHAR NOT NULL,
    tier VARCHAR,
    plugin VARCHAR NOT NULL,
    action VARCHAR NOT NULL,
    article_id VARCHAR NOT NULL,
    score DOUBLE NOT NULL,
    reasons JSON NOT NULL,
    confidence VARCHAR NOT NULL,
    playbook VARCHAR,
    validator JSON NOT NULL,
    verdict VARCHAR NOT NULL,
    gate_rules JSON NOT NULL,
    gate_detail JSON NOT NULL,
    policy_hash VARCHAR NOT NULL,
    autonomy_score DOUBLE
);
CREATE TABLE IF NOT EXISTS autopilot_events (
    decision_id VARCHAR NOT NULL,
    at_ns BIGINT NOT NULL,
    kind VARCHAR NOT NULL,
    detail JSON NOT NULL
);
CREATE INDEX IF NOT EXISTS autopilot_events_by_decision
ON autopilot_events (decision_id, at_ns);
CREATE TABLE IF NOT EXISTS autopilot_change_events (
    service_id VARCHAR NOT NULL,
    at_ns BIGINT NOT NULL,
    source VARCHAR NOT NULL,
    detail VARCHAR
);

-- tumult-lake/src/schema/mod.rs:runs::DDL
CREATE TABLE IF NOT EXISTS run_registry (
    id VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    definition_toon VARCHAR NOT NULL,
    content_hash VARCHAR NOT NULL,
    registered_at_ns BIGINT NOT NULL,
    registered_by VARCHAR
);
CREATE TABLE IF NOT EXISTS runs (
    id VARCHAR NOT NULL,
    registry_id VARCHAR NOT NULL,
    state VARCHAR NOT NULL,
    params_json JSON,
    experiment_id VARCHAR,
    rollback_status VARCHAR,
    error VARCHAR,
    queued_at_ns BIGINT NOT NULL,
    started_at_ns BIGINT,
    ended_at_ns BIGINT
);
CREATE TABLE IF NOT EXISTS run_audit (
    run_id VARCHAR NOT NULL,
    at_ns BIGINT NOT NULL,
    event VARCHAR NOT NULL,
    detail VARCHAR
);
-- v6: `actor` is the authenticated session identity on run audit events
-- (NULL for system events). Additive and idempotent, like the v1.1
-- metric_histograms ALTERs above.
ALTER TABLE run_audit ADD COLUMN IF NOT EXISTS actor VARCHAR;

-- v7: approval workflows (T10, ADR-013). `approval_requests` pins one run
-- to exactly one canonical content hash (definition + params + env +
-- target) with a TTL and a quorum; `approval_decisions` holds one row per
-- approver decision (T3's quorum 2 = two approved rows from distinct
-- approvers). T0 runs never gate and appear in neither table. Same
-- index-free rule as the v5 run tables: sequential scans are free at this
-- scale; one-decision-per-approver and approver≠requester are enforced in
-- code (`Writer::insert_approval_decision`).
CREATE TABLE IF NOT EXISTS approval_requests (
    run_id VARCHAR NOT NULL,
    tier VARCHAR NOT NULL,              -- T1|T2|T3
    pin_hash VARCHAR NOT NULL,          -- sha256 hex of the canonical pin
    env VARCHAR NOT NULL,
    target VARCHAR,
    quorum_required INTEGER NOT NULL,
    requested_by VARCHAR NOT NULL,
    requested_at_ns BIGINT NOT NULL,
    expires_at_ns BIGINT NOT NULL,
    consumed_at_ns BIGINT,              -- single-use: stamped at dispatch
    break_glass BOOLEAN NOT NULL DEFAULT FALSE,
    break_glass_by VARCHAR,
    break_glass_justification VARCHAR
);
CREATE TABLE IF NOT EXISTS approval_decisions (
    run_id VARCHAR NOT NULL,
    approver VARCHAR NOT NULL,
    decision VARCHAR NOT NULL,          -- approved|rejected
    note VARCHAR,
    decided_at_ns BIGINT NOT NULL
);
-- v7: the run audit hash chain. Every new event's `new_hash` covers the
-- event content plus the previous link's hash (NULL for a run's first
-- link); pre-v7 rows keep NULL hashes and are treated as legacy by
-- `Reader::verify_run_audit_chain`.
ALTER TABLE run_audit ADD COLUMN IF NOT EXISTS prev_hash VARCHAR;
ALTER TABLE run_audit ADD COLUMN IF NOT EXISTS new_hash VARCHAR;

-- v14: immutable cleanup target bindings; secret references only.
CREATE TABLE IF NOT EXISTS run_recovery_plans (
    run_id VARCHAR NOT NULL,
    plan_json JSON NOT NULL
);
-- v15: resolved execution fingerprints are credential verifiers, not public audit.
CREATE TABLE IF NOT EXISTS run_execution_pins (
    run_id VARCHAR NOT NULL,
    execution_hash VARCHAR NOT NULL
);

-- tumult-lake/src/schema/mod.rs:auth::DDL
CREATE TABLE IF NOT EXISTS users (
    id VARCHAR NOT NULL,   -- uuid; the bootstrap 'legacy' user uses id 'legacy'
    username VARCHAR NOT NULL,   -- unique at code level
    password_hash VARCHAR NOT NULL,   -- argon2id PHC string; '!' = can never verify (legacy)
    role VARCHAR NOT NULL,   -- viewer|operator|approver|admin
    must_change BOOLEAN NOT NULL,   -- one-time bootstrap password must be changed
    disabled BOOLEAN NOT NULL,
    created_at_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    id_hash VARCHAR NOT NULL,   -- sha256 hex of the opaque session id (cookie value never stored)
    user_id VARCHAR NOT NULL,
    created_at_ns BIGINT NOT NULL,
    expires_at_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS tokens (
    id VARCHAR NOT NULL,   -- uuid of the token record (revocation handle)
    user_id VARCHAR NOT NULL,
    name VARCHAR NOT NULL,   -- human label, e.g. 'deploy script'
    token_hash VARCHAR NOT NULL,   -- sha256 hex of the kro_-prefixed token
    created_at_ns BIGINT NOT NULL,
    last_used_at_ns BIGINT,
    revoked BOOLEAN NOT NULL
);
-- v9: optional token expiry (NULL = never expires; pre-v9 tokens keep
-- working). Additive and idempotent, like the v6/v7 ALTERs above.
ALTER TABLE tokens ADD COLUMN IF NOT EXISTS expires_at_ns BIGINT;
CREATE TABLE IF NOT EXISTS user_env_scopes (
    user_id VARCHAR NOT NULL,
    environment VARCHAR NOT NULL    -- one row per allowed env; zero rows = all environments
);

-- tumult-lake/src/schema/mod.rs:table_stakes::DDL
CREATE TABLE IF NOT EXISTS run_schedules (
    id VARCHAR NOT NULL,   -- uuid
    name VARCHAR NOT NULL,
    registry_id VARCHAR NOT NULL,   -- references run_registry.id
    interval_s BIGINT NOT NULL,    -- seconds between fires
    vars_json VARCHAR,            -- template vars, same shape as runs.params_json
    env VARCHAR NOT NULL,   -- tier-classified at fire time (default 'dev')
    target VARCHAR,
    enabled BOOLEAN NOT NULL,
    next_run_at_ns BIGINT NOT NULL,
    last_run_at_ns BIGINT,
    last_run_id VARCHAR,
    created_by VARCHAR,
    created_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS webhooks (
    id VARCHAR NOT NULL,   -- uuid
    name VARCHAR NOT NULL,
    url VARCHAR NOT NULL,
    secret VARCHAR NOT NULL,   -- HMAC key; never serialized by the API
    events VARCHAR NOT NULL,   -- JSON array of event names; [] = all
    enabled BOOLEAN NOT NULL,
    created_by VARCHAR,
    created_at_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS webhook_cursors (
    webhook_id VARCHAR NOT NULL,
    last_at_ns BIGINT NOT NULL     -- run_audit position delivered up to
);

-- v13: webhook dead letters. Same index-free rule. One row per audit event
-- the dispatcher gave up on after bounded retries; `run_audit` remains the
-- source of truth for replay, this table is the record of the loss.
CREATE TABLE IF NOT EXISTS webhook_dead_letters (
    webhook_id VARCHAR NOT NULL,
    run_id VARCHAR NOT NULL,
    at_ns BIGINT NOT NULL,    -- the audit event's original timestamp
    event VARCHAR NOT NULL,
    detail VARCHAR,
    actor VARCHAR,
    error VARCHAR,            -- last delivery error
    attempts INTEGER NOT NULL,   -- consecutive failed dispatch ticks
    dead_at_ns BIGINT NOT NULL     -- when the dispatcher gave up
);

-- v12: GameDay campaigns (additive, like the v9 token-expiry ALTER).
ALTER TABLE run_registry ADD COLUMN IF NOT EXISTS kind VARCHAR;
ALTER TABLE runs ADD COLUMN IF NOT EXISTS gameday_id VARCHAR;

-- tumult-lake/src/schema/mod.rs:objectives::DDL
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS test_kind VARCHAR;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS rto_target_s DOUBLE;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS rpo_target_s DOUBLE;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS rto_measured_s DOUBLE;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS rpo_measured_s DOUBLE;
CREATE TABLE IF NOT EXISTS probe_samples (
    experiment_id VARCHAR NOT NULL, probe_name VARCHAR NOT NULL,
    phase VARCHAR NOT NULL, ts_ns BIGINT NOT NULL,
    value DOUBLE NOT NULL, ok BOOLEAN NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_probe_samples_experiment_id ON probe_samples (experiment_id);
CREATE TABLE IF NOT EXISTS nfr_verdicts (
    experiment_id VARCHAR NOT NULL, nfr_id VARCHAR NOT NULL,
    kind VARCHAR NOT NULL, metric VARCHAR NOT NULL,
    operator VARCHAR NOT NULL, threshold DOUBLE NOT NULL,
    observed DOUBLE, state VARCHAR NOT NULL, margin DOUBLE,
    criticality VARCHAR NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_nfr_verdicts_experiment_id ON nfr_verdicts (experiment_id);

-- tumult-lake/src/schema/mod.rs:objectives::READING_COLUMN
ALTER TABLE probe_samples ADD COLUMN IF NOT EXISTS reading DOUBLE;

-- tumult-lake/src/schema/mod.rs:risk::DDL
CREATE TABLE IF NOT EXISTS risk_suppressions (
    id VARCHAR NOT NULL, risk_id VARCHAR NOT NULL,
    reason VARCHAR NOT NULL, actor VARCHAR NOT NULL,
    at_ns BIGINT NOT NULL, expires_at_ns BIGINT,
    prev_hash VARCHAR, new_hash VARCHAR NOT NULL
);

-- tumult-lake/src/schema/mod.rs:perf::DDL
CREATE TABLE IF NOT EXISTS perf_verdicts (
    target VARCHAR NOT NULL, probe VARCHAR NOT NULL,
    baseline_version VARCHAR NOT NULL, candidate_version VARCHAR NOT NULL,
    quantile VARCHAR NOT NULL,
    baseline_n BIGINT NOT NULL, candidate_n BIGINT NOT NULL,
    baseline_p50 DOUBLE, baseline_p95 DOUBLE, baseline_p99 DOUBLE,
    candidate_p50 DOUBLE, candidate_p95 DOUBLE, candidate_p99 DOUBLE,
    delta DOUBLE, delta_pct DOUBLE, ci_low DOUBLE, ci_high DOUBLE,
    confidence DOUBLE NOT NULL, margin DOUBLE NOT NULL,
    verdict VARCHAR NOT NULL, reasons JSON NOT NULL,
    computed_at_ns BIGINT NOT NULL,
    envs JSON
);
ALTER TABLE perf_verdicts ADD COLUMN IF NOT EXISTS envs JSON;
CREATE INDEX IF NOT EXISTS idx_perf_verdicts_target ON perf_verdicts (target);
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS target_version VARCHAR;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS version_source VARCHAR;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS aborted BOOLEAN;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS truncated BOOLEAN;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS planned_windows INTEGER;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS completed_windows INTEGER;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS unanswered_windows INTEGER;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS lost_to_unanswered INTEGER;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS sampled_duration_s DOUBLE;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS version_shares VARCHAR;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_sent BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_ok BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_timed_out BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_transport BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_http_4xx BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_http_5xx BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_http_other BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS requests_unclassified BIGINT;
ALTER TABLE load_results ADD COLUMN IF NOT EXISTS censored_windows INTEGER;
CREATE TABLE IF NOT EXISTS service_version_sightings (
    service_name VARCHAR NOT NULL, environment VARCHAR,
    service_version VARCHAR NOT NULL,
    first_seen_ns BIGINT NOT NULL, last_seen_ns BIGINT NOT NULL
);
ALTER TABLE service_version_sightings ADD COLUMN IF NOT EXISTS last_deployed_ns BIGINT;
ALTER TABLE service_version_sightings ADD COLUMN IF NOT EXISTS deployments INTEGER;
ALTER TABLE service_version_sightings ADD COLUMN IF NOT EXISTS sanitized BOOLEAN;
ALTER TABLE service_version_sightings ADD COLUMN IF NOT EXISTS first_anchor_ns BIGINT;
CREATE TABLE IF NOT EXISTS sightings_backfill (
    done BOOLEAN NOT NULL, cursor_ns BIGINT
);

-- tumult-lake/src/schema/mod.rs:objectives::DR_FACTS_COLUMNS
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS impact_observed BOOLEAN;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS outage_started_at_ns BIGINT;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS recovered_at_ns BIGINT;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS mttr_s DOUBLE;
ALTER TABLE nfr_verdicts ADD COLUMN IF NOT EXISTS recovered BOOLEAN;
ALTER TABLE nfr_verdicts ADD COLUMN IF NOT EXISTS reason VARCHAR;

-- tumult-lake/src/schema/mod.rs:objectives::SCENARIOS_COLUMN
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS dora_scenarios VARCHAR;

-- tumult-lake/src/schema/mod.rs:forecast::DDL
CREATE TABLE IF NOT EXISTS forecasts (
    series_key VARCHAR NOT NULL, model VARCHAR NOT NULL,
    model_version VARCHAR NOT NULL, weights_hash VARCHAR NOT NULL,
    context_start_ns BIGINT NOT NULL, context_end_ns BIGINT NOT NULL,
    context_points BIGINT NOT NULL, insufficient_history BOOLEAN NOT NULL,
    horizon BIGINT NOT NULL, step_ns BIGINT NOT NULL,
    quantile_levels DOUBLE[] NOT NULL, quantiles DOUBLE[][] NOT NULL,
    created_at_ns BIGINT NOT NULL,
    degenerate_band BOOLEAN DEFAULT FALSE
);
ALTER TABLE forecasts ADD COLUMN IF NOT EXISTS degenerate_band BOOLEAN DEFAULT FALSE;
CREATE INDEX IF NOT EXISTS idx_forecasts_series_key ON forecasts (series_key);
DROP INDEX IF EXISTS idx_forecasts_created_at;

-- tumult-lake/src/schema/mod.rs:ict::DDL
CREATE TABLE IF NOT EXISTS ict_legal_entities (
    lei VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    country VARCHAR,
    entity_type VARCHAR,
    competent_authority VARCHAR,
    profile VARCHAR NOT NULL,
    flags VARCHAR NOT NULL,
    feeds VARCHAR NOT NULL,
    registry_signed_by VARCHAR,
    registry_signed_at VARCHAR,
    updated_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS ict_functions (
    function_id VARCHAR NOT NULL,
    register_code VARCHAR NOT NULL,
    lei VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    licensed_activity VARCHAR NOT NULL,
    tier VARCHAR NOT NULL,
    is_critical_or_important BOOLEAN NOT NULL,
    reasons VARCHAR,
    last_assessed VARCHAR,
    rto_s DOUBLE,
    rpo_s DOUBLE,
    impact VARCHAR,
    org_unit VARCHAR,
    declared VARCHAR NOT NULL,
    test_plan VARCHAR NOT NULL,
    active BOOLEAN NOT NULL,
    position BIGINT NOT NULL,
    registered_at_ns BIGINT NOT NULL,
    updated_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS ict_function_services (
    function_id VARCHAR NOT NULL,
    kind VARCHAR NOT NULL,
    pattern VARCHAR NOT NULL,
    position BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS requirement_status_daily (
    as_of DATE NOT NULL,
    function_id VARCHAR NOT NULL,
    requirement_id VARCHAR NOT NULL,
    status VARCHAR NOT NULL,
    value DOUBLE,
    source VARCHAR NOT NULL,
    computed_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS maturity_daily (
    as_of DATE NOT NULL,
    lei VARCHAR NOT NULL,
    level INTEGER NOT NULL,
    index_value DOUBLE NOT NULL,
    unknown_share DOUBLE NOT NULL,
    source VARCHAR NOT NULL,
    computed_at_ns BIGINT NOT NULL
);

-- tumult-lake/src/schema/mod.rs:entities::DDL
CREATE TABLE IF NOT EXISTS entity_versions (
    entity_key VARCHAR NOT NULL,
    environment VARCHAR NOT NULL DEFAULT '',
    entity_type VARCHAR NOT NULL,
    entity_id MAP (VARCHAR, VARCHAR) NOT NULL,
    state_hash VARCHAR NOT NULL,
    description JSON,
    relationships JSON,
    valid_from_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    last_received_ns BIGINT NOT NULL,
    interval_s BIGINT NOT NULL DEFAULT 0,
    deleted_at_ns BIGINT,
    delete_reason VARCHAR,
    wire_form VARCHAR NOT NULL,
    observer VARCHAR NOT NULL,
    schema_url VARCHAR
);

-- tumult-lake/src/schema/mod.rs:MIGRATE_V5_RUN_TABLES_INDEX_FREE
CREATE TABLE runs_v5 (
    id VARCHAR NOT NULL,
    registry_id VARCHAR NOT NULL,
    state VARCHAR NOT NULL,
    params_json JSON,
    experiment_id VARCHAR,
    rollback_status VARCHAR,
    error VARCHAR,
    queued_at_ns BIGINT NOT NULL,
    started_at_ns BIGINT,
    ended_at_ns BIGINT
);
INSERT INTO runs_v5 SELECT
    id,
    registry_id,
    state,
    params_json,
    experiment_id,
    rollback_status,
    error,
    queued_at_ns,
    started_at_ns,
    ended_at_ns
FROM runs;
DROP TABLE runs;
ALTER TABLE runs_v5 RENAME TO runs;
CREATE TABLE run_registry_v5 (
    id VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    definition_toon VARCHAR NOT NULL,
    content_hash VARCHAR NOT NULL,
    registered_at_ns BIGINT NOT NULL,
    registered_by VARCHAR
);
INSERT INTO run_registry_v5 SELECT
    id,
    name,
    definition_toon,
    content_hash,
    registered_at_ns,
    registered_by
FROM run_registry;
DROP TABLE run_registry;
ALTER TABLE run_registry_v5 RENAME TO run_registry;
DROP INDEX IF EXISTS idx_run_audit_run;

-- tumult-lake/src/schema/mod.rs:MIGRATE_V8_MANUAL_EXPERIMENTS_INDEX_FREE
-- Not prepared: it copies by position from manual_experiments as v2 to v7 left it.
CREATE TABLE manual_experiments_v8 (
    id VARCHAR NOT NULL,
    experiment_name VARCHAR NOT NULL,
    exercise_type VARCHAR NOT NULL,
    executed_at_ns BIGINT NOT NULL,
    hypothesis VARCHAR NOT NULL,
    method VARCHAR NOT NULL,
    outcome_status VARCHAR NOT NULL,
    hypothesis_met BOOLEAN,
    findings VARCHAR,
    action_items JSON,
    target_system VARCHAR,
    target_environment VARCHAR,
    blast_radius VARCHAR,
    recovery_time_s DOUBLE,
    duration_s DOUBLE,
    origin VARCHAR NOT NULL DEFAULT 'manual',
    entered_by VARCHAR NOT NULL,
    entered_at_ns BIGINT NOT NULL,
    attestation VARCHAR NOT NULL,
    status VARCHAR NOT NULL DEFAULT 'draft',
    reviewed_by VARCHAR,
    reviewed_at_ns BIGINT,
    review_note VARCHAR,
    renewal_due_ns BIGINT,
    framework_refs VARCHAR[],
    batch_id VARCHAR,
    content_hash VARCHAR NOT NULL
);
INSERT INTO manual_experiments_v8 SELECT * FROM manual_experiments;
DROP TABLE manual_experiments;
ALTER TABLE manual_experiments_v8 RENAME TO manual_experiments;

-- tumult-lake/src/schema/mod.rs:manual::V22_COLUMNS
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS rto_target_s DOUBLE;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS rpo_target_s DOUBLE;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS rpo_measured_s DOUBLE;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS data_verified BOOLEAN;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS participants JSON;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS plan_id VARCHAR;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS hash_version INTEGER DEFAULT 1;
ALTER TABLE evidence_attachments ADD COLUMN IF NOT EXISTS media_type VARCHAR;
ALTER TABLE evidence_attachments ADD COLUMN IF NOT EXISTS size_bytes BIGINT;
ALTER TABLE manual_experiment_audit ADD COLUMN IF NOT EXISTS link_hash VARCHAR;
ALTER TABLE manual_plan_audit ADD COLUMN IF NOT EXISTS link_hash VARCHAR;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS findings_severity VARCHAR;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS tester VARCHAR;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS tester_kind VARCHAR;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS tlpt_attestation_ref VARCHAR;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS tlpt_attested_at_ns BIGINT;
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS tlpt_summary_ref VARCHAR;
ALTER TABLE manual_action_items ADD COLUMN IF NOT EXISTS severity VARCHAR;
ALTER TABLE manual_action_items ADD COLUMN IF NOT EXISTS retest_kind VARCHAR;
ALTER TABLE manual_action_items ADD COLUMN IF NOT EXISTS retest_id VARCHAR;

-- tumult-lake/src/schema/mod.rs:manual::V26_COLUMNS
ALTER TABLE manual_experiments ADD COLUMN IF NOT EXISTS scenarios VARCHAR[];

-- tumult-lake/src/schema/mod.rs:entities::ADD_RECEIPT_COLUMN
ALTER TABLE entity_versions ADD COLUMN IF NOT EXISTS last_received_ns BIGINT;
UPDATE entity_versions SET last_received_ns = last_seen_ns
WHERE last_received_ns IS NULL;

-- tumult-lake/src/schema/mod.rs:run_roots_view()
CREATE OR REPLACE VIEW run_roots AS
SELECT
    s.ts_ns,
    s.trace_id,
    s.span_id,
    s.parent_span_id,
    s.span_name,
    s.span_kind,
    s.duration_ns,
    s.status_code,
    s.status_message,
    s.service_name,
    s.service_version,
    s.experiment_id,
    s.experiment_name,
    s.outcome_status,
    s.fault_type,
    s.fault_subtype,
    s.fault_severity,
    s.blast_radius,
    s.target_system,
    s.target_technology,
    s.target_environment,
    s.plugin_name,
    s.hypothesis_met,
    nullif(s.recovery_time_s, 0) AS recovery_time_s,
    s.span_attrs,
    s.resource_attrs,
    s.events,
    FALSE AS journal_only
FROM spans AS s
WHERE s.span_name = 'resilience.experiment'
UNION ALL
SELECT
    e.started_at_ns AS ts_ns,
    NULL AS trace_id,
    NULL AS span_id,
    NULL AS parent_span_id,
    'resilience.experiment' AS span_name,
    'Internal' AS span_kind,
    e.ended_at_ns - e.started_at_ns AS duration_ns,
    CASE WHEN lower(e.status) = 'completed' THEN 'Ok' ELSE 'Error' END AS status_code,
    '' AS status_message,
    'tumult' AS service_name,
    NULL AS service_version,
    e.experiment_id,
    e.title AS experiment_name,
    lower(e.status) AS outcome_status,
    NULL AS fault_type,
    NULL AS fault_subtype,
    NULL AS fault_severity,
    NULL AS blast_radius,
    json_extract_string(g.attrs, '$.target_system') AS target_system,
    json_extract_string(g.attrs, '$.target_technology') AS target_technology,
    COALESCE(json_extract_string(g.attrs, '$.target_environment'), a.env) AS target_environment,
    NULL AS plugin_name,
    coalesce(
        e.hypothesis_after_met,
        CASE WHEN NOT e.hypothesis_before_met THEN FALSE END
    ) AS hypothesis_met,
    nullif(coalesce(e.mttr_s, e.rto_measured_s), 0) AS recovery_time_s,
    NULL AS span_attrs,
    NULL AS resource_attrs,
    NULL AS events,
    TRUE AS journal_only
FROM experiments AS e
LEFT JOIN graph_nodes AS g ON g.id = 'run:' || e.experiment_id
LEFT JOIN (
    SELECT
        q.experiment_id,
        CASE WHEN count(DISTINCT COALESCE(q.env, '')) = 1 THEN any_value(q.env) END AS env
    FROM (
        SELECT
            r.experiment_id,
            COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END)) AS env
        FROM runs AS r
        WHERE r.experiment_id IS NOT NULL
    ) AS q
    GROUP BY q.experiment_id
) AS a ON e.experiment_id = a.experiment_id
WHERE NOT EXISTS (
    SELECT 1 FROM spans AS r
    WHERE
        r.span_name = 'resilience.experiment'
        AND r.experiment_id = e.experiment_id
);

-- tumult-lake/src/schema/mod.rs:run_completions_view()
CREATE OR REPLACE VIEW run_completions AS
SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE body = 'experiment.completed'
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1;

-- tumult-lake/src/schema/mod.rs:experiment_runs_view()
CREATE OR REPLACE VIEW experiment_runs AS
SELECT
    s.experiment_id,
    any_value(s.experiment_name) AS experiment_name,
    min(s.ts_ns) AS started_at_ns,
    max(s.ts_ns + s.duration_ns) AS ended_at_ns,
    max(s.duration_ns) AS duration_ns,
    any_value(lower(coalesce(s.outcome_status, l.log_attrs['status']))) AS outcome_status,
    any_value(s.hypothesis_met) AS hypothesis_met
FROM run_roots AS s
LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id
GROUP BY s.experiment_id;

-- tumult-lake/src/schema/mod.rs:entities::VIEW
CREATE OR REPLACE VIEW entities_current AS
SELECT
    entity_key,
    environment,
    entity_type,
    entity_id,
    state_hash,
    description,
    relationships,
    valid_from_ns,
    last_seen_ns,
    last_received_ns,
    interval_s,
    deleted_at_ns,
    delete_reason,
    wire_form,
    observer,
    schema_url,
    CASE
        WHEN deleted_at_ns IS NOT NULL THEN 'gone'
        WHEN
            interval_s > 0
            AND epoch_ns(now()) - last_received_ns > 3 * interval_s * 1000000000
            THEN 'expired'
        ELSE 'live'
    END AS liveness
FROM entity_versions
QUALIFY
    row_number() OVER (
        PARTITION BY entity_key, environment
        ORDER BY valid_from_ns DESC
    ) = 1;

-- tumult-lake/src/schema/mod.rs:dr::dr_tests_view(&dr_types)
CREATE OR REPLACE VIEW dr_tests AS
WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(list_value('backup', 'drill', 'failover', 'restore'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged;

-- tumult-lake/src/schema/mod.rs:incidents::latest_view()
CREATE OR REPLACE VIEW incident_latest AS
WITH ranked AS (
    SELECT
        lei,
        incident_ref,
        stage,
        submitted_at_ns,
        fields_json,
        records_json,
        row_number() OVER (
            PARTITION BY lei, incident_ref
            ORDER BY
                CASE stage WHEN 'initial' THEN 1 WHEN 'intermediate' THEN 2 WHEN 'final' THEN 3 WHEN 'reclassified' THEN 4 ELSE 0 END DESC,
                submitted_at_ns DESC,
                recorded_at_ns DESC,
                rowid DESC
        ) AS newness
    FROM incident_versions
    WHERE source = 'dora-its'
),

newest_fields AS (
    SELECT
        r.lei,
        r.incident_ref,
        f.key,
        f.value
    FROM ranked AS r, json_each(r.fields_json) AS f
    QUALIFY
        row_number() OVER (
            PARTITION BY r.lei, r.incident_ref, f.key
            ORDER BY r.newness
        ) = 1
),

merged AS (
    SELECT
        lei,
        incident_ref,
        json_group_object(key, value) AS fields_json
    FROM newest_fields
    GROUP BY lei, incident_ref
)

SELECT
    r.lei,
    r.incident_ref,
    arg_min(r.stage, r.newness) AS stage,
    arg_min(r.stage, r.newness) != 'reclassified' AS major,
    arg_min(r.submitted_at_ns, r.newness) AS submitted_at_ns,
    count(*) AS versions,
    coalesce(any_value(m.fields_json), '{}') AS fields_json,
    coalesce(
        arg_min(r.records_json, r.newness) FILTER (WHERE r.records_json != '[]'),
        '[]'
    ) AS records_json
FROM ranked AS r
LEFT JOIN merged AS m ON r.lei = m.lei AND r.incident_ref = m.incident_ref
GROUP BY r.lei, r.incident_ref;

-- tumult-lake/src/schema/mod.rs:run_completions_sql(Some(1_774_980_000_000_000_000))
SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= 1774980000000000000
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1;

-- tumult-lake/src/schema/mod.rs:dr::dr_tests_sql("list_value('backup', 'restore')")
WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(list_value('backup', 'restore'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged;

-- tumult-lake/src/schema/mod.rs:dr::dr_register_sql("list_value('backup', 'restore')", "1774980000000000000")
WITH
dr_tests AS (
    WITH
    rto AS (
        SELECT
            experiment_id,
            bool_and(recovered) AS recovered
        FROM nfr_verdicts
        WHERE kind = 'rto' AND nfr_id = 'rto'
        GROUP BY experiment_id
    ),

    roots AS (
        SELECT
            experiment_id,
            any_value(target_system) AS target_system,
            any_value(target_environment) AS target_environment
        FROM run_roots
        GROUP BY experiment_id
    ),

    automated AS (
        SELECT
            'automated' AS origin,
            e.experiment_id AS evidence_id,
            e.title AS experiment_name,
            NULL AS exercise_type,
            r.target_system,
            r.target_environment,
            e.started_at_ns AS executed_at_ns,
            lower(e.status) AS outcome,
            e.rto_target_s,
            nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
            coalesce(
                v.recovered,
                CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
            ) AS recovered,
            NOT e.impact_observed AS no_outage,
            e.rpo_target_s,
            e.rpo_measured_s,
            NULL AS data_verified,
            NULL AS reviewer,
            NULL AS plan_id
        FROM experiments AS e
        LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
        LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
        WHERE
            e.test_kind = 'dr'
            AND CASE lower(e.status)
            WHEN 'completed' THEN 'pass'
            WHEN 'deviated' THEN 'fail'
            WHEN 'failed' THEN 'fail'
            WHEN 'halted' THEN 'fail'
            WHEN 'aborted' THEN 'no_evidence'
            WHEN 'interrupted' THEN 'no_evidence'
        END IS DISTINCT FROM 'no_evidence'
    ),

    manual AS (
        SELECT
            'manual' AS origin,
            m.id AS evidence_id,
            m.experiment_name,
            m.exercise_type,
            m.target_system,
            m.target_environment,
            m.executed_at_ns,
            m.outcome_status AS outcome,
            m.rto_target_s,
            m.recovery_time_s AS rto_measured_s,
            CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
            NULL AS no_outage,
            m.rpo_target_s,
            m.rpo_measured_s,
            m.data_verified,
            m.reviewed_by AS reviewer,
            m.plan_id
        FROM manual_experiments AS m
        WHERE
            m.status IN ('submitted', 'verified')
            AND list_contains(list_value('backup', 'restore'), m.exercise_type)
    ),

    tests AS (
        SELECT * FROM automated
        UNION ALL
        SELECT * FROM manual
    ),

    judged AS (
        SELECT
            *,
            origin || ':' || evidence_id AS test_id,
            CASE
                WHEN NOT recovered THEN 'not_recovered'
                WHEN
                    rto_measured_s > rto_target_s
                    OR rpo_measured_s > rpo_target_s
                    THEN 'breached'
                WHEN
                    coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                    AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                    AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                    THEN 'met'
                ELSE 'not_measured'
            END AS verdict
        FROM tests
    )

    SELECT
        test_id,
        origin,
        experiment_name,
        exercise_type,
        target_system,
        target_environment,
        executed_at_ns,
        outcome,
        rto_target_s,
        rto_measured_s,
        recovered,
        no_outage,
        rpo_target_s,
        rpo_measured_s,
        data_verified,
        verdict,
        evidence_id,
        reviewer,
        plan_id
    FROM judged
),

counted AS (
    SELECT
        target_system,
        target_environment,
        test_id,
        executed_at_ns
    FROM dr_tests
    WHERE
        target_system IS NOT NULL
        AND executed_at_ns <= 1774980000000000000
        AND outcome NOT IN ('inconclusive')
        AND NOT coalesce(no_outage, FALSE)
),

last_tests AS (
    SELECT
        target_system,
        target_environment,
        max(executed_at_ns) AS last_test_at_ns,
        arg_max(test_id, executed_at_ns) AS last_test_id
    FROM counted
    GROUP BY target_system, target_environment
),

dr_plans AS (
    SELECT
        id,
        target_system,
        target_environment,
        interval_days,
        due_at_ns
    FROM manual_exercise_plans
    WHERE
        status = 'planned'
        AND target_system IS NOT NULL
        AND list_contains(list_value('backup', 'restore'), exercise_type)
),

declared AS (
    SELECT
        r.target_system,
        r.target_environment
    FROM experiments AS e
    INNER JOIN run_roots AS r ON e.experiment_id = r.experiment_id
    WHERE e.rto_target_s IS NOT NULL OR e.test_kind = 'dr'
    UNION
    SELECT
        target_system,
        target_environment
    FROM manual_experiments
    WHERE rto_target_s IS NOT NULL AND status IN ('submitted', 'verified')
    UNION
    SELECT
        target_system,
        target_environment
    FROM manual_exercise_plans
    WHERE rto_target_s IS NOT NULL AND status = 'planned'
),

seen AS (
    SELECT
        target_system,
        target_environment
    FROM dr_tests
    UNION
    SELECT
        target_system,
        target_environment
    FROM declared
),

targets AS (
    SELECT
        target_system,
        target_environment
    FROM seen
    WHERE target_system IS NOT NULL
    UNION
    SELECT
        p.target_system,
        p.target_environment
    FROM dr_plans AS p
    WHERE NOT EXISTS (
        SELECT 1 FROM seen AS s
        WHERE
            s.target_system = p.target_system
            AND (
                p.target_environment IS NULL
                OR s.target_environment = p.target_environment
            )
    )
),

covering_plans AS (
    SELECT
        t.target_system,
        t.target_environment,
        arg_min(p.id, p.due_at_ns) AS plan_id,
        min(p.due_at_ns) AS plan_due_at_ns,
        min(p.interval_days) AS interval_days
    FROM targets AS t
    INNER JOIN dr_plans AS p
        ON
            t.target_system = p.target_system
            AND (
                p.target_environment IS NULL
                OR t.target_environment = p.target_environment
            )
    GROUP BY t.target_system, t.target_environment
),

planned_tests AS (
    SELECT
        function_id,
        unnest(
            from_json(test_plan, '[{"kind": "VARCHAR", "interval_days": "BIGINT"}]')
        ) AS planned
    FROM ict_functions
    WHERE active
),

function_intervals AS (
    SELECT
        function_id,
        min(
            least(struct_extract(planned, 'interval_days'), 3650)
        ) AS interval_days
    FROM planned_tests
    WHERE
        struct_extract(planned, 'kind') = 'dr'
        AND struct_extract(planned, 'interval_days') > 0
    GROUP BY function_id
),

target_names AS (
    SELECT DISTINCT target_system FROM targets
),

service_patterns AS (
    SELECT
        function_id,
        kind,
        pattern,
        replace(
            replace(replace(replace(pattern, '!', '!!'), '%', '!%'), '_', '!_'),
            '*',
            '%'
        ) AS like_pattern
    FROM ict_function_services
),

bound_functions AS (
    SELECT
        t.target_system,
        f.function_id
    FROM target_names AS t
    INNER JOIN function_intervals AS f ON t.target_system = f.function_id
    UNION
    SELECT
        t.target_system,
        s.function_id
    FROM target_names AS t
    INNER JOIN service_patterns AS s
        ON
            (s.kind = 'entity' AND t.target_system = s.pattern)
            OR (
                s.kind = 'service'
                AND t.target_system LIKE s.like_pattern ESCAPE '!'
            )
),

target_intervals AS (
    SELECT
        b.target_system,
        min(f.interval_days) AS interval_days
    FROM bound_functions AS b
    INNER JOIN function_intervals AS f ON b.function_id = f.function_id
    GROUP BY b.target_system
),

due_rows AS (
    SELECT
        t.target_system,
        t.target_environment,
        l.last_test_at_ns,
        l.last_test_id,
        c.plan_id,
        c.plan_due_at_ns,
        coalesce(c.interval_days, i.interval_days, 365) AS interval_days,
        CASE
            WHEN c.interval_days IS NOT NULL THEN 'plan'
            WHEN i.interval_days IS NOT NULL THEN 'function'
            ELSE 'default'
        END AS interval_source
    FROM targets AS t
    LEFT JOIN last_tests AS l
        ON
            t.target_system = l.target_system
            AND t.target_environment IS NOT DISTINCT FROM l.target_environment
    LEFT JOIN covering_plans AS c
        ON
            t.target_system = c.target_system
            AND t.target_environment IS NOT DISTINCT FROM c.target_environment
    LEFT JOIN target_intervals AS i ON t.target_system = i.target_system
)

SELECT
    target_system,
    target_environment,
    last_test_at_ns,
    last_test_id,
    interval_days,
    interval_source,
    plan_id,
    plan_due_at_ns,
    last_test_at_ns + interval_days * 86400000000000 AS next_due_at_ns,
    CASE
        WHEN last_test_at_ns IS NULL THEN 'never_tested'
        WHEN last_test_at_ns + interval_days * 86400000000000 < 1774980000000000000 THEN 'overdue'
        WHEN
            last_test_at_ns + interval_days * 86400000000000 - 1774980000000000000
            <= 2592000000000000
            THEN 'due'
        ELSE 'ok'
    END AS state
FROM due_rows;

-- tumult-lake/src/schema/mod.rs:run_outcome_sql("s", "l")
SELECT lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS outcome FROM run_roots AS s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id;

-- tumult-lake/src/schema/mod.rs:run_verdict_sql("s.outcome_status")
SELECT CASE lower(s.outcome_status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END AS verdict FROM run_roots AS s;

-- tumult-lake/src/schema/mod.rs:mean_recovery_time_sql("s")
SELECT avg(s.recovery_time_s) AS mean_recovery_time_s FROM run_roots AS s;

-- tumult-lake/src/schema/mod.rs:measured_recovery_sql("e.mttr_s")
SELECT nullif(e.mttr_s, 0) AS mttr_s FROM experiments AS e;

-- tumult-lake/src/schema/mod.rs:measured_verdict_sql("v")
SELECT CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN NULL ELSE v.observed END AS observed, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN 'inconclusive' ELSE v.state END AS state, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN NULL ELSE v.margin END AS margin FROM nfr_verdicts AS v;

-- tumult-lake/src/schema/mod.rs:hypothesis_met_sql("e")
SELECT coalesce(
        e.hypothesis_after_met,
        CASE WHEN NOT e.hypothesis_before_met THEN FALSE END
    ) AS hypothesis_met FROM experiments AS e;

-- tumult-lake/src/schema/mod.rs:run_root_sql("s")
SELECT s.span_id FROM spans AS s WHERE s.span_name = 'resilience.experiment';

-- tumult-lake/src/schema/mod.rs:run_completion_join_sql("s", "l", Some(1_774_980_000_000_000_000))
SELECT s.experiment_id, l.ts_ns FROM run_roots AS s LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= 1774980000000000000
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS l ON s.experiment_id = l.experiment_id;

-- tumult-lake/src/schema/mod.rs:run_environment_sql("r", "e") over run_telemetry_join_sql("r", "e")
SELECT r.id, COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) AS env FROM runs AS r LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id;

-- tumult-lake/src/migrate/mod.rs:LEDGER_DDL
CREATE TABLE IF NOT EXISTS schema_ledger (
    step BIGINT NOT NULL,
    name VARCHAR NOT NULL,
    checksum VARCHAR NOT NULL,
    applied_at_ns BIGINT NOT NULL,
    tumult_version VARCHAR NOT NULL
);

-- tumult-lake/src/migrate/mod.rs:HAS_LEDGER
SELECT count(*) > 0
FROM duckdb_tables()
WHERE
    database_name = current_database()
    AND schema_name = 'main'
    AND table_name = 'schema_ledger';

-- tumult-lake/src/migrate/mod.rs:LEDGER_ROWS
SELECT
    step,
    name,
    checksum
FROM schema_ledger
ORDER BY step;

-- tumult-lake/src/migrate/mod.rs:LEDGER_INSERT
INSERT INTO schema_ledger (step, name, checksum, applied_at_ns, tumult_version)
VALUES (?, ?, ?, ?, ?);

-- tumult-lake/src/migrate/mod.rs:STORED_VERSION
SELECT value FROM schema_meta
WHERE key = 'version';

-- tumult-lake/src/migrate/mod.rs:VERSION_RAISE
UPDATE schema_meta SET value = ?
WHERE key = 'version' AND value < ?;

-- tumult-lake/src/migrate/mod.rs:VERSION_INSERT
INSERT INTO schema_meta (key, value) VALUES ('version', ?);

-- tumult-lake/src/migrate/mod.rs:CHECKPOINT
-- Not linted: sqlfluff has no grammar for CHECKPOINT.
-- CHECKPOINT;

-- tumult-lake/src/migrate/converge.rs:LEGACY_USER
INSERT INTO users VALUES ('legacy', 'legacy', '!', 'viewer', FALSE, TRUE, 0);

-- tumult-lake/migrations/V27__break_glass_default.sql
-- Step 27. A lake first made by 2.19.0 to 2.22.0 (DuckDB 1.5) keeps the
-- default of approval_requests.break_glass as CAST('f' AS BOOLEAN). The value
-- is the same, but the catalog differs from a new lake. Write it again.
ALTER TABLE approval_requests ALTER COLUMN break_glass SET DEFAULT FALSE;

-- tumult-lake/migrations/V28__score_input_history.sql
-- Step 28, DORA gap G11: keep the inputs of the score. The function
-- register is written again on every sync, so each version of it is kept,
-- and each set of house parameters. Each stored day names the register
-- version, the parameters hash and the requirement registry version it
-- was scored with. A day stored before this step reads NULL there. No key
-- and no index, like the other tables that receive writes. Each statement
-- is IF NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS ict_register_history (
    version BIGINT NOT NULL,
    content_hash VARCHAR NOT NULL,
    register_json VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS house_params_history (
    params_hash VARCHAR NOT NULL,
    params_json VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

ALTER TABLE requirement_status_daily ADD COLUMN IF NOT EXISTS register_version BIGINT;
ALTER TABLE requirement_status_daily ADD COLUMN IF NOT EXISTS params_hash VARCHAR;
ALTER TABLE requirement_status_daily ADD COLUMN IF NOT EXISTS registry_version VARCHAR;
ALTER TABLE maturity_daily ADD COLUMN IF NOT EXISTS register_version BIGINT;
ALTER TABLE maturity_daily ADD COLUMN IF NOT EXISTS params_hash VARCHAR;
ALTER TABLE maturity_daily ADD COLUMN IF NOT EXISTS registry_version VARCHAR;

-- tumult-lake/migrations/V29__service_level_objectives.sql
-- Step 29: the service level objectives a team defines. slo_definitions
-- keeps every version of each SLO, named by slo_id and version: a save that
-- changes the SLO or its status adds a version, so a stored day or run can
-- name the version it was judged by. spec_json is the SLO as Tumult checks
-- it, and content_hash the SHA-256 of that text. slo_daily keeps the good
-- and the valid events of an SLO version on a day in an environment, so a
-- window adds up days and does not depend on how long spans stay.
-- run_slo_impacts keeps what a run did to each SLO it checked.
-- nfr_verdicts.slo_id names the SLO an objective came from, NULL on the
-- rows stored before this step. No key and no index, like the other tables
-- that receive writes: the writer numbers the versions. Each statement is
-- IF NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS slo_definitions (
    slo_id VARCHAR NOT NULL,
    version BIGINT NOT NULL,
    status VARCHAR NOT NULL,
    spec_json VARCHAR NOT NULL,
    content_hash VARCHAR NOT NULL,
    created_by VARCHAR NOT NULL,
    created_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS slo_daily (
    slo_id VARCHAR NOT NULL,
    slo_version BIGINT NOT NULL,
    as_of DATE NOT NULL,
    environment VARCHAR,
    good BIGINT NOT NULL,
    valid BIGINT NOT NULL,
    computed_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS run_slo_impacts (
    experiment_id VARCHAR NOT NULL,
    slo_id VARCHAR NOT NULL,
    bad_events BIGINT,
    budget_burned DOUBLE,
    downtime_seen_s DOUBLE,
    projected_downtime_s DOUBLE,
    rts_json VARCHAR
);

ALTER TABLE nfr_verdicts ADD COLUMN IF NOT EXISTS slo_id VARCHAR;

-- tumult-lake/migrations/V30__incidents.sql
-- DORA gap G8: the incidents a financial entity imports, from files of
-- tumult.incidents/v1. Each import is kept, each report of an incident is a
-- version, and each link of an incident to a function, service, workload
-- or test is a row. Nothing is changed or deleted: the view incident_latest
-- reads the newest version of each incident. No key and no index, like the
-- other tables that receive writes. Each statement is IF NOT EXISTS, like
-- the DDL of step 26.
CREATE TABLE IF NOT EXISTS incident_imports (
    import_id VARCHAR NOT NULL,
    lei VARCHAR NOT NULL,
    source_format VARCHAR NOT NULL,
    file_sha256 VARCHAR NOT NULL,
    period_from DATE NOT NULL,
    period_to DATE NOT NULL,
    imported_by VARCHAR NOT NULL,
    imported_at_ns BIGINT NOT NULL,
    incident_count BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS incident_versions (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    authority_ref VARCHAR,
    stage VARCHAR NOT NULL,
    submitted_at_ns BIGINT NOT NULL,
    content_sha256 VARCHAR NOT NULL,
    fields_json VARCHAR NOT NULL,
    records_json VARCHAR NOT NULL,
    source VARCHAR NOT NULL,
    import_id VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS incident_links (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    kind VARCHAR NOT NULL,
    target VARCHAR NOT NULL,
    added_by VARCHAR NOT NULL,
    added_at_ns BIGINT NOT NULL,
    import_id VARCHAR
);

-- tumult-lake/migrations/V31__service_changes.sql
-- DORA gap G19: the changes of a service that a person or a CI job
-- records, so that a later rule can say when a critical or important
-- function needs a test after a change. One row per recorded change; a
-- row is never changed or removed. A change seen in telemetry is not
-- copied here: the sightings rollup keeps it. The environment is NULL when
-- the change names none, as in the rollup. `substantive` is what the
-- recorder declares, NULL when the house rule decides. No key and no
-- index, like the other tables that receive writes: a service changes a
-- few times a day, so a read by service and time scans a small table. The
-- statement is IF NOT EXISTS, like the DDL of the steps before it.
CREATE TABLE IF NOT EXISTS service_changes (
    id VARCHAR NOT NULL,
    service_name VARCHAR NOT NULL,
    environment VARCHAR,
    service_version VARCHAR NOT NULL,
    previous_version VARCHAR,
    changed_at_ns BIGINT NOT NULL,
    source VARCHAR NOT NULL,
    reference VARCHAR,
    substantive BOOLEAN,
    recorded_by VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

-- tumult-lake/migrations/V32__roi_imports.sql
-- DORA gap G9: the register of information a financial entity imports, from
-- an EBA report package or its table files. Each import is kept with the
-- rows of the four templates Tumult reads: B_06.01 functions, B_05.01
-- providers, B_02.02 the services that support each function, and B_07.01
-- the assessment of each service. Each row keeps the raw EBA codes and its
-- line in the file. Cost columns and notice periods are not kept, and the
-- personal data of a provider that is a person is dropped or kept as a
-- hash (redacted is true). Nothing is changed or deleted. No key and no
-- index, like the other tables that receive writes. Each statement is IF
-- NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS roi_imports (
    import_id VARCHAR NOT NULL,
    lei VARCHAR NOT NULL,
    scope VARCHAR,
    ref_date DATE,
    module VARCHAR,
    file_name VARCHAR NOT NULL,
    file_sha256 VARCHAR NOT NULL,
    imported_by VARCHAR NOT NULL,
    imported_at_ns BIGINT NOT NULL,
    function_rows BIGINT NOT NULL,
    provider_rows BIGINT NOT NULL,
    service_link_rows BIGINT NOT NULL,
    assessment_rows BIGINT NOT NULL,
    warnings_json VARCHAR NOT NULL
);

-- B_06.01, columns c0010 to c0100.
CREATE TABLE IF NOT EXISTS roi_functions (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    function_code VARCHAR,
    activity VARCHAR,
    function_name VARCHAR,
    lei VARCHAR,
    criticality VARCHAR,
    reasons VARCHAR,
    assessed_on DATE,
    rto_hours BIGINT,
    rpo_hours BIGINT,
    impact VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- B_05.01, columns c0010 to c0080, c0110 and c0120.
CREATE TABLE IF NOT EXISTS roi_providers (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    provider_code VARCHAR,
    code_type VARCHAR,
    other_code VARCHAR,
    other_code_type VARCHAR,
    legal_name VARCHAR,
    latin_name VARCHAR,
    person_type VARCHAR,
    hq_country VARCHAR,
    parent_code VARCHAR,
    parent_code_type VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- B_02.02, columns c0010 to c0090 and c0130 to c0180.
CREATE TABLE IF NOT EXISTS roi_service_links (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    contract_ref VARCHAR,
    entity_lei VARCHAR,
    provider_code VARCHAR,
    provider_code_type VARCHAR,
    function_code VARCHAR,
    service_type VARCHAR,
    starts_on DATE,
    ends_on DATE,
    termination_reason VARCHAR,
    provision_country VARCHAR,
    stores_data VARCHAR,
    storage_country VARCHAR,
    processing_country VARCHAR,
    sensitiveness VARCHAR,
    reliance VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- B_07.01, columns c0010 to c0120.
CREATE TABLE IF NOT EXISTS roi_assessments (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    contract_ref VARCHAR,
    provider_code VARCHAR,
    provider_code_type VARCHAR,
    service_type VARCHAR,
    substitutability VARCHAR,
    substitutability_reason VARCHAR,
    last_audit_on DATE,
    exit_plan VARCHAR,
    reintegration VARCHAR,
    discontinuing_impact VARCHAR,
    alternatives VARCHAR,
    alternatives_text VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- tumult-lake/migrations/V33__incident_submission_time.sql
-- The reports of step 30 keep whether their file gives the time each was
-- sent. A report to Finansinspektionen gives only its day, and a CSSF file
-- gives one time for all its sections, so such a report keeps the latest
-- time it was sent by, and false here. A report is never called late by a
-- time its file does not give. A version stored before this step reads as
-- given, as it did. Like the DDL of step 26, the statement is IF NOT EXISTS.
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS submitted_at_given BOOLEAN DEFAULT TRUE;

-- tumult-lake/migrations/V34__slo_band_at_start.sql
-- Step 34: run_slo_impacts keeps the test advice band each SLO had when
-- the run started (room, care, protect or freeze), so the evidence says why
-- the test ran then. NULL when the run could not read the budget of the
-- SLO, and on the rows stored before this step. Like the DDL of step 26,
-- the statement is IF NOT EXISTS.
ALTER TABLE run_slo_impacts ADD COLUMN IF NOT EXISTS band_at_start VARCHAR;

-- tumult-lake/migrations/V35__token_kind.sql
-- Step 35: a token is for the HTTP API or for MCP. A token for MCP names
-- its user to the MCP server and opens no route of the API, and a token for
-- the API does not name anyone to MCP. Each token stored before this step
-- is a token for the API, as it was. Like the DDL of step 26, the statement
-- is IF NOT EXISTS.
ALTER TABLE tokens ADD COLUMN IF NOT EXISTS kind VARCHAR DEFAULT 'api';

-- tumult-lake/migrations/V36__approval_binding.sql
-- Step 36: an approval binds the tools of its plan, and a run names its
-- people. approval_requests.tools is a JSON object of each tool the plan
-- uses and its digest, NULL on a request stored before this step: its next
-- approval stores it. approval_requests.binding counts what the request was
-- bound to: 1 when it was made, and one more each time a change bound it
-- again. The experiments columns name who asked for a run of
-- the daemon, who approved it and who broke the glass, NULL on every other
-- run and on the rows stored before this step. Like the DDL of step 26,
-- each statement is IF NOT EXISTS.
ALTER TABLE approval_requests ADD COLUMN IF NOT EXISTS tools JSON;
ALTER TABLE approval_requests ADD COLUMN IF NOT EXISTS binding BIGINT DEFAULT 1;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS requested_by VARCHAR;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS approved_by VARCHAR;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS break_glass_by VARCHAR;

-- tumult-lake/migrations/V37__experiment_drafts.sql
-- Step 37: the drafts of experiments. A draft is a definition of
-- run_registry with the kind 'draft', which has the text and its hash and an
-- id of its own: a file with the same text is another row. A row here says
-- that a version was asked for: the first row of a version made it, and a
-- later row with the same version asks for its text again, so the newest row
-- of a draft names the version that was asked for last. It says who asked for it, through which
-- client, for which environment, from which candidate and why. drafted_by_id
-- is the id of the user, client the name the client of an agent gave itself,
-- NULL when no agent asked. reasons_json is what the generator said of the
-- candidate when the version was made. A row is never changed or removed. No
-- key and no index, like the other tables that receive writes. The statement
-- is IF NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS experiment_drafts (
    id VARCHAR NOT NULL,
    version BIGINT NOT NULL,
    kind VARCHAR NOT NULL,
    registry_id VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    candidate VARCHAR NOT NULL,
    drafted_by VARCHAR NOT NULL,
    drafted_by_id VARCHAR NOT NULL,
    client VARCHAR,
    reasons_json VARCHAR NOT NULL,
    drafted_at_ns BIGINT NOT NULL
);

-- tumult-lake/migrations/V38__alert_events.sql
-- Step 38: the alerts that other tools sent, such as Alertmanager and
-- Grafana, and the one environment of a token that may send them. One row
-- is one alert from its start to its end: a repeat, or the word that it
-- ended, moves last_seen_ns and notices of its row, and an alert that fires
-- again has another start and so another row. id is a hash of the source,
-- the environment, the fingerprint and the start, which is the key. These
-- rows are no report to an authority: the incident_* tables hold those.
-- summary and sent_json are text of others, kept short and without control
-- characters. The run an alert was noticed in is not stored: a read works
-- it out, since a run can reach the lake after its alert. No key and no
-- index, like the other tables that receive writes. The statements are IF
-- NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS alert_events (
    id VARCHAR NOT NULL,
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    fingerprint VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    service VARCHAR,
    severity VARCHAR,
    summary VARCHAR,
    started_at_ns BIGINT NOT NULL,
    resolved_at_ns BIGINT,
    first_seen_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    notices BIGINT NOT NULL,
    sent_json VARCHAR NOT NULL
);
ALTER TABLE tokens ADD COLUMN IF NOT EXISTS environment VARCHAR;

-- tumult-lake/migrations/V39__topology_by_source.sql
-- Step 39: the declared topology by source. Each source of it, a file or an
-- importer, says what it knows in rows of its own, and an import replaces the
-- rows of its own source only. The service nodes and the depends_on edges of
-- the run_id '__topology__' in graph_nodes and graph_edges are made from
-- these rows: one node for each service, whatever the number of its sources.
-- What the lake holds came from a file that a person imported, so it goes to
-- the source 'file'. No time was kept, so imported_at_ns is NULL. A service
-- that only an edge names is declared too. position keeps the order of the
-- file. No key and no index, like the other tables that receive writes.
CREATE TABLE IF NOT EXISTS topology_services (
    source VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    owner VARCHAR,
    tier VARCHAR,
    position BIGINT NOT NULL,
    imported_at_ns BIGINT
);
CREATE TABLE IF NOT EXISTS topology_dependencies (
    source VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    depends_on VARCHAR NOT NULL,
    position BIGINT NOT NULL,
    imported_at_ns BIGINT
);
INSERT INTO topology_services (source, service, owner, tier, position, imported_at_ns)
WITH named AS (
    SELECT id FROM graph_nodes
    WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true'
    UNION
    SELECT src FROM graph_edges
    WHERE run_id = '__topology__' AND rel = 'depends_on'
    UNION
    SELECT dst FROM graph_edges
    WHERE run_id = '__topology__' AND rel = 'depends_on'
)

SELECT
    'file' AS source,
    substr(named.id, 5) AS service,
    json_extract_string(n.attrs, '$.owner') AS owner,
    json_extract_string(n.attrs, '$.tier') AS tier,
    row_number() OVER (ORDER BY named.id) AS position,
    NULL AS imported_at_ns
FROM named
LEFT JOIN graph_nodes AS n ON named.id = n.id
WHERE starts_with(named.id, 'svc:');
INSERT INTO topology_dependencies (source, service, depends_on, position, imported_at_ns)
SELECT
    'file' AS source,
    substr(src, 5) AS service,
    substr(dst, 5) AS depends_on,
    row_number() OVER (ORDER BY min(rowid)) AS position,
    NULL AS imported_at_ns
FROM graph_edges
WHERE
    run_id = '__topology__' AND rel = 'depends_on'
    AND starts_with(src, 'svc:') AND starts_with(dst, 'svc:')
GROUP BY src, dst;

-- tumult-lake/migrations/V40__outside_facts.sql
-- Step 40: what the connectors read from the tools a team already uses, such
-- as SigNoz. source is the name of the connector in the file of the
-- operator, and environment the one that file gives it. A row is what one
-- source saw: nothing here is declared, and what two sources saw is never
-- added up. first_seen_ns and last_seen_ns are the times the source saw it,
-- by the end of the window that Tumult asked for. confirmed_ns is when Tumult
-- last asked and it was there. The rates are those of the last window, NULL
-- when the source gives none. server_kind is 'service' or 'peer', NULL when
-- the source does not say. A row of outside_series_hourly is one complete
-- UTC hour of one series. connector_feeds is how far each connector has read
-- each feed, so a restart goes on where it was, and connector_runs the runs
-- it told its tool of. alert_events.connector is the connector that found
-- the alert in its tool, and confirmed_ns when it last did, both NULL when
-- only a message told of the alert. The names are texts of others, kept
-- short and without control characters. No key and no index, like the other
-- tables that receive writes. The statements are IF NOT EXISTS, like the
-- DDL of step 26.
CREATE TABLE IF NOT EXISTS outside_services (
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    remote_id VARCHAR,
    calls_per_s DOUBLE,
    error_share DOUBLE,
    p99_ns DOUBLE,
    first_seen_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    confirmed_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS outside_calls (
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    client VARCHAR NOT NULL,
    server VARCHAR NOT NULL,
    server_kind VARCHAR,
    calls_per_s DOUBLE,
    error_share DOUBLE,
    p99_ns DOUBLE,
    first_seen_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    confirmed_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS outside_series_hourly (
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    series VARCHAR NOT NULL,
    hour_ns BIGINT NOT NULL,
    low DOUBLE NOT NULL,
    mean DOUBLE NOT NULL,
    high DOUBLE NOT NULL,
    points BIGINT NOT NULL,
    confirmed_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS connector_feeds (
    connector VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    feed VARCHAR NOT NULL,
    read_to_ns BIGINT,
    last_try_ns BIGINT NOT NULL,
    last_good_ns BIGINT,
    next_try_ns BIGINT NOT NULL,
    failures BIGINT NOT NULL,
    problem VARCHAR,
    note VARCHAR,
    facts BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS connector_runs (
    connector VARCHAR NOT NULL,
    run_id VARCHAR NOT NULL,
    sent_at_ns BIGINT NOT NULL
);
ALTER TABLE alert_events ADD COLUMN IF NOT EXISTS connector VARCHAR;
ALTER TABLE alert_events ADD COLUMN IF NOT EXISTS confirmed_ns BIGINT;

-- tumult-lake/migrations/V41__incident_causes.sql
-- Step 41: what a person confirmed of the text about an incident, such as a
-- post-mortem. symptom is the name of a row of the table of symptoms of the
-- generator, and words_json the words of that table that the text held, as
-- a JSON list, empty when the person named the symptom without a text. The
-- text itself is never kept: text_sha256 says which one it was, NULL without
-- one. An incident has each symptom once. No key and no index, like the
-- other tables that receive writes. The statement is IF NOT EXISTS, like
-- the DDL of step 26.
CREATE TABLE IF NOT EXISTS incident_causes (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    symptom VARCHAR NOT NULL,
    words_json VARCHAR NOT NULL,
    text_sha256 VARCHAR,
    confirmed_by VARCHAR NOT NULL,
    confirmed_at_ns BIGINT NOT NULL
);

-- tumult-lake/migrations/V42__tool_incidents.sql
-- Step 42: the incidents that a connector reads from an incident tool, such
-- as PagerDuty, are rows of incident_versions too. lei is then 'tool:' and
-- the name of the connector, which is no LEI, so no score of DORA reads
-- them, and source is the kind of the tool. Such an incident is no report to
-- an authority: its stage is 'none', it has one row, and an update of the
-- tool changes that row. environment is the one of the connector, and
-- tool_json what the tool says of the incident beside its text: its status,
-- its severity, its times, its services and its page. text_asked_ns is when
-- Tumult last asked for its post-mortem, NULL before the first time. All
-- three are NULL for a report to an authority.
--
-- The title and the post-mortem are in incident_texts, one row for each
-- incident that has a text, because not everybody may read them: no SQL of
-- a caller reads that table. No key and no index, like the other tables of
-- the incidents. The statements are IF NOT EXISTS, like the DDL of step 26.
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS environment VARCHAR;
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS tool_json VARCHAR;
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS text_asked_ns BIGINT;

CREATE TABLE IF NOT EXISTS incident_texts (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    title VARCHAR NOT NULL,
    post_mortem VARCHAR
);

-- tumult-lake/migrations/V43__planned_outages.sql
-- Step 43: a run keeps what each guard with back_within_s measured of the
-- outage it waited for. experiments.planned_outages is a JSON list of
-- {guard, allowed_s, down_after_s, back_after_s}, in seconds from the start of
-- the method; back_after_s is left out for a target that was not seen back.
-- NULL on a run without such an outage and on the rows stored before this step.
-- Like the DDL of step 26, the statement is IF NOT EXISTS.
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS planned_outages VARCHAR;

-- tumult-lake/migrations/V44__looks.sql
-- Step 44: a run keeps where each of its checks looked from. experiments.looks
-- is a JSON list of {step, layer, by}: layer is black, grey, white or none, and
-- is left out for a check that does not say it; by is step when the author of
-- the test said it. An empty list is a run whose checks did not run. NULL on
-- the rows stored before this step and on a run of an older Tumult.
-- Like the DDL of step 26, the statement is IF NOT EXISTS.
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS looks VARCHAR;

-- tumult-lake/src/sql/alerts.rs:NOTE_ALERT
UPDATE alert_events SET
    resolved_at_ns = $1,
    last_seen_ns = greatest(last_seen_ns, $2),
    notices = notices + 1,
    summary = $3,
    sent_json = $4
WHERE
    started_at_ns BETWEEN $5 AND $5 + 999999
    AND (
        id = $6
        OR (connector IS NOT NULL AND environment = $7 AND fingerprint = $8)
    );

-- tumult-lake/src/sql/alerts.rs:INSERT_ALERT
INSERT INTO alert_events (
    id, source, environment, fingerprint, name, service, severity, summary,
    started_at_ns, resolved_at_ns, first_seen_ns, last_seen_ns, notices,
    sent_json
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?);

-- tumult-lake/src/sql/alerts.rs:LAST_NOTICE
SELECT max(last_seen_ns) AS last_ns FROM alert_events
WHERE
    notices > 0
    AND (
        $1 IS NULL
        OR list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), environment)
    );

-- tumult-lake/src/sql/alerts.rs:ALERTS
WITH told AS (
    SELECT
        *,
        CASE
            WHEN resolved_at_ns IS NOT NULL THEN 'past'
            WHEN notices > 0 OR CAST($9 AS VARCHAR) IS NULL THEN 'open'
            WHEN
                list_contains(
                    from_json(CAST($9 AS VARCHAR), '[["VARCHAR"]]'), [connector, environment]
                )
                THEN 'open'
            ELSE 'unknown'
        END AS state
    FROM alert_events
),

kept AS (
    SELECT * FROM told
    WHERE
        (
            $1 IS NULL
            OR list_contains(
                from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), environment
            )
        )
        AND (
            CAST($2 AS BOOLEAN) IS NULL
            OR (state = 'open') = CAST($2 AS BOOLEAN)
        )
        AND (CAST($3 AS VARCHAR) IS NULL OR source = CAST($3 AS VARCHAR))
        AND (CAST($4 AS VARCHAR) IS NULL OR service = CAST($4 AS VARCHAR))
        AND (
            CAST($5 AS BIGINT) IS NULL
            OR started_at_ns >= CAST($5 AS BIGINT)
            OR state = 'open'
        )
),


journal_faults AS (
    SELECT
        experiment_id,
        min(started_at_ns) AS at_ns
    FROM activity_results
    WHERE phase = 'method' AND activity_type = 'action'
    GROUP BY experiment_id
),

trace_faults AS (
    SELECT
        trace_id,
        min(ts_ns) AS at_ns
    FROM spans
    WHERE span_name = 'resilience.action'
    GROUP BY trace_id
),

tests AS (
    SELECT
        r.experiment_id,
        r.experiment_name,
        r.target_system,
        r.target_environment,
        coalesce(j.at_ns, t.at_ns, r.ts_ns) AS fault_at_ns,
        r.ts_ns + r.duration_ns AS ended_at_ns
    FROM run_roots AS r
    LEFT JOIN journal_faults AS j ON r.experiment_id = j.experiment_id
    LEFT JOIN trace_faults AS t ON r.trace_id = t.trace_id
    WHERE r.experiment_id IS NOT NULL AND r.target_system IS NOT NULL
),

noticed AS (
    SELECT
        k.id,
        t.experiment_id AS run_id,
        t.experiment_name AS run_name,
        k.started_at_ns - t.fault_at_ns AS detected_after_ns
    FROM kept AS k
    INNER JOIN tests AS t
        ON
            k.service = t.target_system
            AND k.environment = t.target_environment
            AND k.started_at_ns >= t.fault_at_ns
            AND k.started_at_ns <= t.ended_at_ns + CAST($7 AS BIGINT)
    QUALIFY
        row_number() OVER (
            PARTITION BY k.id
            ORDER BY t.fault_at_ns DESC, t.experiment_id ASC
        ) = 1
)

SELECT
    k.*,
    n.run_id,
    n.run_name,
    n.detected_after_ns
FROM kept AS k
LEFT JOIN noticed AS n ON k.id = n.id
WHERE CAST($6 AS VARCHAR) IS NULL OR n.run_id = CAST($6 AS VARCHAR)
ORDER BY k.started_at_ns DESC, k.id ASC
LIMIT $8;

-- tumult-lake/src/sql/alerts.rs:ALERTS_BY_NAME
WITH told AS (
    SELECT
        *,
        CASE
            WHEN resolved_at_ns IS NOT NULL THEN 'past'
            WHEN notices > 0 OR CAST($9 AS VARCHAR) IS NULL THEN 'open'
            WHEN
                list_contains(
                    from_json(CAST($9 AS VARCHAR), '[["VARCHAR"]]'), [connector, environment]
                )
                THEN 'open'
            ELSE 'unknown'
        END AS state
    FROM alert_events
),

kept AS (
    SELECT * FROM told
    WHERE
        (
            $1 IS NULL
            OR list_contains(
                from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), environment
            )
        )
        AND (
            CAST($2 AS BOOLEAN) IS NULL
            OR (state = 'open') = CAST($2 AS BOOLEAN)
        )
        AND (CAST($3 AS VARCHAR) IS NULL OR source = CAST($3 AS VARCHAR))
        AND (CAST($4 AS VARCHAR) IS NULL OR service = CAST($4 AS VARCHAR))
        AND (
            CAST($5 AS BIGINT) IS NULL
            OR started_at_ns >= CAST($5 AS BIGINT)
            OR state = 'open'
        )
),


journal_faults AS (
    SELECT
        experiment_id,
        min(started_at_ns) AS at_ns
    FROM activity_results
    WHERE phase = 'method' AND activity_type = 'action'
    GROUP BY experiment_id
),

trace_faults AS (
    SELECT
        trace_id,
        min(ts_ns) AS at_ns
    FROM spans
    WHERE span_name = 'resilience.action'
    GROUP BY trace_id
),

tests AS (
    SELECT
        r.experiment_id,
        r.experiment_name,
        r.target_system,
        r.target_environment,
        coalesce(j.at_ns, t.at_ns, r.ts_ns) AS fault_at_ns,
        r.ts_ns + r.duration_ns AS ended_at_ns
    FROM run_roots AS r
    LEFT JOIN journal_faults AS j ON r.experiment_id = j.experiment_id
    LEFT JOIN trace_faults AS t ON r.trace_id = t.trace_id
    WHERE r.experiment_id IS NOT NULL AND r.target_system IS NOT NULL
),

noticed AS (
    SELECT
        k.id,
        t.experiment_id AS run_id,
        t.experiment_name AS run_name,
        k.started_at_ns - t.fault_at_ns AS detected_after_ns
    FROM kept AS k
    INNER JOIN tests AS t
        ON
            k.service = t.target_system
            AND k.environment = t.target_environment
            AND k.started_at_ns >= t.fault_at_ns
            AND k.started_at_ns <= t.ended_at_ns + CAST($7 AS BIGINT)
    QUALIFY
        row_number() OVER (
            PARTITION BY k.id
            ORDER BY t.fault_at_ns DESC, t.experiment_id ASC
        ) = 1
)

SELECT
    k.environment,
    k.service,
    k.name,
    k.sent_json ->> '$.labels.tumult_symptom' AS symptom,
    count(*) AS alerts,
    count(*) FILTER (WHERE k.state = 'open') AS open,
    min(k.started_at_ns) AS first_started_at_ns,
    max(k.started_at_ns) AS last_started_at_ns,
    max(k.first_seen_ns) AS newest_seen_ns
FROM kept AS k
LEFT JOIN noticed AS n ON k.id = n.id
WHERE
    n.id IS NULL
    AND k.service IS NOT NULL
    AND k.state <> 'unknown'
    AND k.started_at_ns > (
        SELECT max(l.started_at_ns) FROM kept AS l
        WHERE l.state <> 'unknown'
    ) - CAST($6 AS BIGINT)
GROUP BY k.environment, k.service, k.name, symptom
QUALIFY
    row_number() OVER (
        PARTITION BY k.environment, k.service
        ORDER BY last_started_at_ns DESC, k.name ASC, symptom ASC
    ) <= $8
ORDER BY last_started_at_ns DESC, k.environment ASC, k.service ASC, k.name ASC, symptom ASC;

-- tumult-lake/src/sql/causes.rs:CAUSE_KEPT
SELECT count(*) > 0 FROM incident_causes
WHERE lei = $1 AND incident_ref = $2 AND symptom = $3;

-- tumult-lake/src/sql/causes.rs:INSERT_CAUSE
INSERT INTO incident_causes (
    lei, incident_ref, symptom, words_json, text_sha256, confirmed_by,
    confirmed_at_ns
)
VALUES (?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/causes.rs:DELETE_CAUSE
DELETE FROM incident_causes WHERE lei = $1 AND incident_ref = $2 AND symptom = $3;

-- tumult-lake/src/sql/causes.rs:CAUSES
SELECT
    symptom,
    words_json,
    text_sha256,
    confirmed_by,
    confirmed_at_ns
FROM incident_causes
WHERE lei = $1 AND incident_ref = $2
ORDER BY confirmed_at_ns ASC, symptom ASC;

-- tumult-lake/src/sql/analytics.rs:EXPERIMENT_EXISTS
SELECT count(*) FROM experiments WHERE experiment_id = ?;

-- tumult-lake/src/sql/analytics.rs:DELETE_EXPERIMENT
DELETE FROM experiments WHERE experiment_id = ?;

-- tumult-lake/src/sql/analytics.rs:AGENTIC_RUN_EXISTS
SELECT count(*) FROM agentic_runs WHERE run_id = ?;

-- tumult-lake/src/sql/analytics.rs:INSERT_AGENTIC_RUN
INSERT INTO agentic_runs (
        run_id, experiment_id, target_type, scenario,
        resilience_score, trace_id, replay_id
    ) VALUES (?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/analytics.rs:INSERT_CONTRACT_OUTCOME
INSERT INTO agentic_contract_outcomes (
        run_id, scenario, contract_type, passed, reason, severity
    ) VALUES (?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/analytics.rs:INSERT_FAULT_APPLICATION
INSERT INTO agentic_fault_applications (
        run_id, scenario, fault_type, applied
    ) VALUES (?, ?, ?, ?);

-- tumult-lake/src/sql/analytics.rs:INSERT_REPLAY_OUTCOME
INSERT INTO agentic_replay_outcomes (
        run_id, replay_id, scenario, passed
    ) VALUES (?, ?, ?, ?);

-- tumult-lake/src/sql/analytics.rs:PURGE_EXPERIMENTS
DELETE FROM experiments WHERE started_at_ns < ? RETURNING experiment_id;

-- tumult-lake/src/sql/analytics.rs:ACTIVITIES_EXPORT
SELECT experiment_id, name, activity_type, status, started_at_ns, duration_ms, output, error, phase FROM activity_results;

-- tumult-lake/src/sql/analytics.rs:DENY_EXTERNAL_ACCESS
SET enable_external_access = false;

-- tumult-lake/src/sql/analytics.rs:INSERT_AUTOPILOT_DECISION
INSERT INTO autopilot_decisions VALUES
    (?, ?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS JSON), ?, ?, CAST(? AS JSON), ?,
     CAST(? AS JSON), CAST(? AS JSON), ?, ?);

-- tumult-lake/src/sql/analytics.rs:INSERT_AUTOPILOT_EVENT
INSERT INTO autopilot_events VALUES (?, ?, ?, CAST(? AS JSON));

-- tumult-lake/src/sql/analytics.rs:LATEST_AUTOPILOT_EVENT_OF_KINDS
SELECT kind FROM autopilot_events
    WHERE decision_id = ? AND kind IN (?, ?, ?)
    ORDER BY at_ns DESC, kind
    LIMIT 1;

-- tumult-lake/src/sql/analytics.rs:INSERT_CHANGE_EVENT
INSERT INTO autopilot_change_events VALUES (?, ?, ?, ?);

-- tumult-lake/src/sql/analytics.rs:CURRENT_DATABASE
SELECT current_database();

-- tumult-lake/src/sql/analytics.rs:TABLE_COLUMNS
SELECT column_name FROM information_schema.columns
    WHERE table_catalog = ? AND table_name = ? ORDER BY ordinal_position;

-- tumult-lake/src/sql/analytics.rs:COUNT_EXPERIMENTS
SELECT count(*) FROM experiments;

-- tumult-lake/src/sql/analytics.rs:COUNT_ACTIVITIES
SELECT count(*) FROM activity_results;

-- tumult-lake/src/sql/analytics.rs:run_tally()
SELECT
    count(*) FILTER (WHERE r.verdict = 'pass') AS passed,
    count(*) FILTER (WHERE r.verdict = 'fail') AS failed,
    count(*) FILTER (WHERE r.verdict = 'no_evidence') AS no_evidence,
    count(*) FILTER (WHERE r.verdict = 'pass') / nullif(count(*) FILTER (WHERE r.verdict IN ('pass', 'fail')), 0) AS pass_rate
FROM (
    SELECT CASE lower(status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END AS verdict
    FROM experiments
) AS r;

-- tumult-lake/src/sql/approvals.rs:INSERT_REQUEST
INSERT INTO approval_requests (run_id, tier, pin_hash, env, target, quorum_required, requested_by, requested_at_ns, expires_at_ns, tools) VALUES (?,?,?,?,?,?,?,?,?,CAST(? AS JSON));

-- tumult-lake/src/sql/approvals.rs:INSERT_DECISION
INSERT INTO approval_decisions (run_id, approver, decision, note, decided_at_ns) VALUES (?,?,?,?,?);

-- tumult-lake/src/sql/approvals.rs:COUNT_IN_STATE
SELECT COUNT(*) FROM runs WHERE id = ? AND state = ?;

-- tumult-lake/src/sql/approvals.rs:CONSUME
UPDATE approval_requests SET consumed_at_ns = ? WHERE run_id = ?;

-- tumult-lake/src/sql/approvals.rs:BREAK_GLASS
UPDATE approval_requests SET break_glass = TRUE, break_glass_by = ?, break_glass_justification = ? WHERE run_id = ?;

-- tumult-lake/src/sql/approvals.rs:QUEUE
SELECT r.id AS run_id, r.state, r.queued_at_ns, r.params_json, g.name AS definition_name, q.* EXCLUDE (run_id), (SELECT COUNT(*) FROM approval_decisions d WHERE d.run_id = r.id AND d.decision = 'approved') AS approved_count, (SELECT any_value(s.name) FROM run_schedules s WHERE s.last_run_id = r.id) AS schedule_name FROM runs r JOIN approval_requests q ON q.run_id = r.id LEFT JOIN run_registry g ON g.id = r.registry_id WHERE r.state = 'pending_approval' ORDER BY q.requested_at_ns;

-- tumult-lake/src/sql/approvals.rs:REQUESTER
SELECT requested_by, env FROM approval_requests WHERE run_id = ?;

-- tumult-lake/src/sql/approvals.rs:DECISION_OF
SELECT approver FROM approval_decisions WHERE run_id = ? AND approver = ? AND decision <> 'voided';

-- tumult-lake/src/sql/approvals.rs:COUNT_BOUND
SELECT COUNT(*) FROM approval_requests WHERE run_id = ? AND pin_hash = ? AND binding = ?;

-- tumult-lake/src/sql/approvals.rs:COUNT_STANDING
SELECT COUNT(*) FROM approval_decisions d JOIN approval_requests q ON q.run_id = d.run_id WHERE d.run_id = ? AND d.decision = 'approved' AND q.expires_at_ns >= ? AND NOT EXISTS (SELECT 1 FROM approval_decisions r WHERE r.run_id = d.run_id AND r.decision = 'rejected');

-- tumult-lake/src/sql/approvals.rs:VOID_APPROVALS
UPDATE approval_decisions SET decision = 'voided' WHERE run_id = ? AND decision = 'approved';

-- tumult-lake/src/sql/approvals.rs:BIND_AGAIN
UPDATE approval_requests SET pin_hash = ?, tools = CAST(? AS JSON), tier = ?, binding = binding + 1, break_glass = FALSE, break_glass_by = NULL, break_glass_justification = NULL WHERE run_id = ? AND pin_hash = ? AND binding = ? AND consumed_at_ns IS NULL;

-- tumult-lake/src/sql/approvals.rs:BIND_FILES
UPDATE approval_requests SET pin_hash = ?, tools = CAST(? AS JSON), binding = binding + 1 WHERE run_id = ? AND pin_hash = ? AND binding = ? AND break_glass = TRUE AND consumed_at_ns IS NULL;

-- tumult-lake/src/sql/approvals.rs:BIND_TOOLS
UPDATE approval_requests SET pin_hash = ?, tools = CAST(? AS JSON), binding = binding + 1 WHERE run_id = ? AND pin_hash = ? AND tools IS NULL AND consumed_at_ns IS NULL;

-- tumult-lake/src/sql/approvals.rs:ASKED_BY
SELECT actor FROM run_audit WHERE run_id = ? AND event IN ('requested', 'enqueued') ORDER BY at_ns LIMIT 1;

-- tumult-lake/src/sql/approvals.rs:ALLOWED
SELECT detail FROM run_audit WHERE run_id = ? AND event = 'allowed_test' ORDER BY at_ns LIMIT 1;

-- tumult-lake/src/sql/approvals.rs:allowed_runs(50, 0)
SELECT r.id AS run_id, g.name AS definition_name, r.started_at_ns AS started_at_ns, r.state AS run_state, a.detail AS allowed, json_extract_string(c.detail, '$.env') AS env FROM run_audit a JOIN runs r ON r.id = a.run_id LEFT JOIN run_registry g ON g.id = r.registry_id LEFT JOIN run_audit c ON c.run_id = a.run_id AND c.event = 'requested_context' WHERE a.event = 'allowed_test' AND r.started_at_ns BETWEEN CAST(? AS BIGINT) AND CAST(? AS BIGINT) ORDER BY r.started_at_ns DESC, r.id LIMIT 50;

-- tumult-lake/src/sql/approvals.rs:allowed_runs(50, 2)
SELECT r.id AS run_id, g.name AS definition_name, r.started_at_ns AS started_at_ns, r.state AS run_state, a.detail AS allowed, json_extract_string(c.detail, '$.env') AS env FROM run_audit a JOIN runs r ON r.id = a.run_id LEFT JOIN run_registry g ON g.id = r.registry_id LEFT JOIN run_audit c ON c.run_id = a.run_id AND c.event = 'requested_context' WHERE a.event = 'allowed_test' AND r.started_at_ns BETWEEN CAST(? AS BIGINT) AND CAST(? AS BIGINT) AND json_extract_string(c.detail, '$.env') IN (?, ?) ORDER BY r.started_at_ns DESC, r.id LIMIT 50;

-- tumult-lake/src/sql/approvals.rs:REQUEST
SELECT * FROM approval_requests WHERE run_id = ?;

-- tumult-lake/src/sql/approvals.rs:DECISIONS
SELECT * FROM approval_decisions WHERE run_id = ? ORDER BY decided_at_ns;

-- tumult-lake/src/sql/approvals.rs:requests(50)
SELECT q.*, g.name AS definition_name, r.state AS run_state, (SELECT COUNT(*) FROM approval_decisions d WHERE d.run_id = q.run_id AND d.decision = 'approved') AS approved_count, (SELECT COUNT(*) FROM approval_decisions d WHERE d.run_id = q.run_id AND d.decision = 'rejected') AS rejected_count, (SELECT list(d.approver ORDER BY d.decided_at_ns) FROM approval_decisions d WHERE d.run_id = q.run_id AND d.decision = 'approved') AS approvers FROM approval_requests q LEFT JOIN runs r ON r.id = q.run_id LEFT JOIN run_registry g ON g.id = r.registry_id ORDER BY q.requested_at_ns DESC LIMIT 50;

-- tumult-lake/src/sql/approvals.rs:expired_pending(1_774_980_000_000_000_000)
SELECT r.id AS run_id FROM runs r JOIN approval_requests q ON q.run_id = r.id WHERE r.state = 'pending_approval' AND q.expires_at_ns < 1774980000000000000;

-- tumult-lake/src/sql/approvals.rs:AUDIT_CHAIN
SELECT at_ns, event, detail, actor, prev_hash, new_hash FROM run_audit WHERE run_id = ? ORDER BY at_ns, rowid;

-- tumult-lake/src/sql/auth.rs:INSERT_USER
INSERT INTO users VALUES (?,?,?,?,?,?,?);

-- tumult-lake/src/sql/auth.rs:SET_PASSWORD
UPDATE users SET password_hash = ?, must_change = false WHERE id = ?;

-- tumult-lake/src/sql/auth.rs:RESET_PASSWORD
UPDATE users SET password_hash = ?, must_change = true WHERE id = ?;

-- tumult-lake/src/sql/auth.rs:SET_ROLE
UPDATE users SET role = ? WHERE id = ?;

-- tumult-lake/src/sql/auth.rs:SET_DISABLED
UPDATE users SET disabled = ? WHERE id = ?;

-- tumult-lake/src/sql/auth.rs:INSERT_SESSION
INSERT INTO sessions VALUES (?,?,?,?);

-- tumult-lake/src/sql/auth.rs:DELETE_SESSION
DELETE FROM sessions WHERE id_hash = ?;

-- tumult-lake/src/sql/auth.rs:DELETE_USER_SESSIONS
DELETE FROM sessions WHERE user_id = ?;

-- tumult-lake/src/sql/auth.rs:INSERT_TOKEN
INSERT INTO tokens (id, user_id, name, token_hash, created_at_ns, last_used_at_ns, revoked, expires_at_ns, kind, environment) VALUES (?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/auth.rs:REVOKE_TOKEN
UPDATE tokens SET revoked = true WHERE id = ?;

-- tumult-lake/src/sql/auth.rs:REVOKE_OWN_TOKEN
UPDATE tokens SET revoked = true WHERE id = ? AND user_id = ? AND kind = ?;

-- tumult-lake/src/sql/auth.rs:COUNT_LIVE_TOKENS
SELECT count(*) AS c FROM tokens WHERE kind = ? AND user_id = ? AND revoked = false AND (expires_at_ns IS NULL OR expires_at_ns > ?);

-- tumult-lake/src/sql/auth.rs:REVOKE_USER_TOKENS
UPDATE tokens SET revoked = true WHERE user_id = ?;

-- tumult-lake/src/sql/auth.rs:TOUCH_TOKEN
UPDATE tokens SET last_used_at_ns = ? WHERE token_hash = ?;

-- tumult-lake/src/sql/auth.rs:DELETE_ENV_SCOPES
DELETE FROM user_env_scopes WHERE user_id = ?;

-- tumult-lake/src/sql/auth.rs:INSERT_ENV_SCOPE
INSERT INTO user_env_scopes VALUES (?,?);

-- tumult-lake/src/sql/auth.rs:COUNT_USERS
SELECT count(*) AS c FROM users;

-- tumult-lake/src/sql/auth.rs:COUNT_REAL_USERS
SELECT count(*) AS c FROM users WHERE id != 'legacy';

-- tumult-lake/src/sql/auth.rs:USERS
SELECT * FROM users ORDER BY username;

-- tumult-lake/src/sql/auth.rs:TOKENS
SELECT * FROM tokens ORDER BY created_at_ns DESC, id DESC;

-- tumult-lake/src/sql/auth.rs:TOKENS_OF_USER
SELECT * FROM tokens WHERE user_id = ? ORDER BY created_at_ns DESC, id DESC;

-- tumult-lake/src/sql/auth.rs:USER_BY_USERNAME
SELECT * FROM users WHERE username = ?;

-- tumult-lake/src/sql/auth.rs:USER_BY_ID
SELECT * FROM users WHERE id = ?;

-- tumult-lake/src/sql/auth.rs:SESSION_WITH_USER
SELECT s.id_hash, s.user_id, s.created_at_ns, s.expires_at_ns, u.id AS u_id, u.username AS u_username, u.password_hash AS u_password_hash, u.role AS u_role, u.must_change AS u_must_change, u.disabled AS u_disabled, u.created_at_ns AS u_created_at_ns FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.id_hash = ? AND s.expires_at_ns > ?;

-- tumult-lake/src/sql/auth.rs:TOKEN_WITH_USER
SELECT t.id, t.user_id, t.name, t.token_hash, t.created_at_ns, t.last_used_at_ns, t.revoked, t.expires_at_ns, t.kind, t.environment, u.id AS u_id, u.username AS u_username, u.password_hash AS u_password_hash, u.role AS u_role, u.must_change AS u_must_change, u.disabled AS u_disabled, u.created_at_ns AS u_created_at_ns FROM tokens t JOIN users u ON u.id = t.user_id WHERE t.token_hash = ? AND t.revoked = false AND (t.expires_at_ns IS NULL OR t.expires_at_ns > ?);

-- tumult-lake/src/sql/auth.rs:COUNT_LIVE_TOKENS_FOR
SELECT count(*) AS c FROM tokens t JOIN users u ON u.id = t.user_id WHERE t.kind = $1 AND t.revoked = false AND u.disabled = false AND (t.expires_at_ns IS NULL OR t.expires_at_ns > $2) AND ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), t.environment));

-- tumult-lake/src/sql/auth.rs:ENV_SCOPES
SELECT environment FROM user_env_scopes WHERE user_id = ? ORDER BY environment;

-- tumult-lake/src/sql/caller.rs:EXPLAIN_LOGICAL_PLAN
SET SESSION explain_output = 'optimized_only';

-- tumult-lake/src/sql/caller.rs:EXPLAIN_PHYSICAL_PLAN
SET SESSION explain_output = 'physical_only';

-- tumult-lake/src/sql/caller.rs:NO_OPTIMIZER
SET SESSION enable_optimizer = false;

-- tumult-lake/src/sql/caller.rs:OTHER_OPTIMIZERS
SELECT string_agg(name, ',') AS other_steps
FROM duckdb_optimizers()
WHERE name <> 'unused_columns';

-- tumult-lake/src/sql/caller.rs:turn_off("filter_pushdown,top_n")
SET GLOBAL disabled_optimizers = 'filter_pushdown,top_n';

-- tumult-lake/src/sql/caller.rs:SCHEMA
SELECT made.sql AS made_by
FROM (
    SELECT
        t.sql,
        t.table_name AS made_name,
        1 AS turn
    FROM duckdb_tables() AS t
    WHERE t.database_name = current_database() AND NOT t.internal
    UNION ALL
    SELECT
        v.sql,
        v.view_name AS made_name,
        2 AS turn
    FROM duckdb_views() AS v
    WHERE v.database_name = current_database() AND NOT v.internal
) AS made
ORDER BY made.turn ASC, made.made_name ASC;

-- tumult-lake/src/sql/caller.rs:SERIALIZE
SELECT json_serialize_sql(CAST(? AS VARCHAR));

-- tumult-lake/src/sql/caller.rs:explain("SELECT experiment_id FROM experiments")
EXPLAIN (FORMAT JSON) SELECT experiment_id FROM experiments;

-- tumult-lake/src/sql/changes.rs:INSERT_CHANGE
INSERT INTO service_changes (
       id, service_name, environment, service_version, previous_version,
       changed_at_ns, source, reference, substantive, recorded_by, recorded_at_ns
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/changes.rs:CHANGES
SELECT
       id,
       service_name AS service,
       environment,
       service_version AS version,
       previous_version,
       changed_at_ns,
       source,
       reference,
       substantive,
       recorded_by,
       recorded_at_ns
    FROM service_changes
    WHERE (CAST($1 AS VARCHAR) IS NULL OR service_name = CAST($1 AS VARCHAR))
      AND ($2 IS NULL OR list_contains(
           from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), environment))
      AND (CAST($3 AS BIGINT) IS NULL OR changed_at_ns >= CAST($3 AS BIGINT))
      AND (CAST($4 AS BIGINT) IS NULL OR changed_at_ns <= CAST($4 AS BIGINT))
    ORDER BY changed_at_ns DESC, recorded_at_ns DESC, id ASC
    LIMIT $5;

-- tumult-lake/src/sql/drafts.rs:INSERT_DRAFT_DEFINITION
INSERT INTO run_registry (id, name, definition_toon, content_hash, registered_at_ns, registered_by, kind) VALUES (?,?,?,?,?,?,'draft');

-- tumult-lake/src/sql/drafts.rs:INSERT_DRAFT
INSERT INTO experiment_drafts (id, version, kind, registry_id, environment, candidate, drafted_by, drafted_by_id, client, reasons_json, drafted_at_ns) VALUES (?,?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/drafts.rs:COUNT_DRAFTS_SINCE
SELECT count(*) FROM experiment_drafts WHERE drafted_by_id = ? AND drafted_at_ns > ?;

-- tumult-lake/src/sql/drafts.rs:VERSIONS
SELECT d.*, r.name, r.content_hash, r.definition_toon, max(d.drafted_at_ns) OVER (PARTITION BY d.id, d.version) AS asked_at_ns FROM experiment_drafts AS d INNER JOIN run_registry AS r ON d.registry_id = r.id WHERE d.id = ? QUALIFY row_number() OVER (PARTITION BY d.id, d.version ORDER BY d.drafted_at_ns) = 1 ORDER BY d.version DESC;

-- tumult-lake/src/sql/drafts.rs:IN_ENVIRONMENTS
SELECT d.*, r.name, r.content_hash, r.definition_toon, max(d.drafted_at_ns) OVER (PARTITION BY d.id, d.version) AS asked_at_ns FROM experiment_drafts AS d INNER JOIN run_registry AS r ON d.registry_id = r.id WHERE $1 IS NULL OR list_contains(CAST($1 AS VARCHAR[]), d.environment) QUALIFY row_number() OVER (PARTITION BY d.id, d.version ORDER BY d.drafted_at_ns) = 1 ORDER BY asked_at_ns DESC, d.id, d.version DESC;

-- tumult-lake/src/sql/drafts.rs:OF_DEFINITION
SELECT d.*, r.name, r.content_hash, r.definition_toon, max(d.drafted_at_ns) OVER (PARTITION BY d.id, d.version) AS asked_at_ns FROM experiment_drafts AS d INNER JOIN run_registry AS r ON d.registry_id = r.id WHERE r.content_hash = (SELECT k.content_hash FROM run_registry AS k WHERE k.id = ? LIMIT 1) QUALIFY row_number() OVER (PARTITION BY d.id, d.version ORDER BY d.drafted_at_ns) = 1 ORDER BY d.drafted_at_ns, d.id;

-- tumult-lake/src/sql/drafts.rs:DRAFT_DEFINITIONS
SELECT d.registry_id, min(d.environment) AS environment, min_by(d.version, d.drafted_at_ns) AS version, min_by(d.id, d.drafted_at_ns) AS id FROM experiment_drafts AS d INNER JOIN run_registry AS r ON d.registry_id = r.id WHERE r.kind = 'draft' GROUP BY d.registry_id;

-- tumult-lake/src/sql/drafts.rs:listed(500)
SELECT r.id, r.name, r.content_hash, r.registered_at_ns, r.registered_by, min(d.environment) AS environment, min_by(d.version, d.drafted_at_ns) AS version, min_by(d.id, d.drafted_at_ns) AS draft FROM run_registry AS r INNER JOIN experiment_drafts AS d ON r.id = d.registry_id WHERE r.kind = 'draft' AND ($1 IS NULL OR list_contains(CAST($1 AS VARCHAR[]), d.environment)) GROUP BY r.id, r.name, r.content_hash, r.registered_at_ns, r.registered_by ORDER BY r.registered_at_ns DESC LIMIT 500;

-- tumult-lake/src/sql/entities.rs:COUNT_VERSIONS
SELECT count(*) FROM entity_versions;

-- tumult-lake/src/sql/forecast.rs:PRUNE
DELETE FROM forecasts WHERE rowid IN (SELECT rowid FROM forecasts WHERE created_at_ns < ? ORDER BY created_at_ns, rowid LIMIT ?);

-- tumult-lake/src/sql/forecast.rs:CAP
DELETE FROM forecasts WHERE rowid IN (SELECT rowid FROM forecasts WHERE series_key = ? ORDER BY created_at_ns DESC, rowid DESC OFFSET ?);

-- tumult-lake/src/sql/forecast.rs:insert("[0.1, 0.5, 0.9]", "[[1.0, 2.0, 3.0]]")
INSERT INTO forecasts (series_key, model, model_version, weights_hash, context_start_ns, context_end_ns, context_points, insufficient_history, degenerate_band, horizon, step_ns, quantile_levels, quantiles, created_at_ns) VALUES (?,?,?,?,?,?,?,?,?,?,?, CAST([0.1, 0.5, 0.9] AS DOUBLE[]), CAST([[1.0, 2.0, 3.0]] AS DOUBLE[][]), ?);

-- tumult-lake/src/sql/forecast.rs:latest("=")
SELECT row_to_json(t) AS j FROM (SELECT series_key, model, model_version, weights_hash, context_start_ns, context_end_ns, context_points, insufficient_history, degenerate_band, horizon, step_ns, quantile_levels, quantiles, created_at_ns FROM forecasts WHERE series_key = ? AND model = ? AND step_ns = ? AND horizon = ? AND context_start_ns = ? AND context_end_ns = ? ORDER BY created_at_ns DESC, rowid DESC LIMIT 1) AS t;

-- tumult-lake/src/sql/forecast.rs:latest("<>")
SELECT row_to_json(t) AS j FROM (SELECT series_key, model, model_version, weights_hash, context_start_ns, context_end_ns, context_points, insufficient_history, degenerate_band, horizon, step_ns, quantile_levels, quantiles, created_at_ns FROM forecasts WHERE series_key = ? AND model <> ? AND step_ns = ? AND horizon = ? AND context_start_ns = ? AND context_end_ns = ? ORDER BY created_at_ns DESC, rowid DESC LIMIT 1) AS t;

-- tumult-lake/src/sql/ict.rs:LEGAL_ENTITIES
SELECT lei, name, country, entity_type, competent_authority, profile, flags, feeds, registry_signed_by, registry_signed_at FROM ict_legal_entities ORDER BY lei;

-- tumult-lake/src/sql/ict.rs:FUNCTION_SERVICES
SELECT function_id, kind, pattern FROM ict_function_services ORDER BY position;

-- tumult-lake/src/sql/ict.rs:DELETE_LEGAL_ENTITIES
DELETE FROM ict_legal_entities;

-- tumult-lake/src/sql/ict.rs:INSERT_LEGAL_ENTITY
INSERT INTO ict_legal_entities (lei, name, country, entity_type, competent_authority, profile, flags, feeds, registry_signed_by, registry_signed_at, updated_at_ns) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/ict.rs:DEACTIVATE_FUNCTIONS
UPDATE ict_functions SET active = false, updated_at_ns = ? WHERE active;

-- tumult-lake/src/sql/ict.rs:UPDATE_FUNCTION
UPDATE ict_functions SET name = ?, tier = ?, is_critical_or_important = ?, reasons = ?, last_assessed = ?, rto_s = ?, rpo_s = ?, impact = ?, org_unit = ?, declared = ?, test_plan = ?, active = ?, position = ?, updated_at_ns = ? WHERE function_id = ? AND lei = ? AND licensed_activity = ?;

-- tumult-lake/src/sql/ict.rs:INSERT_FUNCTION
INSERT INTO ict_functions (function_id, register_code, lei, name, licensed_activity, tier, is_critical_or_important, reasons, last_assessed, rto_s, rpo_s, impact, org_unit, declared, test_plan, active, position, registered_at_ns, updated_at_ns) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/ict.rs:DELETE_FUNCTION_SERVICES
DELETE FROM ict_function_services;

-- tumult-lake/src/sql/ict.rs:INSERT_FUNCTION_SERVICE
INSERT INTO ict_function_services (function_id, kind, pattern, position) VALUES (?, ?, ?, ?);

-- tumult-lake/src/sql/ict.rs:DELETE_REQUIREMENT_STATUS
DELETE FROM requirement_status_daily WHERE as_of = DATE '1970-01-01' + CAST(? AS INTEGER) AND function_id = ? AND requirement_id = ?;

-- tumult-lake/src/sql/ict.rs:INSERT_REQUIREMENT_STATUS
INSERT INTO requirement_status_daily (as_of, function_id, requirement_id, status, value, source, computed_at_ns, register_version, params_hash, registry_version) VALUES (DATE '1970-01-01' + CAST(? AS INTEGER), ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/ict.rs:DELETE_MATURITY
DELETE FROM maturity_daily WHERE as_of = DATE '1970-01-01' + CAST(? AS INTEGER) AND lei = ?;

-- tumult-lake/src/sql/ict.rs:INSERT_MATURITY
INSERT INTO maturity_daily (as_of, lei, level, index_value, unknown_share, source, computed_at_ns, register_version, params_hash, registry_version) VALUES (DATE '1970-01-01' + CAST(? AS INTEGER), ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/ict.rs:NEWEST_REGISTER_VERSION
SELECT version, content_hash FROM ict_register_history ORDER BY version DESC LIMIT 1;

-- tumult-lake/src/sql/ict.rs:INSERT_REGISTER_VERSION
INSERT INTO ict_register_history (version, content_hash, register_json, recorded_at_ns) VALUES (?, ?, ?, ?);

-- tumult-lake/src/sql/ict.rs:PARAMS_KEPT
SELECT count(*) > 0 FROM house_params_history WHERE params_hash = ?;

-- tumult-lake/src/sql/ict.rs:INSERT_PARAMS
INSERT INTO house_params_history (params_hash, params_json, recorded_at_ns) VALUES (?, ?, ?);

-- tumult-lake/src/sql/ict.rs:PRUNE_REGISTER_HISTORY
DELETE FROM ict_register_history WHERE recorded_at_ns < ? AND version < (SELECT max(version) FROM ict_register_history) AND version NOT IN (SELECT register_version FROM requirement_status_daily WHERE register_version IS NOT NULL) AND version NOT IN (SELECT register_version FROM maturity_daily WHERE register_version IS NOT NULL);

-- tumult-lake/src/sql/ict.rs:PRUNE_PARAMS_HISTORY
DELETE FROM house_params_history WHERE recorded_at_ns < ? AND recorded_at_ns < (SELECT max(recorded_at_ns) FROM house_params_history) AND params_hash NOT IN (SELECT params_hash FROM requirement_status_daily WHERE params_hash IS NOT NULL) AND params_hash NOT IN (SELECT params_hash FROM maturity_daily WHERE params_hash IS NOT NULL);

-- tumult-lake/src/sql/ict.rs:status_between(20_500, 20_530, 1_000)
SELECT * FROM (SELECT CAST(datediff('day', DATE '1970-01-01', as_of) AS BIGINT) AS as_of_day, function_id, requirement_id, status, value, source, register_version, params_hash, registry_version FROM requirement_status_daily WHERE as_of BETWEEN DATE '1970-01-01' + CAST(20500 AS INTEGER) AND DATE '1970-01-01' + CAST(20530 AS INTEGER) ORDER BY as_of DESC, function_id DESC, requirement_id DESC LIMIT 1000) AS newest ORDER BY as_of_day, function_id, requirement_id;

-- tumult-lake/src/sql/ict.rs:maturity_between(20_500, 20_530)
SELECT CAST(datediff('day', DATE '1970-01-01', as_of) AS BIGINT) AS as_of_day, lei, level, index_value, unknown_share, source, register_version, params_hash, registry_version FROM maturity_daily WHERE lei = ? AND as_of BETWEEN DATE '1970-01-01' + CAST(20500 AS INTEGER) AND DATE '1970-01-01' + CAST(20530 AS INTEGER) ORDER BY as_of;

-- tumult-lake/src/sql/ict.rs:prune_status(20_400)
DELETE FROM requirement_status_daily WHERE as_of < DATE '1970-01-01' + CAST(20400 AS INTEGER);

-- tumult-lake/src/sql/ict.rs:prune_maturity(20_400)
DELETE FROM maturity_daily WHERE as_of < DATE '1970-01-01' + CAST(20400 AS INTEGER);

-- tumult-lake/src/sql/incidents.rs:INSERT_IMPORT
INSERT INTO incident_imports (
    import_id, lei, source_format, file_sha256, period_from, period_to,
    imported_by, imported_at_ns, incident_count
)
VALUES (?, ?, ?, ?, CAST(? AS DATE), CAST(? AS DATE), ?, ?, ?);

-- tumult-lake/src/sql/incidents.rs:INCIDENT_KEPT
SELECT count(*) > 0 FROM incident_versions
WHERE lei = ? AND incident_ref = ?;

-- tumult-lake/src/sql/incidents.rs:VERSION_KEPT
SELECT count(*) > 0 FROM incident_versions
WHERE lei = ? AND incident_ref = ? AND stage = ? AND content_sha256 = ?;

-- tumult-lake/src/sql/incidents.rs:INSERT_VERSION
INSERT INTO incident_versions (
    lei, incident_ref, authority_ref, stage, submitted_at_ns, content_sha256,
    fields_json, records_json, source, import_id, recorded_at_ns,
    submitted_at_given
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/incidents.rs:LINK_KEPT
SELECT count(*) > 0 FROM incident_links
WHERE lei = ? AND incident_ref = ? AND kind = ? AND target = ?;

-- tumult-lake/src/sql/incidents.rs:INSERT_LINK
INSERT INTO incident_links (
    lei, incident_ref, kind, target, added_by, added_at_ns, import_id
)
VALUES (?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/incidents.rs:DELETE_LINK
DELETE FROM incident_links
WHERE lei = ? AND incident_ref = ? AND kind = ? AND target = ?;

-- tumult-lake/src/sql/incidents.rs:IMPORTS
SELECT
    import_id,
    source_format,
    file_sha256,
    CAST(period_from AS VARCHAR) AS period_from,
    CAST(period_to AS VARCHAR) AS period_to,
    imported_by,
    imported_at_ns,
    incident_count
FROM incident_imports
WHERE lei = ?
ORDER BY imported_at_ns, rowid;

-- tumult-lake/src/sql/incidents.rs:VERSIONS
SELECT
    incident_ref,
    authority_ref,
    stage,
    submitted_at_ns,
    content_sha256,
    fields_json,
    records_json,
    source,
    import_id,
    recorded_at_ns,
    coalesce(submitted_at_given, TRUE) AS submitted_at_given
FROM incident_versions
WHERE lei = ?
ORDER BY incident_ref, submitted_at_ns, recorded_at_ns, rowid;

-- tumult-lake/src/sql/incidents.rs:LINKS
SELECT
    incident_ref,
    kind,
    target,
    added_by,
    added_at_ns,
    import_id
FROM incident_links
WHERE lei = ?
ORDER BY incident_ref, added_at_ns, rowid;

-- tumult-lake/src/sql/incidents.rs:LATEST
SELECT
    incident_ref,
    stage,
    major,
    submitted_at_ns,
    versions,
    fields_json,
    records_json
FROM incident_latest
WHERE lei = ?
ORDER BY incident_ref;

-- tumult-lake/src/sql/manual.rs:INSERT_SIGNOFF
INSERT INTO manual_signoffs (
       id, subject_id, subject_kind, role, signed_by, signed_at_ns, decision, note,
       signed_hash, prev_hash, link_hash
    ) VALUES (?,?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:RECORD_ROW
SELECT row_to_json(t) AS j FROM (SELECT * FROM manual_experiments WHERE id = ?) AS t;

-- tumult-lake/src/sql/manual.rs:PLAN_ROW
SELECT row_to_json(t) AS j FROM (SELECT * FROM manual_exercise_plans WHERE id = ?) AS t;

-- tumult-lake/src/sql/manual.rs:RESEAL_RECORD
UPDATE manual_experiments SET content_hash = ?, hash_version = ? WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:RESEAL_PLAN
UPDATE manual_exercise_plans SET content_hash = ? WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:INSERT_PLAN
INSERT INTO manual_exercise_plans (
       id, name, exercise_type, target_system, target_environment, function_id,
       scope, owner, planned_at_ns, due_at_ns, interval_days, rto_target_s,
       rpo_target_s, status, created_by, created_at_ns, content_hash
    ) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:CLOSE_PLAN
UPDATE manual_exercise_plans SET status = ?, updated_by = ?, updated_at_ns = ? WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:LINKED_FUNCTIONS
SELECT linked_id FROM manual_experiment_links WHERE experiment_id = ? AND kind = 'function' ORDER BY ordinal;

-- tumult-lake/src/sql/manual.rs:UPDATE_PLAN
UPDATE manual_exercise_plans SET
       name = ?, exercise_type = ?, target_system = ?, target_environment = ?,
       function_id = ?, scope = ?, owner = ?, planned_at_ns = ?, due_at_ns = ?,
       interval_days = ?, rto_target_s = ?, rpo_target_s = ?,
       updated_by = ?, updated_at_ns = ?
    WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:PLAN
SELECT * FROM manual_exercise_plans WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:PLAN_AUDIT
SELECT * FROM manual_plan_audit WHERE plan_id = ? ORDER BY changed_at_ns ASC, id ASC;

-- tumult-lake/src/sql/manual.rs:RECORDS_WITH_STATUS
SELECT * FROM manual_experiments WHERE status = ? ORDER BY entered_at_ns DESC;

-- tumult-lake/src/sql/manual.rs:RECORDS
SELECT * FROM manual_experiments ORDER BY entered_at_ns DESC;

-- tumult-lake/src/sql/manual.rs:RECORD
SELECT * FROM manual_experiments WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:RECORD_AUDIT
SELECT * FROM manual_experiment_audit WHERE experiment_id = ? ORDER BY changed_at_ns ASC, id ASC;

-- tumult-lake/src/sql/manual.rs:ATTACHMENTS
SELECT * FROM evidence_attachments WHERE experiment_id = ? ORDER BY added_at_ns ASC;

-- tumult-lake/src/sql/manual.rs:ATTACHMENTS_IN_ORDER
SELECT * FROM evidence_attachments WHERE experiment_id = ? ORDER BY added_at_ns, id;

-- tumult-lake/src/sql/manual.rs:INSERT_STEP
INSERT INTO manual_exercise_steps (
       experiment_id, ordinal, title, actor, started_at_ns, ended_at_ns, result, note
    ) VALUES (?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:INSERT_ACTION
INSERT INTO manual_action_items (
       id, experiment_id, ordinal, title, owner, due_at_ns, ticket,
       severity, retest_kind, retest_id
    ) VALUES (?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:INSERT_LINK
INSERT INTO manual_experiment_links (
       experiment_id, ordinal, kind, linked_id, label
    ) VALUES (?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:INSERT_DRAFT
INSERT INTO manual_experiments (
       id, experiment_name, exercise_type, executed_at_ns, hypothesis, method,
       outcome_status, hypothesis_met, findings, action_items,
       target_system, target_environment, blast_radius,
       recovery_time_s, duration_s, origin,
       entered_by, entered_at_ns, attestation, status,
       renewal_due_ns, framework_refs, batch_id, content_hash,
       rto_target_s, rpo_target_s, rpo_measured_s, data_verified, participants,
       plan_id, findings_severity, tester, tester_kind,
       tlpt_attestation_ref, tlpt_attested_at_ns, tlpt_summary_ref, scenarios
    ) VALUES (?,?,?,?,?,?,?,?,?,CAST(? AS JSON),?,?,?,?,?,?,
              ?,?,?,?,?, CAST(? AS VARCHAR[]),?,?,?,?,?,?,CAST(? AS JSON),?,
              ?,?,?,?,?,?, CAST(? AS VARCHAR[]));

-- tumult-lake/src/sql/manual.rs:UPDATE_DRAFT
UPDATE manual_experiments SET
       experiment_name = ?, exercise_type = ?, executed_at_ns = ?,
       hypothesis = ?, method = ?, outcome_status = ?,
       hypothesis_met = ?, findings = ?, action_items = CAST(? AS JSON),
       target_system = ?, target_environment = ?, blast_radius = ?,
       recovery_time_s = ?, duration_s = ?, attestation = ?,
       renewal_due_ns = ?, framework_refs = CAST(? AS VARCHAR[]),
       rto_target_s = ?, rpo_target_s = ?, rpo_measured_s = ?,
       data_verified = ?, participants = CAST(? AS JSON), plan_id = ?,
       findings_severity = ?, tester = ?, tester_kind = ?,
       tlpt_attestation_ref = ?, tlpt_attested_at_ns = ?, tlpt_summary_ref = ?,
       scenarios = CAST(? AS VARCHAR[])
    WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:SUBMIT
UPDATE manual_experiments SET status = 'submitted', attestation = ? WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:REVIEW
UPDATE manual_experiments SET status = ?, reviewed_by = ?, reviewed_at_ns = ?, review_note = ? WHERE id = ?;

-- tumult-lake/src/sql/manual.rs:COUNT_AUTHORED
SELECT COUNT(*) FROM manual_experiment_audit WHERE experiment_id = ? AND changed_by = ? AND action IN ('create', 'edit', 'submit', 'attach');

-- tumult-lake/src/sql/manual.rs:INSERT_ATTACHMENT
INSERT INTO evidence_attachments (
       id, experiment_id, kind, uri, label, file_hash, added_by, added_at_ns
    ) VALUES (?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:INSERT_FILE
INSERT INTO evidence_attachments (
       id, experiment_id, kind, uri, label, file_hash, added_by, added_at_ns,
       media_type, size_bytes
    ) VALUES (?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/manual.rs:INSERT_IMPORT_BATCH
INSERT INTO import_batches (id, source, imported_at_ns, rows, label) VALUES (?,?,?,?,?);

-- tumult-lake/src/sql/outside.rs:UPDATE_SERVICES
UPDATE outside_services AS o SET
    remote_id = f.remote_id,
    calls_per_s = f.calls_per_s,
    error_share = f.error_share,
    p99_ns = f.p99_ns,
    last_seen_ns = CAST($4 AS BIGINT),
    confirmed_ns = greatest(o.confirmed_ns, CAST($5 AS BIGINT))
FROM (
    SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
        "service": "VARCHAR", "remote_id": "VARCHAR", "calls_per_s": "DOUBLE",
        "error_share": "DOUBLE", "p99_ns": "DOUBLE"
    }]'), recursive := true)
) AS f
WHERE
    o.source = CAST($1 AS VARCHAR)
    AND o.environment = CAST($2 AS VARCHAR)
    AND o.service = f.service
    AND o.last_seen_ns <= CAST($4 AS BIGINT);

-- tumult-lake/src/sql/outside.rs:INSERT_SERVICES
INSERT INTO outside_services (
    source, environment, service, remote_id, calls_per_s, error_share, p99_ns,
    first_seen_ns, last_seen_ns, confirmed_ns
)
SELECT
    CAST($1 AS VARCHAR),
    CAST($2 AS VARCHAR),
    f.service,
    f.remote_id,
    f.calls_per_s,
    f.error_share,
    f.p99_ns,
    CAST($4 AS BIGINT),
    CAST($4 AS BIGINT),
    CAST($5 AS BIGINT)
FROM (
    SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
        "service": "VARCHAR", "remote_id": "VARCHAR", "calls_per_s": "DOUBLE",
        "error_share": "DOUBLE", "p99_ns": "DOUBLE"
    }]'), recursive := true)
) AS f
WHERE NOT EXISTS (
    SELECT 1 FROM outside_services AS o
    WHERE
        o.source = CAST($1 AS VARCHAR)
        AND o.environment = CAST($2 AS VARCHAR)
        AND o.service = f.service
);

-- tumult-lake/src/sql/outside.rs:PRUNE_SERVICES
DELETE FROM outside_services
WHERE rowid IN (
    SELECT o.rowid FROM outside_services AS o
    WHERE o.source = CAST($1 AS VARCHAR) AND o.environment = CAST($2 AS VARCHAR)
    QUALIFY
        o.last_seen_ns < CAST($3 AS BIGINT)
        OR row_number() OVER (
            ORDER BY o.last_seen_ns DESC, o.calls_per_s DESC NULLS LAST, o.service ASC
        ) > CAST($4 AS BIGINT)
);

-- tumult-lake/src/sql/outside.rs:UPDATE_CALLS
UPDATE outside_calls AS o SET
    server_kind = f.server_kind,
    calls_per_s = f.calls_per_s,
    error_share = f.error_share,
    p99_ns = f.p99_ns,
    last_seen_ns = CAST($4 AS BIGINT),
    confirmed_ns = greatest(o.confirmed_ns, CAST($5 AS BIGINT))
FROM (
    SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
        "client": "VARCHAR", "server": "VARCHAR", "server_kind": "VARCHAR",
        "calls_per_s": "DOUBLE", "error_share": "DOUBLE", "p99_ns": "DOUBLE"
    }]'), recursive := true)
) AS f
WHERE
    o.source = CAST($1 AS VARCHAR)
    AND o.environment = CAST($2 AS VARCHAR)
    AND o.client = f.client
    AND o.server = f.server
    AND o.last_seen_ns <= CAST($4 AS BIGINT);

-- tumult-lake/src/sql/outside.rs:INSERT_CALLS
INSERT INTO outside_calls (
    source, environment, client, server, server_kind, calls_per_s, error_share,
    p99_ns, first_seen_ns, last_seen_ns, confirmed_ns
)
SELECT
    CAST($1 AS VARCHAR),
    CAST($2 AS VARCHAR),
    f.client,
    f.server,
    f.server_kind,
    f.calls_per_s,
    f.error_share,
    f.p99_ns,
    CAST($4 AS BIGINT),
    CAST($4 AS BIGINT),
    CAST($5 AS BIGINT)
FROM (
    SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
        "client": "VARCHAR", "server": "VARCHAR", "server_kind": "VARCHAR",
        "calls_per_s": "DOUBLE", "error_share": "DOUBLE", "p99_ns": "DOUBLE"
    }]'), recursive := true)
) AS f
WHERE NOT EXISTS (
    SELECT 1 FROM outside_calls AS o
    WHERE
        o.source = CAST($1 AS VARCHAR)
        AND o.environment = CAST($2 AS VARCHAR)
        AND o.client = f.client
        AND o.server = f.server
);

-- tumult-lake/src/sql/outside.rs:PRUNE_CALLS
DELETE FROM outside_calls
WHERE rowid IN (
    SELECT o.rowid FROM outside_calls AS o
    WHERE o.source = CAST($1 AS VARCHAR) AND o.environment = CAST($2 AS VARCHAR)
    QUALIFY
        o.last_seen_ns < CAST($3 AS BIGINT)
        OR row_number() OVER (
            ORDER BY
                o.last_seen_ns DESC,
                o.calls_per_s DESC NULLS LAST,
                o.client ASC,
                o.server ASC
        ) > CAST($4 AS BIGINT)
);

-- tumult-lake/src/sql/outside.rs:INSERT_HOURS
INSERT INTO outside_series_hourly (
    source, environment, service, series, hour_ns, low, mean, high, points,
    confirmed_ns
)
WITH held AS (
    SELECT
        hour_ns // 86400000000000 AS day_number,
        count(*) AS rows_held
    FROM outside_series_hourly
    WHERE source = CAST($1 AS VARCHAR)
    GROUP BY hour_ns // 86400000000000
),

new_hours AS (
    SELECT f.* FROM (
        SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
            "service": "VARCHAR", "series": "VARCHAR", "hour_ns": "BIGINT",
            "low": "DOUBLE", "mean": "DOUBLE", "high": "DOUBLE", "points": "BIGINT"
        }]'), recursive := true)
    ) AS f
    WHERE NOT EXISTS (
        SELECT 1 FROM outside_series_hourly AS o
        WHERE
            o.source = CAST($1 AS VARCHAR)
            AND o.environment = CAST($2 AS VARCHAR)
            AND o.service = f.service
            AND o.series = f.series
            AND o.hour_ns = f.hour_ns
    )
)

SELECT
    CAST($1 AS VARCHAR),
    CAST($2 AS VARCHAR),
    n.service,
    n.series,
    n.hour_ns,
    n.low,
    n.mean,
    n.high,
    n.points,
    CAST($4 AS BIGINT)
FROM new_hours AS n
LEFT JOIN held AS h ON n.hour_ns // 86400000000000 = h.day_number
QUALIFY
    row_number() OVER (
        PARTITION BY n.hour_ns // 86400000000000
        ORDER BY n.hour_ns ASC, n.service ASC, n.series ASC
    ) + coalesce(h.rows_held, 0) <= CAST($5 AS BIGINT);

-- tumult-lake/src/sql/outside.rs:PRUNE_HOURS
DELETE FROM outside_series_hourly WHERE source = $1 AND hour_ns < $2;

-- tumult-lake/src/sql/outside.rs:CONFIRM_ALERT
UPDATE alert_events SET
    source = $3,
    connector = $1,
    confirmed_ns = $2,
    resolved_at_ns = NULL,
    last_seen_ns = CASE WHEN notices = 0 THEN $2 ELSE last_seen_ns END,
    summary = $5,
    sent_json = $6
WHERE
    started_at_ns BETWEEN $4 AND $4 + 999999
    AND environment = $7
    AND fingerprint = $8
    AND last_seen_ns <= $2
    AND coalesce(confirmed_ns, 0) <= $2;

-- tumult-lake/src/sql/outside.rs:KNOWN_ALERT
SELECT count(*) FROM alert_events
WHERE
    started_at_ns BETWEEN $3 AND $3 + 999999
    AND environment = $1
    AND fingerprint = $2;

-- tumult-lake/src/sql/outside.rs:INSERT_FOUND_ALERT
INSERT INTO alert_events (
    id, source, environment, fingerprint, name, service, severity, summary,
    started_at_ns, resolved_at_ns, first_seen_ns, last_seen_ns, notices,
    sent_json, connector, confirmed_ns
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, 0, ?, ?, ?);

-- tumult-lake/src/sql/outside.rs:END_ALERT
UPDATE alert_events SET
    resolved_at_ns = $4,
    confirmed_ns = $3,
    last_seen_ns = CASE WHEN notices = 0 THEN $3 ELSE last_seen_ns END
WHERE
    connector = $1
    AND environment = $2
    AND started_at_ns BETWEEN $5 AND $5 + 999999
    AND fingerprint = $6
    AND resolved_at_ns IS NULL
    AND last_seen_ns <= $3
    AND confirmed_ns <= $3;

-- tumult-lake/src/sql/outside.rs:END_ALERTS
UPDATE alert_events SET
    resolved_at_ns = $3,
    last_seen_ns = CASE WHEN notices = 0 THEN $3 ELSE last_seen_ns END
WHERE
    connector = $1
    AND environment = $2
    AND resolved_at_ns IS NULL
    AND started_at_ns >= $4
    AND confirmed_ns < $3
    AND last_seen_ns < $3;

-- tumult-lake/src/sql/outside.rs:FEEDS
SELECT
    connector,
    environment,
    feed,
    read_to_ns,
    last_try_ns,
    last_good_ns,
    next_try_ns,
    failures,
    problem,
    note,
    facts
FROM connector_feeds
ORDER BY connector ASC, environment ASC, feed ASC;

-- tumult-lake/src/sql/outside.rs:DELETE_FEED
DELETE FROM connector_feeds WHERE connector = $1 AND environment = $2 AND feed = $3;

-- tumult-lake/src/sql/outside.rs:INSERT_FEED
INSERT INTO connector_feeds (
    connector, environment, feed, read_to_ns, last_try_ns, last_good_ns,
    next_try_ns, failures, problem, note, facts
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/outside.rs:INSERT_SENT_RUN
INSERT INTO connector_runs (connector, run_id, sent_at_ns)
SELECT
    CAST($1 AS VARCHAR),
    CAST($2 AS VARCHAR),
    CAST($3 AS BIGINT)
WHERE NOT EXISTS (
    SELECT 1 FROM connector_runs
    WHERE connector = CAST($1 AS VARCHAR) AND run_id = CAST($2 AS VARCHAR)
);

-- tumult-lake/src/sql/outside.rs:KNOWN_SERVICES
SELECT known.service FROM (
    SELECT
        target_system AS service,
        0 AS place
    FROM run_roots
    WHERE target_environment = CAST($1 AS VARCHAR)
    UNION ALL
    SELECT
        service,
        0 AS place
    FROM topology_services
    UNION ALL
    SELECT
        service_name AS service,
        1 AS place
    FROM spans
    WHERE ts_ns >= CAST($2 AS BIGINT) AND target_environment = CAST($1 AS VARCHAR)
) AS known
WHERE
    coalesce(known.service, '') <> ''
    AND known.service NOT IN ('tumult', 'tumultd', 'tumult-mcp')
GROUP BY known.service
ORDER BY min(known.place) ASC, known.service ASC
LIMIT $3;

-- tumult-lake/src/sql/outside.rs:SERIES_HOURS
SELECT
    environment,
    service,
    source,
    series,
    hour_ns,
    mean
FROM outside_series_hourly
WHERE
    hour_ns >= $2
    AND hour_ns < $3
    AND (
        $1 = '[]'
        OR list_contains(from_json($1, '["VARCHAR"]'), environment)
    )
ORDER BY environment ASC, service ASC, source ASC, series ASC, hour_ns ASC;

-- tumult-lake/src/sql/outside.rs:RUN_TIMES
SELECT
    experiment_id AS run_id,
    any_value(experiment_name) AS title,
    any_value(target_system) AS target,
    any_value(target_environment) AS environment,
    min(ts_ns) AS started_ns,
    max(ts_ns + duration_ns) AS ended_ns
FROM run_roots
WHERE
    experiment_id IS NOT NULL
    AND target_environment IS NOT NULL
    AND ts_ns >= $2 - 604800000000000
    AND ts_ns < $3
    AND ts_ns + duration_ns > $2
    AND coalesce(resource_attrs['tumult.synthetic'], '') <> 'true'
    AND (
        $1 = '[]'
        OR list_contains(from_json($1, '["VARCHAR"]'), target_environment)
    )
GROUP BY experiment_id
ORDER BY started_ns ASC, run_id ASC;

-- tumult-lake/src/sql/outside.rs:runs_to_send()
SELECT
    r.experiment_id AS run_id,
    any_value(r.experiment_name) AS title,
    any_value(r.target_system) AS target,
    any_value(coalesce(r.fault_type, r.plugin_name)) AS fault,
    any_value(lower(coalesce(r.outcome_status, l.log_attrs['status']))) AS outcome,
    min(r.ts_ns) AS started_ns,
    max(r.ts_ns + r.duration_ns) AS ended_ns
FROM run_roots AS r LEFT JOIN run_completions AS l ON r.experiment_id = l.experiment_id
WHERE
    r.target_environment = CAST($1 AS VARCHAR)
    AND r.experiment_id IS NOT NULL
    AND r.ts_ns >= CAST($2 AS BIGINT) - 604800000000000
    AND r.ts_ns + r.duration_ns >= CAST($2 AS BIGINT)
    AND lower(coalesce(r.outcome_status, l.log_attrs['status'])) IS NOT NULL
    AND coalesce(r.resource_attrs['tumult.synthetic'], '') <> 'true'
    AND NOT EXISTS (
        SELECT 1 FROM connector_runs AS sent
        WHERE sent.connector = CAST($3 AS VARCHAR) AND sent.run_id = r.experiment_id
    )
GROUP BY r.experiment_id
ORDER BY ended_ns ASC, run_id ASC
LIMIT $4;

-- tumult-lake/src/sql/perf.rs:INSERT_VERDICT
INSERT INTO perf_verdicts (
       target, probe, baseline_version, candidate_version, quantile,
       baseline_n, candidate_n,
       baseline_p50, baseline_p95, baseline_p99,
       candidate_p50, candidate_p95, candidate_p99,
       delta, delta_pct, ci_low, ci_high, confidence, margin,
       verdict, reasons, computed_at_ns, envs
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/perf.rs:VERDICTS
SELECT target, probe, baseline_version, candidate_version, quantile,
           baseline_n, candidate_n,
           baseline_p50, baseline_p95, baseline_p99,
           candidate_p50, candidate_p95, candidate_p99,
           delta, delta_pct, ci_low, ci_high, confidence, margin,
           verdict, CAST(reasons AS VARCHAR), computed_at_ns,
           CAST(envs AS VARCHAR)
    FROM perf_verdicts WHERE target = ?
      AND (? OR (envs IS NOT NULL AND list_has_all(
           CAST(CAST(? AS JSON) AS VARCHAR[]), CAST(envs AS VARCHAR[]))))
    ORDER BY computed_at_ns DESC, rowid DESC LIMIT ?;

-- tumult-lake/src/sql/reader.rs:EXPERIMENT_RUNS
SELECT experiment_id, experiment_name, started_at_ns, ended_at_ns,
           duration_ns, outcome_status, hypothesis_met
    FROM experiment_runs ORDER BY started_at_ns;

-- tumult-lake/src/sql/risk.rs:LAST_SUPPRESSION_HASH
SELECT new_hash FROM risk_suppressions WHERE risk_id = ? ORDER BY at_ns DESC, rowid DESC LIMIT 1;

-- tumult-lake/src/sql/risk.rs:INSERT_SUPPRESSION
INSERT INTO risk_suppressions (id, risk_id, reason, actor, at_ns, expires_at_ns, prev_hash, new_hash) VALUES (?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/risk.rs:SUPPRESSIONS
SELECT * FROM risk_suppressions ORDER BY at_ns ASC, rowid ASC;

-- tumult-lake/src/sql/roi.rs:IMPORT_KEPT
SELECT import_id FROM roi_imports
WHERE lei = ? AND file_sha256 = ?
ORDER BY imported_at_ns, rowid
LIMIT 1;

-- tumult-lake/src/sql/roi.rs:INSERT_IMPORT
INSERT INTO roi_imports (
    import_id, lei, scope, ref_date, module, file_name, file_sha256,
    imported_by, imported_at_ns, function_rows, provider_rows,
    service_link_rows, assessment_rows, warnings_json
)
VALUES (?, ?, ?, CAST(? AS DATE), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/roi.rs:INSERT_SENT_AGAIN
INSERT INTO roi_imports (
    import_id, lei, scope, ref_date, module, file_name, file_sha256,
    imported_by, imported_at_ns, function_rows, provider_rows,
    service_link_rows, assessment_rows, warnings_json
)
SELECT
    import_id,
    lei,
    scope,
    ref_date,
    module,
    ? AS file_name,
    file_sha256,
    ? AS imported_by,
    ? AS imported_at_ns,
    function_rows,
    provider_rows,
    service_link_rows,
    assessment_rows,
    warnings_json
FROM roi_imports
WHERE import_id = ?
ORDER BY imported_at_ns, rowid
LIMIT 1;

-- tumult-lake/src/sql/roi.rs:IMPORT_LEI
SELECT lei FROM roi_imports
WHERE import_id = ?
LIMIT 1;

-- tumult-lake/src/sql/roi.rs:DELETE_IMPORT
DELETE FROM roi_imports
WHERE import_id = ?;

-- tumult-lake/src/sql/roi.rs:DELETE_FUNCTIONS
DELETE FROM roi_functions
WHERE import_id = ?;

-- tumult-lake/src/sql/roi.rs:DELETE_PROVIDERS
DELETE FROM roi_providers
WHERE import_id = ?;

-- tumult-lake/src/sql/roi.rs:DELETE_SERVICE_LINKS
DELETE FROM roi_service_links
WHERE import_id = ?;

-- tumult-lake/src/sql/roi.rs:DELETE_ASSESSMENTS
DELETE FROM roi_assessments
WHERE import_id = ?;

-- tumult-lake/src/sql/roi.rs:INSERT_FUNCTION
INSERT INTO roi_functions (
    import_id, line, function_code, activity, function_name, lei,
    criticality, reasons, assessed_on, rto_hours, rpo_hours, impact, redacted
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS DATE), ?, ?, ?, ?);

-- tumult-lake/src/sql/roi.rs:INSERT_PROVIDER
INSERT INTO roi_providers (
    import_id, line, provider_code, code_type, other_code, other_code_type,
    legal_name, latin_name, person_type, hq_country, parent_code,
    parent_code_type, redacted
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/roi.rs:INSERT_SERVICE_LINK
INSERT INTO roi_service_links (
    import_id, line, contract_ref, entity_lei, provider_code,
    provider_code_type, function_code, service_type, starts_on, ends_on,
    termination_reason, provision_country, stores_data, storage_country,
    processing_country, sensitiveness, reliance, redacted
)
VALUES (
    ?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS DATE), CAST(? AS DATE), ?, ?, ?, ?, ?,
    ?, ?, ?
);

-- tumult-lake/src/sql/roi.rs:INSERT_ASSESSMENT
INSERT INTO roi_assessments (
    import_id, line, contract_ref, provider_code, provider_code_type,
    service_type, substitutability, substitutability_reason, last_audit_on,
    exit_plan, reintegration, discontinuing_impact, alternatives,
    alternatives_text, redacted
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS DATE), ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/roi.rs:IMPORTS
SELECT
    import_id,
    lei,
    scope,
    CAST(ref_date AS VARCHAR) AS ref_date,
    module,
    file_name,
    file_sha256,
    imported_by,
    imported_at_ns,
    function_rows,
    provider_rows,
    service_link_rows,
    assessment_rows,
    warnings_json
FROM roi_imports
WHERE lei = coalesce(CAST(? AS VARCHAR), lei)
ORDER BY imported_at_ns, rowid;

-- tumult-lake/src/sql/roi.rs:FUNCTIONS
SELECT
    line,
    function_code,
    activity,
    function_name,
    lei,
    criticality,
    reasons,
    CAST(assessed_on AS VARCHAR) AS assessed_on,
    rto_hours,
    rpo_hours,
    impact,
    redacted
FROM roi_functions
WHERE import_id = ?
ORDER BY line, rowid;

-- tumult-lake/src/sql/roi.rs:PROVIDERS
SELECT
    line,
    provider_code,
    code_type,
    other_code,
    other_code_type,
    legal_name,
    latin_name,
    person_type,
    hq_country,
    parent_code,
    parent_code_type,
    redacted
FROM roi_providers
WHERE import_id = ?
ORDER BY line, rowid;

-- tumult-lake/src/sql/roi.rs:SERVICE_LINKS
SELECT
    line,
    contract_ref,
    entity_lei,
    provider_code,
    provider_code_type,
    function_code,
    service_type,
    CAST(starts_on AS VARCHAR) AS starts_on,
    CAST(ends_on AS VARCHAR) AS ends_on,
    termination_reason,
    provision_country,
    stores_data,
    storage_country,
    processing_country,
    sensitiveness,
    reliance,
    redacted
FROM roi_service_links
WHERE import_id = ?
ORDER BY line, rowid;

-- tumult-lake/src/sql/roi.rs:ASSESSMENTS
SELECT
    line,
    contract_ref,
    provider_code,
    provider_code_type,
    service_type,
    substitutability,
    substitutability_reason,
    CAST(last_audit_on AS VARCHAR) AS last_audit_on,
    exit_plan,
    reintegration,
    discontinuing_impact,
    alternatives,
    alternatives_text,
    redacted
FROM roi_assessments
WHERE import_id = ?
ORDER BY line, rowid;

-- tumult-lake/src/sql/runs.rs:INSERT_RUN
INSERT INTO runs (id, registry_id, state, params_json, queued_at_ns) VALUES (?,?,?,CAST(? AS JSON),?);

-- tumult-lake/src/sql/runs.rs:COUNT_RUN
SELECT COUNT(*) FROM runs WHERE id = ?;

-- tumult-lake/src/sql/runs.rs:SET_GAMEDAY
UPDATE runs SET gameday_id = ? WHERE id = ?;

-- tumult-lake/src/sql/runs.rs:INSERT_IMPORTED_RUN
INSERT INTO runs (id, registry_id, state, params_json, experiment_id, queued_at_ns, started_at_ns, ended_at_ns, gameday_id) VALUES (?, ?, ?, CAST(? AS JSON), ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/runs.rs:INSERT_DEFINITION
INSERT INTO run_registry (id, name, definition_toon, content_hash, registered_at_ns, registered_by) VALUES (?,?,?,?,?,?);

-- tumult-lake/src/sql/runs.rs:INSERT_GAMEDAY_DEFINITION
INSERT INTO run_registry (id, name, definition_toon, content_hash, registered_at_ns, registered_by, kind) VALUES (?,?,?,?,?,?,'gameday');

-- tumult-lake/src/sql/runs.rs:INSERT_EXECUTION_PIN
INSERT INTO run_execution_pins (run_id, execution_hash) VALUES (?, ?);

-- tumult-lake/src/sql/runs.rs:set_state()
UPDATE runs SET state = ? WHERE id = ? AND state NOT IN ('passed', 'deviated', 'failed', 'aborted', 'rejected', 'expired') AND (? <> 'queued' OR state = 'pending_approval');

-- tumult-lake/src/sql/runs.rs:mark_started()
UPDATE runs SET state = ?, started_at_ns = ?, experiment_id = COALESCE(?, experiment_id) WHERE id = ? AND state IN ('queued', 'validating');

-- tumult-lake/src/sql/runs.rs:CLAIM
UPDATE runs SET state = 'validating' WHERE id = ? AND state = 'queued';

-- tumult-lake/src/sql/runs.rs:COUNT_OWN_EVIDENCE
SELECT COUNT(*) FROM runs r WHERE r.experiment_id = ? AND NOT EXISTS (SELECT 1 FROM run_audit a WHERE a.run_id = r.id AND a.event = 'imported');

-- tumult-lake/src/sql/runs.rs:WAIT_AGAIN
UPDATE runs SET state = 'pending_approval' WHERE id = ? AND started_at_ns IS NULL AND state IN ('pending_approval', 'queued', 'validating');

-- tumult-lake/src/sql/runs.rs:DROP_EXECUTION_PIN
DELETE FROM run_execution_pins WHERE run_id = ?;

-- tumult-lake/src/sql/runs.rs:BEGIN_EXECUTION
UPDATE runs SET state = 'running', started_at_ns = ?, experiment_id = ? WHERE id = ? AND state = 'validating';

-- tumult-lake/src/sql/runs.rs:CONSUME_PINNED_APPROVAL
UPDATE approval_requests SET consumed_at_ns = ? WHERE run_id = ? AND pin_hash = ? AND binding = ? AND consumed_at_ns IS NULL AND (break_glass = TRUE OR (expires_at_ns >= ? AND EXISTS (SELECT 1 FROM approval_decisions d WHERE d.run_id = approval_requests.run_id AND d.decision = 'approved')));

-- tumult-lake/src/sql/runs.rs:INSERT_RECOVERY_PLAN
INSERT INTO run_recovery_plans (run_id, plan_json) VALUES (?, CAST(? AS JSON));

-- tumult-lake/src/sql/runs.rs:UPDATE_RECOVERY_PLAN
UPDATE run_recovery_plans SET plan_json = CAST(? AS JSON) WHERE run_id = ?;

-- tumult-lake/src/sql/runs.rs:PATCH_RECOVERY_PLAN
UPDATE run_recovery_plans SET plan_json = json_merge_patch(plan_json, CAST(? AS JSON)) WHERE run_id = ?;

-- tumult-lake/src/sql/runs.rs:request_stop()
UPDATE runs SET state = CASE WHEN started_at_ns IS NULL THEN 'aborted' ELSE 'stopping' END, ended_at_ns = CASE WHEN started_at_ns IS NULL THEN ? ELSE ended_at_ns END, rollback_status = CASE WHEN started_at_ns IS NULL THEN 'not_needed' ELSE rollback_status END, error = CASE WHEN started_at_ns IS NULL THEN 'cancelled before start' ELSE error END WHERE id = ? AND state IN ('queued', 'validating', 'running', 'stopping', 'pending_approval');

-- tumult-lake/src/sql/runs.rs:STATE
SELECT state FROM runs WHERE id = ?;

-- tumult-lake/src/sql/runs.rs:fail()
UPDATE runs SET state = CASE WHEN started_at_ns IS NULL THEN 'failed' ELSE 'rollback_pending' END, error = ?, ended_at_ns = CASE WHEN started_at_ns IS NULL THEN ? ELSE ended_at_ns END WHERE id = ? AND state IN ('queued', 'validating', 'running', 'stopping');

-- tumult-lake/src/sql/runs.rs:FINISH
UPDATE runs SET state = ?, ended_at_ns = ?, experiment_id = COALESCE(?, experiment_id), rollback_status = ?, error = ? WHERE id = ? AND (NOT ? OR state = 'pending_approval');

-- tumult-lake/src/sql/runs.rs:LAST_AUDIT_HASH
SELECT new_hash FROM run_audit WHERE run_id = ? ORDER BY at_ns DESC, rowid DESC LIMIT 1;

-- tumult-lake/src/sql/runs.rs:INSERT_AUDIT
INSERT INTO run_audit (run_id, at_ns, event, detail, actor, prev_hash, new_hash) VALUES (?,?,?,?,?,?,?);

-- tumult-lake/src/sql/runs.rs:EXECUTION_HASH
SELECT execution_hash FROM run_execution_pins WHERE run_id = ?;

-- tumult-lake/src/sql/runs.rs:active_campaign()
SELECT r.id FROM runs r WHERE r.registry_id = ? AND r.gameday_id IS NULL AND r.state IN ('queued', 'validating', 'running', 'stopping', 'orphaned', 'rollback_pending') LIMIT 1;

-- tumult-lake/src/sql/runs.rs:DEFINITION
SELECT * FROM run_registry WHERE id = ?;

-- tumult-lake/src/sql/runs.rs:DEFINITION_BY_HASH
SELECT * FROM run_registry WHERE content_hash = ? AND kind IS DISTINCT FROM 'draft' ORDER BY registered_at_ns LIMIT 1;

-- tumult-lake/src/sql/runs.rs:files(50)
SELECT id, name, content_hash, registered_at_ns, registered_by FROM run_registry WHERE kind IS NULL ORDER BY registered_at_ns DESC LIMIT 50;

-- tumult-lake/src/sql/runs.rs:runs(true, 50)
SELECT r.*, g.name AS definition_name FROM runs r LEFT JOIN run_registry g ON g.id = r.registry_id WHERE r.state = ? ORDER BY r.queued_at_ns DESC LIMIT 50;

-- tumult-lake/src/sql/runs.rs:runs(false, 50)
SELECT r.*, g.name AS definition_name FROM runs r LEFT JOIN run_registry g ON g.id = r.registry_id  ORDER BY r.queued_at_ns DESC LIMIT 50;

-- tumult-lake/src/sql/runs.rs:RUN
SELECT r.*, g.name AS definition_name FROM runs r LEFT JOIN run_registry g ON g.id = r.registry_id WHERE r.id = ?;

-- tumult-lake/src/sql/runs.rs:AUDIT_TRAIL
SELECT * FROM run_audit WHERE run_id = ? ORDER BY at_ns;

-- tumult-lake/src/sql/runs.rs:active_runs()
SELECT r.*, g.name AS definition_name, g.definition_toon, p.plan_json AS recovery_plan_json FROM runs r JOIN run_registry g ON g.id = r.registry_id LEFT JOIN run_recovery_plans p ON p.run_id = r.id WHERE r.state IN ('queued', 'validating', 'running', 'stopping', 'orphaned', 'rollback_pending') AND g.kind IS DISTINCT FROM 'gameday' ORDER BY r.queued_at_ns;

-- tumult-lake/src/sql/schedules.rs:INSERT
INSERT INTO run_schedules VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/schedules.rs:SET_ENABLED
UPDATE run_schedules SET enabled = ? WHERE id = ?;

-- tumult-lake/src/sql/schedules.rs:DELETE
DELETE FROM run_schedules WHERE id = ?;

-- tumult-lake/src/sql/schedules.rs:FIRED
UPDATE run_schedules SET last_run_at_ns = ?, last_run_id = ?, next_run_at_ns = ? WHERE id = ?;

-- tumult-lake/src/sql/schedules.rs:MOVED_ON
UPDATE run_schedules SET next_run_at_ns = ? WHERE id = ?;

-- tumult-lake/src/sql/schedules.rs:LIST
SELECT * FROM run_schedules ORDER BY name;

-- tumult-lake/src/sql/schedules.rs:due(1_774_980_000_000_000_000)
SELECT * FROM run_schedules WHERE enabled AND next_run_at_ns <= 1774980000000000000 ORDER BY next_run_at_ns;

-- tumult-lake/src/sql/sightings.rs:AHEAD_STORED
SELECT service_name, target_environment, service_version,
           count(*) AS spans, min(ts_ns) AS first_ns
    FROM spans
    WHERE ts_ns > ? AND ts_ns <= ?
      AND service_version IS NOT NULL AND service_version <> ''
    GROUP BY service_name, target_environment, service_version
    ORDER BY spans DESC, first_ns
    LIMIT 1;

-- tumult-lake/src/sql/sightings.rs:UPDATE
UPDATE service_version_sightings
    SET first_seen_ns = ?, last_seen_ns = ?, last_deployed_ns = ?,
        deployments = ?, sanitized = ?, first_anchor_ns = ?
    WHERE service_name = ? AND service_version = ?
      AND environment IS NOT DISTINCT FROM ?;

-- tumult-lake/src/sql/sightings.rs:INSERT
INSERT INTO service_version_sightings
       (service_name, environment, service_version, first_seen_ns, last_seen_ns,
        last_deployed_ns, deployments, sanitized, first_anchor_ns)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/sightings.rs:BACKFILL_STATE
SELECT done, cursor_ns FROM sightings_backfill LIMIT 1;

-- tumult-lake/src/sql/sightings.rs:BACKFILL_RESTART
DELETE FROM service_version_sightings;
    DELETE FROM sightings_backfill;
    INSERT INTO sightings_backfill (done, cursor_ns) VALUES (false, NULL);

-- tumult-lake/src/sql/sightings.rs:NEXT_VERSIONED_SPAN
SELECT min(ts_ns) FROM spans
    WHERE ts_ns > ? AND service_version IS NOT NULL AND service_version <> '';

-- tumult-lake/src/sql/sightings.rs:BACKFILL_DONE
UPDATE sightings_backfill SET done = true;

-- tumult-lake/src/sql/sightings.rs:BACKFILL_SLICE
SELECT service_name, target_environment, service_version,
           min(ts_ns) AS first_ns, max(ts_ns) AS last_ns
    FROM spans
    WHERE ts_ns > ? AND ts_ns <= ?
      AND service_version IS NOT NULL AND service_version <> ''
    GROUP BY service_name, target_environment, service_version, ts_ns // ?
    ORDER BY first_ns;

-- tumult-lake/src/sql/sightings.rs:SET_BACKFILL_CURSOR
UPDATE sightings_backfill SET cursor_ns = ?;

-- tumult-lake/src/sql/sightings.rs:OBSERVED_VERSIONS
SELECT service_version, count(*) FROM spans
    WHERE service_name = ? AND ts_ns BETWEEN ? AND ?
      AND target_environment IS NOT DISTINCT FROM ?
      AND service_version IS NOT NULL AND service_version <> ''
      AND (upper(span_kind) IN ('SERVER', 'CONSUMER')
           OR parent_span_id IS NULL OR parent_span_id = '')
      AND (? IS NULL OR resource_attrs['service.namespace'] = ?)
    GROUP BY service_version;

-- tumult-lake/src/sql/slo.rs:NEWEST_VERSION
SELECT version, content_hash, status FROM slo_definitions WHERE slo_id = ? ORDER BY version DESC LIMIT 1;

-- tumult-lake/src/sql/slo.rs:INSERT_VERSION
INSERT INTO slo_definitions (slo_id, version, status, spec_json, content_hash, created_by, created_at_ns) VALUES (?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/slo.rs:VERSIONS
SELECT version, status, spec_json, created_by, created_at_ns FROM slo_definitions WHERE slo_id = ? ORDER BY version;

-- tumult-lake/src/sql/slo.rs:CURRENT
SELECT d.slo_id, d.version, d.status, d.spec_json, d.created_by, d.created_at_ns FROM slo_definitions AS d WHERE d.version = (SELECT max(n.version) FROM slo_definitions AS n WHERE n.slo_id = d.slo_id) ORDER BY d.slo_id;

-- tumult-lake/src/sql/slo.rs:INSERT_RUN_IMPACT
INSERT INTO run_slo_impacts (experiment_id, slo_id, bad_events, budget_burned, downtime_seen_s, projected_downtime_s, rts_json, band_at_start) VALUES (?, ?, ?, ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/slo.rs:INSERT_DAY
INSERT INTO slo_daily (slo_id, slo_version, as_of, environment, good, valid, computed_at_ns) SELECT CAST($1 AS VARCHAR), CAST($2 AS BIGINT), DATE '1970-01-01' + CAST($3 AS INTEGER), CAST($4 AS VARCHAR), CAST($5 AS BIGINT), CAST($6 AS BIGINT), CAST($7 AS BIGINT) WHERE NOT EXISTS (SELECT 1 FROM slo_daily WHERE slo_id = CAST($1 AS VARCHAR) AND slo_version = CAST($2 AS BIGINT) AND as_of = DATE '1970-01-01' + CAST($3 AS INTEGER) AND environment IS NOT DISTINCT FROM CAST($4 AS VARCHAR));

-- tumult-lake/src/sql/slo.rs:RAISE_DAY
UPDATE slo_daily SET good = CAST($5 AS BIGINT), valid = CAST($6 AS BIGINT), computed_at_ns = CAST($7 AS BIGINT) WHERE slo_id = CAST($1 AS VARCHAR) AND slo_version = CAST($2 AS BIGINT) AND as_of = DATE '1970-01-01' + CAST($3 AS INTEGER) AND environment IS NOT DISTINCT FROM CAST($4 AS VARCHAR) AND valid < CAST($6 AS BIGINT);

-- tumult-lake/src/sql/slo.rs:DAYS
SELECT CAST(datediff('day', DATE '1970-01-01', as_of) AS BIGINT) AS day_no, good, valid FROM slo_daily WHERE slo_id = CAST($1 AS VARCHAR) AND slo_version = CAST($2 AS BIGINT) AND environment IS NOT DISTINCT FROM CAST($3 AS VARCHAR) AND as_of BETWEEN DATE '1970-01-01' + CAST($4 AS INTEGER) AND DATE '1970-01-01' + CAST($5 AS INTEGER) ORDER BY as_of;

-- tumult-lake/src/sql/slo.rs:span_days("demo-app", Some("demo"), &routes, DAY, &below_500)
WITH service_spans AS (SELECT ts_ns // 86400000000000 AS day_no, span_kind IN ('Server', 'Consumer') AS entry_kind, coalesce(parent_span_id, '') = '' AS is_root, coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, status_code, duration_ns, TRY_CAST(coalesce(map_extract_value(span_attrs, 'http.response.status_code'), map_extract_value(span_attrs, 'http.status_code')) AS INTEGER) AS http_status FROM spans WHERE service_name = $1 AND ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT) AND target_environment IN ($4)), day_spans AS (SELECT *, bool_or(entry_kind) OVER (PARTITION BY day_no) AS day_has_entry FROM service_spans) SELECT day_no, count(*) FILTER (WHERE status_code <> 'Error' AND (http_status IS NULL OR http_status < CAST($5 AS INTEGER))) AS good_events, count(*) AS valid_events FROM day_spans WHERE (entry_kind OR (NOT day_has_entry AND is_root)) AND operation_name IN ($6) GROUP BY day_no ORDER BY day_no;

-- tumult-lake/src/sql/slo.rs:span_days("demo-app", None, &[], DAY, &not_failed)
WITH service_spans AS (SELECT ts_ns // 86400000000000 AS day_no, span_kind IN ('Server', 'Consumer') AS entry_kind, coalesce(parent_span_id, '') = '' AS is_root, coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, status_code, duration_ns, TRY_CAST(coalesce(map_extract_value(span_attrs, 'http.response.status_code'), map_extract_value(span_attrs, 'http.status_code')) AS INTEGER) AS http_status FROM spans WHERE service_name = $1 AND ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT)), day_spans AS (SELECT *, bool_or(entry_kind) OVER (PARTITION BY day_no) AS day_has_entry FROM service_spans) SELECT day_no, count(*) FILTER (WHERE status_code <> 'Error') AS good_events, count(*) AS valid_events FROM day_spans WHERE (entry_kind OR (NOT day_has_entry AND is_root)) GROUP BY day_no ORDER BY day_no;

-- tumult-lake/src/sql/slo.rs:span_days("demo-app", None, &[], DAY, &fast)
WITH service_spans AS (SELECT ts_ns // 86400000000000 AS day_no, span_kind IN ('Server', 'Consumer') AS entry_kind, coalesce(parent_span_id, '') = '' AS is_root, coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, status_code, duration_ns, TRY_CAST(coalesce(map_extract_value(span_attrs, 'http.response.status_code'), map_extract_value(span_attrs, 'http.status_code')) AS INTEGER) AS http_status FROM spans WHERE service_name = $1 AND ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT)), day_spans AS (SELECT *, bool_or(entry_kind) OVER (PARTITION BY day_no) AS day_has_entry FROM service_spans) SELECT day_no, count(*) FILTER (WHERE duration_ns <= CAST($4 AS BIGINT)) AS good_events, count(*) AS valid_events FROM day_spans WHERE (entry_kind OR (NOT day_has_entry AND is_root)) GROUP BY day_no ORDER BY day_no;

-- tumult-lake/src/sql/slo.rs:histogram_points("http.server.request.duration", "demo-app", Some("demo"), &routes, DAY)
SELECT ts_ns // 86400000000000 AS day_no, TRY_CAST(coalesce(map_extract_value(attrs, 'http.response.status_code'), map_extract_value(attrs, 'http.status_code')) AS INTEGER) AS http_status, count, bucket_counts, explicit_bounds FROM metric_histograms WHERE metric_name = $1 AND map_extract_value(resource_attrs, 'service.name') = $2 AND ts_ns >= CAST($3 AS BIGINT) AND ts_ns < CAST($4 AS BIGINT) AND COALESCE(map_extract_value(metric_histograms.attrs, $5), map_extract_value(metric_histograms.resource_attrs, $5), map_extract_value(metric_histograms.resource_attrs, $6), map_extract_value(metric_histograms.resource_attrs, $7)) IN ($8) AND map_extract_value(attrs, 'http.route') IN ($9) ORDER BY ts_ns;

-- tumult-lake/src/sql/slo.rs:histogram_points("http.server.request.duration", "demo-app", None, &[], DAY)
SELECT ts_ns // 86400000000000 AS day_no, TRY_CAST(coalesce(map_extract_value(attrs, 'http.response.status_code'), map_extract_value(attrs, 'http.status_code')) AS INTEGER) AS http_status, count, bucket_counts, explicit_bounds FROM metric_histograms WHERE metric_name = $1 AND map_extract_value(resource_attrs, 'service.name') = $2 AND ts_ns >= CAST($3 AS BIGINT) AND ts_ns < CAST($4 AS BIGINT) ORDER BY ts_ns;

-- tumult-lake/src/sql/slo_suggest.rs:span_traffic(DAY, None, &[])
WITH service_spans AS (SELECT service_name, target_environment AS environment, ts_ns // 86400000000000 AS day_no, span_kind IN ('Server', 'Consumer') AS entry_kind, coalesce(parent_span_id, '') = '' AS is_root, experiment_id IS NOT NULL AS is_run, coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, status_code, duration_ns, TRY_CAST(coalesce(map_extract_value(span_attrs, 'http.response.status_code'), map_extract_value(span_attrs, 'http.status_code')) AS INTEGER) AS http_status FROM spans WHERE service_name <> '' AND ts_ns >= CAST($1 AS BIGINT) AND ts_ns < CAST($2 AS BIGINT)), day_spans AS (SELECT *, bool_or(entry_kind) OVER (PARTITION BY service_name, environment, day_no) AS day_has_entry FROM service_spans) SELECT service_name, environment, operation_name, day_no, count(*) AS valid_events, count(*) FILTER (WHERE status_code <> 'Error' AND (http_status IS NULL OR http_status < 500)) AS available_events, count(http_status) AS with_http_status, count(*) FILTER (WHERE duration_ns <= 100000000) AS within_100_ms, count(*) FILTER (WHERE duration_ns <= 200000000) AS within_200_ms, count(*) FILTER (WHERE duration_ns <= 250000000) AS within_250_ms, count(*) FILTER (WHERE duration_ns <= 300000000) AS within_300_ms, count(*) FILTER (WHERE duration_ns <= 500000000) AS within_500_ms, count(*) FILTER (WHERE duration_ns <= 1000000000) AS within_1000_ms, count(*) FILTER (WHERE duration_ns <= 2000000000) AS within_2000_ms, count(*) FILTER (WHERE duration_ns <= 2500000000) AS within_2500_ms, count(*) FILTER (WHERE duration_ns <= 3000000000) AS within_3000_ms, count(*) FILTER (WHERE duration_ns <= 5000000000) AS within_5000_ms, count(*) FILTER (WHERE duration_ns <= 10000000000) AS within_10000_ms, count(*) FILTER (WHERE duration_ns <= 20000000000) AS within_20000_ms, count(*) FILTER (WHERE duration_ns <= 25000000000) AS within_25000_ms, count(*) FILTER (WHERE duration_ns <= 30000000000) AS within_30000_ms, count(*) FILTER (WHERE duration_ns <= 50000000000) AS within_50000_ms FROM day_spans WHERE entry_kind OR (NOT day_has_entry AND is_root AND NOT is_run) GROUP BY service_name, environment, operation_name, day_no ORDER BY service_name, environment, operation_name, day_no;

-- tumult-lake/src/sql/slo_suggest.rs:span_traffic(DAY, Some("demo-app"), &demo)
WITH service_spans AS (SELECT service_name, target_environment AS environment, ts_ns // 86400000000000 AS day_no, span_kind IN ('Server', 'Consumer') AS entry_kind, coalesce(parent_span_id, '') = '' AS is_root, experiment_id IS NOT NULL AS is_run, coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, status_code, duration_ns, TRY_CAST(coalesce(map_extract_value(span_attrs, 'http.response.status_code'), map_extract_value(span_attrs, 'http.status_code')) AS INTEGER) AS http_status FROM spans WHERE service_name <> '' AND ts_ns >= CAST($1 AS BIGINT) AND ts_ns < CAST($2 AS BIGINT) AND service_name IN ($3) AND target_environment IN ($4)), day_spans AS (SELECT *, bool_or(entry_kind) OVER (PARTITION BY service_name, environment, day_no) AS day_has_entry FROM service_spans) SELECT service_name, environment, operation_name, day_no, count(*) AS valid_events, count(*) FILTER (WHERE status_code <> 'Error' AND (http_status IS NULL OR http_status < 500)) AS available_events, count(http_status) AS with_http_status, count(*) FILTER (WHERE duration_ns <= 100000000) AS within_100_ms, count(*) FILTER (WHERE duration_ns <= 200000000) AS within_200_ms, count(*) FILTER (WHERE duration_ns <= 250000000) AS within_250_ms, count(*) FILTER (WHERE duration_ns <= 300000000) AS within_300_ms, count(*) FILTER (WHERE duration_ns <= 500000000) AS within_500_ms, count(*) FILTER (WHERE duration_ns <= 1000000000) AS within_1000_ms, count(*) FILTER (WHERE duration_ns <= 2000000000) AS within_2000_ms, count(*) FILTER (WHERE duration_ns <= 2500000000) AS within_2500_ms, count(*) FILTER (WHERE duration_ns <= 3000000000) AS within_3000_ms, count(*) FILTER (WHERE duration_ns <= 5000000000) AS within_5000_ms, count(*) FILTER (WHERE duration_ns <= 10000000000) AS within_10000_ms, count(*) FILTER (WHERE duration_ns <= 20000000000) AS within_20000_ms, count(*) FILTER (WHERE duration_ns <= 25000000000) AS within_25000_ms, count(*) FILTER (WHERE duration_ns <= 30000000000) AS within_30000_ms, count(*) FILTER (WHERE duration_ns <= 50000000000) AS within_50000_ms FROM day_spans WHERE entry_kind OR (NOT day_has_entry AND is_root AND NOT is_run) GROUP BY service_name, environment, operation_name, day_no ORDER BY service_name, environment, operation_name, day_no;

-- tumult-lake/src/sql/slo_suggest.rs:histogram_points("http.server.request.duration", DAY, None, &[])
SELECT map_extract_value(metric_histograms.resource_attrs, 'service.name') AS service_name, COALESCE(map_extract_value(metric_histograms.attrs, $4), map_extract_value(metric_histograms.resource_attrs, $4), map_extract_value(metric_histograms.resource_attrs, $5), map_extract_value(metric_histograms.resource_attrs, $6)) AS environment, map_extract_value(metric_histograms.attrs, 'http.route') AS operation_name, ts_ns // 86400000000000 AS day_no, TRY_CAST(coalesce(map_extract_value(metric_histograms.attrs, 'http.response.status_code'), map_extract_value(metric_histograms.attrs, 'http.status_code')) AS INTEGER) AS http_status, count, bucket_counts, explicit_bounds FROM metric_histograms WHERE metric_name = $1 AND ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT) AND coalesce(map_extract_value(metric_histograms.resource_attrs, 'service.name'), '') <> '' AND map_extract_value(metric_histograms.attrs, 'http.route') IS NOT NULL ORDER BY ts_ns;

-- tumult-lake/src/sql/slo_suggest.rs:histogram_points("http.server.request.duration", DAY, Some("demo-app"), &demo)
SELECT map_extract_value(metric_histograms.resource_attrs, 'service.name') AS service_name, COALESCE(map_extract_value(metric_histograms.attrs, $4), map_extract_value(metric_histograms.resource_attrs, $4), map_extract_value(metric_histograms.resource_attrs, $5), map_extract_value(metric_histograms.resource_attrs, $6)) AS environment, map_extract_value(metric_histograms.attrs, 'http.route') AS operation_name, ts_ns // 86400000000000 AS day_no, TRY_CAST(coalesce(map_extract_value(metric_histograms.attrs, 'http.response.status_code'), map_extract_value(metric_histograms.attrs, 'http.status_code')) AS INTEGER) AS http_status, count, bucket_counts, explicit_bounds FROM metric_histograms WHERE metric_name = $1 AND ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT) AND coalesce(map_extract_value(metric_histograms.resource_attrs, 'service.name'), '') <> '' AND map_extract_value(metric_histograms.attrs, 'http.route') IS NOT NULL AND map_extract_value(metric_histograms.resource_attrs, 'service.name') IN ($7) AND COALESCE(map_extract_value(metric_histograms.attrs, $8), map_extract_value(metric_histograms.resource_attrs, $8), map_extract_value(metric_histograms.resource_attrs, $9), map_extract_value(metric_histograms.resource_attrs, $10)) IN ($11) ORDER BY ts_ns;

-- tumult-lake/src/sql/store.rs:SCHEMA_META_EXISTS
SELECT count(*) > 0 FROM information_schema.tables WHERE table_name = 'schema_meta';

-- tumult-lake/src/sql/store.rs:NEWEST_SCHEMA_VERSION
SELECT max(value) FROM schema_meta WHERE key = 'version';

-- tumult-lake/src/sql/store.rs:SCHEMA_VERSION
SELECT value FROM schema_meta WHERE key = 'version';

-- tumult-lake/src/sql/store.rs:SCHEMA_VERSION_AS_V
SELECT value AS v FROM schema_meta WHERE key = 'version';

-- tumult-lake/src/sql/store.rs:STORAGE_VERSION
SELECT tags['storage_version'] FROM duckdb_databases() WHERE database_name = current_database();

-- tumult-lake/src/sql/tool_incidents.rs:KEPT
SELECT
    v.environment,
    v.fields_json,
    v.tool_json,
    t.title,
    t.post_mortem
FROM incident_versions AS v
LEFT JOIN incident_texts AS t
    ON v.lei = t.lei AND v.incident_ref = t.incident_ref
WHERE v.lei = ? AND v.incident_ref = ?;

-- tumult-lake/src/sql/tool_incidents.rs:IN_THE_READ
SELECT
    incident_ref,
    tool_json,
    submitted_at_ns
FROM incident_versions
WHERE
    lei = $1
    AND tool_json ->> '$.status' IN ('open', 'over')
    AND CASE
        WHEN NOT $2 THEN submitted_at_ns >= $3
        WHEN tool_json ->> '$.status' = 'open' THEN TRUE
        ELSE coalesce(CAST(tool_json ->> '$.ended_at_ns' AS BIGINT), submitted_at_ns) >= $3
    END
ORDER BY incident_ref ASC;

-- tumult-lake/src/sql/tool_incidents.rs:INSERT_TEXT
INSERT INTO incident_texts (lei, incident_ref, title, post_mortem)
VALUES (?, ?, ?, ?);

-- tumult-lake/src/sql/tool_incidents.rs:DELETE_TEXT
DELETE FROM incident_texts
WHERE lei = ? AND incident_ref = ?;

-- tumult-lake/src/sql/tool_incidents.rs:OLDEST_TEXT
SELECT
    min(
        least(
            v.submitted_at_ns,
            coalesce(CAST(v.tool_json ->> '$.ended_at_ns' AS BIGINT), v.submitted_at_ns)
        )
    ) AS oldest_ns
FROM incident_texts AS t
INNER JOIN incident_versions AS v
    ON t.lei = v.lei AND t.incident_ref = v.incident_ref
WHERE t.lei = $1;

-- tumult-lake/src/sql/tool_incidents.rs:INSERT
INSERT INTO incident_versions (
    lei, incident_ref, authority_ref, stage, submitted_at_ns, content_sha256,
    fields_json, records_json, source, import_id, recorded_at_ns, environment,
    tool_json
)
VALUES (?, ?, NULL, 'none', ?, ?, ?, '[]', ?, ?, ?, ?, ?);

-- tumult-lake/src/sql/tool_incidents.rs:UPDATE
UPDATE incident_versions SET
    submitted_at_ns = ?,
    content_sha256 = ?,
    fields_json = ?,
    import_id = ?,
    environment = ?,
    tool_json = ?
WHERE lei = ? AND incident_ref = ?;

-- tumult-lake/src/sql/tool_incidents.rs:NOTE_ASKED
UPDATE incident_versions SET text_asked_ns = ?
WHERE lei = ? AND incident_ref = ?;

-- tumult-lake/src/sql/tool_incidents.rs:DELETE_SERVICE_LINK
DELETE FROM incident_links
WHERE
    lei = ?
    AND incident_ref = ?
    AND kind = 'service'
    AND target = ?
    AND import_id IS NOT NULL;

-- tumult-lake/src/sql/tool_incidents.rs:INCIDENTS
SELECT
    v.lei AS owner,
    v.incident_ref AS reference,
    v.source,
    v.environment,
    v.tool_json,
    t.title,
    t.post_mortem,
    v.submitted_at_ns AS changed_at_ns,
    v.recorded_at_ns AS first_seen_ns
FROM incident_versions AS v
LEFT JOIN incident_texts AS t
    ON v.lei = t.lei AND v.incident_ref = t.incident_ref
WHERE
    v.tool_json IS NOT NULL
    AND (
        CAST($1 AS VARCHAR) IS NULL
        OR (v.lei = CAST($1 AS VARCHAR) AND v.incident_ref = CAST($2 AS VARCHAR))
    )
ORDER BY
    CAST(v.tool_json ->> '$.started_at_ns' AS BIGINT) DESC,
    v.lei ASC,
    v.incident_ref ASC
LIMIT $3;

-- tumult-lake/src/sql/tool_incidents.rs:TEXTS_TO_ASK
SELECT incident_ref AS reference
FROM incident_versions
WHERE
    tool_json ->> '$.status' = 'over'
    AND lei = $1
    AND submitted_at_ns >= $2
    AND coalesce(text_asked_ns, 0) < $3
ORDER BY coalesce(text_asked_ns, 0) ASC, submitted_at_ns DESC, incident_ref ASC
LIMIT $4;

-- tumult-lake/src/sql/tool_incidents.rs:INCIDENTS_BY_SERVICE
WITH kept AS (
    SELECT
        v.environment,
        l.target AS service,
        v.lei AS owner,
        v.incident_ref AS reference,
        x.title,
        v.tool_json ->> '$.status' = 'open' AS open,
        CAST(v.tool_json ->> '$.started_at_ns' AS BIGINT) AS started_at_ns,
        v.recorded_at_ns AS first_seen_ns
    FROM incident_versions AS v
    INNER JOIN incident_links AS l
        ON v.lei = l.lei AND v.incident_ref = l.incident_ref AND l.kind = 'service'
    LEFT JOIN incident_texts AS x
        ON v.lei = x.lei AND v.incident_ref = x.incident_ref
    WHERE
        (
            v.tool_json ->> '$.status' = 'over'
            OR (
                v.tool_json ->> '$.status' = 'open'
                AND (
                    CAST($5 AS VARCHAR) IS NULL
                    OR list_contains(
                        from_json(CAST($5 AS VARCHAR), '[["VARCHAR"]]'),
                        [v.lei, v.environment]
                    )
                )
            )
        )
        AND (
            $1 IS NULL
            OR list_contains(
                from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), v.environment
            )
        )
),

journal_faults AS (
    SELECT
        experiment_id,
        min(started_at_ns) AS at_ns
    FROM activity_results
    WHERE phase = 'method' AND activity_type = 'action'
    GROUP BY experiment_id
),

trace_faults AS (
    SELECT
        trace_id,
        min(ts_ns) AS at_ns
    FROM spans
    WHERE span_name = 'resilience.action'
    GROUP BY trace_id
),

tests AS (
    SELECT
        r.experiment_id,
        r.experiment_name,
        r.target_system,
        r.target_environment,
        coalesce(j.at_ns, t.at_ns, r.ts_ns) AS fault_at_ns,
        r.ts_ns + r.duration_ns AS ended_at_ns
    FROM run_roots AS r
    LEFT JOIN journal_faults AS j ON r.experiment_id = j.experiment_id
    LEFT JOIN trace_faults AS t ON r.trace_id = t.trace_id
    WHERE r.experiment_id IS NOT NULL AND r.target_system IS NOT NULL
)
SELECT
    k.environment,
    k.service,
    k.owner,
    k.reference,
    k.title,
    k.open,
    k.started_at_ns,
    k.first_seen_ns
FROM kept AS k
WHERE
    k.started_at_ns > (SELECT max(l.started_at_ns) FROM kept AS l) - CAST($2 AS BIGINT)
    AND NOT EXISTS (
        SELECT 1 FROM tests AS t
        WHERE
            k.service = t.target_system
            AND k.environment = t.target_environment
            AND k.started_at_ns >= t.fault_at_ns
            AND k.started_at_ns <= t.ended_at_ns + CAST($3 AS BIGINT)
    )
QUALIFY
    row_number() OVER (
        PARTITION BY k.environment, k.service
        ORDER BY k.started_at_ns DESC, k.owner ASC, k.reference ASC
    ) <= $4
ORDER BY k.started_at_ns DESC, k.environment ASC, k.service ASC, k.owner ASC, k.reference ASC;

-- tumult-lake/src/sql/topology.rs:SERVICES
SELECT source, service, owner, tier, imported_at_ns FROM topology_services ORDER BY source, position;

-- tumult-lake/src/sql/topology.rs:DEPENDENCIES
SELECT source, service, depends_on, imported_at_ns FROM topology_dependencies ORDER BY source, position;

-- tumult-lake/src/sql/topology.rs:HAS_SOURCES
SELECT count(*) > 0 FROM duckdb_tables() WHERE database_name = current_database() AND schema_name = 'main' AND table_name = 'topology_services';

-- tumult-lake/src/sql/topology.rs:DELETE_SERVICES
DELETE FROM topology_services WHERE source = ?;

-- tumult-lake/src/sql/topology.rs:DELETE_DEPENDENCIES
DELETE FROM topology_dependencies WHERE source = ?;

-- tumult-lake/src/sql/topology.rs:graph_services("")
WITH named AS ( SELECT id FROM graph_nodes WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true' UNION SELECT src FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' UNION SELECT dst FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' ) SELECT 'file' AS source, substr(named.id, 5) AS service, json_extract_string(n.attrs, '$.owner') AS owner, json_extract_string(n.attrs, '$.tier') AS tier, row_number() OVER (ORDER BY named.id) AS position, CAST(NULL AS BIGINT) AS imported_at_ns FROM named LEFT JOIN graph_nodes AS n ON named.id = n.id WHERE starts_with(named.id, 'svc:');

-- tumult-lake/src/sql/topology.rs:graph_dependencies("")
SELECT 'file' AS source, substr(src, 5) AS service, substr(dst, 5) AS depends_on, row_number() OVER (ORDER BY min(rowid)) AS position, CAST(NULL AS BIGINT) AS imported_at_ns FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' AND starts_with(src, 'svc:') AND starts_with(dst, 'svc:') GROUP BY src, dst;

-- tumult-lake/src/sql/topology.rs:services_of_the_graph()
SELECT source, service, owner, tier, imported_at_ns FROM (WITH named AS ( SELECT id FROM graph_nodes WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true' UNION SELECT src FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' UNION SELECT dst FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' ) SELECT 'file' AS source, substr(named.id, 5) AS service, json_extract_string(n.attrs, '$.owner') AS owner, json_extract_string(n.attrs, '$.tier') AS tier, row_number() OVER (ORDER BY named.id) AS position, CAST(NULL AS BIGINT) AS imported_at_ns FROM named LEFT JOIN graph_nodes AS n ON named.id = n.id WHERE starts_with(named.id, 'svc:')) ORDER BY position;

-- tumult-lake/src/sql/topology.rs:dependencies_of_the_graph()
SELECT source, service, depends_on, imported_at_ns FROM (SELECT 'file' AS source, substr(src, 5) AS service, substr(dst, 5) AS depends_on, row_number() OVER (ORDER BY min(rowid)) AS position, CAST(NULL AS BIGINT) AS imported_at_ns FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' AND starts_with(src, 'svc:') AND starts_with(dst, 'svc:') GROUP BY src, dst) ORDER BY position;

-- tumult-lake/src/sql/topology.rs:adopt_services("")
INSERT INTO topology_services (source, service, owner, tier, position, imported_at_ns) SELECT f.* FROM (WITH named AS ( SELECT id FROM graph_nodes WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true' UNION SELECT src FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' UNION SELECT dst FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' ) SELECT 'file' AS source, substr(named.id, 5) AS service, json_extract_string(n.attrs, '$.owner') AS owner, json_extract_string(n.attrs, '$.tier') AS tier, row_number() OVER (ORDER BY named.id) AS position, CAST(NULL AS BIGINT) AS imported_at_ns FROM named LEFT JOIN graph_nodes AS n ON named.id = n.id WHERE starts_with(named.id, 'svc:')) AS f WHERE NOT EXISTS ( SELECT 1 FROM topology_services AS s WHERE s.source = 'file' AND s.service = f.service );

-- tumult-lake/src/sql/topology.rs:adopt_dependencies("")
INSERT INTO topology_dependencies (source, service, depends_on, position, imported_at_ns) SELECT f.* FROM (SELECT 'file' AS source, substr(src, 5) AS service, substr(dst, 5) AS depends_on, row_number() OVER (ORDER BY min(rowid)) AS position, CAST(NULL AS BIGINT) AS imported_at_ns FROM graph_edges WHERE run_id = '__topology__' AND rel = 'depends_on' AND starts_with(src, 'svc:') AND starts_with(dst, 'svc:') GROUP BY src, dst) AS f WHERE NOT EXISTS ( SELECT 1 FROM topology_dependencies AS d WHERE d.source = 'file' AND d.service = f.service AND d.depends_on = f.depends_on );

-- tumult-lake/src/sql/tx.rs:BEGIN
BEGIN TRANSACTION;

-- tumult-lake/src/sql/tx.rs:COMMIT
COMMIT;

-- tumult-lake/src/sql/tx.rs:ROLLBACK
ROLLBACK;

-- tumult-lake/src/sql/webhooks.rs:INSERT
INSERT INTO webhooks VALUES (?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/webhooks.rs:SET_ENABLED
UPDATE webhooks SET enabled = ? WHERE id = ?;

-- tumult-lake/src/sql/webhooks.rs:DELETE
DELETE FROM webhooks WHERE id = ?;

-- tumult-lake/src/sql/webhooks.rs:DELETE_CURSOR
DELETE FROM webhook_cursors WHERE webhook_id = ?;

-- tumult-lake/src/sql/webhooks.rs:INSERT_CURSOR
INSERT INTO webhook_cursors VALUES (?,?);

-- tumult-lake/src/sql/webhooks.rs:INSERT_DEAD_LETTER
INSERT INTO webhook_dead_letters VALUES (?,?,?,?,?,?,?,?,?);

-- tumult-lake/src/sql/webhooks.rs:LIST
SELECT * FROM webhooks ORDER BY name;

-- tumult-lake/src/sql/webhooks.rs:LIST_ENABLED
SELECT * FROM webhooks WHERE enabled ORDER BY name;

-- tumult-lake/src/sql/webhooks.rs:CURSOR
SELECT last_at_ns FROM webhook_cursors WHERE webhook_id = ?;

-- tumult-lake/src/sql/writer.rs:INSERT_SPAN
INSERT INTO spans VALUES (
    ?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
    CAST(? AS JSON));

-- tumult-lake/src/sql/writer.rs:INSERT_LOG
INSERT INTO logs (ts_ns, severity_text, body, trace_id, span_id,
       service_name, log_attrs, resource_attrs, event_name, scope_attrs)
    VALUES (?,?,?,?,?,?,
       CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
       CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
       ?,
       CAST(json(?) AS MAP(VARCHAR,VARCHAR)));

-- tumult-lake/src/sql/writer.rs:INSERT_METRIC_SUM
INSERT INTO metric_sums VALUES (?,?,?,?,?,?,
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)));

-- tumult-lake/src/sql/writer.rs:INSERT_METRIC_GAUGE
INSERT INTO metric_gauges VALUES (?,?,?,?,?,?,
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)));

-- tumult-lake/src/sql/writer.rs:INSERT_METRIC_HISTOGRAM
INSERT INTO metric_histograms VALUES (?,?,?,?,?,?,
    CAST(? AS BIGINT[]), CAST(? AS DOUBLE[]),
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
    CAST(json(?) AS MAP(VARCHAR,VARCHAR)),
    ?,?,?);

-- tumult-lake/src/sql/writer.rs:INSERT_IMPORT_BATCH
INSERT INTO import_batches VALUES (?,?,?,?,?);

-- tumult-lake/src/backup.rs:ATTACH_SOURCE
-- Not linted: sqlfluff has no grammar for ATTACH.
-- ATTACH ? AS source_store (READ_ONLY);

-- tumult-lake/src/backup.rs:ATTACH_SNAPSHOT
-- Not linted: sqlfluff has no grammar for ATTACH.
-- ATTACH ? AS backup_store;

-- tumult-lake/src/backup.rs:COPY_TO_SNAPSHOT
-- Not prepared: it copies one attached store into the other.
-- Not linted: sqlfluff has no grammar for COPY FROM DATABASE and DETACH.
-- COPY FROM DATABASE source_store TO backup_store; CHECKPOINT backup_store; DETACH backup_store; DETACH source_store;

-- tumult-lake/src/calls.rs:service_calls_sql(1_774_900_000_000_000_000, 1_774_986_400_000_000_000, &prod)
SELECT p.service_name AS client, c.service_name AS server, COUNT(*) AS calls, COUNT(*) FILTER (WHERE c.status_code = 'Error') AS errors, AVG(c.duration_ns) AS avg_duration_ns FROM spans c JOIN spans p ON c.parent_span_id = p.span_id WHERE p.service_name <> c.service_name AND p.service_name <> '' AND c.service_name <> '' AND c.ts_ns >= 1774900000000000000 AND c.ts_ns < 1774986400000000000 AND p.ts_ns >= 1774896400000000000 AND p.ts_ns < 1774986400000000000 AND c.target_environment IN ($1) AND p.target_environment IN ($2) GROUP BY 1, 2;

-- tumult-lake/src/dr.rs:tests_sql()
SELECT * FROM (WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged) AS t WHERE $2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), t.target_environment) ORDER BY t.executed_at_ns, t.test_id;

-- tumult-lake/src/dr.rs:due_register_sql()
SELECT * FROM (WITH
dr_tests AS (
    WITH
    rto AS (
        SELECT
            experiment_id,
            bool_and(recovered) AS recovered
        FROM nfr_verdicts
        WHERE kind = 'rto' AND nfr_id = 'rto'
        GROUP BY experiment_id
    ),

    roots AS (
        SELECT
            experiment_id,
            any_value(target_system) AS target_system,
            any_value(target_environment) AS target_environment
        FROM run_roots
        GROUP BY experiment_id
    ),

    automated AS (
        SELECT
            'automated' AS origin,
            e.experiment_id AS evidence_id,
            e.title AS experiment_name,
            NULL AS exercise_type,
            r.target_system,
            r.target_environment,
            e.started_at_ns AS executed_at_ns,
            lower(e.status) AS outcome,
            e.rto_target_s,
            nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
            coalesce(
                v.recovered,
                CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
            ) AS recovered,
            NOT e.impact_observed AS no_outage,
            e.rpo_target_s,
            e.rpo_measured_s,
            NULL AS data_verified,
            NULL AS reviewer,
            NULL AS plan_id
        FROM experiments AS e
        LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
        LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
        WHERE
            e.test_kind = 'dr'
            AND CASE lower(e.status)
            WHEN 'completed' THEN 'pass'
            WHEN 'deviated' THEN 'fail'
            WHEN 'failed' THEN 'fail'
            WHEN 'halted' THEN 'fail'
            WHEN 'aborted' THEN 'no_evidence'
            WHEN 'interrupted' THEN 'no_evidence'
        END IS DISTINCT FROM 'no_evidence'
    ),

    manual AS (
        SELECT
            'manual' AS origin,
            m.id AS evidence_id,
            m.experiment_name,
            m.exercise_type,
            m.target_system,
            m.target_environment,
            m.executed_at_ns,
            m.outcome_status AS outcome,
            m.rto_target_s,
            m.recovery_time_s AS rto_measured_s,
            CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
            NULL AS no_outage,
            m.rpo_target_s,
            m.rpo_measured_s,
            m.data_verified,
            m.reviewed_by AS reviewer,
            m.plan_id
        FROM manual_experiments AS m
        WHERE
            m.status IN ('submitted', 'verified')
            AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
    ),

    tests AS (
        SELECT * FROM automated
        UNION ALL
        SELECT * FROM manual
    ),

    judged AS (
        SELECT
            *,
            origin || ':' || evidence_id AS test_id,
            CASE
                WHEN NOT recovered THEN 'not_recovered'
                WHEN
                    rto_measured_s > rto_target_s
                    OR rpo_measured_s > rpo_target_s
                    THEN 'breached'
                WHEN
                    coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                    AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                    AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                    THEN 'met'
                ELSE 'not_measured'
            END AS verdict
        FROM tests
    )

    SELECT
        test_id,
        origin,
        experiment_name,
        exercise_type,
        target_system,
        target_environment,
        executed_at_ns,
        outcome,
        rto_target_s,
        rto_measured_s,
        recovered,
        no_outage,
        rpo_target_s,
        rpo_measured_s,
        data_verified,
        verdict,
        evidence_id,
        reviewer,
        plan_id
    FROM judged
),

counted AS (
    SELECT
        target_system,
        target_environment,
        test_id,
        executed_at_ns
    FROM dr_tests
    WHERE
        target_system IS NOT NULL
        AND executed_at_ns <= $2
        AND outcome NOT IN ('inconclusive')
        AND NOT coalesce(no_outage, FALSE)
),

last_tests AS (
    SELECT
        target_system,
        target_environment,
        max(executed_at_ns) AS last_test_at_ns,
        arg_max(test_id, executed_at_ns) AS last_test_id
    FROM counted
    GROUP BY target_system, target_environment
),

dr_plans AS (
    SELECT
        id,
        target_system,
        target_environment,
        interval_days,
        due_at_ns
    FROM manual_exercise_plans
    WHERE
        status = 'planned'
        AND target_system IS NOT NULL
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), exercise_type)
),

declared AS (
    SELECT
        r.target_system,
        r.target_environment
    FROM experiments AS e
    INNER JOIN run_roots AS r ON e.experiment_id = r.experiment_id
    WHERE e.rto_target_s IS NOT NULL OR e.test_kind = 'dr'
    UNION
    SELECT
        target_system,
        target_environment
    FROM manual_experiments
    WHERE rto_target_s IS NOT NULL AND status IN ('submitted', 'verified')
    UNION
    SELECT
        target_system,
        target_environment
    FROM manual_exercise_plans
    WHERE rto_target_s IS NOT NULL AND status = 'planned'
),

seen AS (
    SELECT
        target_system,
        target_environment
    FROM dr_tests
    UNION
    SELECT
        target_system,
        target_environment
    FROM declared
),

targets AS (
    SELECT
        target_system,
        target_environment
    FROM seen
    WHERE target_system IS NOT NULL
    UNION
    SELECT
        p.target_system,
        p.target_environment
    FROM dr_plans AS p
    WHERE NOT EXISTS (
        SELECT 1 FROM seen AS s
        WHERE
            s.target_system = p.target_system
            AND (
                p.target_environment IS NULL
                OR s.target_environment = p.target_environment
            )
    )
),

covering_plans AS (
    SELECT
        t.target_system,
        t.target_environment,
        arg_min(p.id, p.due_at_ns) AS plan_id,
        min(p.due_at_ns) AS plan_due_at_ns,
        min(p.interval_days) AS interval_days
    FROM targets AS t
    INNER JOIN dr_plans AS p
        ON
            t.target_system = p.target_system
            AND (
                p.target_environment IS NULL
                OR t.target_environment = p.target_environment
            )
    GROUP BY t.target_system, t.target_environment
),

planned_tests AS (
    SELECT
        function_id,
        unnest(
            from_json(test_plan, '[{"kind": "VARCHAR", "interval_days": "BIGINT"}]')
        ) AS planned
    FROM ict_functions
    WHERE active
),

function_intervals AS (
    SELECT
        function_id,
        min(
            least(struct_extract(planned, 'interval_days'), 3650)
        ) AS interval_days
    FROM planned_tests
    WHERE
        struct_extract(planned, 'kind') = 'dr'
        AND struct_extract(planned, 'interval_days') > 0
    GROUP BY function_id
),

target_names AS (
    SELECT DISTINCT target_system FROM targets
),

service_patterns AS (
    SELECT
        function_id,
        kind,
        pattern,
        replace(
            replace(replace(replace(pattern, '!', '!!'), '%', '!%'), '_', '!_'),
            '*',
            '%'
        ) AS like_pattern
    FROM ict_function_services
),

bound_functions AS (
    SELECT
        t.target_system,
        f.function_id
    FROM target_names AS t
    INNER JOIN function_intervals AS f ON t.target_system = f.function_id
    UNION
    SELECT
        t.target_system,
        s.function_id
    FROM target_names AS t
    INNER JOIN service_patterns AS s
        ON
            (s.kind = 'entity' AND t.target_system = s.pattern)
            OR (
                s.kind = 'service'
                AND t.target_system LIKE s.like_pattern ESCAPE '!'
            )
),

target_intervals AS (
    SELECT
        b.target_system,
        min(f.interval_days) AS interval_days
    FROM bound_functions AS b
    INNER JOIN function_intervals AS f ON b.function_id = f.function_id
    GROUP BY b.target_system
),

due_rows AS (
    SELECT
        t.target_system,
        t.target_environment,
        l.last_test_at_ns,
        l.last_test_id,
        c.plan_id,
        c.plan_due_at_ns,
        coalesce(c.interval_days, i.interval_days, 365) AS interval_days,
        CASE
            WHEN c.interval_days IS NOT NULL THEN 'plan'
            WHEN i.interval_days IS NOT NULL THEN 'function'
            ELSE 'default'
        END AS interval_source
    FROM targets AS t
    LEFT JOIN last_tests AS l
        ON
            t.target_system = l.target_system
            AND t.target_environment IS NOT DISTINCT FROM l.target_environment
    LEFT JOIN covering_plans AS c
        ON
            t.target_system = c.target_system
            AND t.target_environment IS NOT DISTINCT FROM c.target_environment
    LEFT JOIN target_intervals AS i ON t.target_system = i.target_system
)

SELECT
    target_system,
    target_environment,
    last_test_at_ns,
    last_test_id,
    interval_days,
    interval_source,
    plan_id,
    plan_due_at_ns,
    last_test_at_ns + interval_days * 86400000000000 AS next_due_at_ns,
    CASE
        WHEN last_test_at_ns IS NULL THEN 'never_tested'
        WHEN last_test_at_ns + interval_days * 86400000000000 < $2 THEN 'overdue'
        WHEN
            last_test_at_ns + interval_days * 86400000000000 - $2
            <= 2592000000000000
            THEN 'due'
        ELSE 'ok'
    END AS state
FROM due_rows) AS r WHERE $3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), r.target_environment) ORDER BY r.target_system, r.target_environment NULLS FIRST;

-- tumult-lake/src/dr.rs:kept_tests_sql()
SELECT * FROM (WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged) AS t WHERE ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), t.target_environment)) AND (CAST($3 AS VARCHAR) IS NULL OR t.target_system = CAST($3 AS VARCHAR)) AND (CAST($4 AS BIGINT) IS NULL OR t.executed_at_ns >= CAST($4 AS BIGINT)) AND (CAST($5 AS BIGINT) IS NULL OR t.executed_at_ns <= CAST($5 AS BIGINT));

-- tumult-lake/src/dr.rs:tests_page_sql(50)
SELECT * FROM (WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged) AS t WHERE ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), t.target_environment)) AND (CAST($3 AS VARCHAR) IS NULL OR t.target_system = CAST($3 AS VARCHAR)) AND (CAST($4 AS BIGINT) IS NULL OR t.executed_at_ns >= CAST($4 AS BIGINT)) AND (CAST($5 AS BIGINT) IS NULL OR t.executed_at_ns <= CAST($5 AS BIGINT)) AND (CAST($6 AS BIGINT) IS NULL OR t.executed_at_ns < CAST($6 AS BIGINT) OR (t.executed_at_ns = CAST($6 AS BIGINT) AND t.test_id > CAST($7 AS VARCHAR))) ORDER BY t.executed_at_ns DESC, t.test_id LIMIT 50;

-- tumult-lake/src/dr.rs:test_counts_sql()
SELECT k.origin, k.verdict, count(*) AS tests FROM (SELECT * FROM (WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged) AS t WHERE ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), t.target_environment)) AND (CAST($3 AS VARCHAR) IS NULL OR t.target_system = CAST($3 AS VARCHAR)) AND (CAST($4 AS BIGINT) IS NULL OR t.executed_at_ns >= CAST($4 AS BIGINT)) AND (CAST($5 AS BIGINT) IS NULL OR t.executed_at_ns <= CAST($5 AS BIGINT))) AS k GROUP BY k.origin, k.verdict ORDER BY k.origin, k.verdict;

-- tumult-lake/src/dr.rs:targets_sql()
SELECT r.target_system, r.target_environment, r.state, r.last_test_id, r.last_test_at_ns, t.origin AS last_test_origin, t.verdict AS last_test_verdict, r.next_due_at_ns, r.interval_days, r.interval_source, r.plan_id, r.plan_due_at_ns, coalesce(t.rto_target_s, p.rto_target_s) AS rto_target_s, coalesce(t.rpo_target_s, p.rpo_target_s) AS rpo_target_s, t.rto_measured_s, t.rpo_measured_s, t.recovered FROM (WITH
dr_tests AS (
    WITH
    rto AS (
        SELECT
            experiment_id,
            bool_and(recovered) AS recovered
        FROM nfr_verdicts
        WHERE kind = 'rto' AND nfr_id = 'rto'
        GROUP BY experiment_id
    ),

    roots AS (
        SELECT
            experiment_id,
            any_value(target_system) AS target_system,
            any_value(target_environment) AS target_environment
        FROM run_roots
        GROUP BY experiment_id
    ),

    automated AS (
        SELECT
            'automated' AS origin,
            e.experiment_id AS evidence_id,
            e.title AS experiment_name,
            NULL AS exercise_type,
            r.target_system,
            r.target_environment,
            e.started_at_ns AS executed_at_ns,
            lower(e.status) AS outcome,
            e.rto_target_s,
            nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
            coalesce(
                v.recovered,
                CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
            ) AS recovered,
            NOT e.impact_observed AS no_outage,
            e.rpo_target_s,
            e.rpo_measured_s,
            NULL AS data_verified,
            NULL AS reviewer,
            NULL AS plan_id
        FROM experiments AS e
        LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
        LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
        WHERE
            e.test_kind = 'dr'
            AND CASE lower(e.status)
            WHEN 'completed' THEN 'pass'
            WHEN 'deviated' THEN 'fail'
            WHEN 'failed' THEN 'fail'
            WHEN 'halted' THEN 'fail'
            WHEN 'aborted' THEN 'no_evidence'
            WHEN 'interrupted' THEN 'no_evidence'
        END IS DISTINCT FROM 'no_evidence'
    ),

    manual AS (
        SELECT
            'manual' AS origin,
            m.id AS evidence_id,
            m.experiment_name,
            m.exercise_type,
            m.target_system,
            m.target_environment,
            m.executed_at_ns,
            m.outcome_status AS outcome,
            m.rto_target_s,
            m.recovery_time_s AS rto_measured_s,
            CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
            NULL AS no_outage,
            m.rpo_target_s,
            m.rpo_measured_s,
            m.data_verified,
            m.reviewed_by AS reviewer,
            m.plan_id
        FROM manual_experiments AS m
        WHERE
            m.status IN ('submitted', 'verified')
            AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
    ),

    tests AS (
        SELECT * FROM automated
        UNION ALL
        SELECT * FROM manual
    ),

    judged AS (
        SELECT
            *,
            origin || ':' || evidence_id AS test_id,
            CASE
                WHEN NOT recovered THEN 'not_recovered'
                WHEN
                    rto_measured_s > rto_target_s
                    OR rpo_measured_s > rpo_target_s
                    THEN 'breached'
                WHEN
                    coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                    AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                    AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                    THEN 'met'
                ELSE 'not_measured'
            END AS verdict
        FROM tests
    )

    SELECT
        test_id,
        origin,
        experiment_name,
        exercise_type,
        target_system,
        target_environment,
        executed_at_ns,
        outcome,
        rto_target_s,
        rto_measured_s,
        recovered,
        no_outage,
        rpo_target_s,
        rpo_measured_s,
        data_verified,
        verdict,
        evidence_id,
        reviewer,
        plan_id
    FROM judged
),

counted AS (
    SELECT
        target_system,
        target_environment,
        test_id,
        executed_at_ns
    FROM dr_tests
    WHERE
        target_system IS NOT NULL
        AND executed_at_ns <= $2
        AND outcome NOT IN ('inconclusive')
        AND NOT coalesce(no_outage, FALSE)
),

last_tests AS (
    SELECT
        target_system,
        target_environment,
        max(executed_at_ns) AS last_test_at_ns,
        arg_max(test_id, executed_at_ns) AS last_test_id
    FROM counted
    GROUP BY target_system, target_environment
),

dr_plans AS (
    SELECT
        id,
        target_system,
        target_environment,
        interval_days,
        due_at_ns
    FROM manual_exercise_plans
    WHERE
        status = 'planned'
        AND target_system IS NOT NULL
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), exercise_type)
),

declared AS (
    SELECT
        r.target_system,
        r.target_environment
    FROM experiments AS e
    INNER JOIN run_roots AS r ON e.experiment_id = r.experiment_id
    WHERE e.rto_target_s IS NOT NULL OR e.test_kind = 'dr'
    UNION
    SELECT
        target_system,
        target_environment
    FROM manual_experiments
    WHERE rto_target_s IS NOT NULL AND status IN ('submitted', 'verified')
    UNION
    SELECT
        target_system,
        target_environment
    FROM manual_exercise_plans
    WHERE rto_target_s IS NOT NULL AND status = 'planned'
),

seen AS (
    SELECT
        target_system,
        target_environment
    FROM dr_tests
    UNION
    SELECT
        target_system,
        target_environment
    FROM declared
),

targets AS (
    SELECT
        target_system,
        target_environment
    FROM seen
    WHERE target_system IS NOT NULL
    UNION
    SELECT
        p.target_system,
        p.target_environment
    FROM dr_plans AS p
    WHERE NOT EXISTS (
        SELECT 1 FROM seen AS s
        WHERE
            s.target_system = p.target_system
            AND (
                p.target_environment IS NULL
                OR s.target_environment = p.target_environment
            )
    )
),

covering_plans AS (
    SELECT
        t.target_system,
        t.target_environment,
        arg_min(p.id, p.due_at_ns) AS plan_id,
        min(p.due_at_ns) AS plan_due_at_ns,
        min(p.interval_days) AS interval_days
    FROM targets AS t
    INNER JOIN dr_plans AS p
        ON
            t.target_system = p.target_system
            AND (
                p.target_environment IS NULL
                OR t.target_environment = p.target_environment
            )
    GROUP BY t.target_system, t.target_environment
),

planned_tests AS (
    SELECT
        function_id,
        unnest(
            from_json(test_plan, '[{"kind": "VARCHAR", "interval_days": "BIGINT"}]')
        ) AS planned
    FROM ict_functions
    WHERE active
),

function_intervals AS (
    SELECT
        function_id,
        min(
            least(struct_extract(planned, 'interval_days'), 3650)
        ) AS interval_days
    FROM planned_tests
    WHERE
        struct_extract(planned, 'kind') = 'dr'
        AND struct_extract(planned, 'interval_days') > 0
    GROUP BY function_id
),

target_names AS (
    SELECT DISTINCT target_system FROM targets
),

service_patterns AS (
    SELECT
        function_id,
        kind,
        pattern,
        replace(
            replace(replace(replace(pattern, '!', '!!'), '%', '!%'), '_', '!_'),
            '*',
            '%'
        ) AS like_pattern
    FROM ict_function_services
),

bound_functions AS (
    SELECT
        t.target_system,
        f.function_id
    FROM target_names AS t
    INNER JOIN function_intervals AS f ON t.target_system = f.function_id
    UNION
    SELECT
        t.target_system,
        s.function_id
    FROM target_names AS t
    INNER JOIN service_patterns AS s
        ON
            (s.kind = 'entity' AND t.target_system = s.pattern)
            OR (
                s.kind = 'service'
                AND t.target_system LIKE s.like_pattern ESCAPE '!'
            )
),

target_intervals AS (
    SELECT
        b.target_system,
        min(f.interval_days) AS interval_days
    FROM bound_functions AS b
    INNER JOIN function_intervals AS f ON b.function_id = f.function_id
    GROUP BY b.target_system
),

due_rows AS (
    SELECT
        t.target_system,
        t.target_environment,
        l.last_test_at_ns,
        l.last_test_id,
        c.plan_id,
        c.plan_due_at_ns,
        coalesce(c.interval_days, i.interval_days, 365) AS interval_days,
        CASE
            WHEN c.interval_days IS NOT NULL THEN 'plan'
            WHEN i.interval_days IS NOT NULL THEN 'function'
            ELSE 'default'
        END AS interval_source
    FROM targets AS t
    LEFT JOIN last_tests AS l
        ON
            t.target_system = l.target_system
            AND t.target_environment IS NOT DISTINCT FROM l.target_environment
    LEFT JOIN covering_plans AS c
        ON
            t.target_system = c.target_system
            AND t.target_environment IS NOT DISTINCT FROM c.target_environment
    LEFT JOIN target_intervals AS i ON t.target_system = i.target_system
)

SELECT
    target_system,
    target_environment,
    last_test_at_ns,
    last_test_id,
    interval_days,
    interval_source,
    plan_id,
    plan_due_at_ns,
    last_test_at_ns + interval_days * 86400000000000 AS next_due_at_ns,
    CASE
        WHEN last_test_at_ns IS NULL THEN 'never_tested'
        WHEN last_test_at_ns + interval_days * 86400000000000 < $2 THEN 'overdue'
        WHEN
            last_test_at_ns + interval_days * 86400000000000 - $2
            <= 2592000000000000
            THEN 'due'
        ELSE 'ok'
    END AS state
FROM due_rows) AS r LEFT JOIN (WITH
rto AS (
    SELECT
        experiment_id,
        bool_and(recovered) AS recovered
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto'
    GROUP BY experiment_id
),

roots AS (
    SELECT
        experiment_id,
        any_value(target_system) AS target_system,
        any_value(target_environment) AS target_environment
    FROM run_roots
    GROUP BY experiment_id
),

automated AS (
    SELECT
        'automated' AS origin,
        e.experiment_id AS evidence_id,
        e.title AS experiment_name,
        NULL AS exercise_type,
        r.target_system,
        r.target_environment,
        e.started_at_ns AS executed_at_ns,
        lower(e.status) AS outcome,
        e.rto_target_s,
        nullif(coalesce(e.rto_measured_s, e.mttr_s), 0) AS rto_measured_s,
        coalesce(
            v.recovered,
            CASE WHEN nullif(e.mttr_s, 0) IS NOT NULL THEN TRUE END
        ) AS recovered,
        NOT e.impact_observed AS no_outage,
        e.rpo_target_s,
        e.rpo_measured_s,
        NULL AS data_verified,
        NULL AS reviewer,
        NULL AS plan_id
    FROM experiments AS e
    LEFT JOIN roots AS r ON e.experiment_id = r.experiment_id
    LEFT JOIN rto AS v ON e.experiment_id = v.experiment_id
    WHERE
        e.test_kind = 'dr'
        AND CASE lower(e.status)
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IS DISTINCT FROM 'no_evidence'
),

manual AS (
    SELECT
        'manual' AS origin,
        m.id AS evidence_id,
        m.experiment_name,
        m.exercise_type,
        m.target_system,
        m.target_environment,
        m.executed_at_ns,
        m.outcome_status AS outcome,
        m.rto_target_s,
        m.recovery_time_s AS rto_measured_s,
        CASE WHEN m.recovery_time_s IS NOT NULL THEN TRUE END AS recovered,
        NULL AS no_outage,
        m.rpo_target_s,
        m.rpo_measured_s,
        m.data_verified,
        m.reviewed_by AS reviewer,
        m.plan_id
    FROM manual_experiments AS m
    WHERE
        m.status IN ('submitted', 'verified')
        AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), m.exercise_type)
),

tests AS (
    SELECT * FROM automated
    UNION ALL
    SELECT * FROM manual
),

judged AS (
    SELECT
        *,
        origin || ':' || evidence_id AS test_id,
        CASE
            WHEN NOT recovered THEN 'not_recovered'
            WHEN
                rto_measured_s > rto_target_s
                OR rpo_measured_s > rpo_target_s
                THEN 'breached'
            WHEN
                coalesce(rto_target_s, rpo_target_s) IS NOT NULL
                AND (rto_target_s IS NULL OR rto_measured_s IS NOT NULL)
                AND (rpo_target_s IS NULL OR rpo_measured_s IS NOT NULL)
                THEN 'met'
            ELSE 'not_measured'
        END AS verdict
    FROM tests
)

SELECT
    test_id,
    origin,
    experiment_name,
    exercise_type,
    target_system,
    target_environment,
    executed_at_ns,
    outcome,
    rto_target_s,
    rto_measured_s,
    recovered,
    no_outage,
    rpo_target_s,
    rpo_measured_s,
    data_verified,
    verdict,
    evidence_id,
    reviewer,
    plan_id
FROM judged) AS t ON r.last_test_id = t.test_id LEFT JOIN manual_exercise_plans AS p ON r.plan_id = p.id WHERE ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), r.target_environment)) AND (CAST($4 AS VARCHAR) IS NULL OR r.target_system = CAST($4 AS VARCHAR)) ORDER BY r.target_system, r.target_environment NULLS FIRST;

-- tumult-lake/src/dr.rs:target_named_sql()
SELECT 1 AS named FROM ( SELECT target_system, target_environment FROM run_roots UNION ALL SELECT target_system, target_environment FROM manual_experiments UNION ALL SELECT target_system, target_environment FROM manual_exercise_plans ) AS n WHERE n.target_system = $1 AND ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), n.target_environment)) LIMIT 1;

-- tumult-lake/src/duckdb_store/autopilot.rs:copy_sql("autopilot_decisions")
-- Not linted: sqlfluff reads the placeholder of the path as a number, and COPY TO takes a string.
-- COPY autopilot_decisions TO ? (FORMAT PARQUET);

-- tumult-lake/src/duckdb_store/autopilot.rs:copy_sql("autopilot_events")
-- Not linted: sqlfluff reads the placeholder of the path as a number, and COPY TO takes a string.
-- COPY autopilot_events TO ? (FORMAT PARQUET);

-- tumult-lake/src/duckdb_store/ingest.rs:delete_run_sql(activity_results)
DELETE FROM activity_results WHERE experiment_id = ?;

-- tumult-lake/src/duckdb_store/ingest.rs:delete_run_sql(load_results)
DELETE FROM load_results WHERE experiment_id = ?;

-- tumult-lake/src/duckdb_store/ingest.rs:delete_run_sql(probe_samples)
DELETE FROM probe_samples WHERE experiment_id = ?;

-- tumult-lake/src/duckdb_store/ingest.rs:delete_run_sql(nfr_verdicts)
DELETE FROM nfr_verdicts WHERE experiment_id = ?;

-- tumult-lake/src/duckdb_store/ingest.rs:delete_run_sql(run_slo_impacts)
DELETE FROM run_slo_impacts WHERE experiment_id = ?;

-- tumult-lake/src/duckdb_store/ingest.rs:delete_run_sql(graph_edges)
DELETE FROM graph_edges WHERE run_id = ?;

-- tumult-lake/src/duckdb_store/legacy.rs:attach_sql()
-- Not linted: sqlfluff has no grammar for ATTACH.
-- ATTACH ? AS legacy (READ_ONLY);

-- tumult-lake/src/duckdb_store/legacy.rs:detach_sql()
-- Not prepared: no legacy store is attached to a fresh lake.
-- Not linted: sqlfluff has no grammar for DETACH.
-- DETACH legacy;

-- tumult-lake/src/duckdb_store/legacy.rs:merge_sql("experiments", &[&id, &status], &["experiment_id"])
-- Not prepared: it reads the tables of a legacy store attached as legacy.
INSERT INTO experiments (experiment_id, status)
                 SELECT experiment_id, status FROM legacy.experiments src
                 WHERE NOT EXISTS (SELECT 1 FROM experiments cur WHERE cur.experiment_id IS NOT DISTINCT FROM src.experiment_id);

-- tumult-lake/src/duckdb_store/maintenance.rs:select_of(&experiments_schema(), "experiments")
SELECT experiment_id, title, status, started_at_ns, ended_at_ns, duration_ms, method_step_count, rollback_count, hypothesis_before_met, hypothesis_after_met, estimate_accuracy, resilience_score, test_kind, rto_target_s, rpo_target_s, rto_measured_s, rpo_measured_s, target_version, version_source, version_shares, impact_observed, outage_started_at_ns, recovered_at_ns, mttr_s, dora_scenarios, requested_by, approved_by, break_glass_by, planned_outages, looks FROM experiments;

-- tumult-lake/src/duckdb_store/maintenance.rs:select_of(&load_results_schema(), "load_results")
SELECT experiment_id, tool, started_at_ns, ended_at_ns, duration_s, vus, throughput_rps, latency_p50_ms, latency_p95_ms, latency_p99_ms, error_rate, total_requests, thresholds_met, aborted, truncated, planned_windows, completed_windows, unanswered_windows, lost_to_unanswered, sampled_duration_s, requests_sent, requests_ok, requests_timed_out, requests_transport, requests_http_4xx, requests_http_5xx, requests_http_other, requests_unclassified, censored_windows FROM load_results;

-- tumult-lake/src/duckdb_store/maintenance.rs:select_of(&journal_probe_samples_schema(), "probe_samples")
SELECT experiment_id, probe_name, phase, ts_ns, value, ok, reading FROM probe_samples;

-- tumult-lake/src/duckdb_store/maintenance.rs:roots_export_sql()
SELECT ts_ns, trace_id, span_id, parent_span_id, span_kind, duration_ns, status_code, status_message, service_name, service_version, experiment_id, experiment_name, outcome_status, target_system, target_technology, target_environment, span_attrs['resilience.target.version'] AS target_version, span_attrs['resilience.target.version_source'] AS version_source FROM spans WHERE spans.span_name = 'resilience.experiment' AND experiment_id IS NOT NULL ORDER BY ts_ns, span_id;

-- tumult-lake/src/duckdb_store/maintenance.rs:SIGHTINGS_EXPORT
SELECT service_name, environment, service_version, min(first_seen_ns) AS first_seen_ns, max(last_seen_ns) AS last_seen_ns, max(coalesce(last_deployed_ns, first_seen_ns)) AS last_deployed_ns, CAST(max(coalesce(deployments, 1)) AS INTEGER) AS deployments, coalesce(bool_or(sanitized), false) AS sanitized FROM service_version_sightings GROUP BY service_name, environment, service_version ORDER BY service_name, first_seen_ns, service_version, environment;

-- tumult-lake/src/duckdb_store/maintenance.rs:stage_sql(ROOTS_STAGE)
CREATE OR REPLACE TEMP TABLE import_stage (ts_ns BIGINT, trace_id VARCHAR, span_id VARCHAR, parent_span_id VARCHAR, span_kind VARCHAR, duration_ns BIGINT, status_code VARCHAR, status_message VARCHAR, service_name VARCHAR, service_version VARCHAR, experiment_id VARCHAR, experiment_name VARCHAR, outcome_status VARCHAR, target_system VARCHAR, target_technology VARCHAR, target_environment VARCHAR, target_version VARCHAR, version_source VARCHAR);

-- tumult-lake/src/duckdb_store/maintenance.rs:merge_stage_sql(ROOTS_IMPORT)
-- Prepared after tumult-lake/src/duckdb_store/maintenance.rs:stage_sql(ROOTS_STAGE).
-- Not linted: sqlfluff has no grammar for the MAP literal.
-- INSERT INTO spans (ts_ns, trace_id, span_id, parent_span_id, span_kind, duration_ns, status_code, status_message, service_name, service_version, experiment_id, experiment_name, outcome_status, target_system, target_technology, target_environment, span_name, span_attrs, events) SELECT s.ts_ns, s.trace_id, s.span_id, s.parent_span_id, s.span_kind, s.duration_ns, s.status_code, s.status_message, s.service_name, s.service_version, s.experiment_id, s.experiment_name, s.outcome_status, s.target_system, s.target_technology, s.target_environment, 'resilience.experiment', CASE WHEN s.target_version IS NULL THEN NULL ELSE MAP {'resilience.target.version': s.target_version, 'resilience.target.version_source': s.version_source} END, '[]' FROM import_stage AS s WHERE NOT EXISTS (SELECT 1 FROM spans AS t WHERE t.trace_id = s.trace_id AND t.span_id = s.span_id); DROP TABLE import_stage;

-- tumult-lake/src/duckdb_store/maintenance.rs:stage_sql(SIGHTINGS_STAGE)
CREATE OR REPLACE TEMP TABLE import_stage (service_name VARCHAR, environment VARCHAR, service_version VARCHAR, first_seen_ns BIGINT, last_seen_ns BIGINT, last_deployed_ns BIGINT, deployments INTEGER, sanitized BOOLEAN);

-- tumult-lake/src/duckdb_store/maintenance.rs:merge_stage_sql(SIGHTINGS_IMPORT)
-- Prepared after tumult-lake/src/duckdb_store/maintenance.rs:stage_sql(SIGHTINGS_STAGE).
UPDATE service_version_sightings AS t SET first_seen_ns = least(t.first_seen_ns, s.first_seen_ns), last_seen_ns = greatest(t.last_seen_ns, s.last_seen_ns), last_deployed_ns = greatest(coalesce(t.last_deployed_ns, t.first_seen_ns), s.last_deployed_ns), deployments = greatest(coalesce(t.deployments, 1), s.deployments), sanitized = coalesce(t.sanitized, false) OR s.sanitized FROM import_stage AS s WHERE t.service_name = s.service_name AND t.service_version = s.service_version AND t.environment IS NOT DISTINCT FROM s.environment; INSERT INTO service_version_sightings (service_name, environment, service_version, first_seen_ns, last_seen_ns, last_deployed_ns, deployments, sanitized) SELECT s.service_name, s.environment, s.service_version, s.first_seen_ns, s.last_seen_ns, s.last_deployed_ns, s.deployments, s.sanitized FROM import_stage AS s WHERE NOT EXISTS (SELECT 1 FROM service_version_sightings AS t WHERE t.service_name = s.service_name AND t.service_version = s.service_version AND t.environment IS NOT DISTINCT FROM s.environment); DROP TABLE import_stage;

-- tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(EXPERIMENTS.table)
CREATE OR REPLACE TEMP TABLE import_stage AS SELECT * FROM experiments LIMIT 0;

-- tumult-lake/src/duckdb_store/maintenance.rs:import_new_sql(&EXPERIMENTS)
-- Prepared after tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(EXPERIMENTS.table).
INSERT INTO experiments SELECT * FROM import_stage AS s WHERE NOT EXISTS (SELECT 1 FROM experiments AS t WHERE t.experiment_id IS NOT DISTINCT FROM s.experiment_id); DROP TABLE import_stage;

-- tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(ACTIVITIES.table)
CREATE OR REPLACE TEMP TABLE import_stage AS SELECT * FROM activity_results LIMIT 0;

-- tumult-lake/src/duckdb_store/maintenance.rs:import_new_sql(&ACTIVITIES)
-- Prepared after tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(ACTIVITIES.table).
INSERT INTO activity_results SELECT * FROM import_stage AS s WHERE NOT EXISTS (SELECT 1 FROM activity_results AS t WHERE t.experiment_id IS NOT DISTINCT FROM s.experiment_id AND t.name IS NOT DISTINCT FROM s.name AND t.activity_type IS NOT DISTINCT FROM s.activity_type AND t.phase IS NOT DISTINCT FROM s.phase AND t.started_at_ns IS NOT DISTINCT FROM s.started_at_ns); DROP TABLE import_stage;

-- tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(LOAD_RESULTS.table)
CREATE OR REPLACE TEMP TABLE import_stage AS SELECT * FROM load_results LIMIT 0;

-- tumult-lake/src/duckdb_store/maintenance.rs:import_new_sql(&LOAD_RESULTS)
-- Prepared after tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(LOAD_RESULTS.table).
INSERT INTO load_results SELECT * FROM import_stage AS s WHERE NOT EXISTS (SELECT 1 FROM load_results AS t WHERE t.experiment_id IS NOT DISTINCT FROM s.experiment_id); DROP TABLE import_stage;

-- tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(PROBE_SAMPLES.table)
CREATE OR REPLACE TEMP TABLE import_stage AS SELECT * FROM probe_samples LIMIT 0;

-- tumult-lake/src/duckdb_store/maintenance.rs:import_new_sql(&PROBE_SAMPLES)
-- Prepared after tumult-lake/src/duckdb_store/maintenance.rs:stage_like_sql(PROBE_SAMPLES.table).
INSERT INTO probe_samples SELECT * FROM import_stage AS s WHERE NOT EXISTS (SELECT 1 FROM probe_samples AS t WHERE t.experiment_id IS NOT DISTINCT FROM s.experiment_id AND t.probe_name IS NOT DISTINCT FROM s.probe_name AND t.phase IS NOT DISTINCT FROM s.phase AND t.ts_ns IS NOT DISTINCT FROM s.ts_ns); DROP TABLE import_stage;

-- tumult-lake/src/duckdb_store/recovery_trend.rs:rto_sql()
WITH unrecovered AS (
    SELECT experiment_id, max(observed) AS watched_s
    FROM nfr_verdicts
    WHERE kind = 'rto' AND nfr_id = 'rto' AND recovered = false
    GROUP BY experiment_id
)
SELECT e.experiment_id, e.title, e.status, e.started_at_ns,
    CASE
        WHEN nullif(e.rto_measured_s, 0) IS NOT NULL THEN 'measured'
        WHEN u.watched_s IS NOT NULL THEN 'not_recovered'
        WHEN e.impact_observed = false THEN 'no_outage'
        ELSE 'not_measured'
    END AS point,
    coalesce(nullif(e.rto_measured_s, 0), u.watched_s) AS value,
    e.rto_target_s AS target
FROM experiments AS e
LEFT JOIN unrecovered AS u ON u.experiment_id = e.experiment_id
WHERE nullif(e.rto_measured_s, 0) IS NOT NULL OR e.rto_target_s IS NOT NULL
ORDER BY e.started_at_ns, e.experiment_id;

-- tumult-lake/src/duckdb_store/recovery_trend.rs:RPO_SQL
SELECT e.experiment_id, e.title, e.status, e.started_at_ns,
    CASE WHEN e.rpo_measured_s IS NOT NULL THEN 'measured' ELSE 'not_measured' END AS point,
    e.rpo_measured_s AS value,
    e.rpo_target_s AS target
FROM experiments AS e
WHERE e.rpo_measured_s IS NOT NULL
    OR e.rpo_target_s IS NOT NULL
    OR EXISTS (
        SELECT 1 FROM nfr_verdicts AS v
        WHERE v.experiment_id = e.experiment_id AND v.kind = 'rpo'
    )
ORDER BY e.started_at_ns, e.experiment_id;

-- tumult-lake/src/entities/batch.rs:STAGING
CREATE TEMP TABLE IF NOT EXISTS entity_batch_keys (
    entity_key VARCHAR,
    environment VARCHAR
);
CREATE TEMP TABLE IF NOT EXISTS entity_batch_changes (
    entity_key VARCHAR,
    environment VARCHAR,
    valid_from_ns BIGINT,
    last_seen_ns BIGINT,
    last_received_ns BIGINT,
    wire_form VARCHAR,
    deleted_at_ns BIGINT,
    delete_reason VARCHAR
);
DELETE FROM entity_batch_keys;
DELETE FROM entity_batch_changes;

-- tumult-lake/src/entities/batch.rs:STAGE_KEYS
-- Prepared after tumult-lake/src/entities/batch.rs:STAGING.
INSERT INTO entity_batch_keys
SELECT u.entity_key, u.environment
FROM (
    SELECT unnest(from_json(CAST(? AS VARCHAR), '[{
        "entity_key": "VARCHAR", "environment": "VARCHAR"
    }]')) AS u
);

-- tumult-lake/src/entities/batch.rs:LOAD_LATEST
-- Prepared after tumult-lake/src/entities/batch.rs:STAGING.
SELECT entity_key, environment, valid_from_ns, last_seen_ns, interval_s,
       wire_form, state_hash, deleted_at_ns, delete_reason, observer,
       last_received_ns
FROM entity_versions
WHERE (entity_key, environment) IN (
    SELECT entity_key, environment FROM entity_batch_keys
)
QUALIFY row_number() OVER (
    PARTITION BY entity_key, environment ORDER BY valid_from_ns DESC
) = 1;

-- tumult-lake/src/entities/batch.rs:INSERT_VERSIONS
-- Prepared after tumult-lake/src/entities/batch.rs:STAGING.
INSERT INTO entity_versions (
    entity_key, environment, entity_type, entity_id, state_hash,
    description, relationships, valid_from_ns, last_seen_ns, interval_s,
    deleted_at_ns, delete_reason, wire_form, observer, schema_url,
    last_received_ns
)
SELECT u.entity_key, u.environment, u.entity_type, u.entity_id,
       u.state_hash, CAST(u.description AS JSON),
       CAST(u.relationships AS JSON), u.valid_from_ns, u.last_seen_ns,
       u.interval_s, u.deleted_at_ns, u.delete_reason, u.wire_form,
       u.observer, u.schema_url, u.last_received_ns
FROM (
    SELECT unnest(from_json(CAST(? AS VARCHAR), '[{
        "entity_key": "VARCHAR", "environment": "VARCHAR",
        "entity_type": "VARCHAR",
        "entity_id": "MAP(VARCHAR, VARCHAR)",
        "state_hash": "VARCHAR", "description": "VARCHAR",
        "relationships": "VARCHAR", "valid_from_ns": "BIGINT",
        "last_seen_ns": "BIGINT", "interval_s": "BIGINT",
        "deleted_at_ns": "BIGINT", "delete_reason": "VARCHAR",
        "wire_form": "VARCHAR", "observer": "VARCHAR",
        "schema_url": "VARCHAR", "last_received_ns": "BIGINT"
    }]')) AS u
);

-- tumult-lake/src/entities/batch.rs:STAGE_CHANGES
-- Prepared after tumult-lake/src/entities/batch.rs:STAGING.
INSERT INTO entity_batch_changes
SELECT u.entity_key, u.environment, u.valid_from_ns, u.last_seen_ns,
       u.last_received_ns, u.wire_form, u.deleted_at_ns, u.delete_reason
FROM (
    SELECT unnest(from_json(CAST(? AS VARCHAR), '[{
        "entity_key": "VARCHAR", "environment": "VARCHAR",
        "valid_from_ns": "BIGINT", "last_seen_ns": "BIGINT",
        "last_received_ns": "BIGINT", "wire_form": "VARCHAR",
        "deleted_at_ns": "BIGINT", "delete_reason": "VARCHAR"
    }]')) AS u
);

-- tumult-lake/src/entities/batch.rs:UPDATE_VERSIONS
-- Prepared after tumult-lake/src/entities/batch.rs:STAGING.
UPDATE entity_versions AS v
SET last_seen_ns = u.last_seen_ns,
    last_received_ns = u.last_received_ns,
    wire_form = u.wire_form,
    deleted_at_ns = u.deleted_at_ns,
    delete_reason = u.delete_reason
FROM entity_batch_changes AS u
WHERE v.entity_key = u.entity_key
    AND v.environment = u.environment
    AND v.valid_from_ns = u.valid_from_ns;

-- tumult-lake/src/entities/caps.rs:CENSUS
SELECT environment, count(DISTINCT entity_key)
FROM entity_versions
GROUP BY environment;

-- tumult-lake/src/entities/caps.rs:CAP_VERSIONS
-- Prepared after tumult-lake/src/entities/caps.rs:super::batch::STAGING.
DELETE FROM entity_versions WHERE rowid IN (
    SELECT rowid FROM entity_versions
    WHERE (entity_key, environment) IN (
        SELECT entity_key, environment FROM entity_batch_keys
    )
    QUALIFY row_number() OVER (
        PARTITION BY entity_key, environment ORDER BY valid_from_ns DESC
    ) > ?
);

-- tumult-lake/src/entities/caps.rs:VICTIMS
CREATE TEMP TABLE IF NOT EXISTS entity_victims (
    entity_key VARCHAR,
    environment VARCHAR,
    reason VARCHAR
);
DELETE FROM entity_victims;

-- tumult-lake/src/entities/caps.rs:STAGE_PRUNED
-- Prepared after tumult-lake/src/entities/caps.rs:VICTIMS.
INSERT INTO entity_victims
SELECT entity_key, environment, 'retention' FROM entities_current
WHERE liveness <> 'live' AND last_received_ns < ?
ORDER BY last_received_ns, entity_key, environment
LIMIT ?;

-- tumult-lake/src/entities/caps.rs:STAGE_PURGED
-- Prepared after tumult-lake/src/entities/caps.rs:VICTIMS.
INSERT INTO entity_victims
SELECT DISTINCT entity_key, environment, 'purge' FROM entity_versions
WHERE environment = ?
    AND (CAST(? AS VARCHAR) IS NULL OR entity_type = ?);

-- tumult-lake/src/entities/caps.rs:COUNT_VICTIMS
-- Prepared after tumult-lake/src/entities/caps.rs:VICTIMS.
SELECT environment, reason, count(*)
FROM entity_victims
GROUP BY environment, reason;

-- tumult-lake/src/entities/caps.rs:DELETE_VICTIMS
-- Prepared after tumult-lake/src/entities/caps.rs:VICTIMS.
DELETE FROM entity_versions WHERE (entity_key, environment) IN (
    SELECT entity_key, environment FROM entity_victims
);

-- tumult-lake/src/entities/caps.rs:STAGE_EVICTED
-- Prepared after tumult-lake/src/entities/caps.rs:super::batch::STAGING and tumult-lake/src/entities/caps.rs:VICTIMS.
INSERT INTO entity_victims
SELECT entity_key, environment,
       CASE liveness
           WHEN 'gone' THEN 'gone'
           WHEN 'expired' THEN 'expired'
           ELSE 'unreported'
       END
FROM entities_current
WHERE (CAST(? AS VARCHAR) IS NULL OR environment = ?)
    AND (liveness <> 'live' OR (interval_s = 0 AND last_received_ns < ?))
    AND (entity_key, environment) NOT IN (
        SELECT entity_key, environment FROM entity_batch_keys
    )
ORDER BY liveness = 'live', last_received_ns, entity_key, environment
LIMIT ?;

-- tumult-lake/src/ict.rs:REGISTER_FUNCTIONS_SQL
SELECT function_id, register_code, lei, name, licensed_activity, tier, reasons, last_assessed, rto_s, rpo_s, impact, org_unit, declared, test_plan, active FROM ict_functions ORDER BY lei, CAST(substr(register_code, 2) AS BIGINT);

-- tumult-lake/src/lake.rs:fingerprint_sql(spans)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'spans') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM spans t);

-- tumult-lake/src/lake.rs:fingerprint_sql(logs)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'logs') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM logs t);

-- tumult-lake/src/lake.rs:fingerprint_sql(metric_sums)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'metric_sums') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM metric_sums t);

-- tumult-lake/src/lake.rs:fingerprint_sql(metric_gauges)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'metric_gauges') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM metric_gauges t);

-- tumult-lake/src/lake.rs:fingerprint_sql(metric_histograms)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'metric_histograms') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM metric_histograms t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_experiment_audit)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_experiment_audit') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_experiment_audit t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_experiments)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_experiments') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_experiments t);

-- tumult-lake/src/lake.rs:fingerprint_sql(evidence_attachments)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'evidence_attachments') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM evidence_attachments t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_exercise_steps)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_exercise_steps') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_exercise_steps t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_action_items)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_action_items') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_action_items t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_experiment_links)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_experiment_links') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_experiment_links t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_exercise_plans)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_exercise_plans') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_exercise_plans t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_plan_audit)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_plan_audit') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_plan_audit t);

-- tumult-lake/src/lake.rs:fingerprint_sql(manual_signoffs)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'manual_signoffs') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM manual_signoffs t);

-- tumult-lake/src/lake.rs:fingerprint_sql(import_batches)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'import_batches') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM import_batches t);

-- tumult-lake/src/lake.rs:fingerprint_sql(experiments)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'experiments') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM experiments t);

-- tumult-lake/src/lake.rs:fingerprint_sql(activity_results)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'activity_results') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM activity_results t);

-- tumult-lake/src/lake.rs:fingerprint_sql(load_results)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'load_results') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM load_results t);

-- tumult-lake/src/lake.rs:fingerprint_sql(probe_samples)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'probe_samples') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM probe_samples t);

-- tumult-lake/src/lake.rs:fingerprint_sql(nfr_verdicts)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'nfr_verdicts') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM nfr_verdicts t);

-- tumult-lake/src/lake.rs:fingerprint_sql(perf_verdicts)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'perf_verdicts') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM perf_verdicts t);

-- tumult-lake/src/lake.rs:fingerprint_sql(forecasts)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'forecasts') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM forecasts t);

-- tumult-lake/src/lake.rs:fingerprint_sql(autopilot_decisions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'autopilot_decisions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM autopilot_decisions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(autopilot_events)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'autopilot_events') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM autopilot_events t);

-- tumult-lake/src/lake.rs:fingerprint_sql(autopilot_change_events)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'autopilot_change_events') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM autopilot_change_events t);

-- tumult-lake/src/lake.rs:fingerprint_sql(graph_nodes)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'graph_nodes') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM graph_nodes t);

-- tumult-lake/src/lake.rs:fingerprint_sql(graph_edges)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'graph_edges') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM graph_edges t);

-- tumult-lake/src/lake.rs:fingerprint_sql(topology_services)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'topology_services') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM topology_services t);

-- tumult-lake/src/lake.rs:fingerprint_sql(topology_dependencies)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'topology_dependencies') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM topology_dependencies t);

-- tumult-lake/src/lake.rs:fingerprint_sql(agentic_runs)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'agentic_runs') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM agentic_runs t);

-- tumult-lake/src/lake.rs:fingerprint_sql(agentic_contract_outcomes)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'agentic_contract_outcomes') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM agentic_contract_outcomes t);

-- tumult-lake/src/lake.rs:fingerprint_sql(agentic_fault_applications)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'agentic_fault_applications') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM agentic_fault_applications t);

-- tumult-lake/src/lake.rs:fingerprint_sql(agentic_replay_outcomes)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'agentic_replay_outcomes') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM agentic_replay_outcomes t);

-- tumult-lake/src/lake.rs:fingerprint_sql(runs)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'runs') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM runs t);

-- tumult-lake/src/lake.rs:fingerprint_sql(run_registry)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'run_registry') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM run_registry t);

-- tumult-lake/src/lake.rs:fingerprint_sql(experiment_drafts)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'experiment_drafts') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM experiment_drafts t);

-- tumult-lake/src/lake.rs:fingerprint_sql(run_audit)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'run_audit') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM run_audit t);

-- tumult-lake/src/lake.rs:fingerprint_sql(run_schedules)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'run_schedules') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM run_schedules t);

-- tumult-lake/src/lake.rs:fingerprint_sql(approval_requests)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'approval_requests') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM approval_requests t);

-- tumult-lake/src/lake.rs:fingerprint_sql(approval_decisions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'approval_decisions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM approval_decisions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(webhook_cursors)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'webhook_cursors') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM webhook_cursors t);

-- tumult-lake/src/lake.rs:fingerprint_sql(webhook_dead_letters)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'webhook_dead_letters') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM webhook_dead_letters t);

-- tumult-lake/src/lake.rs:fingerprint_sql(risk_suppressions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'risk_suppressions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM risk_suppressions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(ict_legal_entities)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'ict_legal_entities') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM ict_legal_entities t);

-- tumult-lake/src/lake.rs:fingerprint_sql(ict_functions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'ict_functions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM ict_functions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(ict_function_services)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'ict_function_services') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM ict_function_services t);

-- tumult-lake/src/lake.rs:fingerprint_sql(requirement_status_daily)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'requirement_status_daily') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM requirement_status_daily t);

-- tumult-lake/src/lake.rs:fingerprint_sql(maturity_daily)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'maturity_daily') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM maturity_daily t);

-- tumult-lake/src/lake.rs:fingerprint_sql(ict_register_history)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'ict_register_history') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM ict_register_history t);

-- tumult-lake/src/lake.rs:fingerprint_sql(house_params_history)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'house_params_history') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM house_params_history t);

-- tumult-lake/src/lake.rs:fingerprint_sql(slo_definitions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'slo_definitions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM slo_definitions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(slo_daily)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'slo_daily') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM slo_daily t);

-- tumult-lake/src/lake.rs:fingerprint_sql(run_slo_impacts)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'run_slo_impacts') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM run_slo_impacts t);

-- tumult-lake/src/lake.rs:fingerprint_sql(incident_imports)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'incident_imports') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM incident_imports t);

-- tumult-lake/src/lake.rs:fingerprint_sql(incident_versions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'incident_versions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM incident_versions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(incident_links)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'incident_links') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM incident_links t);

-- tumult-lake/src/lake.rs:fingerprint_sql(incident_causes)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'incident_causes') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM incident_causes t);

-- tumult-lake/src/lake.rs:fingerprint_sql(roi_imports)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'roi_imports') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM roi_imports t);

-- tumult-lake/src/lake.rs:fingerprint_sql(roi_functions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'roi_functions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM roi_functions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(roi_providers)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'roi_providers') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM roi_providers t);

-- tumult-lake/src/lake.rs:fingerprint_sql(roi_service_links)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'roi_service_links') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM roi_service_links t);

-- tumult-lake/src/lake.rs:fingerprint_sql(roi_assessments)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'roi_assessments') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM roi_assessments t);

-- tumult-lake/src/lake.rs:fingerprint_sql(entity_versions)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'entity_versions') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM entity_versions t);

-- tumult-lake/src/lake.rs:fingerprint_sql(service_version_sightings)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'service_version_sightings') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM service_version_sightings t);

-- tumult-lake/src/lake.rs:fingerprint_sql(service_changes)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'service_changes') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM service_changes t);

-- tumult-lake/src/lake.rs:fingerprint_sql(alert_events)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'alert_events') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM alert_events t);

-- tumult-lake/src/lake.rs:fingerprint_sql(outside_services)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'outside_services') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM outside_services t);

-- tumult-lake/src/lake.rs:fingerprint_sql(outside_calls)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'outside_calls') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM outside_calls t);

-- tumult-lake/src/lake.rs:fingerprint_sql(outside_series_hourly)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'outside_series_hourly') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM outside_series_hourly t);

-- tumult-lake/src/lake.rs:fingerprint_sql(connector_feeds)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'connector_feeds') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM connector_feeds t);

-- tumult-lake/src/lake.rs:fingerprint_sql(connector_runs)
SELECT sha256( (SELECT COALESCE(string_agg(sha256(CAST(row_to_json(c) AS VARCHAR)), ',' ORDER BY ordinal_position), '') FROM (SELECT column_name, data_type, is_nullable, column_default, ordinal_position FROM information_schema.columns WHERE table_schema = 'main' AND table_name = 'connector_runs') c) || ':' || COALESCE(string_agg(h, ',' ORDER BY h), '')) AS fp FROM (SELECT sha256(CAST(row_to_json(t) AS VARCHAR)) AS h FROM connector_runs t);

-- tumult-lake/src/lake.rs:count_sql("runs")
SELECT count(*) AS n FROM runs;

-- tumult-lake/src/lake.rs:copy_sql("runs")
-- Not linted: sqlfluff reads the placeholder of the path as a number, and COPY TO takes a string.
-- COPY (SELECT * FROM runs) TO ? (FORMAT PARQUET);

-- tumult-lake/src/manual/chain.rs:Trail::Record.insert_sql()
INSERT INTO manual_experiment_audit (
                    id, experiment_id, changed_by, changed_at_ns, action, diff,
                    prev_hash, new_hash, link_hash
                 ) VALUES (?,?,?,?,?,CAST(? AS JSON),?,?,?);

-- tumult-lake/src/manual/chain.rs:Trail::Plan.insert_sql()
INSERT INTO manual_plan_audit (
                    id, plan_id, changed_by, changed_at_ns, action, diff,
                    prev_hash, new_hash, link_hash
                 ) VALUES (?,?,?,?,?,CAST(? AS JSON),?,?,?);

-- tumult-lake/src/manual/chain.rs:Trail::Record.rows_sql()
SELECT id, experiment_id AS subject_id, changed_by, changed_at_ns, action, CAST(diff AS VARCHAR) AS diff, prev_hash, new_hash, link_hash FROM manual_experiment_audit WHERE experiment_id = ? ORDER BY changed_at_ns ASC, id ASC;

-- tumult-lake/src/manual/chain.rs:Trail::Plan.rows_sql()
SELECT id, plan_id AS subject_id, changed_by, changed_at_ns, action, CAST(diff AS VARCHAR) AS diff, prev_hash, new_hash, link_hash FROM manual_plan_audit WHERE plan_id = ? ORDER BY changed_at_ns ASC, id ASC;

-- tumult-lake/src/manual/chain.rs:Trail::Record.last_sql()
SELECT link_hash, changed_at_ns AS at_ns FROM manual_experiment_audit WHERE experiment_id = ? ORDER BY changed_at_ns DESC, id DESC LIMIT 1;

-- tumult-lake/src/manual/chain.rs:Trail::Plan.last_sql()
SELECT link_hash, changed_at_ns AS at_ns FROM manual_plan_audit WHERE plan_id = ? ORDER BY changed_at_ns DESC, id DESC LIMIT 1;

-- tumult-lake/src/manual/chain.rs:SIGNOFFS_SQL
SELECT * FROM manual_signoffs WHERE subject_kind = ? AND subject_id = ? ORDER BY signed_at_ns ASC, id ASC;

-- tumult-lake/src/manual/chain.rs:LAST_SIGNOFF_SQL
SELECT link_hash, signed_at_ns AS at_ns FROM manual_signoffs WHERE subject_kind = ? AND subject_id = ? ORDER BY signed_at_ns DESC, id DESC LIMIT 1;

-- tumult-lake/src/manual/files.rs:FILE_HASHES_SQL
SELECT DISTINCT file_hash AS h FROM evidence_attachments WHERE kind = 'file' AND file_hash IS NOT NULL ORDER BY h;

-- tumult-lake/src/manual/plans.rs:plans_sql(&PlanFilter::default()).0
SELECT * FROM manual_exercise_plans WHERE TRUE ORDER BY due_at_ns ASC, id ASC;

-- tumult-lake/src/manual/plans.rs:plans_sql(&every).0
SELECT * FROM manual_exercise_plans WHERE TRUE AND status = ? AND target_system = ? AND due_at_ns < ? ORDER BY due_at_ns ASC, id ASC;

-- tumult-lake/src/manual/reader.rs:STEPS_SQL
SELECT ordinal, title, actor, started_at_ns, ended_at_ns, result, note FROM manual_exercise_steps WHERE experiment_id = ? ORDER BY ordinal;

-- tumult-lake/src/manual/reader.rs:ACTIONS_SQL
SELECT id, ordinal, title, owner, due_at_ns, ticket, status, closed_at_ns, closed_by, severity, retest_kind, retest_id FROM manual_action_items WHERE experiment_id = ? ORDER BY ordinal;

-- tumult-lake/src/manual/reader.rs:LINKS_SQL
SELECT ordinal, kind, linked_id, label FROM manual_experiment_links WHERE experiment_id = ? ORDER BY ordinal;

-- tumult-lake/src/manual/writer.rs:DELETE_CHILDREN[0]
DELETE FROM manual_exercise_steps WHERE experiment_id = ?;

-- tumult-lake/src/manual/writer.rs:DELETE_CHILDREN[1]
DELETE FROM manual_action_items WHERE experiment_id = ?;

-- tumult-lake/src/manual/writer.rs:DELETE_CHILDREN[2]
DELETE FROM manual_experiment_links WHERE experiment_id = ?;

-- tumult-lake/src/perf.rs:SAME_AS_LATEST
SELECT count(*) FROM (
    SELECT * FROM perf_verdicts
    WHERE target = ? AND probe = ? AND baseline_version = ?
      AND candidate_version = ? AND quantile = ?
      AND CAST(envs AS VARCHAR) IS NOT DISTINCT FROM ?
    ORDER BY computed_at_ns DESC, rowid DESC LIMIT 1
) AS latest
WHERE latest.baseline_n = ? AND latest.candidate_n = ?
  AND latest.baseline_p50 IS NOT DISTINCT FROM ?
  AND latest.baseline_p95 IS NOT DISTINCT FROM ?
  AND latest.baseline_p99 IS NOT DISTINCT FROM ?
  AND latest.candidate_p50 IS NOT DISTINCT FROM ?
  AND latest.candidate_p95 IS NOT DISTINCT FROM ?
  AND latest.candidate_p99 IS NOT DISTINCT FROM ?
  AND latest.delta IS NOT DISTINCT FROM ?
  AND latest.delta_pct IS NOT DISTINCT FROM ?
  AND latest.ci_low IS NOT DISTINCT FROM ?
  AND latest.ci_high IS NOT DISTINCT FROM ?
  AND latest.confidence = ? AND latest.margin = ? AND latest.verdict = ?;

-- tumult-lake/src/scope.rs:and(in_list("target_environment", &envs, &mut Binds::new()))
SELECT count(*) AS n FROM run_roots WHERE TRUE AND target_environment IN ($1, $2);

-- tumult-lake/src/scope.rs:and(table_predicate("metric_sums", &envs, &mut Binds::new()))
SELECT count(*) AS n FROM metric_sums WHERE TRUE AND COALESCE(map_extract_value(metric_sums.attrs, $1), map_extract_value(metric_sums.resource_attrs, $1), map_extract_value(metric_sums.resource_attrs, $2), map_extract_value(metric_sums.resource_attrs, $3)) IN ($4, $5);

-- tumult-lake/src/scope.rs:and(named_in("logs", "log_attrs", &envs, &mut Binds::new()))
SELECT count(*) AS n FROM logs WHERE TRUE AND COALESCE(map_extract_value(logs.log_attrs, $1), map_extract_value(logs.resource_attrs, $1), map_extract_value(logs.resource_attrs, $2), map_extract_value(logs.resource_attrs, $3)) IN ($4, $5);

-- tumult-lake/src/sightings.rs:HELD
SELECT
    environment,
    service_version,
    min(first_seen_ns) AS first_seen_ns,
    max(last_seen_ns) AS last_seen_ns,
    max(coalesce(last_deployed_ns, first_seen_ns)) AS last_deployed_ns,
    max(coalesce(deployments, 1)) AS deployments,
    coalesce(bool_or(sanitized), false) AS sanitized,
    min(coalesce(first_anchor_ns, first_seen_ns)) AS first_anchor_ns
FROM service_version_sightings
WHERE service_name = ?
GROUP BY environment, service_version
ORDER BY first_seen_ns, service_version, environment;

-- tumult-lake/src/store.rs:json_rows_sql("SELECT id, state FROM runs")
SELECT row_to_json(t) AS j FROM (SELECT id, state FROM runs) AS t;
