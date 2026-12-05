//! Environment scopes on metric points and logs. A point or a log record
//! belongs to the environment it names: its own
//! `resilience.target.environment`, else the `deployment.environment.name`
//! of its resource, else the older `deployment.environment`. A reader with
//! scopes sees the points and the records of its environments and nothing
//! else. One that names no environment is only for a reader without scopes.

use std::collections::BTreeSet;

use crate::common::*;
use serde_json::Value;
use tumult_lake::{LogRow, MetricGaugeRow, MetricHistogramRow, MetricSumRow, SpanRow};

type Attrs = Vec<(String, String)>;

/// The trace of a run in staging.
const STAGING_TRACE: &str = "trace-staging-run";

/// The attribute `key` with the value `env`.
fn named(key: &str, env: &str) -> Attrs {
    vec![(key.to_string(), env.to_string())]
}

/// Its own `resilience.target.environment`.
fn own(env: &str) -> Attrs {
    named("resilience.target.environment", env)
}

/// The `deployment.environment.name` of a resource.
fn resource(env: &str) -> Attrs {
    named("deployment.environment.name", env)
}

/// The older `deployment.environment` of a resource.
fn older(env: &str) -> Attrs {
    named("deployment.environment", env)
}

/// A point of the counter `name` with `value` at `at`.
fn sum(name: &str, value: f64, at: i64, attrs: Attrs, resource_attrs: Attrs) -> MetricSumRow {
    MetricSumRow {
        ts_ns: at,
        metric_name: name.into(),
        value,
        attrs,
        resource_attrs,
        ..MetricSumRow::default()
    }
}

/// A run of an experiment that ended with `outcome`, as tumult counts it.
fn run_count(outcome: &str, at: i64, resource_attrs: Attrs) -> MetricSumRow {
    MetricSumRow {
        outcome_status: Some(outcome.into()),
        ..sum("tumult.experiments.total", 1.0, at, vec![], resource_attrs)
    }
}

/// A run that lasted `seconds`, as tumult records it.
fn run_duration(seconds: f64, at: i64, resource_attrs: Attrs) -> MetricHistogramRow {
    MetricHistogramRow {
        ts_ns: at,
        metric_name: "tumult.experiment.duration".into(),
        count: 1,
        sum: seconds,
        bucket_counts: vec![1],
        explicit_bounds: vec![],
        resource_attrs,
        ..MetricHistogramRow::default()
    }
}

/// A gauge point of the CPU at `at`.
fn cpu(value: f64, at: i64, resource_attrs: Attrs) -> MetricGaugeRow {
    MetricGaugeRow {
        ts_ns: at,
        metric_name: "cpu.usage".into(),
        value,
        resource_attrs,
        ..MetricGaugeRow::default()
    }
}

/// A log record with `body` at `at`.
fn log(
    body: &str,
    at: i64,
    trace: Option<&str>,
    log_attrs: Attrs,
    resource_attrs: Attrs,
) -> LogRow {
    LogRow {
        ts_ns: at,
        severity_text: "INFO".into(),
        body: body.into(),
        trace_id: trace.map(Into::into),
        service_name: "shop".into(),
        log_attrs,
        resource_attrs,
        ..LogRow::default()
    }
}

/// Points and logs of staging and of prod, two minutes ago, named in each
/// way a row can name its environment, and some that name none. One run in
/// staging has a trace that a log names.
fn store(w: &tumult_lake::Writer) -> Result<(), String> {
    let at = now_ns() - 120 * NS;
    let err = |e: tumult_lake::StoreError| e.to_string();
    w.insert_metric_sums(&[
        sum("orders.placed", 2.0, at, vec![], resource("staging")),
        sum("orders.placed", 30.0, at, vec![], resource("prod")),
        sum("orders.placed", 400.0, at, vec![], vec![]),
        sum("staging.older", 1.0, at, vec![], older("staging")),
        sum("prod.own", 1.0, at, own("prod"), resource("staging")),
        sum("unnamed.orders", 1.0, at, vec![], vec![]),
        run_count("success", at, resource("staging")),
        run_count("failure", at, resource("prod")),
        sum(
            "tumult.hypothesis.deviations.total",
            1.0,
            at,
            vec![],
            resource("prod"),
        ),
    ])
    .map_err(err)?;
    w.insert_metric_gauges(&[
        cpu(0.25, at, resource("staging")),
        cpu(0.75, at, resource("prod")),
    ])
    .map_err(err)?;
    w.insert_metric_histograms(&[
        run_duration(10.0, at, resource("staging")),
        run_duration(30.0, at, resource("prod")),
    ])
    .map_err(err)?;
    w.insert_logs(&[
        log("staging app log", at, None, vec![], resource("staging")),
        log("staging older log", at, None, vec![], older("staging")),
        log("prod app log", at, None, vec![], resource("prod")),
        log("prod own log", at, None, own("prod"), resource("staging")),
        log("unnamed log", at, None, vec![], vec![]),
        log("staging run log", at, Some(STAGING_TRACE), vec![], vec![]),
        log(
            "prod log in a staging run",
            at,
            Some(STAGING_TRACE),
            vec![],
            resource("prod"),
        ),
    ])
    .map_err(err)?;
    w.insert_spans(&[SpanRow {
        ts_ns: at,
        trace_id: STAGING_TRACE.into(),
        span_id: "staging-run-root".into(),
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        service_name: "tumult".into(),
        experiment_id: Some("staging-run".into()),
        experiment_name: Some("staging drill".into()),
        target_environment: Some("staging".into()),
        events: "[]".into(),
        ..SpanRow::default()
    }])
    .map_err(err)
}

/// The readers: one scoped to staging, one to prod, one to demo (where the
/// seeded runs are) and an admin without scopes.
struct Readers {
    staging: String,
    prod: String,
    demo: String,
    admin: String,
}

/// The test server with the rows of [`store`] and its readers.
async fn serve() -> (TestServer, Readers) {
    let srv = spawn_server().await;
    exec_write(&srv, store).await;
    let readers = Readers {
        staging: add_scoped_token(&srv, "staging-viewer", "viewer", &["staging"]).await,
        prod: add_scoped_token(&srv, "prod-viewer", "viewer", &["prod"]).await,
        demo: add_scoped_token(&srv, "demo-viewer", "viewer", &["demo"]).await,
        admin: add_scoped_token(&srv, "all-admin", "admin", &[]).await,
    };
    (srv, readers)
}

/// GET `path` as `token`, which must answer 200.
async fn read(srv: &TestServer, path: &str, token: &str) -> Value {
    let (status, body) = get_auth(&srv.base, path, token).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// The values of `key` in the rows of `body` under `list`.
fn texts(body: &Value, list: &str, key: &str) -> BTreeSet<String> {
    body[list]
        .as_array()
        .unwrap_or_else(|| panic!("no {list}: {body}"))
        .iter()
        .filter_map(|row| row[key].as_str().map(str::to_string))
        .collect()
}

/// A set of the names `names`.
fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

/// The names of the raw metrics `token` may see.
async fn catalog(srv: &TestServer, token: &str) -> BTreeSet<String> {
    texts(
        &read(srv, "/api/metrics/catalog", token).await,
        "metrics",
        "name",
    )
}

/// The status of a query of the raw metric `name` over the last hour, and
/// the sum of its values.
async fn query(srv: &TestServer, name: &str, token: &str) -> (u16, f64) {
    let path = format!("/api/metrics/query?name={name}&range=1h");
    let (status, body) = get_auth(&srv.base, &path, token).await;
    let total = body["series"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|series| series["points"].as_array().cloned().unwrap_or_default())
        .filter_map(|point| point["v"].as_f64())
        .sum();
    (status, total)
}

/// The values of the series of the metric definition `metric` over the
/// last hour that are not null.
async fn series(srv: &TestServer, metric: &str, token: &str) -> Vec<f64> {
    let path = format!("/api/timeseries?metric={metric}&range=1h");
    read(srv, &path, token).await["points"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|point| point["value"].as_f64())
        .collect()
}

/// The bodies of the logs `token` may see over the last day.
async fn logs(srv: &TestServer, token: &str) -> BTreeSet<String> {
    texts(
        &read(srv, "/api/logs?limit=1000", token).await,
        "logs",
        "body",
    )
}

/// How many logs the volume counts for `token` over the last day.
async fn volume(srv: &TestServer, token: &str) -> u64 {
    read(srv, "/api/logs/volume", token).await["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["count"].as_u64())
        .sum()
}

#[tokio::test]
async fn a_reader_scoped_to_staging_sees_the_raw_metrics_of_staging_and_never_those_of_prod() {
    let (srv, readers) = serve().await;

    assert_eq!(
        catalog(&srv, &readers.staging).await,
        set(&[
            "cpu.usage",
            "orders.placed",
            "staging.older",
            "tumult.experiment.duration",
            "tumult.experiments.total",
        ])
    );
    assert_eq!(
        catalog(&srv, &readers.prod).await,
        set(&[
            "cpu.usage",
            "orders.placed",
            "prod.own",
            "tumult.experiment.duration",
            "tumult.experiments.total",
            "tumult.hypothesis.deviations.total",
        ])
    );
    assert_eq!(
        query(&srv, "orders.placed", &readers.staging).await,
        (200, 2.0)
    );
    assert_eq!(
        query(&srv, "orders.placed", &readers.prod).await,
        (200, 30.0)
    );
    assert_eq!(
        query(&srv, "cpu.usage", &readers.staging).await,
        (200, 0.25)
    );
    assert_eq!(
        query(&srv, "staging.older", &readers.staging).await,
        (200, 1.0)
    );
    assert_eq!(query(&srv, "staging.older", &readers.prod).await.0, 404);
}

#[tokio::test]
async fn the_own_environment_of_a_point_wins_over_the_one_of_its_resource() {
    let (srv, readers) = serve().await;

    assert_eq!(query(&srv, "prod.own", &readers.prod).await, (200, 1.0));
    assert_eq!(query(&srv, "prod.own", &readers.staging).await.0, 404);
}

#[tokio::test]
async fn a_series_of_a_metric_definition_counts_only_the_points_of_the_readers_environment() {
    let (srv, readers) = serve().await;

    assert_eq!(
        series(&srv, "hypothesis_pass_rate", &readers.staging).await,
        [1.0]
    );
    assert_eq!(
        series(&srv, "hypothesis_pass_rate", &readers.prod).await,
        [0.0]
    );
    assert_eq!(series(&srv, "deviation_rate", &readers.prod).await, [1.0]);
    assert_eq!(
        series(&srv, "experiment_duration_s", &readers.staging).await,
        [10.0]
    );
    assert_eq!(
        series(&srv, "experiment_duration_s", &readers.prod).await,
        [30.0]
    );
}

#[tokio::test]
async fn a_reader_scoped_to_staging_sees_the_logs_of_staging_without_a_trace_id() {
    let (srv, readers) = serve().await;

    assert_eq!(
        logs(&srv, &readers.staging).await,
        set(&[
            "prod log in a staging run",
            "staging app log",
            "staging older log",
            "staging run log",
        ])
    );
    assert_eq!(volume(&srv, &readers.staging).await, 4);
    assert_eq!(
        logs(&srv, &readers.prod).await,
        set(&["prod app log", "prod log in a staging run", "prod own log"])
    );
    assert_eq!(volume(&srv, &readers.prod).await, 3);
}

#[tokio::test]
async fn a_point_or_a_log_that_names_no_environment_is_hidden_from_every_scoped_reader() {
    let (srv, readers) = serve().await;

    for token in [&readers.staging, &readers.prod, &readers.demo] {
        assert_eq!(query(&srv, "unnamed.orders", token).await.0, 404);
        assert!(!logs(&srv, token).await.contains("unnamed log"));
    }
    // The seeded run counters name no environment: a reader of demo, where
    // their runs are, does not see them either.
    assert!(!catalog(&srv, &readers.demo)
        .await
        .contains("tumult.experiments.total"));
    assert_eq!(
        series(&srv, "hypothesis_pass_rate", &readers.demo).await,
        Vec::<f64>::new()
    );
}

#[tokio::test]
async fn an_admin_without_scopes_sees_the_points_and_logs_of_every_environment() {
    let (srv, readers) = serve().await;

    let names = catalog(&srv, &readers.admin).await;
    for name in [
        "orders.placed",
        "prod.own",
        "staging.older",
        "unnamed.orders",
    ] {
        assert!(names.contains(name), "{name}: {names:?}");
    }
    assert_eq!(
        query(&srv, "orders.placed", &readers.admin).await,
        (200, 432.0)
    );
    assert!(series(&srv, "experiment_duration_s", &readers.admin)
        .await
        .contains(&20.0));
    let bodies = logs(&srv, &readers.admin).await;
    for body in [
        "staging app log",
        "staging older log",
        "prod app log",
        "prod own log",
        "unnamed log",
        "staging run log",
        "prod log in a staging run",
    ] {
        assert!(bodies.contains(body), "{body}: {bodies:?}");
    }
}
