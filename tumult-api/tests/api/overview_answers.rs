//! The answers of `GET /api/overview` for a fixed set of requests on the
//! lake of `kept_lake`, kept in `tests/golden/overview.json`.

use serde_json::{json, Value};

use crate::kept_lake::{assert_answers_kept, KeptLake};

/// The requests of the overview: each range, then one it refuses.
const REQUESTS: [&str; 5] = ["", "range=24h", "range=7d", "range=30d", "range=1y"];

/// The requests a viewer of `prod` makes.
const SCOPED: [&str; 2] = ["", "range=7d"];

/// `body` with its window as its length, and each bucket of its series by
/// the bucket of the anchor. A range of a day has buckets of an hour; a
/// longer one, of a day. The runs per day are always per day.
fn shown(lake: &KeptLake, body: Value) -> Value {
    let (Some(from), Some(to)) = (body["from_ns"].as_i64(), body["to_ns"].as_i64()) else {
        return body;
    };
    let width = if to - from == 86_400 * 1_000_000_000 {
        3_600
    } else {
        86_400
    };
    let mut body = body;
    body["from_ns"] = json!(format!("to_ns - {}s", (to - from) / 1_000_000_000));
    body["to_ns"] = json!("now");
    body["kpis"] = lake.buckets(body["kpis"].take(), &["ts"], width);
    body["targets"] = by_rank(body["targets"].take(), "experiments");
    body["faults"] = by_rank(body["faults"].take(), "count");
    body["experiments_per_day"] = lake.buckets(body["experiments_per_day"].take(), &["ts"], 86_400);
    body
}

/// The rows of a list ranked by `key`, most first, with the rows of one
/// rank in the order of their text. The overview orders by the rank only;
/// that order holds.
fn by_rank(mut rows: Value, key: &str) -> Value {
    let Some(list) = rows.as_array_mut() else {
        return rows;
    };
    let ranks: Vec<i64> = list.iter().map(|row| -row[key].as_i64().unwrap()).collect();
    assert!(ranks.is_sorted(), "{key}: {ranks:?}");
    list.sort_by_key(|row| (-row[key].as_i64().unwrap(), row.to_string()));
    rows
}

#[tokio::test]
async fn every_kept_request_of_the_overview_gets_its_kept_answer() {
    let lake = KeptLake::start().await;

    let answers = lake
        .answers("/api/overview", &REQUESTS, &SCOPED, |_, body| {
            shown(&lake, body)
        })
        .await;

    assert_answers_kept("overview.json", &answers);
}
