//! The statements of the SLI proposer (`slo_suggest.rs`).

use tumult_core::slo::{SERVER_ERROR_STATUS, SPAN_THRESHOLDS_MS};

use crate::bind::{Binds, Bound};
use crate::scope;

/// Nanoseconds in a day: `ts_ns // DAY_NS` is the UTC day of a time, as
/// days since the Unix epoch.
const DAY_NS: i64 = 86_400_000_000_000;

const NS_PER_MS: i64 = 1_000_000;

/// The HTTP status code in the attributes `map`: the `OpenTelemetry` key,
/// then its older name. NULL when neither holds a whole number.
fn http_status(map: &str) -> String {
    format!(
        "TRY_CAST(coalesce(map_extract_value({map}, 'http.response.status_code'), \
         map_extract_value({map}, 'http.status_code')) AS INTEGER)"
    )
}

/// The entry spans of each service, environment and operation on each UTC
/// day from `from_ns` up to `to_ns`, of `service` when given and in `envs`
/// when any: `(service_name, environment, operation_name, day_no,
/// valid_events, available_events, with_http_status)`, then for each
/// threshold of `SPAN_THRESHOLDS_MS` the spans that took at most that
/// long. Ordered by service, environment, operation and day.
///
/// An entry span is of kind `Server` or `Consumer`; on a day when a
/// service has neither in an environment, its root spans are the entries,
/// but for the root of a Tumult run, which names its experiment. The
/// operation of a span is its `http.route`, else its name. An available
/// span has no error status, and no HTTP status of 500 or more. Every
/// value is bound.
pub(crate) fn span_traffic(
    (from_ns, to_ns): (i64, i64),
    service: Option<&str>,
    envs: &[String],
) -> Bound {
    let mut binds = Binds::new();
    let from = binds.text(&from_ns.to_string());
    let to = binds.text(&to_ns.to_string());
    let services: Vec<String> = service.map(str::to_string).into_iter().collect();
    let in_service = scope::and(scope::in_list("service_name", &services, &mut binds));
    let in_environment = scope::and(scope::in_list("target_environment", envs, &mut binds));
    let status = http_status("span_attrs");
    let within: String = SPAN_THRESHOLDS_MS
        .iter()
        .map(|ms| {
            format!(
                ", count(*) FILTER (WHERE duration_ns <= {}) AS within_{ms}_ms",
                i64::from(*ms) * NS_PER_MS
            )
        })
        .collect();
    let sql = format!(
        "WITH service_spans AS (SELECT service_name, target_environment AS environment, \
         ts_ns // {DAY_NS} AS day_no, span_kind IN ('Server', 'Consumer') AS entry_kind, \
         coalesce(parent_span_id, '') = '' AS is_root, experiment_id IS NOT NULL AS is_run, \
         coalesce(map_extract_value(span_attrs, 'http.route'), span_name) AS operation_name, \
         status_code, duration_ns, {status} AS http_status \
         FROM spans WHERE service_name <> '' \
         AND ts_ns >= CAST({from} AS BIGINT) AND ts_ns < CAST({to} AS BIGINT)\
         {in_service}{in_environment}), \
         day_spans AS (SELECT *, bool_or(entry_kind) OVER \
         (PARTITION BY service_name, environment, day_no) AS day_has_entry \
         FROM service_spans) \
         SELECT service_name, environment, operation_name, day_no, count(*) AS valid_events, \
         count(*) FILTER (WHERE status_code <> 'Error' \
         AND (http_status IS NULL OR http_status < {SERVER_ERROR_STATUS})) AS available_events, \
         count(http_status) AS with_http_status{within} \
         FROM day_spans WHERE entry_kind OR (NOT day_has_entry AND is_root AND NOT is_run) \
         GROUP BY service_name, environment, operation_name, day_no \
         ORDER BY service_name, environment, operation_name, day_no"
    );
    Bound { sql, binds }
}

/// The points of the request histogram `metric` from `from_ns` up to
/// `to_ns` that name a service and a route, of `service` when given and in
/// `envs` when any: `(service_name, environment, operation_name, day_no,
/// http_status, count, bucket_counts, explicit_bounds)`. The service is
/// the `service.name` of the resource of a point, its environment the one
/// [`scope::environment_of`] reads, and its operation its `http.route`.
/// Every value is bound.
pub(crate) fn histogram_points(
    metric: &str,
    (from_ns, to_ns): (i64, i64),
    service: Option<&str>,
    envs: &[String],
) -> Bound {
    let mut binds = Binds::new();
    let metric = binds.text(metric);
    let from = binds.text(&from_ns.to_string());
    let to = binds.text(&to_ns.to_string());
    let environment = scope::environment_of("metric_histograms", "attrs", &mut binds);
    let service_name = "map_extract_value(metric_histograms.resource_attrs, 'service.name')";
    let route = "map_extract_value(metric_histograms.attrs, 'http.route')";
    let services: Vec<String> = service.map(str::to_string).into_iter().collect();
    let in_service = scope::and(scope::in_list(service_name, &services, &mut binds));
    let in_environment = scope::and(scope::named_in(
        "metric_histograms",
        "attrs",
        envs,
        &mut binds,
    ));
    let status = http_status("metric_histograms.attrs");
    let sql = format!(
        "SELECT {service_name} AS service_name, {environment} AS environment, \
         {route} AS operation_name, ts_ns // {DAY_NS} AS day_no, {status} AS http_status, \
         count, bucket_counts, explicit_bounds FROM metric_histograms \
         WHERE metric_name = {metric} \
         AND ts_ns >= CAST({from} AS BIGINT) AND ts_ns < CAST({to} AS BIGINT) \
         AND coalesce({service_name}, '') <> '' AND {route} IS NOT NULL\
         {in_service}{in_environment} ORDER BY ts_ns"
    );
    Bound { sql, binds }
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    const DAY: (i64, i64) = (1_800_000_000_000_000_000, 1_800_086_400_000_000_000);
    let demo = ["demo".to_string()];
    tumult_test_utils::sql_statements![
        span_traffic(DAY, None, &[]),
        span_traffic(DAY, Some("demo-app"), &demo),
        histogram_points("http.server.request.duration", DAY, None, &[]),
        histogram_points("http.server.request.duration", DAY, Some("demo-app"), &demo),
    ]
}
