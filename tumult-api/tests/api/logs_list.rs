//! The answers of `GET /api/logs` and `GET /api/logs/volume` for a fixed
//! set of requests on the lake of `kept_lake`, kept in
//! `tests/golden/logs.json`.

use serde_json::Value;

use crate::kept_lake::{assert_answers_kept, interval_s, KeptLake};

/// The requests of the list: each filter alone, the limits, then filters
/// together, then the requests it refuses.
const LIST: [&str; 23] = [
    "",
    "range=7d",
    "severity=error",
    "severity=WARN",
    "severity=err",
    "service=checkout",
    "service=nobody",
    "q=50%25",
    "q=o'neil_",
    "q=TIMEOUT",
    "attr=http.route=/orders",
    "attr=k8s.pod.name=api-0",
    "attr_not=http.route=/orders",
    "limit=2",
    "limit=0",
    "limit=5000",
    "range=7d&severity=error&service=checkout&q=timeout&limit=1",
    "range=7d&attr_not=experiment_id=exp-fail&severity=info",
    "range=1y",
    "attr=bad",
    "attr_not=bad",
    "q=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "severity=&service=&q=",
];

/// The requests of the list a viewer of `prod` makes.
const SCOPED_LIST: [&str; 3] = ["", "range=7d", "q=step"];

/// The requests of the volume.
const VOLUME: [&str; 9] = [
    "",
    "interval=5m",
    "interval=1d",
    "range=7d&interval=1d",
    "range=7d&interval=1h&severity=error",
    "interval=5m&service=checkout&q=timeout",
    "interval=5m&attr=http.route=/charge",
    "interval=2h",
    "range=1y",
];

/// The requests of the volume a viewer of `prod` makes.
const SCOPED_VOLUME: [&str; 2] = ["", "range=7d&interval=1d"];

/// `body` of the volume with the rows of each bucket in the order of their
/// severity. The volume orders its rows by bucket only; that order holds.
fn by_severity(mut body: Value) -> Value {
    let Some(rows) = body["rows"].as_array_mut() else {
        return body;
    };
    let buckets: Vec<i64> = rows.iter().map(|row| row["ts"].as_i64().unwrap()).collect();
    assert!(buckets.is_sorted(), "{buckets:?}");
    rows.sort_by_key(|row| (row["ts"].as_i64(), row["severity"].to_string()));
    body
}

#[tokio::test]
async fn every_kept_request_of_the_logs_gets_its_kept_answer() {
    let lake = KeptLake::start().await;

    let mut answers = lake
        .answers("/api/logs", &LIST, &SCOPED_LIST, |_, body| {
            lake.times(body, &["ts_ns"])
        })
        .await;
    answers.extend(
        lake.answers(
            "/api/logs/volume",
            &VOLUME,
            &SCOPED_VOLUME,
            |query, body| lake.buckets(by_severity(body), &["ts"], interval_s(query, 3_600)),
        )
        .await,
    );

    assert_answers_kept("logs.json", &answers);
}
