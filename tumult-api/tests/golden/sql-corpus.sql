-- The SQL corpus of tumult-api: every statement the crate runs, as its
-- code renders it, each under the file and the item that hold it. A test
-- of the crate prepares each statement on a fresh lake and keeps this
-- file; CI lints it with sqlfluff. Change the SQL in the code, then write
-- this file again and read the difference:
--   TUMULT_BLESS=1 cargo test -p tumult-api -- sql_corpus

-- tumult-api/src/sql.rs:GAMEDAYS
SELECT id, name, content_hash, registered_at_ns, registered_by FROM run_registry WHERE kind = 'gameday' ORDER BY registered_at_ns DESC LIMIT 500;

-- tumult-api/src/sql.rs:METRIC_POINTS
SELECT 'sum' AS kind, ts_ns, metric_name, value, outcome_status, plugin_name FROM metric_sums WHERE experiment_name = $1 AND ts_ns BETWEEN $2 AND $3 UNION ALL SELECT 'gauge', ts_ns, metric_name, value, outcome_status, plugin_name FROM metric_gauges WHERE experiment_name = $1 AND ts_ns BETWEEN $2 AND $3 ORDER BY 2 LIMIT 1000;

-- tumult-api/src/sql.rs:RUNNABLE
SELECT rg.id FROM run_registry rg WHERE rg.kind IS DISTINCT FROM 'gameday';

-- tumult-api/src/sql.rs:DEFINITIONS
SELECT rg.id, rg.name, (SELECT COUNT(*) FROM runs r WHERE r.registry_id = rg.id) AS runs FROM run_registry rg WHERE rg.kind IS NULL ORDER BY rg.name;

-- tumult-api/src/sql.rs:EVIDENCE_EDGES
SELECT DISTINCT src, rel, dst FROM graph_edges WHERE rel IN ('evidences', 'maps_to_compliance');

-- tumult-api/src/sql.rs:DEPENDS_ON_EDGES
SELECT DISTINCT src, dst FROM graph_edges WHERE rel = 'depends_on';

-- tumult-api/src/sql.rs:DECLARED_SERVICES
SELECT id FROM graph_nodes WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true';

-- tumult-api/src/sql.rs:SERVICE_DECLARATIONS
SELECT service, source, owner, tier, imported_at_ns FROM topology_services;

-- tumult-api/src/sql.rs:DEPENDENCY_DECLARATIONS
SELECT service, depends_on, source, imported_at_ns FROM topology_dependencies;

-- tumult-api/src/approvals.rs:runs_since_sql(1_774_900_000_000_000_000)
SELECT COUNT(*) AS n FROM runs WHERE started_at_ns > 1774900000000000000;

-- tumult-api/src/ask.rs:GOLDEN[how many experiments ran]
SELECT COUNT(*) AS experiments FROM run_roots;

-- tumult-api/src/ask.rs:GOLDEN[what is the pass rate]
SELECT count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS pass_rate FROM run_roots s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id;

-- tumult-api/src/ask.rs:GOLDEN[which experiments failed]
SELECT s.experiment_id, s.experiment_name, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status FROM run_roots s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'fail' ORDER BY s.ts_ns DESC;

-- tumult-api/src/ask.rs:GOLDEN[what faults were injected]
SELECT fault_type, COUNT(*) AS count FROM spans WHERE fault_type IS NOT NULL GROUP BY fault_type ORDER BY count DESC;

-- tumult-api/src/ask.rs:GOLDEN[experiments per day]
SELECT (ts_ns // 86400000000000) * 86400000000000 // 1000000000 AS day_s, COUNT(*) AS experiments FROM run_roots GROUP BY 1 ORDER BY 1;

-- tumult-api/src/ask.rs:GOLDEN[show recent experiments]
SELECT s.experiment_id, s.experiment_name, s.ts_ns AS started_ns, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status FROM run_roots s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id ORDER BY s.ts_ns DESC LIMIT 20;

-- tumult-api/src/auth/scopes.rs:run_in_scope_sql("run-1", &["prod".to_string()])
SELECT r.id FROM runs r LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE r.id = $1 AND (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($2));

-- tumult-api/src/auth/scopes.rs:run_in_scope_sql("run-1", &[])
SELECT r.id FROM runs r LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE r.id = $1 AND (TRUE);

-- tumult-api/src/events.rs:feed(&none, &[])
SELECT a.*, g.name AS definition_name FROM "run_audit" AS "a" LEFT JOIN "runs" AS "r" ON r.id = a.run_id LEFT JOIN "run_registry" AS "g" ON g.id = r.registry_id ORDER BY "a"."at_ns" DESC LIMIT $1;

-- tumult-api/src/events.rs:feed(&every, &["prod".to_string()])
SELECT a.*, g.name AS definition_name FROM "run_audit" AS "a" LEFT JOIN "runs" AS "r" ON r.id = a.run_id LEFT JOIN "run_registry" AS "g" ON g.id = r.registry_id LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) AS "e" ON e.experiment_id = r.experiment_id WHERE "a"."run_id" = $1 AND "a"."event" = $2 AND "a"."at_ns" < $3 AND (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($4)) ORDER BY "a"."at_ns" DESC LIMIT $5;

-- tumult-api/src/forecast/metric.rs:series_sql(action_duration_p95)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, quantile_cont(CAST(duration_ns AS DOUBLE), 0.95) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND target_system = $4)
WHERE span_name = $1
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(action_duration_s)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, SUM(CAST(sum AS DOUBLE)) / NULLIF(SUM(CAST(count AS DOUBLE)), 0) AS value
FROM (SELECT * FROM metric_histograms WHERE COALESCE(map_extract_value(metric_histograms.attrs, $3), map_extract_value(metric_histograms.resource_attrs, $3), map_extract_value(metric_histograms.resource_attrs, $4), map_extract_value(metric_histograms.resource_attrs, $5)) IN ($6) AND EXISTS (SELECT 1 FROM spans se WHERE se.experiment_name = metric_histograms.experiment_name AND se.target_system = $7))
WHERE metric_name = $1
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(coverage)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, COUNT(DISTINCT target_system) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND target_system = $4)
WHERE span_name = $1
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(deviation_rate)
SELECT (ts_ns // CAST($3 AS BIGINT)) * CAST($3 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) FILTER (WHERE metric_name = $1) / NULLIF(COUNT(*) FILTER (WHERE metric_name = $2), 0) AS value
FROM (SELECT * FROM metric_sums WHERE COALESCE(map_extract_value(metric_sums.attrs, $4), map_extract_value(metric_sums.resource_attrs, $4), map_extract_value(metric_sums.resource_attrs, $5), map_extract_value(metric_sums.resource_attrs, $6)) IN ($7) AND EXISTS (SELECT 1 FROM spans se WHERE se.experiment_name = metric_sums.experiment_name AND se.target_system = $8))
WHERE ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(experiment_count)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND target_system = $4)
WHERE span_name = $1
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(experiment_coverage)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, COUNT(DISTINCT experiment_name) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND target_system = $4)
WHERE span_name = $1
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(experiment_duration_s)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, SUM(CAST(sum AS DOUBLE)) / NULLIF(SUM(CAST(count AS DOUBLE)), 0) AS value
FROM (SELECT * FROM metric_histograms WHERE COALESCE(map_extract_value(metric_histograms.attrs, $3), map_extract_value(metric_histograms.resource_attrs, $3), map_extract_value(metric_histograms.resource_attrs, $4), map_extract_value(metric_histograms.resource_attrs, $5)) IN ($6) AND EXISTS (SELECT 1 FROM spans se WHERE se.experiment_name = metric_histograms.experiment_name AND se.target_system = $7))
WHERE metric_name = $1
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(hypothesis_pass_rate)
SELECT (ts_ns // CAST($3 AS BIGINT)) * CAST($3 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) FILTER (WHERE outcome_status = $1) / NULLIF(COUNT(*), 0) AS value
FROM (SELECT * FROM metric_sums WHERE COALESCE(map_extract_value(metric_sums.attrs, $4), map_extract_value(metric_sums.resource_attrs, $4), map_extract_value(metric_sums.resource_attrs, $5), map_extract_value(metric_sums.resource_attrs, $6)) IN ($7) AND EXISTS (SELECT 1 FROM spans se WHERE se.experiment_name = metric_sums.experiment_name AND se.target_system = $8))
WHERE metric_name = $2
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(mttr)
SELECT (ts_ns // CAST($1 AS BIGINT)) * CAST($1 AS BIGINT) // 1000000000 AS bucket_s, AVG(recovery_time_s) AS value
FROM (SELECT * FROM run_roots WHERE target_environment IN ($2) AND target_system = $3)
WHERE ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(service_answer_time_p95)
SELECT (ts_ns // CAST($5 AS BIGINT)) * CAST($5 AS BIGINT) // 1000000000 AS bucket_s, quantile_cont(CAST(duration_ns AS DOUBLE), 0.95) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($6) AND target_system = $7 AND service_name = $8 AND span_name = $9)
WHERE span_kind = $1
  AND service_name IS DISTINCT FROM $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(service_error_share)
SELECT (ts_ns // CAST($6 AS BIGINT)) * CAST($6 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) FILTER (WHERE status_code = $1) / NULLIF(COUNT(*), 0) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($7) AND target_system = $8 AND service_name = $9 AND span_name = $10)
WHERE span_kind = $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
  AND service_name IS DISTINCT FROM $5
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/metric.rs:series_sql(service_requests_per_second)
SELECT (ts_ns // CAST($6 AS BIGINT)) * CAST($6 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) * 1e9 / NULLIF(CAST($1 AS BIGINT), 0) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($7) AND target_system = $8 AND service_name = $9 AND span_name = $10)
WHERE span_kind = $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
  AND service_name IS DISTINCT FROM $5
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/forecast/run_impact.rs:experiment_of_run_sql("run-1", &["prod".to_string()])
SELECT r.experiment_id FROM runs r LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE r.id = $1 AND (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($2));

-- tumult-api/src/forecast/run_impact.rs:samples_sql("exp-1")
SELECT probe_name, phase, ts_ns, value, ok FROM probe_samples WHERE experiment_id = $1 ORDER BY ts_ns ASC;

-- tumult-api/src/forecast/run_measured.rs:run_sql("exp-1")
SELECT impact_observed, recovered_at_ns, mttr_s, CAST(planned_outages AS JSON) AS planned_outages FROM experiments WHERE experiment_id = $1;

-- tumult-api/src/forecast/run_measured.rs:before_sql("exp-1")
SELECT name, CAST(duration_ms AS DOUBLE) AS duration_ms FROM activity_results WHERE experiment_id = $1 AND phase = 'hypothesis_before' ORDER BY started_at_ns ASC;

-- tumult-api/src/forecast/service.rs:sql.expect("the SQL of the services")
SELECT service_name, span_name, target_environment, COUNT(*) * 1e9 / NULLIF(86400000000000, 0) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($5))
WHERE span_kind = $1
  AND service_name IS DISTINCT FROM $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
  AND ts_ns >= 1774900000000000000
  AND ts_ns < 1774986400000000000
GROUP BY service_name, span_name, target_environment
ORDER BY service_name, span_name, target_environment;

-- tumult-api/src/backlog.rs:runs_sql()
SELECT r.id, g.content_hash, COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) AS environment, r.state, r.experiment_id, (SELECT any_value(x.status) FROM experiments x WHERE x.experiment_id = r.experiment_id) AS evidence, r.queued_at_ns, r.ended_at_ns FROM runs r INNER JOIN run_registry g ON g.id = r.registry_id LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE EXISTS (SELECT 1 FROM experiment_drafts d INNER JOIN run_registry t ON t.id = d.registry_id WHERE t.content_hash = g.content_hash);

-- tumult-api/src/backlog.rs:run_sql("run-1")
SELECT r.id, r.registry_id FROM runs r WHERE r.experiment_id = $1 LIMIT 1;

-- tumult-api/src/gamedays.rs:GAMEDAY
SELECT * FROM run_registry WHERE id = ? AND kind = 'gameday';

-- tumult-api/src/gamedays.rs:GAMEDAY_PLANS
SELECT id, name, definition_toon FROM run_registry WHERE kind = 'gameday' ORDER BY registered_at_ns DESC LIMIT 500;

-- tumult-api/src/gameday_score.rs:CAMPAIGN_STEPS
SELECT p.id AS campaign_id, p.registry_id AS gameday_id, p.state AS campaign_state, p.queued_at_ns AS campaign_queued_at_ns, p.ended_at_ns AS campaign_ended_at_ns, json_extract_string(p.params_json, '$.env') AS env, json_extract_string(p.params_json, '$.source') AS campaign_source, TRY_CAST(json_extract_string(p.params_json, '$.load_impact_tolerance') AS DOUBLE) AS load_impact_tolerance, c.id AS run_id, c.state AS run_state, d.name AS experiment, e.status AS status, e.impact_observed AS impact_observed, nullif(e.mttr_s, 0) AS recovery_s, e.rto_target_s AS rto_target_s, e.recovered_at_ns AS recovered_at_ns, (SELECT count(*) FROM activity_results a WHERE a.experiment_id = e.experiment_id AND a.phase = 'method') AS method_steps, (SELECT count(*) FROM activity_results a WHERE a.experiment_id = e.experiment_id AND a.phase = 'method' AND a.activity_type = 'action' AND a.status <> 'succeeded') AS failed_actions FROM runs p JOIN run_registry g ON g.id = p.registry_id AND g.kind = 'gameday' LEFT JOIN runs c ON c.gameday_id = p.id LEFT JOIN run_registry d ON d.id = c.registry_id LEFT JOIN experiments e ON e.experiment_id = c.experiment_id WHERE p.gameday_id IS NULL AND p.registry_id = ?  ORDER BY p.queued_at_ns, p.id, c.queued_at_ns, c.id;

-- tumult-api/src/gameday_score.rs:ALL_CAMPAIGN_STEPS
SELECT p.id AS campaign_id, p.registry_id AS gameday_id, p.state AS campaign_state, p.queued_at_ns AS campaign_queued_at_ns, p.ended_at_ns AS campaign_ended_at_ns, json_extract_string(p.params_json, '$.env') AS env, json_extract_string(p.params_json, '$.source') AS campaign_source, TRY_CAST(json_extract_string(p.params_json, '$.load_impact_tolerance') AS DOUBLE) AS load_impact_tolerance, c.id AS run_id, c.state AS run_state, d.name AS experiment, e.status AS status, e.impact_observed AS impact_observed, nullif(e.mttr_s, 0) AS recovery_s, e.rto_target_s AS rto_target_s, e.recovered_at_ns AS recovered_at_ns, (SELECT count(*) FROM activity_results a WHERE a.experiment_id = e.experiment_id AND a.phase = 'method') AS method_steps, (SELECT count(*) FROM activity_results a WHERE a.experiment_id = e.experiment_id AND a.phase = 'method' AND a.activity_type = 'action' AND a.status <> 'succeeded') AS failed_actions FROM runs p JOIN run_registry g ON g.id = p.registry_id AND g.kind = 'gameday' LEFT JOIN runs c ON c.gameday_id = p.id LEFT JOIN run_registry d ON d.id = c.registry_id LEFT JOIN experiments e ON e.experiment_id = c.experiment_id WHERE p.gameday_id IS NULL ORDER BY p.queued_at_ns, p.id, c.queued_at_ns, c.id;

-- tumult-api/src/handlers/conformance.rs:sql(1_774_900_000_000_000_000, "")
SELECT service_name, COUNT(*) AS spans, MAX(ts_ns) AS last_seen_ns, COUNT(*) FILTER (WHERE target_system IS NOT NULL) AS k0, COUNT(*) FILTER (WHERE target_technology IS NOT NULL) AS k1, COUNT(*) FILTER (WHERE target_environment IS NOT NULL) AS k2, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.schema.version') OR list_contains(map_keys(span_attrs), 'ict.schema.version')) AS k3, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.entity.id') OR list_contains(map_keys(span_attrs), 'ict.entity.id')) AS k4, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.entity.tier') OR list_contains(map_keys(span_attrs), 'ict.entity.tier')) AS k5, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.entity.owner') OR list_contains(map_keys(span_attrs), 'ict.entity.owner')) AS k6, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'resilience.target.component') OR list_contains(map_keys(span_attrs), 'resilience.target.component')) AS k7, COUNT(*) FILTER (WHERE service_version IS NOT NULL) AS k8 FROM spans WHERE ts_ns >= 1774900000000000000 AND service_name <> '' GROUP BY 1 ORDER BY 1;

-- tumult-api/src/handlers/conformance.rs:sql(1_774_900_000_000_000_000, &scope)
SELECT service_name, COUNT(*) AS spans, MAX(ts_ns) AS last_seen_ns, COUNT(*) FILTER (WHERE target_system IS NOT NULL) AS k0, COUNT(*) FILTER (WHERE target_technology IS NOT NULL) AS k1, COUNT(*) FILTER (WHERE target_environment IS NOT NULL) AS k2, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.schema.version') OR list_contains(map_keys(span_attrs), 'ict.schema.version')) AS k3, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.entity.id') OR list_contains(map_keys(span_attrs), 'ict.entity.id')) AS k4, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.entity.tier') OR list_contains(map_keys(span_attrs), 'ict.entity.tier')) AS k5, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'ict.entity.owner') OR list_contains(map_keys(span_attrs), 'ict.entity.owner')) AS k6, COUNT(*) FILTER (WHERE list_contains(map_keys(resource_attrs), 'resilience.target.component') OR list_contains(map_keys(span_attrs), 'resilience.target.component')) AS k7, COUNT(*) FILTER (WHERE service_version IS NOT NULL) AS k8 FROM spans WHERE ts_ns >= 1774900000000000000 AND service_name <> '' AND target_environment IN ($1) GROUP BY 1 ORDER BY 1;

-- tumult-api/src/handlers/conformance.rs:entity_ids_sql(1_774_900_000_000_000_000, &scope)
SELECT service_name, LEFT(COALESCE(resource_attrs['ict.entity.id'], span_attrs['ict.entity.id']), 64) AS entity_id, COUNT(*) AS spans, MAX(ts_ns) AS last_seen_ns, COUNT(*) FILTER (WHERE COALESCE(resource_attrs['tumult.ict.entity.id.malformed'], span_attrs['tumult.ict.entity.id.malformed']) = 'true') AS flagged, MAX(length(COALESCE(resource_attrs['ict.entity.id'], span_attrs['ict.entity.id']))) > 64 AS cut FROM spans WHERE ts_ns >= 1774900000000000000 AND service_name <> '' AND COALESCE(resource_attrs['ict.entity.id'], span_attrs['ict.entity.id']) IS NOT NULL AND (length(COALESCE(resource_attrs['ict.entity.id'], span_attrs['ict.entity.id'])) > 63 OR NOT regexp_full_match(COALESCE(resource_attrs['ict.entity.id'], span_attrs['ict.entity.id']), '^[a-z][a-z0-9]*(-[a-z0-9]+)+$')) AND target_environment IN ($1) GROUP BY 1, 2 ORDER BY 1, 2 LIMIT 501;

-- tumult-api/src/handlers/dr.rs:RTO_AT_LEAST_SQL
SELECT experiment_id, max(observed) AS rto_at_least_s FROM nfr_verdicts WHERE kind = 'rto' AND nfr_id = 'rto' AND NOT recovered AND observed IS NOT NULL AND list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), experiment_id) GROUP BY experiment_id;

-- tumult-api/src/handlers/entities.rs:list_count_sql()
SELECT count(*) AS total FROM entities_current WHERE (CAST($1 AS VARCHAR) IS NULL OR entity_type = CAST($1 AS VARCHAR)) AND (CAST($2 AS VARCHAR) IS NULL OR liveness = CAST($2 AS VARCHAR)) AND last_received_ns >= CAST($3 AS BIGINT) AND ($4 IS NULL OR list_contains(from_json(CAST($4 AS VARCHAR), '["VARCHAR"]'), environment));

-- tumult-api/src/handlers/entities.rs:list_page_sql(Sort::Key, 100, MAX_PAGE_BYTES)
WITH candidates AS (SELECT entity_key, environment, entity_type, entity_id, CAST(description AS VARCHAR) AS description, CAST(relationships AS VARCHAR) AS relationships, valid_from_ns, last_seen_ns, last_received_ns, interval_s, deleted_at_ns, delete_reason, wire_form, observer, schema_url, liveness FROM entities_current WHERE (CAST($1 AS VARCHAR) IS NULL OR entity_type = CAST($1 AS VARCHAR)) AND (CAST($2 AS VARCHAR) IS NULL OR liveness = CAST($2 AS VARCHAR)) AND last_received_ns >= CAST($3 AS BIGINT) AND ($4 IS NULL OR list_contains(from_json(CAST($4 AS VARCHAR), '["VARCHAR"]'), environment)) AND (CAST($5 AS VARCHAR) IS NULL OR entity_key > CAST($5 AS VARCHAR) OR (entity_key = CAST($5 AS VARCHAR) AND environment > CAST($6 AS VARCHAR))) ORDER BY entity_key, environment LIMIT 101), weighed AS (SELECT *, count(*) OVER () AS page_candidates, sum(512 + strlen(description) + strlen(relationships)) OVER (ORDER BY entity_key, environment ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS page_bytes_before FROM candidates) SELECT * FROM weighed WHERE coalesce(page_bytes_before, 0) < 4194304 ORDER BY entity_key, environment LIMIT 100;

-- tumult-api/src/handlers/entities.rs:list_page_sql(Sort::Recent, 100, MAX_PAGE_BYTES)
WITH candidates AS (SELECT entity_key, environment, entity_type, entity_id, CAST(description AS VARCHAR) AS description, CAST(relationships AS VARCHAR) AS relationships, valid_from_ns, last_seen_ns, last_received_ns, interval_s, deleted_at_ns, delete_reason, wire_form, observer, schema_url, liveness FROM entities_current WHERE (CAST($1 AS VARCHAR) IS NULL OR entity_type = CAST($1 AS VARCHAR)) AND (CAST($2 AS VARCHAR) IS NULL OR liveness = CAST($2 AS VARCHAR)) AND last_received_ns >= CAST($3 AS BIGINT) AND ($4 IS NULL OR list_contains(from_json(CAST($4 AS VARCHAR), '["VARCHAR"]'), environment)) AND (CAST($5 AS BIGINT) IS NULL OR last_received_ns < CAST($5 AS BIGINT) OR (last_received_ns = CAST($5 AS BIGINT) AND (entity_key > CAST($6 AS VARCHAR) OR (entity_key = CAST($6 AS VARCHAR) AND environment > CAST($7 AS VARCHAR))))) ORDER BY last_received_ns DESC, entity_key, environment LIMIT 101), weighed AS (SELECT *, count(*) OVER () AS page_candidates, sum(512 + strlen(description) + strlen(relationships)) OVER (ORDER BY last_received_ns DESC, entity_key, environment ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS page_bytes_before FROM candidates) SELECT * FROM weighed WHERE coalesce(page_bytes_before, 0) < 4194304 ORDER BY last_received_ns DESC, entity_key, environment LIMIT 100;

-- tumult-api/src/handlers/entities.rs:history_environments_sql()
SELECT environment, count(*) AS versions FROM entity_versions WHERE entity_key = CAST($1 AS VARCHAR) AND ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), environment)) GROUP BY environment ORDER BY environment;

-- tumult-api/src/handlers/entities.rs:history_count_sql()
SELECT count(*) AS total FROM entity_versions WHERE entity_key = CAST($1 AS VARCHAR) AND ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), environment)) AND (CAST($3 AS VARCHAR) IS NULL OR environment = CAST($3 AS VARCHAR));

-- tumult-api/src/handlers/entities.rs:history_page_sql(100, MAX_PAGE_BYTES)
WITH candidates AS (SELECT entity_key, environment, entity_type, entity_id, CAST(description AS VARCHAR) AS description, CAST(relationships AS VARCHAR) AS relationships, valid_from_ns, last_seen_ns, last_received_ns, interval_s, deleted_at_ns, delete_reason, wire_form, observer, schema_url FROM entity_versions WHERE entity_key = CAST($1 AS VARCHAR) AND ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), environment)) AND (CAST($3 AS VARCHAR) IS NULL OR environment = CAST($3 AS VARCHAR)) AND (CAST($4 AS BIGINT) IS NULL OR valid_from_ns < CAST($4 AS BIGINT) OR (valid_from_ns = CAST($4 AS BIGINT) AND environment > CAST($5 AS VARCHAR))) ORDER BY valid_from_ns DESC, environment LIMIT 101), weighed AS (SELECT *, count(*) OVER () AS page_candidates, sum(512 + strlen(description) + strlen(relationships)) OVER (ORDER BY valid_from_ns DESC, environment ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS page_bytes_before FROM candidates) SELECT * FROM weighed WHERE coalesce(page_bytes_before, 0) < 4194304 ORDER BY valid_from_ns DESC, environment LIMIT 100;

-- tumult-api/src/handlers/evidence.rs:limited_sql(&summary_sql(), 1)
SELECT
    test_kind AS kind,
    started_at_ns,
    ended_at_ns,
    {
        'before_met': hypothesis_before_met,
        'after_met': hypothesis_after_met
    } AS hypothesis,
    {
        'rto_target_s': rto_target_s,
        'rto_measured_s': nullif(rto_measured_s, 0),
        'rpo_target_s': rpo_target_s,
        'rpo_measured_s': rpo_measured_s,
        'impact_observed': impact_observed,
        'outage_started_at_ns': outage_started_at_ns,
        'recovered_at_ns': recovered_at_ns,
        'planned_outages': CAST(planned_outages AS JSON)
    } AS recovery
FROM experiments
WHERE experiment_id = $1 LIMIT 1;

-- tumult-api/src/handlers/evidence.rs:limited_sql(STEPS, MAX_ROWS)
SELECT
    phase,
    name,
    activity_type,
    status,
    started_at_ns,
    duration_ms,
    output,
    error
FROM activity_results
WHERE experiment_id = $1
ORDER BY
    CASE phase
        WHEN 'hypothesis_before' THEN 0
        WHEN 'method' THEN 1
        WHEN 'hypothesis_after' THEN 2
        ELSE 3
    END,
    started_at_ns,
    rowid LIMIT 2000;

-- tumult-api/src/handlers/evidence.rs:limited_sql(&objectives_sql(), MAX_ROWS)
SELECT
    v.nfr_id,
    v.kind,
    v.metric,
    v.operator,
    v.threshold,
    CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN NULL ELSE v.observed END AS observed, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN 'inconclusive' ELSE v.state END AS state, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN NULL ELSE v.margin END AS margin,
    v.criticality,
    v.recovered,
    v.reason,
    v.slo_id
FROM nfr_verdicts AS v
WHERE v.experiment_id = $1
ORDER BY v.rowid LIMIT 2000;

-- tumult-api/src/handlers/evidence.rs:limited_sql(SLOS, MAX_ROWS)
SELECT
    slo_id,
    bad_events,
    budget_burned,
    downtime_seen_s,
    projected_downtime_s,
    CAST(rts_json AS JSON) AS rts,
    band_at_start
FROM run_slo_impacts
WHERE experiment_id = $1
ORDER BY rowid LIMIT 2000;

-- tumult-api/src/handlers/evidence.rs:limited_sql(LOAD, 1)
SELECT
    tool,
    started_at_ns,
    ended_at_ns,
    duration_s,
    vus,
    throughput_rps,
    latency_p50_ms,
    latency_p95_ms,
    latency_p99_ms,
    error_rate,
    total_requests,
    thresholds_met
FROM load_results
WHERE experiment_id = $1 LIMIT 1;

-- tumult-api/src/handlers/evidence.rs:load_values_sql()
SELECT ts_ns, probe_name, value FROM probe_samples WHERE experiment_id = $1 AND list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), probe_name) ORDER BY ts_ns, rowid LIMIT 20000;

-- tumult-api/src/handlers/evidence.rs:probe_samples_sql()
SELECT probe_name AS probe, phase, ts_ns, value AS duration_ms, ok FROM probe_samples WHERE experiment_id = $1 AND NOT list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), probe_name) ORDER BY ts_ns, probe_name, rowid LIMIT 5000;

-- tumult-api/src/handlers/evidence.rs:probe_count_sql()
SELECT count(*) AS n FROM probe_samples WHERE experiment_id = $1 AND NOT list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), probe_name);

-- tumult-api/src/handlers/experiments.rs:list(&every_filter)
SELECT s.experiment_id AS id, s.experiment_name AS name, s.ts_ns AS started_ns, s.duration_ns, s.trace_id, s.target_system, s.target_technology, s.target_environment, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, l.log_attrs['deviations'] AS deviations, l.log_attrs['duration_ms'] AS duration_ms, s.journal_only, (SELECT string_agg(DISTINCT c.fault_type, ',') FROM spans c WHERE c.trace_id = s.trace_id AND c.fault_type IS NOT NULL) AS faults, 'automated' AS origin, NULL AS review_status FROM "run_roots" AS "s" LEFT JOIN "run_completions" AS "l" ON s.experiment_id = l.experiment_id WHERE (s.span_name = 'resilience.experiment') AND (s.target_environment IN ($1)) AND "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3 AND "s"."target_system" = $4 AND (("s"."experiment_name" ILIKE $5 ESCAPE '\') OR ("s"."experiment_id" ILIKE $6 ESCAPE '\')) AND "s"."experiment_name" = $7 AND (lower(coalesce(s.outcome_status, l.log_attrs['status'])) = $8) AND EXISTS(SELECT 1 FROM "spans" AS "c" WHERE "c"."trace_id" = "s"."trace_id" AND "c"."fault_type" = $9) ORDER BY "s"."ts_ns" DESC LIMIT $10;

-- tumult-api/src/handlers/experiments.rs:list(&records)
SELECT m.id, m.experiment_name AS name, m.executed_at_ns AS started_ns, CAST(m.duration_s * 1000000000 AS BIGINT) AS duration_ns, NULL AS trace_id, m.target_system, NULL AS target_technology, m.target_environment, m.outcome_status AS status, NULL AS deviations, NULL AS duration_ms, false AS journal_only, NULL AS faults, 'manual' AS origin, m.status AS review_status FROM "manual_experiments" AS "m" WHERE "m"."status" <> ('draft') AND (m.target_environment IN ($1)) AND "m"."executed_at_ns" >= $2 AND "m"."executed_at_ns" < $3 AND "m"."target_system" = $4 AND (("m"."experiment_name" ILIKE $5 ESCAPE '\') OR ("m"."id" ILIKE $6 ESCAPE '\')) AND "m"."experiment_name" = $7 ORDER BY "started_ns" DESC LIMIT $8;

-- tumult-api/src/handlers/experiments.rs:list(&both)
SELECT * FROM (SELECT s.experiment_id AS id, s.experiment_name AS name, s.ts_ns AS started_ns, s.duration_ns, s.trace_id, s.target_system, s.target_technology, s.target_environment, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, l.log_attrs['deviations'] AS deviations, l.log_attrs['duration_ms'] AS duration_ms, s.journal_only, (SELECT string_agg(DISTINCT c.fault_type, ',') FROM spans c WHERE c.trace_id = s.trace_id AND c.fault_type IS NOT NULL) AS faults, 'automated' AS origin, NULL AS review_status FROM "run_roots" AS "s" LEFT JOIN "run_completions" AS "l" ON s.experiment_id = l.experiment_id WHERE (s.span_name = 'resilience.experiment') AND (s.target_environment IN ($1)) AND "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3 AND "s"."target_system" = $4 AND (("s"."experiment_name" ILIKE $5 ESCAPE '\') OR ("s"."experiment_id" ILIKE $6 ESCAPE '\')) AND "s"."experiment_name" = $7 UNION ALL (SELECT m.id, m.experiment_name AS name, m.executed_at_ns AS started_ns, CAST(m.duration_s * 1000000000 AS BIGINT) AS duration_ns, NULL AS trace_id, m.target_system, NULL AS target_technology, m.target_environment, m.outcome_status AS status, NULL AS deviations, NULL AS duration_ms, false AS journal_only, NULL AS faults, 'manual' AS origin, m.status AS review_status FROM "manual_experiments" AS "m" WHERE "m"."status" <> ('draft') AND (m.target_environment IN ($8)) AND "m"."executed_at_ns" >= $9 AND "m"."executed_at_ns" < $10 AND "m"."target_system" = $11 AND (("m"."experiment_name" ILIKE $12 ESCAPE '\') OR ("m"."id" ILIKE $13 ESCAPE '\')) AND "m"."experiment_name" = $14)) AS "u" ORDER BY "started_ns" DESC LIMIT $15;

-- tumult-api/src/handlers/experiments.rs:list(&named)
SELECT s.experiment_id AS id, s.experiment_name AS name, s.ts_ns AS started_ns, s.duration_ns, s.trace_id, s.target_system, s.target_technology, s.target_environment, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, l.log_attrs['deviations'] AS deviations, l.log_attrs['duration_ms'] AS duration_ms, s.journal_only, (SELECT string_agg(DISTINCT c.fault_type, ',') FROM spans c WHERE c.trace_id = s.trace_id AND c.fault_type IS NOT NULL) AS faults, 'automated' AS origin, NULL AS review_status FROM "run_roots" AS "s" LEFT JOIN "run_completions" AS "l" ON s.experiment_id = l.experiment_id WHERE (s.span_name = 'resilience.experiment') AND (s.target_environment IN ($1)) AND "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3 AND EXISTS(SELECT 1 FROM "run_slo_impacts" AS "i" WHERE "i"."experiment_id" = "s"."experiment_id" AND "i"."slo_id" = $4) ORDER BY "s"."ts_ns" DESC LIMIT $5;

-- tumult-api/src/handlers/experiments.rs:run_windows_sql(1_774_900_000_000_000_000, 1_774_986_400_000_000_000, &[])
SELECT experiment_id AS id, experiment_name AS name, started_at_ns AS start_ns, ended_at_ns AS end_ns, outcome_status AS outcome, (SELECT any_value(r.target_environment) FROM run_roots AS r WHERE r.experiment_id = experiment_runs.experiment_id) AS environment FROM experiment_runs WHERE started_at_ns < 1774986400000000000 AND ended_at_ns > 1774900000000000000 ORDER BY started_at_ns LIMIT 200;

-- tumult-api/src/handlers/experiments.rs:run_windows_sql(1_774_900_000_000_000_000, 1_774_986_400_000_000_000, &prod)
SELECT experiment_id AS id, experiment_name AS name, started_at_ns AS start_ns, ended_at_ns AS end_ns, outcome_status AS outcome, (SELECT any_value(r.target_environment) FROM run_roots AS r WHERE r.experiment_id = experiment_runs.experiment_id) AS environment FROM experiment_runs WHERE started_at_ns < 1774986400000000000 AND ended_at_ns > 1774900000000000000 AND EXISTS (SELECT 1 FROM run_roots se WHERE se.experiment_id = experiment_runs.experiment_id AND se.target_environment IN ($1)) ORDER BY started_at_ns LIMIT 200;

-- tumult-api/src/handlers/experiments.rs:detail_sql("run-1", &[])
SELECT s.experiment_id AS id, s.experiment_name AS name, s.ts_ns AS started_ns, s.duration_ns, s.trace_id, s.target_system, s.target_technology, s.target_environment, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, l.log_attrs['deviations'] AS deviations, l.log_attrs['duration_ms'] AS duration_ms, s.journal_only FROM run_roots s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id WHERE s.experiment_id = $1;

-- tumult-api/src/handlers/experiments.rs:detail_sql("run-1", &prod)
SELECT s.experiment_id AS id, s.experiment_name AS name, s.ts_ns AS started_ns, s.duration_ns, s.trace_id, s.target_system, s.target_technology, s.target_environment, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, l.log_attrs['deviations'] AS deviations, l.log_attrs['duration_ms'] AS duration_ms, s.journal_only FROM run_roots s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id WHERE s.experiment_id = $1 AND s.target_environment IN ($2);

-- tumult-api/src/handlers/experiments.rs:detail_spans_sql("run-1")
SELECT ts_ns, trace_id, span_id, parent_span_id, span_name, span_kind, duration_ns, status_code, status_message, service_name, fault_type, fault_subtype, span_attrs, events FROM spans WHERE experiment_id = $1 OR trace_id IN (SELECT trace_id FROM spans WHERE experiment_id = $1) ORDER BY ts_ns LIMIT 2000;

-- tumult-api/src/handlers/experiments.rs:detail_logs_sql("run-1", &[])
SELECT ts_ns, severity_text, body, trace_id, span_id, log_attrs FROM logs WHERE log_attrs['experiment_id'] = $1 ORDER BY ts_ns LIMIT 1000;

-- tumult-api/src/handlers/experiments.rs:detail_logs_sql("run-1", &traces)
SELECT ts_ns, severity_text, body, trace_id, span_id, log_attrs FROM logs WHERE log_attrs['experiment_id'] = $1 OR trace_id IN ($2, $3) ORDER BY ts_ns LIMIT 1000;

-- tumult-api/src/handlers/experiments.rs:outcomes_sql(&prod)
SELECT DISTINCT lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS v FROM run_roots s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id WHERE lower(coalesce(s.outcome_status, l.log_attrs['status'])) IS NOT NULL AND s.target_environment IN ($1) ORDER BY 1;

-- tumult-api/src/handlers/experiments.rs:targets_sql(&prod)
SELECT DISTINCT target_system AS v FROM ( SELECT target_system, target_environment FROM spans UNION ALL SELECT target_system, target_environment FROM run_roots WHERE journal_only) WHERE target_system IS NOT NULL AND target_environment IN ($1) ORDER BY 1;

-- tumult-api/src/handlers/experiments.rs:faults_sql(&prod)
SELECT DISTINCT fault_type AS v FROM spans WHERE fault_type IS NOT NULL AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($1)) ORDER BY 1;

-- tumult-api/src/handlers/experiments.rs:names_sql(&[])
SELECT DISTINCT experiment_name AS v FROM run_roots WHERE experiment_name IS NOT NULL ORDER BY 1;

-- tumult-api/src/handlers/layers.rs:tested_sql(&every)
SELECT target, environment, greatest(max(ts_ns) FILTER (WHERE list_contains(layers, 'black')), max(ts_ns) FILTER (WHERE under_load)) AS black_ns, max(ts_ns) FILTER (WHERE list_contains(layers, 'grey')) AS grey_ns, max(ts_ns) FILTER (WHERE list_contains(layers, 'white')) AS white_ns, bool_or(recent AND proves) AS ended, bool_or(recent AND verdict = 'fail') AS failed, bool_or(latest AND len(layers) < checks) AS not_said, bool_or(latest AND checks IS NULL) AS not_recorded FROM (SELECT *, verdict IN ('pass', 'fail') AS proves, recent AND row_number() OVER (PARTITION BY target, environment, test ORDER BY recent DESC, proves DESC, ts_ns DESC, experiment_id DESC) = 1 AS latest FROM (SELECT s.target_system AS target, s.target_environment AS environment, s.experiment_name AS test, s.experiment_id, s.ts_ns, s.ts_ns >= 1772308000000000000 AS recent, CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END AS verdict, json_extract_string(e.looks, '$[*].layer') AS layers, json_array_length(e.looks) AS checks, s.experiment_id IN (SELECT experiment_id FROM load_results) AS under_load FROM run_roots AS s LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= 1772308000000000000
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS l ON s.experiment_id = l.experiment_id LEFT JOIN experiments AS e ON s.experiment_id = e.experiment_id WHERE s.target_system <> '' AND s.ts_ns <= 1774900000000000000)) GROUP BY target, environment;

-- tumult-api/src/handlers/layers.rs:tested_sql(&one)
SELECT target, environment, greatest(max(ts_ns) FILTER (WHERE list_contains(layers, 'black')), max(ts_ns) FILTER (WHERE under_load)) AS black_ns, max(ts_ns) FILTER (WHERE list_contains(layers, 'grey')) AS grey_ns, max(ts_ns) FILTER (WHERE list_contains(layers, 'white')) AS white_ns, bool_or(recent AND proves) AS ended, bool_or(recent AND verdict = 'fail') AS failed, bool_or(latest AND len(layers) < checks) AS not_said, bool_or(latest AND checks IS NULL) AS not_recorded FROM (SELECT *, verdict IN ('pass', 'fail') AS proves, recent AND row_number() OVER (PARTITION BY target, environment, test ORDER BY recent DESC, proves DESC, ts_ns DESC, experiment_id DESC) = 1 AS latest FROM (SELECT s.target_system AS target, s.target_environment AS environment, s.experiment_name AS test, s.experiment_id, s.ts_ns, s.ts_ns >= 1772308000000000000 AS recent, CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END AS verdict, json_extract_string(e.looks, '$[*].layer') AS layers, json_array_length(e.looks) AS checks, s.experiment_id IN (SELECT experiment_id FROM load_results) AS under_load FROM run_roots AS s LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= 1772308000000000000
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS l ON s.experiment_id = l.experiment_id LEFT JOIN experiments AS e ON s.experiment_id = e.experiment_id WHERE s.target_system <> '' AND s.ts_ns <= 1774900000000000000 AND s.target_environment IN ($1) AND s.target_system = $2)) GROUP BY target, environment;

-- tumult-api/src/handlers/layers.rs:signals_sql(&every)
SELECT [service_name, target_system] AS services, target_environment AS environment, 'white' AS layer, max(ts_ns) AS last_ns FROM spans WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(service_name, '') NOT IN ($3, $4, $5) AND experiment_id IS NULL GROUP BY ALL UNION ALL SELECT [service_name, map_extract_value(log_attrs, $1), map_extract_value(resource_attrs, $1)] AS services, COALESCE(map_extract_value(logs.log_attrs, $6), map_extract_value(logs.resource_attrs, $6), map_extract_value(logs.resource_attrs, $7), map_extract_value(logs.resource_attrs, $8)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM logs WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(service_name, '') NOT IN ($3, $4, $5) GROUP BY ALL UNION ALL SELECT [map_extract_value(resource_attrs, $2), map_extract_value(attrs, $1), map_extract_value(resource_attrs, $1)] AS services, COALESCE(map_extract_value(metric_sums.attrs, $9), map_extract_value(metric_sums.resource_attrs, $9), map_extract_value(metric_sums.resource_attrs, $10), map_extract_value(metric_sums.resource_attrs, $11)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM metric_sums WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5) GROUP BY ALL UNION ALL SELECT [map_extract_value(resource_attrs, $2), map_extract_value(attrs, $1), map_extract_value(resource_attrs, $1)] AS services, COALESCE(map_extract_value(metric_gauges.attrs, $12), map_extract_value(metric_gauges.resource_attrs, $12), map_extract_value(metric_gauges.resource_attrs, $13), map_extract_value(metric_gauges.resource_attrs, $14)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM metric_gauges WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5) GROUP BY ALL UNION ALL SELECT [map_extract_value(resource_attrs, $2), map_extract_value(attrs, $1), map_extract_value(resource_attrs, $1)] AS services, COALESCE(map_extract_value(metric_histograms.attrs, $15), map_extract_value(metric_histograms.resource_attrs, $15), map_extract_value(metric_histograms.resource_attrs, $16), map_extract_value(metric_histograms.resource_attrs, $17)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM metric_histograms WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5) GROUP BY ALL;

-- tumult-api/src/handlers/layers.rs:signals_sql(&one)
SELECT [service_name, target_system] AS services, target_environment AS environment, 'white' AS layer, max(ts_ns) AS last_ns FROM spans WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(service_name, '') NOT IN ($4, $5, $6) AND experiment_id IS NULL AND (service_name = $1 OR target_system = $1) AND target_environment IN ($7) GROUP BY ALL UNION ALL SELECT [service_name, map_extract_value(log_attrs, $2), map_extract_value(resource_attrs, $2)] AS services, COALESCE(map_extract_value(logs.log_attrs, $8), map_extract_value(logs.resource_attrs, $8), map_extract_value(logs.resource_attrs, $9), map_extract_value(logs.resource_attrs, $10)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM logs WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(service_name, '') NOT IN ($4, $5, $6) AND (service_name = $1 OR map_extract_value(log_attrs, $2) = $1 OR map_extract_value(resource_attrs, $2) = $1) AND COALESCE(map_extract_value(logs.log_attrs, $8), map_extract_value(logs.resource_attrs, $8), map_extract_value(logs.resource_attrs, $9), map_extract_value(logs.resource_attrs, $10)) IN ($11) GROUP BY ALL UNION ALL SELECT [map_extract_value(resource_attrs, $3), map_extract_value(attrs, $2), map_extract_value(resource_attrs, $2)] AS services, COALESCE(map_extract_value(metric_sums.attrs, $12), map_extract_value(metric_sums.resource_attrs, $12), map_extract_value(metric_sums.resource_attrs, $13), map_extract_value(metric_sums.resource_attrs, $14)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM metric_sums WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(map_extract_value(resource_attrs, $3), '') NOT IN ($4, $5, $6) AND (map_extract_value(resource_attrs, $3) = $1 OR map_extract_value(attrs, $2) = $1 OR map_extract_value(resource_attrs, $2) = $1) AND COALESCE(map_extract_value(metric_sums.attrs, $12), map_extract_value(metric_sums.resource_attrs, $12), map_extract_value(metric_sums.resource_attrs, $13), map_extract_value(metric_sums.resource_attrs, $14)) IN ($15) GROUP BY ALL UNION ALL SELECT [map_extract_value(resource_attrs, $3), map_extract_value(attrs, $2), map_extract_value(resource_attrs, $2)] AS services, COALESCE(map_extract_value(metric_gauges.attrs, $16), map_extract_value(metric_gauges.resource_attrs, $16), map_extract_value(metric_gauges.resource_attrs, $17), map_extract_value(metric_gauges.resource_attrs, $18)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM metric_gauges WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(map_extract_value(resource_attrs, $3), '') NOT IN ($4, $5, $6) AND (map_extract_value(resource_attrs, $3) = $1 OR map_extract_value(attrs, $2) = $1 OR map_extract_value(resource_attrs, $2) = $1) AND COALESCE(map_extract_value(metric_gauges.attrs, $16), map_extract_value(metric_gauges.resource_attrs, $16), map_extract_value(metric_gauges.resource_attrs, $17), map_extract_value(metric_gauges.resource_attrs, $18)) IN ($19) GROUP BY ALL UNION ALL SELECT [map_extract_value(resource_attrs, $3), map_extract_value(attrs, $2), map_extract_value(resource_attrs, $2)] AS services, COALESCE(map_extract_value(metric_histograms.attrs, $20), map_extract_value(metric_histograms.resource_attrs, $20), map_extract_value(metric_histograms.resource_attrs, $21), map_extract_value(metric_histograms.resource_attrs, $22)) AS environment, 'grey' AS layer, max(ts_ns) AS last_ns FROM metric_histograms WHERE ts_ns BETWEEN 1772308000000000000 AND 1774900000000000000 AND COALESCE(map_extract_value(resource_attrs, $3), '') NOT IN ($4, $5, $6) AND (map_extract_value(resource_attrs, $3) = $1 OR map_extract_value(attrs, $2) = $1 OR map_extract_value(resource_attrs, $2) = $1) AND COALESCE(map_extract_value(metric_histograms.attrs, $20), map_extract_value(metric_histograms.resource_attrs, $20), map_extract_value(metric_histograms.resource_attrs, $21), map_extract_value(metric_histograms.resource_attrs, $22)) IN ($23) GROUP BY ALL;

-- tumult-api/src/handlers/logs.rs:list(&LogFilters::default(), &[])
SELECT ts_ns, severity_text, body, trace_id, span_id, service_name, log_attrs['experiment_id'] AS experiment_id, log_attrs, resource_attrs FROM "logs" WHERE "ts_ns" >= $1 AND "ts_ns" < $2 ORDER BY "ts_ns" DESC LIMIT $3;

-- tumult-api/src/handlers/logs.rs:list(&every, &prod)
SELECT ts_ns, severity_text, body, trace_id, span_id, service_name, log_attrs['experiment_id'] AS experiment_id, log_attrs, resource_attrs FROM "logs" WHERE "ts_ns" >= $1 AND "ts_ns" < $2 AND ((COALESCE(map_extract_value(logs.log_attrs, $3), map_extract_value(logs.resource_attrs, $4), map_extract_value(logs.resource_attrs, $5), map_extract_value(logs.resource_attrs, $6)) IN ($7) OR EXISTS (SELECT 1 FROM spans se WHERE se.target_environment IN ($8) AND (se.trace_id = logs.trace_id OR se.experiment_id = logs.log_attrs['experiment_id'])))) AND ("severity_text" ILIKE $9 ESCAPE '\') AND "service_name" = $10 AND ("body" ILIKE $11 ESCAPE '\') AND ((map_extract_value(log_attrs, $12) = $13 OR map_extract_value(resource_attrs, $14) = $15) AND NOT (COALESCE(map_extract_value(log_attrs, $16) = $17, false) OR COALESCE(map_extract_value(resource_attrs, $18) = $19, false))) ORDER BY "ts_ns" DESC LIMIT $20;

-- tumult-api/src/handlers/logs.rs:volume(&every, &prod)
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", COALESCE(severity_text, 'UNKNOWN') AS severity, COUNT(*) AS count FROM "logs" WHERE "ts_ns" >= $3 AND "ts_ns" < $4 AND ((COALESCE(map_extract_value(logs.log_attrs, $5), map_extract_value(logs.resource_attrs, $6), map_extract_value(logs.resource_attrs, $7), map_extract_value(logs.resource_attrs, $8)) IN ($9) OR EXISTS (SELECT 1 FROM spans se WHERE se.target_environment IN ($10) AND (se.trace_id = logs.trace_id OR se.experiment_id = logs.log_attrs['experiment_id'])))) AND ("severity_text" ILIKE $11 ESCAPE '\') AND "service_name" = $12 AND ("body" ILIKE $13 ESCAPE '\') AND ((map_extract_value(log_attrs, $14) = $15 OR map_extract_value(resource_attrs, $16) = $17) AND NOT (COALESCE(map_extract_value(log_attrs, $18) = $19, false) OR COALESCE(map_extract_value(resource_attrs, $20) = $21, false))) GROUP BY 1, 2 ORDER BY 1 ASC;

-- tumult-api/src/handlers/looks.rs:checks_sql("run-1")
SELECT CAST(looks AS JSON) AS looks FROM experiments WHERE experiment_id = $1;

-- tumult-api/src/handlers/looks.rs:functions_sql("run-1")
SELECT span_attrs['resilience.action.name'] AS step, arg_min(span_attrs['resilience.target.component'], ts_ns) AS component FROM spans WHERE span_name = 'resilience.action' AND trace_id IN (SELECT trace_id FROM spans WHERE experiment_id = $1) GROUP BY step;

-- tumult-api/src/handlers/looks.rs:plan_sql("run-1")
SELECT g.definition_toon AS plan FROM runs AS r INNER JOIN run_registry AS g ON g.id = r.registry_id WHERE r.experiment_id = $1 LIMIT 1;

-- tumult-api/src/handlers/looks.rs:signals_sql(&target(None), &[])
SELECT (SELECT count(*) FROM spans WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (service_name = $6 OR target_system = $6) AND COALESCE(service_name, '') NOT IN ($3, $4, $5) AND experiment_id IS NULL) AS spans, (SELECT count(*) FROM logs WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (service_name = $7 OR map_extract_value(log_attrs, $1) = $7 OR map_extract_value(resource_attrs, $1) = $7) AND COALESCE(service_name, '') NOT IN ($3, $4, $5)) AS "logs", (SELECT count(*) FROM metric_sums WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (map_extract_value(resource_attrs, $2) = $8 OR map_extract_value(attrs, $1) = $8 OR map_extract_value(resource_attrs, $1) = $8) AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5)) + (SELECT count(*) FROM metric_gauges WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (map_extract_value(resource_attrs, $2) = $9 OR map_extract_value(attrs, $1) = $9 OR map_extract_value(resource_attrs, $1) = $9) AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5)) + (SELECT count(*) FROM metric_histograms WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (map_extract_value(resource_attrs, $2) = $10 OR map_extract_value(attrs, $1) = $10 OR map_extract_value(resource_attrs, $1) = $10) AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5)) AS metrics;

-- tumult-api/src/handlers/looks.rs:signals_sql(&target(Some("prod")), &["prod".to_string()])
SELECT (SELECT count(*) FROM spans WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (service_name = $6 OR target_system = $6) AND COALESCE(service_name, '') NOT IN ($3, $4, $5) AND experiment_id IS NULL AND (target_environment IS NULL OR target_environment = $7) AND target_environment IN ($8)) AS spans, (SELECT count(*) FROM logs WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (service_name = $9 OR map_extract_value(log_attrs, $1) = $9 OR map_extract_value(resource_attrs, $1) = $9) AND COALESCE(service_name, '') NOT IN ($3, $4, $5) AND (COALESCE(map_extract_value(logs.log_attrs, $10), map_extract_value(logs.resource_attrs, $10), map_extract_value(logs.resource_attrs, $11), map_extract_value(logs.resource_attrs, $12)) IS NULL OR COALESCE(map_extract_value(logs.log_attrs, $10), map_extract_value(logs.resource_attrs, $10), map_extract_value(logs.resource_attrs, $11), map_extract_value(logs.resource_attrs, $12)) = $13) AND COALESCE(map_extract_value(logs.log_attrs, $14), map_extract_value(logs.resource_attrs, $14), map_extract_value(logs.resource_attrs, $15), map_extract_value(logs.resource_attrs, $16)) IN ($17)) AS "logs", (SELECT count(*) FROM metric_sums WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (map_extract_value(resource_attrs, $2) = $18 OR map_extract_value(attrs, $1) = $18 OR map_extract_value(resource_attrs, $1) = $18) AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5) AND (COALESCE(map_extract_value(metric_sums.attrs, $19), map_extract_value(metric_sums.resource_attrs, $19), map_extract_value(metric_sums.resource_attrs, $20), map_extract_value(metric_sums.resource_attrs, $21)) IS NULL OR COALESCE(map_extract_value(metric_sums.attrs, $19), map_extract_value(metric_sums.resource_attrs, $19), map_extract_value(metric_sums.resource_attrs, $20), map_extract_value(metric_sums.resource_attrs, $21)) = $22) AND COALESCE(map_extract_value(metric_sums.attrs, $23), map_extract_value(metric_sums.resource_attrs, $23), map_extract_value(metric_sums.resource_attrs, $24), map_extract_value(metric_sums.resource_attrs, $25)) IN ($26)) + (SELECT count(*) FROM metric_gauges WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (map_extract_value(resource_attrs, $2) = $27 OR map_extract_value(attrs, $1) = $27 OR map_extract_value(resource_attrs, $1) = $27) AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5) AND (COALESCE(map_extract_value(metric_gauges.attrs, $28), map_extract_value(metric_gauges.resource_attrs, $28), map_extract_value(metric_gauges.resource_attrs, $29), map_extract_value(metric_gauges.resource_attrs, $30)) IS NULL OR COALESCE(map_extract_value(metric_gauges.attrs, $28), map_extract_value(metric_gauges.resource_attrs, $28), map_extract_value(metric_gauges.resource_attrs, $29), map_extract_value(metric_gauges.resource_attrs, $30)) = $31) AND COALESCE(map_extract_value(metric_gauges.attrs, $32), map_extract_value(metric_gauges.resource_attrs, $32), map_extract_value(metric_gauges.resource_attrs, $33), map_extract_value(metric_gauges.resource_attrs, $34)) IN ($35)) + (SELECT count(*) FROM metric_histograms WHERE ts_ns BETWEEN 1774900000000000000 AND 1774900060000000000 AND (map_extract_value(resource_attrs, $2) = $36 OR map_extract_value(attrs, $1) = $36 OR map_extract_value(resource_attrs, $1) = $36) AND COALESCE(map_extract_value(resource_attrs, $2), '') NOT IN ($3, $4, $5) AND (COALESCE(map_extract_value(metric_histograms.attrs, $37), map_extract_value(metric_histograms.resource_attrs, $37), map_extract_value(metric_histograms.resource_attrs, $38), map_extract_value(metric_histograms.resource_attrs, $39)) IS NULL OR COALESCE(map_extract_value(metric_histograms.attrs, $37), map_extract_value(metric_histograms.resource_attrs, $37), map_extract_value(metric_histograms.resource_attrs, $38), map_extract_value(metric_histograms.resource_attrs, $39)) = $40) AND COALESCE(map_extract_value(metric_histograms.attrs, $41), map_extract_value(metric_histograms.resource_attrs, $41), map_extract_value(metric_histograms.resource_attrs, $42), map_extract_value(metric_histograms.resource_attrs, $43)) IN ($44)) AS metrics;

-- tumult-api/src/handlers/metrics.rs:series_sql(action_duration_p95)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, quantile_cont(CAST(duration_ns AS DOUBLE), 0.95) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND ts_ns >= $4 AND ts_ns < $5)
WHERE span_name = $1
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(action_duration_s)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, SUM(CAST(sum AS DOUBLE)) / NULLIF(SUM(CAST(count AS DOUBLE)), 0) AS value
FROM (SELECT * FROM metric_histograms WHERE COALESCE(map_extract_value(metric_histograms.attrs, $3), map_extract_value(metric_histograms.resource_attrs, $3), map_extract_value(metric_histograms.resource_attrs, $4), map_extract_value(metric_histograms.resource_attrs, $5)) IN ($6) AND ts_ns >= $7 AND ts_ns < $8)
WHERE metric_name = $1
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(coverage)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, COUNT(DISTINCT target_system) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND ts_ns >= $4 AND ts_ns < $5)
WHERE span_name = $1
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(deviation_rate)
SELECT (ts_ns // CAST($3 AS BIGINT)) * CAST($3 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) FILTER (WHERE metric_name = $1) / NULLIF(COUNT(*) FILTER (WHERE metric_name = $2), 0) AS value
FROM (SELECT * FROM metric_sums WHERE COALESCE(map_extract_value(metric_sums.attrs, $4), map_extract_value(metric_sums.resource_attrs, $4), map_extract_value(metric_sums.resource_attrs, $5), map_extract_value(metric_sums.resource_attrs, $6)) IN ($7) AND ts_ns >= $8 AND ts_ns < $9)
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(experiment_count)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND ts_ns >= $4 AND ts_ns < $5)
WHERE span_name = $1
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(experiment_coverage)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, COUNT(DISTINCT experiment_name) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($3) AND ts_ns >= $4 AND ts_ns < $5)
WHERE span_name = $1
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(experiment_duration_s)
SELECT (ts_ns // CAST($2 AS BIGINT)) * CAST($2 AS BIGINT) // 1000000000 AS bucket_s, SUM(CAST(sum AS DOUBLE)) / NULLIF(SUM(CAST(count AS DOUBLE)), 0) AS value
FROM (SELECT * FROM metric_histograms WHERE COALESCE(map_extract_value(metric_histograms.attrs, $3), map_extract_value(metric_histograms.resource_attrs, $3), map_extract_value(metric_histograms.resource_attrs, $4), map_extract_value(metric_histograms.resource_attrs, $5)) IN ($6) AND ts_ns >= $7 AND ts_ns < $8)
WHERE metric_name = $1
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(hypothesis_pass_rate)
SELECT (ts_ns // CAST($3 AS BIGINT)) * CAST($3 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) FILTER (WHERE outcome_status = $1) / NULLIF(COUNT(*), 0) AS value
FROM (SELECT * FROM metric_sums WHERE COALESCE(map_extract_value(metric_sums.attrs, $4), map_extract_value(metric_sums.resource_attrs, $4), map_extract_value(metric_sums.resource_attrs, $5), map_extract_value(metric_sums.resource_attrs, $6)) IN ($7) AND ts_ns >= $8 AND ts_ns < $9)
WHERE metric_name = $2
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(mttr)
SELECT (ts_ns // CAST($1 AS BIGINT)) * CAST($1 AS BIGINT) // 1000000000 AS bucket_s, AVG(recovery_time_s) AS value
FROM (SELECT * FROM run_roots WHERE target_environment IN ($2) AND ts_ns >= $3 AND ts_ns < $4)
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(service_answer_time_p95)
SELECT (ts_ns // CAST($5 AS BIGINT)) * CAST($5 AS BIGINT) // 1000000000 AS bucket_s, quantile_cont(CAST(duration_ns AS DOUBLE), 0.95) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($6) AND ts_ns >= $7 AND ts_ns < $8)
WHERE span_kind = $1
  AND service_name IS DISTINCT FROM $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(service_error_share)
SELECT (ts_ns // CAST($6 AS BIGINT)) * CAST($6 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) FILTER (WHERE status_code = $1) / NULLIF(COUNT(*), 0) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($7) AND ts_ns >= $8 AND ts_ns < $9)
WHERE span_kind = $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
  AND service_name IS DISTINCT FROM $5
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:series_sql(service_requests_per_second)
SELECT (ts_ns // CAST($6 AS BIGINT)) * CAST($6 AS BIGINT) // 1000000000 AS bucket_s, COUNT(*) * 1e9 / NULLIF(CAST($1 AS BIGINT), 0) AS value
FROM (SELECT * FROM spans WHERE target_environment IN ($7) AND ts_ns >= $8 AND ts_ns < $9)
WHERE span_kind = $2
  AND service_name IS DISTINCT FROM $3
  AND service_name IS DISTINCT FROM $4
  AND service_name IS DISTINCT FROM $5
GROUP BY bucket_s
ORDER BY bucket_s;

-- tumult-api/src/handlers/metrics.rs:catalog_sql(metric_sums)
SELECT metric_name, list_distinct(flatten(list(k))) AS k FROM (SELECT DISTINCT metric_name, map_keys(attrs) AS k FROM metric_sums WHERE COALESCE(map_extract_value(metric_sums.attrs, $1), map_extract_value(metric_sums.resource_attrs, $1), map_extract_value(metric_sums.resource_attrs, $2), map_extract_value(metric_sums.resource_attrs, $3)) IN ($4)) AS key_lists GROUP BY metric_name;

-- tumult-api/src/handlers/metrics.rs:metric_hit_sql(metric_sums)
SELECT 1 AS hit FROM metric_sums WHERE metric_name = $1 AND COALESCE(map_extract_value(metric_sums.attrs, $2), map_extract_value(metric_sums.resource_attrs, $2), map_extract_value(metric_sums.resource_attrs, $3), map_extract_value(metric_sums.resource_attrs, $4)) IN ($5) LIMIT 1;

-- tumult-api/src/handlers/metrics.rs:points_sql(metric_sums)
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", SUM(value) AS v, map_extract_value(attrs, $3) AS "grp" FROM "metric_sums" WHERE "metric_name" = $4 AND "ts_ns" >= $5 AND "ts_ns" < $6 AND (COALESCE(map_extract_value(metric_sums.attrs, $7), map_extract_value(metric_sums.resource_attrs, $8), map_extract_value(metric_sums.resource_attrs, $9), map_extract_value(metric_sums.resource_attrs, $10)) IN ($11)) GROUP BY 1, 3 ORDER BY 1 ASC;

-- tumult-api/src/handlers/metrics.rs:catalog_sql(metric_gauges)
SELECT metric_name, list_distinct(flatten(list(k))) AS k FROM (SELECT DISTINCT metric_name, map_keys(attrs) AS k FROM metric_gauges WHERE COALESCE(map_extract_value(metric_gauges.attrs, $1), map_extract_value(metric_gauges.resource_attrs, $1), map_extract_value(metric_gauges.resource_attrs, $2), map_extract_value(metric_gauges.resource_attrs, $3)) IN ($4)) AS key_lists GROUP BY metric_name;

-- tumult-api/src/handlers/metrics.rs:metric_hit_sql(metric_gauges)
SELECT 1 AS hit FROM metric_gauges WHERE metric_name = $1 AND COALESCE(map_extract_value(metric_gauges.attrs, $2), map_extract_value(metric_gauges.resource_attrs, $2), map_extract_value(metric_gauges.resource_attrs, $3), map_extract_value(metric_gauges.resource_attrs, $4)) IN ($5) LIMIT 1;

-- tumult-api/src/handlers/metrics.rs:points_sql(metric_gauges)
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", AVG(value) AS v, map_extract_value(attrs, $3) AS "grp" FROM "metric_gauges" WHERE "metric_name" = $4 AND "ts_ns" >= $5 AND "ts_ns" < $6 AND (COALESCE(map_extract_value(metric_gauges.attrs, $7), map_extract_value(metric_gauges.resource_attrs, $8), map_extract_value(metric_gauges.resource_attrs, $9), map_extract_value(metric_gauges.resource_attrs, $10)) IN ($11)) GROUP BY 1, 3 ORDER BY 1 ASC;

-- tumult-api/src/handlers/metrics.rs:catalog_sql(metric_histograms)
SELECT metric_name, list_distinct(flatten(list(k))) AS k FROM (SELECT DISTINCT metric_name, map_keys(attrs) AS k FROM metric_histograms WHERE COALESCE(map_extract_value(metric_histograms.attrs, $1), map_extract_value(metric_histograms.resource_attrs, $1), map_extract_value(metric_histograms.resource_attrs, $2), map_extract_value(metric_histograms.resource_attrs, $3)) IN ($4)) AS key_lists GROUP BY metric_name;

-- tumult-api/src/handlers/metrics.rs:metric_hit_sql(metric_histograms)
SELECT 1 AS hit FROM metric_histograms WHERE metric_name = $1 AND COALESCE(map_extract_value(metric_histograms.attrs, $2), map_extract_value(metric_histograms.resource_attrs, $2), map_extract_value(metric_histograms.resource_attrs, $3), map_extract_value(metric_histograms.resource_attrs, $4)) IN ($5) LIMIT 1;

-- tumult-api/src/handlers/metrics.rs:histogram_sql(metric_histograms)
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", count, sum, bucket_counts, explicit_bounds, map_extract_value(attrs, $3) AS "grp" FROM "metric_histograms" WHERE "metric_name" = $4 AND "ts_ns" >= $5 AND "ts_ns" < $6 AND (COALESCE(map_extract_value(metric_histograms.attrs, $7), map_extract_value(metric_histograms.resource_attrs, $8), map_extract_value(metric_histograms.resource_attrs, $9), map_extract_value(metric_histograms.resource_attrs, $10)) IN ($11)) ORDER BY 1 ASC LIMIT $12;

-- tumult-api/src/handlers/metrics.rs:catalog_sql("metric_sums", &[])
SELECT metric_name, list_distinct(flatten(list(k))) AS k FROM (SELECT DISTINCT metric_name, map_keys(attrs) AS k FROM metric_sums) AS key_lists GROUP BY metric_name;

-- tumult-api/src/handlers/metrics.rs:gauges(&[])
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", AVG(value) AS v FROM "metric_gauges" WHERE "metric_name" = $3 AND "ts_ns" >= $4 AND "ts_ns" < $5 GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[experiments].value in all
SELECT COUNT(*) AS v FROM "run_roots" WHERE "ts_ns" >= $1 AND "ts_ns" < $2;

-- tumult-api/src/handlers/overview.rs:KPIS[experiments].spark in all
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", COUNT(*) AS v FROM "run_roots" WHERE "ts_ns" >= $3 AND "ts_ns" < $4 GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[pass_rate].value in all
SELECT count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $1
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3;

-- tumult-api/src/handlers/overview.rs:KPIS[pass_rate].spark in all
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $3
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $4 AND "s"."ts_ns" < $5 GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[deviation_rate].value in all
SELECT count(*) FILTER (WHERE lower(coalesce(s.outcome_status, l.log_attrs['status'])) = 'deviated') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $1
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3;

-- tumult-api/src/handlers/overview.rs:KPIS[deviation_rate].spark in all
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", count(*) FILTER (WHERE lower(coalesce(s.outcome_status, l.log_attrs['status'])) = 'deviated') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $3
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $4 AND "s"."ts_ns" < $5 GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[mttr_s].value in all
SELECT avg(s.recovery_time_s) AS v FROM "run_roots" AS "s" WHERE "s"."ts_ns" >= $1 AND "s"."ts_ns" < $2;

-- tumult-api/src/handlers/overview.rs:KPIS[mttr_s].spark in all
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", avg(s.recovery_time_s) AS v FROM "run_roots" AS "s" WHERE "s"."ts_ns" >= $3 AND "s"."ts_ns" < $4 GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[coverage].value in all
SELECT COUNT(DISTINCT target_system) AS v FROM "spans" WHERE "target_system" IS NOT NULL AND "ts_ns" >= $1 AND "ts_ns" < $2;

-- tumult-api/src/handlers/overview.rs:KPIS[coverage].spark in all
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", COUNT(DISTINCT target_system) AS v FROM "spans" WHERE "target_system" IS NOT NULL AND "ts_ns" >= $3 AND "ts_ns" < $4 GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[experiments].value in prod
SELECT COUNT(*) AS v FROM "run_roots" WHERE "ts_ns" >= $1 AND "ts_ns" < $2 AND (target_environment IN ($3));

-- tumult-api/src/handlers/overview.rs:KPIS[experiments].spark in prod
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", COUNT(*) AS v FROM "run_roots" WHERE "ts_ns" >= $3 AND "ts_ns" < $4 AND (target_environment IN ($5)) GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[pass_rate].value in prod
SELECT count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $1
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3 AND (s.target_environment IN ($4));

-- tumult-api/src/handlers/overview.rs:KPIS[pass_rate].spark in prod
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $3
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $4 AND "s"."ts_ns" < $5 AND (s.target_environment IN ($6)) GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[deviation_rate].value in prod
SELECT count(*) FILTER (WHERE lower(coalesce(s.outcome_status, l.log_attrs['status'])) = 'deviated') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $1
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3 AND (s.target_environment IN ($4));

-- tumult-api/src/handlers/overview.rs:KPIS[deviation_rate].spark in prod
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", count(*) FILTER (WHERE lower(coalesce(s.outcome_status, l.log_attrs['status'])) = 'deviated') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS v FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $3
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $4 AND "s"."ts_ns" < $5 AND (s.target_environment IN ($6)) GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[mttr_s].value in prod
SELECT avg(s.recovery_time_s) AS v FROM "run_roots" AS "s" WHERE "s"."ts_ns" >= $1 AND "s"."ts_ns" < $2 AND (s.target_environment IN ($3));

-- tumult-api/src/handlers/overview.rs:KPIS[mttr_s].spark in prod
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", avg(s.recovery_time_s) AS v FROM "run_roots" AS "s" WHERE "s"."ts_ns" >= $3 AND "s"."ts_ns" < $4 AND (s.target_environment IN ($5)) GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:KPIS[coverage].value in prod
SELECT COUNT(DISTINCT target_system) AS v FROM "spans" WHERE "target_system" IS NOT NULL AND "ts_ns" >= $1 AND "ts_ns" < $2 AND (EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($3)));

-- tumult-api/src/handlers/overview.rs:KPIS[coverage].spark in prod
SELECT ("ts_ns" // $1) * $2 // 1000000000 AS "ts", COUNT(DISTINCT target_system) AS v FROM "spans" WHERE "target_system" IS NOT NULL AND "ts_ns" >= $3 AND "ts_ns" < $4 AND (EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($5))) GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:list(sql_per_day, &prod)
SELECT ("s"."ts_ns" // $1) * $2 // 1000000000 AS "ts", COUNT(*) AS v, COUNT(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') AS pass, COUNT(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'fail') AS fail, COUNT(*) FILTER (WHERE coalesce(CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END, 'no_evidence') = 'no_evidence') AS no_evidence FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $3
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $4 AND "s"."ts_ns" < $5 AND (s.target_environment IN ($6)) GROUP BY 1 ORDER BY 1 ASC;

-- tumult-api/src/handlers/overview.rs:list(sql_targets, &prod)
SELECT s.target_system AS target, count(*) AS experiments, count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END = 'pass') / nullif(count(*) FILTER (WHERE CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END IN ('pass', 'fail')), 0) AS pass_rate FROM "run_roots" AS "s" LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= $1
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS "l" ON s.experiment_id = l.experiment_id WHERE "s"."ts_ns" >= $2 AND "s"."ts_ns" < $3 AND (s.target_environment IN ($4)) AND "s"."target_system" IS NOT NULL GROUP BY 1 ORDER BY "experiments" DESC LIMIT $5;

-- tumult-api/src/handlers/overview.rs:list(sql_faults, &[])
SELECT s.fault_type, COALESCE(s.fault_subtype, s.plugin_name) AS fault_subtype, COUNT(*) AS count FROM "spans" AS "s" WHERE (s.fault_type IS NOT NULL AND s.fault_type <> 'observation') AND (NOT EXISTS (SELECT 1 FROM spans AS r WHERE r.trace_id = s.trace_id AND r.span_id = s.parent_span_id AND r.span_name = 'resilience.rollback')) AND "s"."ts_ns" >= $1 AND "s"."ts_ns" < $2 GROUP BY 1, 2 ORDER BY 3 DESC LIMIT $3;

-- tumult-api/src/handlers/overview.rs:list(sql_faults, &prod)
SELECT s.fault_type, COALESCE(s.fault_subtype, s.plugin_name) AS fault_subtype, COUNT(*) AS count FROM "spans" AS "s" WHERE (s.fault_type IS NOT NULL AND s.fault_type <> 'observation') AND (NOT EXISTS (SELECT 1 FROM spans AS r WHERE r.trace_id = s.trace_id AND r.span_id = s.parent_span_id AND r.span_name = 'resilience.rollback')) AND "s"."ts_ns" >= $1 AND "s"."ts_ns" < $2 AND (EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = s.trace_id AND se.target_environment IN ($3))) GROUP BY 1, 2 ORDER BY 3 DESC LIMIT $4;

-- tumult-api/src/handlers/perf/evidence.rs:runs_sql()
WITH roots AS (SELECT experiment_id AS id, min(ts_ns) AS started, max(ts_ns + duration_ns) AS ended, min(target_environment) AS env, max(span_attrs['resilience.target.version']) AS span_version, max(span_attrs['resilience.target.version_source']) AS span_source FROM run_roots WHERE target_system = $1 AND experiment_id IS NOT NULL AND ts_ns >= $2 AND ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), target_environment)) GROUP BY experiment_id), runs AS (SELECT r.id, r.started, r.ended, r.env, e.status, coalesce(nullif(e.target_version, ''), nullif(r.span_version, '')) AS version, CASE WHEN nullif(e.target_version, '') IS NOT NULL THEN e.version_source ELSE r.span_source END AS version_source FROM roots AS r LEFT JOIN experiments AS e ON r.id = e.experiment_id) SELECT u.id, u.started, u.ended, u.env, u.status, u.version, u.version_source, CAST(l.aborted AS INTEGER) AS aborted, CAST(l.truncated AS INTEGER) AS truncated, l.planned_windows AS planned, l.completed_windows AS completed, l.unanswered_windows AS unanswered, l.lost_to_unanswered AS lost, l.requests_sent AS sent, l.requests_ok AS ok FROM runs AS u LEFT JOIN load_results AS l ON u.id = l.experiment_id ORDER BY u.started, u.id;

-- tumult-api/src/handlers/perf/evidence.rs:inside_sql()
WITH roots AS (SELECT experiment_id AS id, min(ts_ns) AS started, max(ts_ns + duration_ns) AS ended, min(target_environment) AS env, max(span_attrs['resilience.target.version']) AS span_version, max(span_attrs['resilience.target.version_source']) AS span_source FROM run_roots WHERE target_system = $1 AND experiment_id IS NOT NULL AND ts_ns >= $2 AND ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), target_environment)) GROUP BY experiment_id), runs AS (SELECT r.id, r.started, r.ended, r.env, e.status, coalesce(nullif(e.target_version, ''), nullif(r.span_version, '')) AS version, CASE WHEN nullif(e.target_version, '') IS NOT NULL THEN e.version_source ELSE r.span_source END AS version_source FROM roots AS r LEFT JOIN experiments AS e ON r.id = e.experiment_id) SELECT u.id AS id, s.service_version AS v, count(*) AS n, count(*) FILTER (WHERE s.ts_ns >= u.started AND s.ts_ns <= u.ended) AS own FROM runs AS u INNER JOIN spans AS s ON s.target_environment IS NOT DISTINCT FROM u.env WHERE u.version IS NULL AND s.service_name = $1 AND s.service_version IS NOT NULL AND s.service_version <> '' AND s.ts_ns >= $4 AND s.ts_ns >= u.started - 2000000000 AND s.ts_ns <= u.ended + 2000000000 AND (upper(s.span_kind) IN ('SERVER', 'CONSUMER') OR s.parent_span_id IS NULL OR s.parent_span_id = '') GROUP BY u.id, s.service_version ORDER BY u.id, s.service_version;

-- tumult-api/src/handlers/perf/evidence.rs:before_sql()
WITH roots AS (SELECT experiment_id AS id, min(ts_ns) AS started, max(ts_ns + duration_ns) AS ended, min(target_environment) AS env, max(span_attrs['resilience.target.version']) AS span_version, max(span_attrs['resilience.target.version_source']) AS span_source FROM run_roots WHERE target_system = $1 AND experiment_id IS NOT NULL AND ts_ns >= $2 AND ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), target_environment)) GROUP BY experiment_id), runs AS (SELECT r.id, r.started, r.ended, r.env, e.status, coalesce(nullif(e.target_version, ''), nullif(r.span_version, '')) AS version, CASE WHEN nullif(e.target_version, '') IS NOT NULL THEN e.version_source ELSE r.span_source END AS version_source FROM roots AS r LEFT JOIN experiments AS e ON r.id = e.experiment_id) SELECT u.id AS id, s.service_version AS v, max(s.ts_ns) AS last FROM runs AS u INNER JOIN spans AS s ON s.target_environment IS NOT DISTINCT FROM u.env WHERE u.version IS NULL AND s.service_name = $1 AND s.service_version IS NOT NULL AND s.service_version <> '' AND s.ts_ns >= $4 AND s.ts_ns < u.started AND s.ts_ns >= u.started - 3600000000000 GROUP BY u.id, s.service_version ORDER BY u.id, s.service_version;

-- tumult-api/src/handlers/perf/evidence.rs:recorded_sql()
WITH roots AS (SELECT experiment_id AS id, min(ts_ns) AS started, max(ts_ns + duration_ns) AS ended, min(target_environment) AS env, max(span_attrs['resilience.target.version']) AS span_version, max(span_attrs['resilience.target.version_source']) AS span_source FROM run_roots WHERE target_system = $1 AND experiment_id IS NOT NULL AND ts_ns >= $2 AND ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), target_environment)) GROUP BY experiment_id), runs AS (SELECT r.id, r.started, r.ended, r.env, e.status, coalesce(nullif(e.target_version, ''), nullif(r.span_version, '')) AS version, CASE WHEN nullif(e.target_version, '') IS NOT NULL THEN e.version_source ELSE r.span_source END AS version_source FROM roots AS r LEFT JOIN experiments AS e ON r.id = e.experiment_id) SELECT u.env AS env, u.version AS version, min(u.started) AS first, max(u.ended) AS last FROM runs AS u WHERE u.version IS NOT NULL AND coalesce(u.version_source, '') <> 'mixed' GROUP BY u.env, u.version ORDER BY u.env, u.version;

-- tumult-api/src/handlers/perf/evidence.rs:samples_sql()
WITH mine AS (SELECT experiment_id, ts_ns, probe_name, value FROM probe_samples WHERE phase = 'during' AND experiment_id IN (SELECT experiment_id FROM run_roots WHERE target_system = $1 AND experiment_id IS NOT NULL AND ts_ns >= $2 AND ($3 IS NULL OR list_contains(from_json(CAST($3 AS VARCHAR), '["VARCHAR"]'), target_environment)))) SELECT p.experiment_id AS id, p.value AS value, w.value AS weight, t.value AS timeout FROM mine AS p LEFT JOIN (SELECT experiment_id, ts_ns, max(value) AS value FROM mine WHERE probe_name = 'load.window_s' GROUP BY experiment_id, ts_ns) AS w ON w.experiment_id = p.experiment_id AND w.ts_ns = p.ts_ns LEFT JOIN (SELECT experiment_id, ts_ns, max(value) AS value FROM mine WHERE probe_name = 'load.request_timeout_ms' GROUP BY experiment_id, ts_ns) AS t ON t.experiment_id = p.experiment_id AND t.ts_ns = p.ts_ns WHERE p.probe_name = $4 ORDER BY p.ts_ns, p.experiment_id, p.value;

-- tumult-api/src/handlers/perf/evidence.rs:targets_sql()
SELECT target_system AS target, target_environment AS env, count(DISTINCT experiment_id) AS runs, max(ts_ns) AS last_run FROM run_roots WHERE target_system IS NOT NULL AND experiment_id IS NOT NULL AND ts_ns >= $1 AND ($2 IS NULL OR list_contains(from_json(CAST($2 AS VARCHAR), '["VARCHAR"]'), target_environment)) GROUP BY target_system, target_environment ORDER BY target_system, target_environment NULLS LAST;

-- tumult-api/src/handlers/recommend.rs:registered_sql(&Registration::Name("checkout-latency".into()))
SELECT id, name, definition_toon FROM run_registry WHERE name = $1 AND kind IS NULL ORDER BY registered_at_ns DESC LIMIT 1;

-- tumult-api/src/handlers/recommend.rs:registered_sql(&Registration::Id("reg-1".into()))
SELECT id, name, definition_toon FROM run_registry WHERE id = $1 AND kind IS NULL ORDER BY registered_at_ns DESC LIMIT 1;

-- tumult-api/src/handlers/risks.rs:automated_kinds_sql(&ids)
SELECT experiment_id, test_kind, rto_target_s, nullif(rto_measured_s, 0) AS rto_measured_s, rpo_target_s, rpo_measured_s FROM experiments WHERE experiment_id IN ($1, $2);

-- tumult-api/src/handlers/risks.rs:manual_kinds_sql(&ids)
SELECT id, exercise_type, recovery_time_s, rto_target_s, rpo_target_s, rpo_measured_s FROM manual_experiments WHERE id IN ($1, $2);

-- tumult-api/src/handlers/risks.rs:verdicts_sql(&ids)
SELECT v.experiment_id, v.nfr_id, v.kind, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN NULL ELSE v.observed END AS observed, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN 'inconclusive' ELSE v.state END AS state, CASE WHEN (v.metric = 'recovery.mttr_s' AND v.observed IS NOT NULL AND nullif(v.observed, 0) IS NULL) THEN NULL ELSE v.margin END AS margin, v.criticality, v.threshold, v.recovered FROM nfr_verdicts AS v WHERE v.experiment_id IN ($1, $2) ORDER BY v.nfr_id;

-- tumult-api/src/handlers/risks.rs:dependencies_sql(&[])
SELECT c.service_name AS service, COUNT(DISTINCT p.service_name) AS callers, COUNT(*) AS calls FROM spans c JOIN spans p ON c.parent_span_id = p.span_id WHERE p.service_name <> c.service_name AND c.service_name <> '' GROUP BY 1 ORDER BY 1;

-- tumult-api/src/handlers/risks.rs:dependencies_sql(&["prod".to_string()])
SELECT c.service_name AS service, COUNT(DISTINCT p.service_name) AS callers, COUNT(*) AS calls FROM spans c JOIN spans p ON c.parent_span_id = p.span_id WHERE p.service_name <> c.service_name AND c.service_name <> '' AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = c.trace_id AND se.target_environment IN ($1)) GROUP BY 1 ORDER BY 1;

-- tumult-api/src/handlers/risks.rs:peer_dependencies_sql(&Window { from_ns: 0, to_ns: DAY_NS, envs: vec!["prod".to_string()], })
SELECT p.peer AS service, COUNT(*) AS callers, CAST(SUM(p.calls) AS BIGINT) AS calls FROM (SELECT k.client AS client, k.peer AS peer, MIN(k.technology) AS technology, MIN(k.environment) AS environment, COUNT(*) AS calls, COUNT(*) FILTER (WHERE k.status_code = 'Error') AS errors, AVG(k.duration_ns) AS avg_duration_ns, list_slice(list_sort(list(DISTINCT left(k.endpoint, 200)) FILTER (WHERE k.endpoint IS NOT NULL)), 1, 11) AS endpoints, list_slice(list_sort(list(DISTINCT left(k.network_peer, 200)) FILTER (WHERE k.network_peer IS NOT NULL)), 1, 11) AS network_peers, list_slice(list_sort(list(DISTINCT left(k.transport, 200)) FILTER (WHERE k.transport IS NOT NULL)), 1, 11) AS transports, list_slice(list_sort(list(DISTINCT left(k.protocol, 200)) FILTER (WHERE k.protocol IS NOT NULL)), 1, 11) AS protocols, list_slice(list_sort(list(DISTINCT left(k.db_name, 200)) FILTER (WHERE k.db_name IS NOT NULL)), 1, 11) AS db_names, list_slice(list_sort(list(DISTINCT left(k.db_instance, 200)) FILTER (WHERE k.db_instance IS NOT NULL)), 1, 11) AS db_instances FROM (SELECT s.service_name AS client, COALESCE(NULLIF(trim(s.span_attrs['server.service.name']), ''), NULLIF(trim(s.span_attrs['service.peer.name']), ''), NULLIF(trim(s.span_attrs['peer.service']), ''), NULLIF(trim(s.span_attrs['db.namespace']), ''), NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '')) AS peer, NULLIF(trim(s.span_attrs['db.system.name']), '') AS technology, NULLIF(s.target_environment, '') AS environment, s.status_code, s.duration_ns, CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(s.span_attrs['server.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(s.span_attrs['server.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(s.span_attrs['server.port']) END AS endpoint, CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(s.span_attrs['network.peer.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(s.span_attrs['network.peer.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(s.span_attrs['network.peer.port']) END AS network_peer, lower(NULLIF(trim(s.span_attrs['network.transport']), '')) AS transport, NULLIF(concat_ws('/', lower(NULLIF(trim(s.span_attrs['network.protocol.name']), '')), NULLIF(trim(s.span_attrs['network.protocol.version']), '')), '') AS protocol, COALESCE(NULLIF(trim(s.span_attrs['db.namespace']), ''), NULLIF(trim(s.span_attrs['db.name']), '')) AS db_name, COALESCE(NULLIF(trim(s.span_attrs['db.instance.id']), ''), NULLIF(trim(s.span_attrs['oracle.db.instance.name']), ''), NULLIF(trim(s.span_attrs['db.mssql.instance_name']), ''), NULLIF(trim(s.span_attrs['elasticsearch.node.name']), ''), NULLIF(trim(s.span_attrs['db.elasticsearch.node.name']), ''), NULLIF(trim(s.span_attrs['cassandra.coordinator.id']), ''), NULLIF(trim(s.span_attrs['db.cassandra.coordinator.id']), '')) AS db_instance FROM spans s WHERE upper(s.span_kind) = 'CLIENT' AND s.service_name <> '' AND s.service_name NOT IN ($1, $2, $3) AND s.ts_ns >= CAST($4 AS BIGINT) AND s.ts_ns < CAST($5 AS BIGINT) AND s.target_environment IN ($7) AND NOT EXISTS (SELECT 1 FROM spans ch WHERE ch.trace_id = s.trace_id AND ch.parent_span_id = s.span_id AND ch.ts_ns >= CAST($6 AS BIGINT))) AS k WHERE k.peer IS NOT NULL GROUP BY 1, 2) AS p GROUP BY 1 ORDER BY 1;

-- tumult-api/src/handlers/slo_runs.rs:runs(&[])
SELECT i.experiment_id AS run_id, s.experiment_name AS experiment, s.ts_ns AS started_at_ns, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END AS verdict, i.band_at_start, i.budget_burned, i.bad_events FROM "run_slo_impacts" AS "i" INNER JOIN "run_roots" AS "s" ON s.experiment_id = i.experiment_id LEFT JOIN "run_completions" AS "l" ON s.experiment_id = l.experiment_id WHERE "i"."slo_id" = $1 ORDER BY "s"."ts_ns" DESC, "i"."experiment_id" ASC LIMIT $2;

-- tumult-api/src/handlers/slo_runs.rs:runs(&prod)
SELECT i.experiment_id AS run_id, s.experiment_name AS experiment, s.ts_ns AS started_at_ns, lower(coalesce(s.outcome_status, l.log_attrs['status'])) AS status, CASE lower(lower(coalesce(s.outcome_status, l.log_attrs['status'])))
        WHEN 'completed' THEN 'pass'
        WHEN 'deviated' THEN 'fail'
        WHEN 'failed' THEN 'fail'
        WHEN 'halted' THEN 'fail'
        WHEN 'aborted' THEN 'no_evidence'
        WHEN 'interrupted' THEN 'no_evidence'
    END AS verdict, i.band_at_start, i.budget_burned, i.bad_events FROM "run_slo_impacts" AS "i" INNER JOIN "run_roots" AS "s" ON s.experiment_id = i.experiment_id LEFT JOIN "run_completions" AS "l" ON s.experiment_id = l.experiment_id WHERE "i"."slo_id" = $1 AND (s.target_environment IN ($2)) ORDER BY "s"."ts_ns" DESC, "i"."experiment_id" ASC LIMIT $3;

-- tumult-api/src/handlers/starmap.rs:services_sql(&open)
SELECT service_name AS service, NULLIF(resource_attrs['ict.entity.id'], '') AS entity_id, NULLIF(resource_attrs['ict.entity.tier'], '') AS entity_tier, NULLIF(resource_attrs['ict.entity.owner'], '') AS entity_owner, NULLIF(target_system, '') AS system, NULLIF(resource_attrs['resilience.target.component'], '') AS component, NULLIF(target_environment, '') AS environment, NULLIF(resource_attrs['k8s.namespace.name'], '') AS k8s_namespace, NULLIF(resource_attrs['k8s.deployment.name'], '') AS k8s_deployment, MAX(service_version) AS version, COUNT(*) AS spans, MAX(ts_ns) AS last_seen_ns, list_slice(list_sort(list(DISTINCT left(NULLIF(trim(service_version), ''), 200)) FILTER (WHERE NULLIF(trim(service_version), '') IS NOT NULL)), 1, 11) AS versions, list_slice(list_sort(list(DISTINCT left(NULLIF(trim(resource_attrs['host.name']), ''), 200)) FILTER (WHERE NULLIF(trim(resource_attrs['host.name']), '') IS NOT NULL)), 1, 11) AS host_names, list_slice(list_sort(list(DISTINCT left(NULLIF(trim(resource_attrs['k8s.pod.ip']), ''), 200)) FILTER (WHERE NULLIF(trim(resource_attrs['k8s.pod.ip']), '') IS NOT NULL)), 1, 11) AS ips, list_slice(list_sort(list(DISTINCT left(CASE WHEN upper(span_kind) = 'SERVER' THEN CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(span_attrs['server.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(span_attrs['server.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(span_attrs['server.port']) END END, 200)) FILTER (WHERE CASE WHEN upper(span_kind) = 'SERVER' THEN CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(span_attrs['server.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(span_attrs['server.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(span_attrs['server.port']) END END IS NOT NULL)), 1, 11) AS endpoints FROM spans WHERE ts_ns >= 1774900000000000000 AND ts_ns < 1774986400000000000 AND service_name <> '' AND span_name <> 'resilience.experiment' GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9;

-- tumult-api/src/handlers/starmap.rs:services_sql(&prod)
SELECT service_name AS service, NULLIF(resource_attrs['ict.entity.id'], '') AS entity_id, NULLIF(resource_attrs['ict.entity.tier'], '') AS entity_tier, NULLIF(resource_attrs['ict.entity.owner'], '') AS entity_owner, NULLIF(target_system, '') AS system, NULLIF(resource_attrs['resilience.target.component'], '') AS component, NULLIF(target_environment, '') AS environment, NULLIF(resource_attrs['k8s.namespace.name'], '') AS k8s_namespace, NULLIF(resource_attrs['k8s.deployment.name'], '') AS k8s_deployment, MAX(service_version) AS version, COUNT(*) AS spans, MAX(ts_ns) AS last_seen_ns, list_slice(list_sort(list(DISTINCT left(NULLIF(trim(service_version), ''), 200)) FILTER (WHERE NULLIF(trim(service_version), '') IS NOT NULL)), 1, 11) AS versions, list_slice(list_sort(list(DISTINCT left(NULLIF(trim(resource_attrs['host.name']), ''), 200)) FILTER (WHERE NULLIF(trim(resource_attrs['host.name']), '') IS NOT NULL)), 1, 11) AS host_names, list_slice(list_sort(list(DISTINCT left(NULLIF(trim(resource_attrs['k8s.pod.ip']), ''), 200)) FILTER (WHERE NULLIF(trim(resource_attrs['k8s.pod.ip']), '') IS NOT NULL)), 1, 11) AS ips, list_slice(list_sort(list(DISTINCT left(CASE WHEN upper(span_kind) = 'SERVER' THEN CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(span_attrs['server.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(span_attrs['server.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(span_attrs['server.port']) END END, 200)) FILTER (WHERE CASE WHEN upper(span_kind) = 'SERVER' THEN CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(span_attrs['server.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(span_attrs['server.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(span_attrs['server.port']) END END IS NOT NULL)), 1, 11) AS endpoints FROM spans WHERE ts_ns >= 1774900000000000000 AND ts_ns < 1774986400000000000 AND service_name <> '' AND span_name <> 'resilience.experiment' AND target_environment IN ($1) GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9;

-- tumult-api/src/handlers/starmap.rs:calls_sql(&prod)
SELECT p.service_name AS client, c.service_name AS server, COUNT(*) AS calls, COUNT(*) FILTER (WHERE c.status_code = 'Error') AS errors, AVG(c.duration_ns) AS avg_duration_ns FROM spans c JOIN spans p ON c.parent_span_id = p.span_id WHERE p.service_name <> c.service_name AND p.service_name <> '' AND c.service_name <> '' AND c.ts_ns >= 1774900000000000000 AND c.ts_ns < 1774986400000000000 AND p.ts_ns >= 1774896400000000000 AND p.ts_ns < 1774986400000000000 AND c.target_environment IN ($1) AND p.target_environment IN ($2) GROUP BY 1, 2;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&peers_sql(&prod).sql, 5_000)
SELECT k.client AS client, k.peer AS peer, MIN(k.technology) AS technology, MIN(k.environment) AS environment, COUNT(*) AS calls, COUNT(*) FILTER (WHERE k.status_code = 'Error') AS errors, AVG(k.duration_ns) AS avg_duration_ns, list_slice(list_sort(list(DISTINCT left(k.endpoint, 200)) FILTER (WHERE k.endpoint IS NOT NULL)), 1, 11) AS endpoints, list_slice(list_sort(list(DISTINCT left(k.network_peer, 200)) FILTER (WHERE k.network_peer IS NOT NULL)), 1, 11) AS network_peers, list_slice(list_sort(list(DISTINCT left(k.transport, 200)) FILTER (WHERE k.transport IS NOT NULL)), 1, 11) AS transports, list_slice(list_sort(list(DISTINCT left(k.protocol, 200)) FILTER (WHERE k.protocol IS NOT NULL)), 1, 11) AS protocols, list_slice(list_sort(list(DISTINCT left(k.db_name, 200)) FILTER (WHERE k.db_name IS NOT NULL)), 1, 11) AS db_names, list_slice(list_sort(list(DISTINCT left(k.db_instance, 200)) FILTER (WHERE k.db_instance IS NOT NULL)), 1, 11) AS db_instances FROM (SELECT s.service_name AS client, COALESCE(NULLIF(trim(s.span_attrs['server.service.name']), ''), NULLIF(trim(s.span_attrs['service.peer.name']), ''), NULLIF(trim(s.span_attrs['peer.service']), ''), NULLIF(trim(s.span_attrs['db.namespace']), ''), NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '')) AS peer, NULLIF(trim(s.span_attrs['db.system.name']), '') AS technology, NULLIF(s.target_environment, '') AS environment, s.status_code, s.duration_ns, CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(s.span_attrs['server.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(s.span_attrs['server.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['server.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(s.span_attrs['server.port']) END AS endpoint, CASE WHEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') IS NULL THEN NULL WHEN NOT regexp_full_match(COALESCE(trim(s.span_attrs['network.peer.port']), ''), '[0-9]{1,5}') THEN NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') WHEN contains(NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), ''), ':') THEN '[' || NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ']:' || trim(s.span_attrs['network.peer.port']) ELSE NULLIF(lower(regexp_replace(regexp_replace(trim(s.span_attrs['network.peer.address']), '^\[([^\]]*)\](:[0-9]+)?$', '\1'), '^([^:]*):[0-9]+$', '\1')), '') || ':' || trim(s.span_attrs['network.peer.port']) END AS network_peer, lower(NULLIF(trim(s.span_attrs['network.transport']), '')) AS transport, NULLIF(concat_ws('/', lower(NULLIF(trim(s.span_attrs['network.protocol.name']), '')), NULLIF(trim(s.span_attrs['network.protocol.version']), '')), '') AS protocol, COALESCE(NULLIF(trim(s.span_attrs['db.namespace']), ''), NULLIF(trim(s.span_attrs['db.name']), '')) AS db_name, COALESCE(NULLIF(trim(s.span_attrs['db.instance.id']), ''), NULLIF(trim(s.span_attrs['oracle.db.instance.name']), ''), NULLIF(trim(s.span_attrs['db.mssql.instance_name']), ''), NULLIF(trim(s.span_attrs['elasticsearch.node.name']), ''), NULLIF(trim(s.span_attrs['db.elasticsearch.node.name']), ''), NULLIF(trim(s.span_attrs['cassandra.coordinator.id']), ''), NULLIF(trim(s.span_attrs['db.cassandra.coordinator.id']), '')) AS db_instance FROM spans s WHERE upper(s.span_kind) = 'CLIENT' AND s.service_name <> '' AND s.service_name NOT IN ($1, $2, $3) AND s.ts_ns >= CAST($4 AS BIGINT) AND s.ts_ns < CAST($5 AS BIGINT) AND s.target_environment IN ($7) AND NOT EXISTS (SELECT 1 FROM spans ch WHERE ch.trace_id = s.trace_id AND ch.parent_span_id = s.span_id AND ch.ts_ns >= CAST($6 AS BIGINT))) AS k WHERE k.peer IS NOT NULL GROUP BY 1, 2 ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:runs_sql(&open)
SELECT s.experiment_id AS id, any_value(s.experiment_name) AS experiment, any_value(s.target_system) AS system, any_value(s.target_environment) AS environment, MIN(s.ts_ns) AS started_ns, any_value(lower(coalesce(s.outcome_status, l.log_attrs['status']))) AS status, false AS manual FROM run_roots s LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= 1774900000000000000
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS l ON s.experiment_id = l.experiment_id WHERE s.experiment_id IS NOT NULL AND s.experiment_name IS NOT NULL AND s.ts_ns >= 1774900000000000000 AND s.ts_ns < 1774986400000000000 GROUP BY s.experiment_id UNION ALL SELECT m.id, m.experiment_name, m.target_system, m.target_environment, m.executed_at_ns, m.outcome_status, true FROM manual_experiments m WHERE m.status = 'verified' AND m.outcome_status != 'inconclusive' AND m.executed_at_ns >= 1774900000000000000 AND m.executed_at_ns < 1774986400000000000;

-- tumult-api/src/handlers/starmap.rs:runs_sql(&prod)
SELECT s.experiment_id AS id, any_value(s.experiment_name) AS experiment, any_value(s.target_system) AS system, any_value(s.target_environment) AS environment, MIN(s.ts_ns) AS started_ns, any_value(lower(coalesce(s.outcome_status, l.log_attrs['status']))) AS status, false AS manual FROM run_roots s LEFT JOIN (SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
WHERE
    body = 'experiment.completed'
    AND ts_ns >= 1774900000000000000
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1) AS l ON s.experiment_id = l.experiment_id WHERE s.experiment_id IS NOT NULL AND s.experiment_name IS NOT NULL AND s.ts_ns >= 1774900000000000000 AND s.ts_ns < 1774986400000000000 AND s.target_environment IN ($1) GROUP BY s.experiment_id UNION ALL SELECT m.id, m.experiment_name, m.target_system, m.target_environment, m.executed_at_ns, m.outcome_status, true FROM manual_experiments m WHERE m.status = 'verified' AND m.outcome_status != 'inconclusive' AND m.executed_at_ns >= 1774900000000000000 AND m.executed_at_ns < 1774986400000000000 AND m.target_environment IN ($2);

-- tumult-api/src/handlers/starmap.rs:capped_sql(crate::sql::EVIDENCE_EDGES, 5_000)
SELECT DISTINCT src, rel, dst FROM graph_edges WHERE rel IN ('evidences', 'maps_to_compliance') ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(crate::sql::DEPENDS_ON_EDGES, 5_000)
SELECT DISTINCT src, dst FROM graph_edges WHERE rel = 'depends_on' ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:manual_refs_sql(&prod)
SELECT m.id AS id, unnest(m.framework_refs) AS reference FROM manual_experiments m WHERE m.status = 'verified' AND m.executed_at_ns >= 1774900000000000000 AND m.executed_at_ns < 1774986400000000000 AND m.target_environment IN ($1);

-- tumult-api/src/handlers/starmap.rs:capped_sql(&nodes_of_kind_sql("compliance_article"), 5_000)
SELECT id, label FROM graph_nodes WHERE kind = 'compliance_article' ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&nodes_of_kind_sql("coverage_gap"), 5_000)
SELECT id, label FROM graph_nodes WHERE kind = 'coverage_gap' ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:deployments_sql(&open)
SELECT json_extract_string(description, CAST($1 AS VARCHAR)) AS namespace, json_extract_string(description, CAST($2 AS VARCHAR)) AS name, environment, liveness FROM entities_current WHERE entity_type = CAST($3 AS VARCHAR) AND last_received_ns >= CAST($4 AS BIGINT);

-- tumult-api/src/handlers/starmap.rs:deployments_sql(&prod)
SELECT json_extract_string(description, CAST($1 AS VARCHAR)) AS namespace, json_extract_string(description, CAST($2 AS VARCHAR)) AS name, environment, liveness FROM entities_current WHERE entity_type = CAST($3 AS VARCHAR) AND last_received_ns >= CAST($4 AS BIGINT) AND environment IN ($5);

-- tumult-api/src/handlers/starmap.rs:capped_sql(&hosts_sql(&open).sql, 5_000)
SELECT entity_id[CAST($1 AS VARCHAR)] AS id, json_extract_string(description, CAST($2 AS VARCHAR)) AS name, environment, liveness, CAST(description AS VARCHAR) AS description FROM entities_current WHERE entity_type = CAST($3 AS VARCHAR) AND last_received_ns >= CAST($4 AS BIGINT) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&hosts_sql(&prod).sql, 5_000)
SELECT entity_id[CAST($1 AS VARCHAR)] AS id, json_extract_string(description, CAST($2 AS VARCHAR)) AS name, environment, liveness, CAST(description AS VARCHAR) AS description FROM entities_current WHERE entity_type = CAST($3 AS VARCHAR) AND last_received_ns >= CAST($4 AS BIGINT) AND environment IN ($5) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&objects_sql(&open).sql, 5_000)
SELECT entity_type, entity_key, environment, liveness, entity_id[CAST($1 AS VARCHAR)] AS pod_uid, CAST(description AS VARCHAR) AS description FROM entities_current WHERE NOT (entity_type = CAST($2 AS VARCHAR) AND COALESCE(entity_id[CAST($3 AS VARCHAR)], '') <> '') AND NOT (entity_type = CAST($4 AS VARCHAR) AND COALESCE(json_extract_string(description, CAST($5 AS VARCHAR)), '') <> '' AND COALESCE(json_extract_string(description, CAST($6 AS VARCHAR)), '') <> '') AND last_received_ns >= CAST($7 AS BIGINT) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&objects_sql(&prod).sql, 5_000)
SELECT entity_type, entity_key, environment, liveness, entity_id[CAST($1 AS VARCHAR)] AS pod_uid, CAST(description AS VARCHAR) AS description FROM entities_current WHERE NOT (entity_type = CAST($2 AS VARCHAR) AND COALESCE(entity_id[CAST($3 AS VARCHAR)], '') <> '') AND NOT (entity_type = CAST($4 AS VARCHAR) AND COALESCE(json_extract_string(description, CAST($5 AS VARCHAR)), '') <> '' AND COALESCE(json_extract_string(description, CAST($6 AS VARCHAR)), '') <> '') AND last_received_ns >= CAST($7 AS BIGINT) AND environment IN ($8) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&service_hosts_sql(&open).sql, 5_000)
SELECT DISTINCT service_name AS service, resource_attrs[CAST($1 AS VARCHAR)] AS host_id FROM spans WHERE ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT) AND service_name <> '' AND span_name <> CAST($4 AS VARCHAR) AND resource_attrs[CAST($1 AS VARCHAR)] <> '' ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&service_hosts_sql(&prod).sql, 5_000)
SELECT DISTINCT service_name AS service, resource_attrs[CAST($1 AS VARCHAR)] AS host_id FROM spans WHERE ts_ns >= CAST($2 AS BIGINT) AND ts_ns < CAST($3 AS BIGINT) AND service_name <> '' AND span_name <> CAST($4 AS VARCHAR) AND resource_attrs[CAST($1 AS VARCHAR)] <> '' AND target_environment IN ($5) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&outside_services_sql(&prod).sql, 5_000)
SELECT service, environment, source, first_seen_ns, last_seen_ns, confirmed_ns, calls_per_s, error_share, p99_ns FROM outside_services WHERE last_seen_ns >= CAST($1 AS BIGINT) AND environment IN ($2) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/starmap.rs:capped_sql(&outside_calls_sql(&prod).sql, 5_000)
SELECT client, server, server_kind, environment, source, first_seen_ns, last_seen_ns, confirmed_ns, calls_per_s, error_share, p99_ns FROM outside_calls WHERE last_seen_ns >= CAST($1 AS BIGINT) AND environment IN ($2) ORDER BY ALL LIMIT 5001;

-- tumult-api/src/handlers/topology.rs:service_nodes_sql(&window)
SELECT 'svc:' || replace(replace(replace(service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS id, service_name AS name, 'service' AS type, COUNT(*) AS runs, COUNT(*) FILTER (WHERE status_code = 'Error') AS errors, AVG(duration_ns) AS avg_duration_ns FROM spans WHERE service_name <> '' AND ts_ns >= 1774900000000000000 AND ts_ns < 1774986400000000000 AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($1)) GROUP BY 1, 2;

-- tumult-api/src/handlers/topology.rs:target_nodes_sql(&window)
SELECT CASE WHEN CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END IS NOT NULL THEN 'cmp:' || CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END || '/' || replace(replace(replace(COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')), '%', '%25'), '/', '%2F'), '|', '%7C') || '/' || replace(replace(replace(CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END, '%', '%25'), '/', '%2F'), '|', '%7C') ELSE 'sys:' || CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END || '/' || replace(replace(replace(COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')), '%', '%25'), '/', '%2F'), '|', '%7C') END AS id, COALESCE(CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END, COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], ''))) AS name, 'target' AS type, COUNT(*) AS runs, COUNT(*) FILTER (WHERE status_code = 'Error') AS errors, AVG(duration_ns) AS avg_duration_ns FROM spans WHERE COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')) IS NOT NULL AND ts_ns >= 1774900000000000000 AND ts_ns < 1774986400000000000 AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($1)) GROUP BY 1, 2;

-- tumult-api/src/handlers/topology.rs:service_edges_sql(&cwindow)
SELECT 'svc:' || replace(replace(replace(p.service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS from_id, 'svc:' || replace(replace(replace(c.service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS to_id, COUNT(*) AS weight FROM spans c JOIN spans p ON c.parent_span_id = p.span_id WHERE (p.service_name <> c.service_name OR p.span_name <> c.span_name) AND c.ts_ns >= 1774900000000000000 AND c.ts_ns < 1774986400000000000 AND p.ts_ns >= 1774896400000000000 AND p.ts_ns < 1774986400000000000 AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = c.trace_id AND se.target_environment IN ($1)) GROUP BY 1, 2;

-- tumult-api/src/handlers/topology.rs:target_edges_sql(&window)
SELECT 'svc:' || replace(replace(replace(service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS from_id, CASE WHEN CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END IS NOT NULL THEN 'cmp:' || CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END || '/' || replace(replace(replace(COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')), '%', '%25'), '/', '%2F'), '|', '%7C') || '/' || replace(replace(replace(CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END, '%', '%25'), '/', '%2F'), '|', '%7C') ELSE 'sys:' || CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END || '/' || replace(replace(replace(COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')), '%', '%25'), '/', '%2F'), '|', '%7C') END AS to_id, COUNT(*) AS weight FROM spans WHERE COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')) IS NOT NULL AND service_name <> '' AND ts_ns >= 1774900000000000000 AND ts_ns < 1774986400000000000 AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($1)) GROUP BY 1, 2;

-- tumult-api/src/handlers/topology.rs:service_edges_sql(&copen)
SELECT 'svc:' || replace(replace(replace(p.service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS from_id, 'svc:' || replace(replace(replace(c.service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS to_id, COUNT(*) AS weight FROM spans c JOIN spans p ON c.parent_span_id = p.span_id WHERE (p.service_name <> c.service_name OR p.span_name <> c.span_name) AND c.ts_ns >= 1774900000000000000 AND c.ts_ns < 1774986400000000000 AND p.ts_ns >= 1774896400000000000 AND p.ts_ns < 1774986400000000000 GROUP BY 1, 2;

-- tumult-api/src/handlers/topology.rs:target_nodes_sql(&open)
SELECT CASE WHEN CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END IS NOT NULL THEN 'cmp:' || CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END || '/' || replace(replace(replace(COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')), '%', '%25'), '/', '%2F'), '|', '%7C') || '/' || replace(replace(replace(CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END, '%', '%25'), '/', '%2F'), '|', '%7C') ELSE 'sys:' || CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END || '/' || replace(replace(replace(COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')), '%', '%25'), '/', '%2F'), '|', '%7C') END AS id, COALESCE(CASE WHEN NULLIF(target_system, '') IS NOT NULL THEN NULLIF(resource_attrs['resilience.target.component'], '') END, COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], ''))) AS name, 'target' AS type, COUNT(*) AS runs, COUNT(*) FILTER (WHERE status_code = 'Error') AS errors, AVG(duration_ns) AS avg_duration_ns FROM spans WHERE COALESCE(NULLIF(target_system, ''), NULLIF(span_attrs['resilience.target.name'], '')) IS NOT NULL AND ts_ns >= 1774900000000000000 AND ts_ns < 1774986400000000000 GROUP BY 1, 2;

-- tumult-api/src/handlers/traces.rs:list(&TracesParams::default(), &[], None)
SELECT t.trace_id, t.started_ns, t.duration_ns, t.span_count, t.error_count, COALESCE(r.span_name, t.first_span) AS root_name, COALESCE(r.service_name, t.first_service) AS service_name, t.experiment_id, t.experiment_name, lower(coalesce(t.outcome_status, l.log_attrs['status'])) AS status FROM (SELECT trace_id, MIN(ts_ns) AS started_ns, MAX(ts_ns + duration_ns) - MIN(ts_ns) AS duration_ns, COUNT(*) AS span_count, COUNT(*) FILTER (WHERE status_code = 'Error') AS error_count, MAX(experiment_id) AS experiment_id, MAX(experiment_name) AS experiment_name, MAX(outcome_status) AS outcome_status, arg_min(span_name, ts_ns) AS first_span, arg_min(service_name, ts_ns) AS first_service FROM "spans" GROUP BY "trace_id") AS "t" LEFT JOIN (SELECT trace_id, span_name, service_name, ROW_NUMBER() OVER (PARTITION BY trace_id ORDER BY ts_ns) AS rn FROM "spans" WHERE "parent_span_id" IS NULL) AS "r" ON r.trace_id = t.trace_id AND r.rn = 1 LEFT JOIN "run_completions" AS "l" ON t.experiment_id = l.experiment_id ORDER BY "t"."started_ns" DESC LIMIT $1;

-- tumult-api/src/handlers/traces.rs:list(&every_filter, &prod, Some(cur))
SELECT t.trace_id, t.started_ns, t.duration_ns, t.span_count, t.error_count, COALESCE(r.span_name, t.first_span) AS root_name, COALESCE(r.service_name, t.first_service) AS service_name, t.experiment_id, t.experiment_name, lower(coalesce(t.outcome_status, l.log_attrs['status'])) AS status FROM (SELECT trace_id, MIN(ts_ns) AS started_ns, MAX(ts_ns + duration_ns) - MIN(ts_ns) AS duration_ns, COUNT(*) AS span_count, COUNT(*) FILTER (WHERE status_code = 'Error') AS error_count, MAX(experiment_id) AS experiment_id, MAX(experiment_name) AS experiment_name, MAX(outcome_status) AS outcome_status, arg_min(span_name, ts_ns) AS first_span, arg_min(service_name, ts_ns) AS first_service FROM "spans" WHERE "ts_ns" >= $1 AND "ts_ns" < $2 GROUP BY "trace_id") AS "t" LEFT JOIN (SELECT trace_id, span_name, service_name, ROW_NUMBER() OVER (PARTITION BY trace_id ORDER BY ts_ns) AS rn FROM "spans" WHERE "parent_span_id" IS NULL) AS "r" ON r.trace_id = t.trace_id AND r.rn = 1 LEFT JOIN "run_completions" AS "l" ON t.experiment_id = l.experiment_id WHERE (EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = t.trace_id AND se.target_environment IN ($3))) AND EXISTS(SELECT 1 FROM "spans" AS "sx" WHERE "sx"."trace_id" = "t"."trace_id" AND "sx"."service_name" = $4) AND "t"."duration_ns" >= $5 AND (lower(coalesce(t.outcome_status, l.log_attrs['status'])) = $6) ORDER BY "t"."started_ns" DESC LIMIT $7;

-- tumult-api/src/handlers/traces.rs:list(&attrs, &[], None)
SELECT t.trace_id, t.started_ns, t.duration_ns, t.span_count, t.error_count, COALESCE(r.span_name, t.first_span) AS root_name, COALESCE(r.service_name, t.first_service) AS service_name, t.experiment_id, t.experiment_name, lower(coalesce(t.outcome_status, l.log_attrs['status'])) AS status FROM (SELECT trace_id, MIN(ts_ns) AS started_ns, MAX(ts_ns + duration_ns) - MIN(ts_ns) AS duration_ns, COUNT(*) AS span_count, COUNT(*) FILTER (WHERE status_code = 'Error') AS error_count, MAX(experiment_id) AS experiment_id, MAX(experiment_name) AS experiment_name, MAX(outcome_status) AS outcome_status, arg_min(span_name, ts_ns) AS first_span, arg_min(service_name, ts_ns) AS first_service FROM "spans" GROUP BY "trace_id") AS "t" LEFT JOIN (SELECT trace_id, span_name, service_name, ROW_NUMBER() OVER (PARTITION BY trace_id ORDER BY ts_ns) AS rn FROM "spans" WHERE "parent_span_id" IS NULL) AS "r" ON r.trace_id = t.trace_id AND r.rn = 1 LEFT JOIN "run_completions" AS "l" ON t.experiment_id = l.experiment_id WHERE EXISTS(SELECT 1 FROM "spans" AS "sx" WHERE "sx"."trace_id" = "t"."trace_id" AND (map_extract_value(sx.span_attrs, $1) = $2 OR map_extract_value(sx.resource_attrs, $3) = $4)) AND (NOT EXISTS(SELECT 1 FROM "spans" AS "sx" WHERE "sx"."trace_id" = "t"."trace_id" AND (map_extract_value(sx.span_attrs, $5) = $6 OR map_extract_value(sx.resource_attrs, $7) = $8))) ORDER BY "t"."started_ns" DESC LIMIT $9;

-- tumult-api/src/handlers/traces.rs:durations(&[], None)
SELECT trace_id, ts_ns, duration_ns / 1000000.0 AS duration_ms FROM "spans" WHERE "parent_span_id" IS NULL ORDER BY "ts_ns" ASC LIMIT $1;

-- tumult-api/src/handlers/traces.rs:durations(&prod, Some(cur))
SELECT trace_id, ts_ns, duration_ns / 1000000.0 AS duration_ms FROM "spans" WHERE "parent_span_id" IS NULL AND (EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($1))) AND "ts_ns" >= $2 AND "ts_ns" < $3 ORDER BY "ts_ns" ASC LIMIT $4;

-- tumult-api/src/handlers/traces.rs:quantiles(&prod, Some(cur))
SELECT quantile_cont(duration_ns, 0.5) / 1000000.0 AS p50, quantile_cont(duration_ns, 0.95) / 1000000.0 AS p95, quantile_cont(duration_ns, 0.99) / 1000000.0 AS p99 FROM "spans" WHERE "parent_span_id" IS NULL AND (EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($1))) AND "ts_ns" >= $2 AND "ts_ns" < $3;

-- tumult-api/src/handlers/traces.rs:trace_spans_sql("trace-1", &[])
SELECT ts_ns, trace_id, span_id, parent_span_id, span_name, span_kind, duration_ns, status_code, status_message, service_name, experiment_id, experiment_name, fault_type, fault_subtype, span_attrs, events FROM spans WHERE trace_id = $1 ORDER BY ts_ns LIMIT 2000;

-- tumult-api/src/handlers/traces.rs:trace_spans_sql("trace-1", &prod)
SELECT ts_ns, trace_id, span_id, parent_span_id, span_name, span_kind, duration_ns, status_code, status_message, service_name, experiment_id, experiment_name, fault_type, fault_subtype, span_attrs, events FROM spans WHERE trace_id = $1 AND EXISTS (SELECT 1 FROM spans se WHERE se.trace_id = spans.trace_id AND se.target_environment IN ($2)) ORDER BY ts_ns LIMIT 2000;

-- tumult-api/src/handlers/traces.rs:trace_logs_sql("trace-1")
SELECT ts_ns, severity_text, body, trace_id, span_id, log_attrs FROM logs WHERE trace_id = $1 ORDER BY ts_ns LIMIT 1000;

-- tumult-api/src/runs/control.rs:haltable_sql(&[])
SELECT id FROM runs WHERE state IN ($1, $2, $3, $4, $5);

-- tumult-api/src/runs/control.rs:haltable_sql(&["prod".to_string()])
SELECT r.id FROM runs r LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE r.state IN ($1, $2, $3, $4, $5) AND (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($6));

-- tumult-api/src/runs/read.rs:list(&[])
SELECT r.*, g.name AS definition_name, COALESCE((SELECT q.requested_by FROM approval_requests q WHERE q.run_id = r.id), (SELECT arg_min(a.actor, a.at_ns) FROM run_audit a WHERE a.run_id = r.id AND a.event IN ('requested', 'enqueued'))) AS requested_by FROM "runs" AS "r" LEFT JOIN "run_registry" AS "g" ON g.id = r.registry_id WHERE "r"."state" = $1 AND "r"."gameday_id" = $2 ORDER BY "r"."queued_at_ns" DESC LIMIT $3;

-- tumult-api/src/runs/read.rs:list(&prod)
SELECT r.*, g.name AS definition_name, COALESCE((SELECT q.requested_by FROM approval_requests q WHERE q.run_id = r.id), (SELECT arg_min(a.actor, a.at_ns) FROM run_audit a WHERE a.run_id = r.id AND a.event IN ('requested', 'enqueued'))) AS requested_by FROM "runs" AS "r" LEFT JOIN "run_registry" AS "g" ON g.id = r.registry_id LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) AS "e" ON e.experiment_id = r.experiment_id WHERE (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($1)) AND "r"."state" = $2 AND "r"."gameday_id" = $3 ORDER BY "r"."queued_at_ns" DESC LIMIT $4;

-- tumult-api/src/runs/read.rs:run_sql("run-1", &prod)
SELECT r.*, g.name AS definition_name FROM runs r LEFT JOIN run_registry g ON g.id = r.registry_id LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE r.id = $1 AND (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($2));

-- tumult-api/src/runs/read.rs:run_id_sql("run-1", &prod)
SELECT r.id FROM runs r LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id WHERE r.id = $1 AND (COALESCE((SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') THEN json_extract_string(r.params_json, '$.env') END), e.env) IN ($2));

-- tumult-api/src/sql_util.rs:run_outcome_where("incomplete", "s", "l", &mut Binds::new()).expect("an outcome")
SELECT count(*) AS n FROM run_roots AS s LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id WHERE lower(coalesce(s.outcome_status, l.log_attrs['status'])) IS NULL;

-- tumult-api/src/sql_util.rs:in_scopes(1, "target_environment")
SELECT count(*) AS n FROM run_roots WHERE ($1 IS NULL OR list_contains(from_json(CAST($1 AS VARCHAR), '["VARCHAR"]'), target_environment));

-- tumult-api/src/sql_util.rs:id_segment_sql("service_name")
SELECT replace(replace(replace(service_name, '%', '%25'), '/', '%2F'), '|', '%7C') AS id FROM spans;

-- tumult-api/src/sql_util.rs:env_segment_sql("target_environment")
SELECT CASE WHEN target_environment IS NULL OR target_environment = '' THEN '-' WHEN target_environment = '-' THEN '%2D' ELSE replace(replace(replace(target_environment, '%', '%25'), '/', '%2F'), '|', '%7C') END AS env FROM spans;

-- tumult-api/src/sql_util.rs:attr_wheres(Some("k=v"), Some("a=b"), ("log_attrs", "resource_attrs"), &mut Binds::new()).expect("valid filters").join(" AND ")
SELECT count(*) AS n FROM logs WHERE (map_extract_value(log_attrs, $1) = $2 OR map_extract_value(resource_attrs, $1) = $2) AND NOT (COALESCE(map_extract_value(log_attrs, $3) = $4, false) OR COALESCE(map_extract_value(resource_attrs, $3) = $4, false));
