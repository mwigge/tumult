//! The answers of `GET /api/traces` and `GET /api/traces/durations` for a
//! fixed set of requests on the lake of `kept_lake`, kept in
//! `tests/golden/traces.json`.

use crate::kept_lake::{assert_answers_kept, KeptLake};

/// The requests of the list: each filter alone, then together, then the
/// requests it refuses.
const LIST: [&str; 22] = [
    "",
    "range=24h",
    "range=7d",
    "service=checkout",
    "service=postgres",
    "service=nobody",
    "min_duration_ms=4500",
    "min_duration_ms=0",
    "min_duration_ms=0.5",
    "outcome=completed",
    "outcome=DEVIATED",
    "outcome=incomplete",
    "attr=http.method=GET",
    "attr_not=http.method=GET",
    "attr=k8s.pod.name=api-0",
    "range=24h&service=tumult&outcome=failed&min_duration_ms=1000",
    "range=7d&min_duration_ms=5000&attr_not=http.method=POST",
    "min_duration_ms=-1",
    "outcome=bogus",
    "attr=bad",
    "range=1y",
    "service=&outcome=",
];

/// The requests of the list a viewer of `prod` makes.
const SCOPED_LIST: [&str; 4] = ["", "range=7d", "service=checkout", "outcome=failed"];

/// The requests of the durations.
const DURATIONS: [&str; 4] = ["", "range=24h", "range=7d", "range=1y"];

/// The requests of the durations a viewer of `prod` makes.
const SCOPED_DURATIONS: [&str; 2] = ["", "range=24h"];

#[tokio::test]
async fn every_kept_request_of_the_traces_gets_its_kept_answer() {
    let lake = KeptLake::start().await;
    let show = |_: &str, body| lake.times(body, &["started_ns", "ts_ns"]);

    let mut answers = lake.answers("/api/traces", &LIST, &SCOPED_LIST, show).await;
    answers.extend(
        lake.answers("/api/traces/durations", &DURATIONS, &SCOPED_DURATIONS, show)
            .await,
    );

    assert_answers_kept("traces.json", &answers);
}
