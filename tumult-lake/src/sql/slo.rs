//! The statements of the service level objectives (`slo.rs`,
//! `slo_daily.rs`).

use tumult_core::slo::GoodEvents;

use crate::bind::{Binds, Bound};
use crate::scope;

/// Nanoseconds in a day: `ts_ns // DAY_NS` is the UTC day of a time, as
/// days since the Unix epoch.
pub(super) const DAY_NS: i64 = 86_400_000_000_000;

/// The newest version of an SLO: its number, its content hash and its
/// status.
pub(crate) const NEWEST_VERSION: &str = "SELECT version, content_hash, status \
    FROM slo_definitions WHERE slo_id = ? ORDER BY version DESC LIMIT 1";

pub(crate) const INSERT_VERSION: &str = "INSERT INTO slo_definitions (slo_id, version, \
    status, spec_json, content_hash, created_by, created_at_ns) \
    VALUES (?, ?, ?, ?, ?, ?, ?)";

/// Every version of an SLO, oldest first.
pub(crate) const VERSIONS: &str = "SELECT version, status, spec_json, created_by, \
    created_at_ns FROM slo_definitions WHERE slo_id = ? ORDER BY version";

/// The newest version of every SLO, by id.
pub(crate) const CURRENT: &str = "SELECT d.slo_id, d.version, d.status, d.spec_json, \
    d.created_by, d.created_at_ns FROM slo_definitions AS d \
    WHERE d.version = (SELECT max(n.version) FROM slo_definitions AS n \
    WHERE n.slo_id = d.slo_id) ORDER BY d.slo_id";

/// Keep what a run did to an SLO: the run, the SLO, the bad events, the
/// share of the budget burned, the downtime seen and projected, the RTS
/// 2024/1772 reading as JSON, and the test advice band of the SLO at the
/// start of the run.
pub(crate) const INSERT_RUN_IMPACT: &str = "INSERT INTO run_slo_impacts (experiment_id, \
    slo_id, bad_events, budget_burned, downtime_seen_s, projected_downtime_s, rts_json, \
    band_at_start) VALUES (?, ?, ?, ?, ?, ?, ?, ?)";

/// Keep a day of an SLO version in an environment, unless the lake holds
/// it: `$1` the SLO, `$2` its version, `$3` the day as days since the Unix
/// epoch, `$4` the environment or NULL, `$5` the good and `$6` the valid
/// events, `$7` when they were counted.
pub(crate) const INSERT_DAY: &str = "INSERT INTO slo_daily (slo_id, slo_version, as_of, \
    environment, good, valid, computed_at_ns) \
    SELECT CAST($1 AS VARCHAR), CAST($2 AS BIGINT), DATE '1970-01-01' + CAST($3 AS INTEGER), \
    CAST($4 AS VARCHAR), CAST($5 AS BIGINT), CAST($6 AS BIGINT), CAST($7 AS BIGINT) \
    WHERE NOT EXISTS (SELECT 1 FROM slo_daily WHERE slo_id = CAST($1 AS VARCHAR) \
    AND slo_version = CAST($2 AS BIGINT) \
    AND as_of = DATE '1970-01-01' + CAST($3 AS INTEGER) \
    AND environment IS NOT DISTINCT FROM CAST($4 AS VARCHAR))";

/// Take a new count of a day of an SLO version in an environment, when it
/// holds more valid events than the day the lake holds: the same `$1` to
/// `$7` as [`INSERT_DAY`]. A count with no more valid events changes
/// nothing, so a day never loses events when its spans are gone.
pub(crate) const RAISE_DAY: &str = "UPDATE slo_daily SET good = CAST($5 AS BIGINT), \
    valid = CAST($6 AS BIGINT), computed_at_ns = CAST($7 AS BIGINT) \
    WHERE slo_id = CAST($1 AS VARCHAR) AND slo_version = CAST($2 AS BIGINT) \
    AND as_of = DATE '1970-01-01' + CAST($3 AS INTEGER) \
    AND environment IS NOT DISTINCT FROM CAST($4 AS VARCHAR) \
    AND valid < CAST($6 AS BIGINT)";

/// The days of an SLO version in an environment, oldest first: `$1` the
/// SLO, `$2` its version, `$3` the environment or NULL, `$4` the first and
/// `$5` the last day, as days since the Unix epoch.
pub(crate) const DAYS: &str = "SELECT CAST(datediff('day', DATE '1970-01-01', as_of) AS BIGINT) \
    AS day_no, good, valid FROM slo_daily \
    WHERE slo_id = CAST($1 AS VARCHAR) AND slo_version = CAST($2 AS BIGINT) \
    AND environment IS NOT DISTINCT FROM CAST($3 AS VARCHAR) \
    AND as_of BETWEEN DATE '1970-01-01' + CAST($4 AS INTEGER) \
    AND DATE '1970-01-01' + CAST($5 AS INTEGER) \
    ORDER BY as_of";

/// The HTTP status code in the attributes `map`: the `OpenTelemetry` key,
/// then its older name. NULL when neither holds a whole number. The SLI
/// proposer (`slo_suggest.rs`) reads the status the same way.
pub(super) fn http_status(map: &str) -> String {
    format!(
        "TRY_CAST(coalesce(map_extract_value({map}, 'http.response.status_code'), \
         map_extract_value({map}, 'http.status_code')) AS INTEGER)"
    )
}

/// What makes an entry span good, with its bound values in `binds`.
fn good_span(good: &GoodEvents, binds: &mut Binds) -> String {
    match good {
        GoodEvents::Available {
            http_status_below: None,
        } => "status_code <> 'Error'".to_string(),
        GoodEvents::Available {
            http_status_below: Some(bound),
        } => format!(
            "status_code <> 'Error' AND (http_status IS NULL \
             OR http_status < CAST({} AS INTEGER))",
            binds.text(&bound.to_string())
        ),
        GoodEvents::FastEnough { threshold_ms } => format!(
            "duration_ns <= CAST({} AS BIGINT)",
            binds.text(&(i64::from(threshold_ms.get()) * 1_000_000).to_string())
        ),
    }
}

/// The good and the valid entry spans of `service` on each UTC day from
/// `from_ns` up to `to_ns`, with `environment` and `operations` when given:
/// `(day_no, good_events, valid_events)`, a day without entry spans left
/// out.
///
/// An entry span is of kind `Server` or `Consumer`; on a day when the
/// service has neither, its root spans are the entries. The operation of a
/// span is its `http.route`, else its name. Every value is bound.
pub(crate) fn span_days(
    service: &str,
    environment: Option<&str>,
    operations: &[String],
    (from_ns, to_ns): (i64, i64),
    good: &GoodEvents,
) -> Bound {
    let mut binds = Binds::new();
    let service = binds.text(service);
    let from = binds.text(&from_ns.to_string());
    let to = binds.text(&to_ns.to_string());
    let environments: Vec<String> = environment.map(str::to_string).into_iter().collect();
    let in_environment = scope::and(scope::in_list(
        "target_environment",
        &environments,
        &mut binds,
    ));
    let good = good_span(good, &mut binds);
    let in_operations = scope::and(scope::in_list("operation_name", operations, &mut binds));
    let status = http_status("span_attrs");
    let sql = format!(
        "WITH service_spans AS (SELECT ts_ns // {DAY_NS} AS day_no, \
         span_kind IN ('Server', 'Consumer') AS entry_kind, \
         coalesce(parent_span_id, '') = '' AS is_root, \
         coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, \
         status_code, duration_ns, {status} AS http_status \
         FROM spans WHERE service_name = {service} \
         AND ts_ns >= CAST({from} AS BIGINT) AND ts_ns < CAST({to} AS BIGINT)\
         {in_environment}), \
         day_spans AS (SELECT *, bool_or(entry_kind) OVER (PARTITION BY day_no) \
         AS day_has_entry FROM service_spans) \
         SELECT day_no, count(*) FILTER (WHERE {good}) AS good_events, \
         count(*) AS valid_events FROM day_spans WHERE (entry_kind OR (NOT day_has_entry AND is_root))\
         {in_operations} GROUP BY day_no ORDER BY day_no"
    );
    Bound { sql, binds }
}

/// The points of the request histogram `metric` of `service` from
/// `from_ns` up to `to_ns`, with `environment` and `operations` when
/// given: `(day_no, http_status, count, bucket_counts, explicit_bounds)`,
/// oldest first. The service is the `service.name` of the resource of a
/// point, its operation its `http.route`. Every value is bound.
pub(crate) fn histogram_points(
    metric: &str,
    service: &str,
    environment: Option<&str>,
    operations: &[String],
    (from_ns, to_ns): (i64, i64),
) -> Bound {
    let mut binds = Binds::new();
    let metric = binds.text(metric);
    let service = binds.text(service);
    let from = binds.text(&from_ns.to_string());
    let to = binds.text(&to_ns.to_string());
    let environments: Vec<String> = environment.map(str::to_string).into_iter().collect();
    let in_environment = scope::and(scope::named_in(
        "metric_histograms",
        "attrs",
        &environments,
        &mut binds,
    ));
    let in_operations = scope::and(scope::in_list(
        "map_extract_value(attrs, 'http.route')",
        operations,
        &mut binds,
    ));
    let status = http_status("attrs");
    let sql = format!(
        "SELECT ts_ns // {DAY_NS} AS day_no, {status} AS http_status, count, \
         bucket_counts, explicit_bounds FROM metric_histograms \
         WHERE metric_name = {metric} \
         AND map_extract_value(resource_attrs, 'service.name') = {service} \
         AND ts_ns >= CAST({from} AS BIGINT) AND ts_ns < CAST({to} AS BIGINT)\
         {in_environment}{in_operations} ORDER BY ts_ns"
    );
    Bound { sql, binds }
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use std::num::NonZeroU32;

    const DAY: (i64, i64) = (1_800_000_000_000_000_000, 1_800_086_400_000_000_000);
    let routes = ["GET /orders".to_string()];
    let below_500 = GoodEvents::Available {
        http_status_below: Some(500),
    };
    let not_failed = GoodEvents::Available {
        http_status_below: None,
    };
    let fast = GoodEvents::FastEnough {
        threshold_ms: NonZeroU32::new(300).expect("300 is above 0"),
    };
    tumult_test_utils::sql_statements![
        NEWEST_VERSION,
        INSERT_VERSION,
        VERSIONS,
        CURRENT,
        INSERT_RUN_IMPACT,
        INSERT_DAY,
        RAISE_DAY,
        DAYS,
        span_days("demo-app", Some("demo"), &routes, DAY, &below_500),
        span_days("demo-app", None, &[], DAY, &not_failed),
        span_days("demo-app", None, &[], DAY, &fast),
        histogram_points(
            "http.server.request.duration",
            "demo-app",
            Some("demo"),
            &routes,
            DAY
        ),
        histogram_points("http.server.request.duration", "demo-app", None, &[], DAY),
    ]
}
