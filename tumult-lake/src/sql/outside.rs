//! The statements of what the connectors read from other tools
//! (`outside.rs`).
//!
//! A read brings thousands of facts, so each statement takes them all at
//! once, as one JSON list. The source is `$1` and the environment `$2`.

use crate::schema::{run_completion_join_sql, run_outcome_sql};

/// The services of the JSON list `$3`, seen in the window that ends at `$4`
/// and read at `$5`: the ones the lake knows get the numbers of this window,
/// unless it holds those of a later one.
pub(crate) const UPDATE_SERVICES: &str = "
UPDATE outside_services AS o SET
    remote_id = f.remote_id,
    calls_per_s = f.calls_per_s,
    error_share = f.error_share,
    p99_ns = f.p99_ns,
    last_seen_ns = CAST($4 AS BIGINT),
    confirmed_ns = greatest(o.confirmed_ns, CAST($5 AS BIGINT))
FROM (
    SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
        \"service\": \"VARCHAR\", \"remote_id\": \"VARCHAR\", \"calls_per_s\": \"DOUBLE\",
        \"error_share\": \"DOUBLE\", \"p99_ns\": \"DOUBLE\"
    }]'), recursive := true)
) AS f
WHERE
    o.source = CAST($1 AS VARCHAR)
    AND o.environment = CAST($2 AS VARCHAR)
    AND o.service = f.service
    AND o.last_seen_ns <= CAST($4 AS BIGINT)
";

/// [`UPDATE_SERVICES`] for the services the lake does not know.
pub(crate) const INSERT_SERVICES: &str = "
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
        \"service\": \"VARCHAR\", \"remote_id\": \"VARCHAR\", \"calls_per_s\": \"DOUBLE\",
        \"error_share\": \"DOUBLE\", \"p99_ns\": \"DOUBLE\"
    }]'), recursive := true)
) AS f
WHERE NOT EXISTS (
    SELECT 1 FROM outside_services AS o
    WHERE
        o.source = CAST($1 AS VARCHAR)
        AND o.environment = CAST($2 AS VARCHAR)
        AND o.service = f.service
)
";

/// Take away the services last seen before `$3`, and all but the `$4` seen
/// last.
pub(crate) const PRUNE_SERVICES: &str = "
DELETE FROM outside_services
WHERE rowid IN (
    SELECT o.rowid FROM outside_services AS o
    WHERE o.source = CAST($1 AS VARCHAR) AND o.environment = CAST($2 AS VARCHAR)
    QUALIFY
        o.last_seen_ns < CAST($3 AS BIGINT)
        OR row_number() OVER (
            ORDER BY o.last_seen_ns DESC, o.calls_per_s DESC NULLS LAST, o.service ASC
        ) > CAST($4 AS BIGINT)
)
";

/// [`UPDATE_SERVICES`] for the calls between two services.
pub(crate) const UPDATE_CALLS: &str = "
UPDATE outside_calls AS o SET
    server_kind = f.server_kind,
    calls_per_s = f.calls_per_s,
    error_share = f.error_share,
    p99_ns = f.p99_ns,
    last_seen_ns = CAST($4 AS BIGINT),
    confirmed_ns = greatest(o.confirmed_ns, CAST($5 AS BIGINT))
FROM (
    SELECT unnest(from_json(CAST($3 AS VARCHAR), '[{
        \"client\": \"VARCHAR\", \"server\": \"VARCHAR\", \"server_kind\": \"VARCHAR\",
        \"calls_per_s\": \"DOUBLE\", \"error_share\": \"DOUBLE\", \"p99_ns\": \"DOUBLE\"
    }]'), recursive := true)
) AS f
WHERE
    o.source = CAST($1 AS VARCHAR)
    AND o.environment = CAST($2 AS VARCHAR)
    AND o.client = f.client
    AND o.server = f.server
    AND o.last_seen_ns <= CAST($4 AS BIGINT)
";

/// [`INSERT_SERVICES`] for the calls between two services.
pub(crate) const INSERT_CALLS: &str = "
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
        \"client\": \"VARCHAR\", \"server\": \"VARCHAR\", \"server_kind\": \"VARCHAR\",
        \"calls_per_s\": \"DOUBLE\", \"error_share\": \"DOUBLE\", \"p99_ns\": \"DOUBLE\"
    }]'), recursive := true)
) AS f
WHERE NOT EXISTS (
    SELECT 1 FROM outside_calls AS o
    WHERE
        o.source = CAST($1 AS VARCHAR)
        AND o.environment = CAST($2 AS VARCHAR)
        AND o.client = f.client
        AND o.server = f.server
)
";

/// [`PRUNE_SERVICES`] for the calls between two services.
pub(crate) const PRUNE_CALLS: &str = "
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
)
";

/// The hours of the JSON list `$3`, read at `$4`, that the lake does not
/// hold: at most `$5` rows of one source for one UTC day, those the lake
/// holds of that day counted.
pub(crate) const INSERT_HOURS: &str = "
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
            \"service\": \"VARCHAR\", \"series\": \"VARCHAR\", \"hour_ns\": \"BIGINT\",
            \"low\": \"DOUBLE\", \"mean\": \"DOUBLE\", \"high\": \"DOUBLE\", \"points\": \"BIGINT\"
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
    ) + coalesce(h.rows_held, 0) <= CAST($5 AS BIGINT)
";

/// Take away the hours of the source `$1` before `$2`.
pub(crate) const PRUNE_HOURS: &str =
    "DELETE FROM outside_series_hourly WHERE source = $1 AND hour_ns < $2";

/// The alert that the connector `$1` found open at `$2` in a tool of the
/// kind `$3`: the row of it, whoever told of it first. The tool keeps the
/// start to the millisecond, and a message says it to the nanosecond, so a
/// start in the millisecond from `$4` is the same one. A row that a message
/// changed after `$2` stays as it is.
pub(crate) const CONFIRM_ALERT: &str = "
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
    AND coalesce(confirmed_ns, 0) <= $2
";

/// How many rows the alert of the environment `$1` with the fingerprint
/// `$2` and the start `$3`, to the millisecond, has.
pub(crate) const KNOWN_ALERT: &str = "
SELECT count(*) FROM alert_events
WHERE
    started_at_ns BETWEEN $3 AND $3 + 999999
    AND environment = $1
    AND fingerprint = $2
";

/// An alert that only a connector told of: it has no notice.
pub(crate) const INSERT_FOUND_ALERT: &str = "
INSERT INTO alert_events (
    id, source, environment, fingerprint, name, service, severity, summary,
    started_at_ns, resolved_at_ns, first_seen_ns, last_seen_ns, notices,
    sent_json, connector, confirmed_ns
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, 0, ?, ?, ?)
";

/// The alert with the start `$5`, to the millisecond, and the fingerprint
/// `$6` ended at `$4`, as the tool of the connector `$1` in the environment
/// `$2` said at `$3`. A row that a message changed after `$3` stays as it is.
pub(crate) const END_ALERT: &str = "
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
    AND confirmed_ns <= $3
";

/// The alerts of the connector `$1` in the environment `$2` that started at
/// `$4` or later and that its tool no longer lists at `$3` have ended. One
/// that a message told of after `$3` has not.
pub(crate) const END_ALERTS: &str = "
UPDATE alert_events SET
    resolved_at_ns = $3,
    last_seen_ns = CASE WHEN notices = 0 THEN $3 ELSE last_seen_ns END
WHERE
    connector = $1
    AND environment = $2
    AND resolved_at_ns IS NULL
    AND started_at_ns >= $4
    AND confirmed_ns < $3
    AND last_seen_ns < $3
";

/// How far each connector has read each feed.
pub(crate) const FEEDS: &str = "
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
ORDER BY connector ASC, environment ASC, feed ASC
";

pub(crate) const DELETE_FEED: &str =
    "DELETE FROM connector_feeds WHERE connector = $1 AND environment = $2 AND feed = $3";

pub(crate) const INSERT_FEED: &str = "
INSERT INTO connector_feeds (
    connector, environment, feed, read_to_ns, last_try_ns, last_good_ns,
    next_try_ns, failures, problem, note, facts
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
";

/// The connector `$1` told its tool of the run `$2` at `$3`.
pub(crate) const INSERT_SENT_RUN: &str = "
INSERT INTO connector_runs (connector, run_id, sent_at_ns)
SELECT
    CAST($1 AS VARCHAR),
    CAST($2 AS VARCHAR),
    CAST($3 AS BIGINT)
WHERE NOT EXISTS (
    SELECT 1 FROM connector_runs
    WHERE connector = CAST($1 AS VARCHAR) AND run_id = CAST($2 AS VARCHAR)
)
";

/// The names in the environment `$1` that Tumult has reason to follow, at
/// most `$3` of them: what a run tested or a source declares, then what
/// sent spans since `$2`.
pub(crate) const KNOWN_SERVICES: &str = "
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
LIMIT $3
";

/// The hours from `$2` up to `$3` in the environments of the JSON list `$1`,
/// and in every one when the list is empty, by series and hour.
pub(crate) const SERIES_HOURS: &str = "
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
        OR list_contains(from_json($1, '[\"VARCHAR\"]'), environment)
    )
ORDER BY environment ASC, service ASC, source ASC, series ASC, hour_ns ASC
";

/// The runs that touch the time from `$2` up to `$3` in the environments of
/// the JSON list `$1`, and in every named one when the list is empty, the one
/// that started first first. A run longer than a week is not found, and one
/// that is made up is left out.
pub(crate) const RUN_TIMES: &str = "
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
        OR list_contains(from_json($1, '[\"VARCHAR\"]'), target_environment)
    )
GROUP BY experiment_id
ORDER BY started_ns ASC, run_id ASC
";

/// The runs of the environment `$1` that ended since `$2` and that the
/// connector `$3` has not told its tool of, the one that ended first first,
/// at most `$4`. A run longer than a week is not found.
pub(crate) fn runs_to_send() -> String {
    format!(
        "
SELECT
    r.experiment_id AS run_id,
    any_value(r.experiment_name) AS title,
    any_value(r.target_system) AS target,
    any_value(coalesce(r.fault_type, r.plugin_name)) AS fault,
    any_value({status}) AS outcome,
    min(r.ts_ns) AS started_ns,
    max(r.ts_ns + r.duration_ns) AS ended_ns
FROM run_roots AS r {completions}
WHERE
    r.target_environment = CAST($1 AS VARCHAR)
    AND r.experiment_id IS NOT NULL
    AND r.ts_ns >= CAST($2 AS BIGINT) - 604800000000000
    AND r.ts_ns + r.duration_ns >= CAST($2 AS BIGINT)
    AND {status} IS NOT NULL
    AND coalesce(r.resource_attrs['tumult.synthetic'], '') <> 'true'
    AND NOT EXISTS (
        SELECT 1 FROM connector_runs AS sent
        WHERE sent.connector = CAST($3 AS VARCHAR) AND sent.run_id = r.experiment_id
    )
GROUP BY r.experiment_id
ORDER BY ended_ns ASC, run_id ASC
LIMIT $4
",
        status = run_outcome_sql("r", "l"),
        completions = run_completion_join_sql("r", "l", None),
    )
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        UPDATE_SERVICES,
        INSERT_SERVICES,
        PRUNE_SERVICES,
        UPDATE_CALLS,
        INSERT_CALLS,
        PRUNE_CALLS,
        INSERT_HOURS,
        PRUNE_HOURS,
        CONFIRM_ALERT,
        KNOWN_ALERT,
        INSERT_FOUND_ALERT,
        END_ALERT,
        END_ALERTS,
        FEEDS,
        DELETE_FEED,
        INSERT_FEED,
        INSERT_SENT_RUN,
        KNOWN_SERVICES,
        SERIES_HOURS,
        RUN_TIMES,
        runs_to_send(),
    ]
}
