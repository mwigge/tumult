//! The answers of `GET /api/runs` for a fixed set of requests on the lake
//! of `kept_lake`, kept in `tests/golden/runs-list.json`.

use crate::kept_lake::{assert_answers_kept, KeptLake};

/// The requests of the list: each filter alone, the limits, then filters
/// together, then the requests it refuses.
const LIST: [&str; 18] = [
    "",
    "state=passed",
    "state=pending_approval",
    "state=queued",
    "limit=2",
    "limit=0",
    "limit=9999",
    "gameday_id=run-gd",
    "registry_id=reg-a",
    "registry_id=reg-gd",
    "registry_id=nobody",
    "state=passed&gameday_id=run-gd&registry_id=reg-a",
    "state=passed&limit=1",
    "state=&gameday_id=&registry_id=",
    "state=bogus",
    "state=passed'%20OR%20'1'='1",
    "gameday_id=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "registry_id=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
];

/// The requests of the list a viewer of `prod` makes.
const SCOPED_LIST: [&str; 5] = [
    "",
    "state=failed",
    "limit=1",
    "gameday_id=run-gd",
    "registry_id=reg-b",
];

#[tokio::test]
async fn every_kept_request_of_the_runs_list_gets_its_kept_answer() {
    let lake = KeptLake::start().await;

    let answers = lake
        .answers("/api/runs", &LIST, &SCOPED_LIST, |_, body| body)
        .await;

    assert_answers_kept("runs-list.json", &answers);
}
