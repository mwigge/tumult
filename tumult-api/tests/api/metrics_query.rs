//! The answers of `GET /api/timeseries` and `GET /api/metrics/query` for a
//! fixed set of requests on the lake of `kept_lake`, kept in
//! `tests/golden/metrics.json`.

use crate::kept_lake::{assert_answers_kept, interval_s, KeptLake};

/// The requests of a metric definition's series.
const SERIES: [&str; 9] = [
    "metric=deviation_rate",
    "metric=experiment_count&interval=5m",
    "metric=deviation_rate&range=7d&interval=1d",
    "metric=mttr&range=7d",
    "metric=action_duration_p95&interval=5m",
    "metric=nope",
    "",
    "metric=deviation_rate&interval=2h",
    "metric=deviation_rate&range=1y",
];

/// The series a viewer of `prod` asks for.
const SCOPED_SERIES: [&str; 2] = ["metric=experiment_count&range=7d", "metric=mttr"];

/// The requests of a raw metric.
const QUERY: [&str; 13] = [
    "name=demo.requests",
    "name=demo.requests&group_by=route",
    "name=demo.requests&interval=5m",
    "name=demo.requests&range=7d&interval=1d&group_by=route",
    "name=demo.latency",
    "name=demo.latency&group_by=route&interval=5m",
    "name=demo.cpu.usage&range=7d&interval=1d",
    "name=demo.cpu.usage&group_by=host&interval=5m",
    "name=tumult.experiments.total&range=7d",
    "name=nope",
    "name=",
    "name=demo.requests&group_by=Route",
    "name=demo.requests&interval=2h",
];

/// The raw metrics a viewer of `prod` asks for: one with no experiment is
/// outside the scope.
const SCOPED_QUERY: [&str; 4] = [
    "name=demo.requests",
    "name=tumult.experiments.total&range=7d&interval=1d",
    "name=demo.latency",
    "name=demo.cpu.usage",
];

#[tokio::test]
async fn every_kept_request_of_the_metrics_gets_its_kept_answer() {
    let lake = KeptLake::start().await;
    let show =
        |query: &str, body| lake.buckets(body, &["bucket_s", "ts"], interval_s(query, 3_600));

    let mut answers = lake
        .answers("/api/timeseries", &SERIES, &SCOPED_SERIES, show)
        .await;
    answers.extend(
        lake.answers("/api/metrics/query", &QUERY, &SCOPED_QUERY, show)
            .await,
    );

    assert_answers_kept("metrics.json", &answers);
}
