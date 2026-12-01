//! The answers of `GET /api/events` for a fixed set of requests on the
//! lake of `kept_lake`, kept in `tests/golden/events.json`.

use crate::kept_lake::{assert_answers_kept, KeptLake};

/// The requests of the feed: each filter alone, the limits, the pages of
/// the cursor, then filters together, then the requests it refuses. The
/// audit trail starts 10 seconds after `T0`.
const LIST: [&str; 17] = [
    "",
    "run_id=run-1",
    "run_id=nobody",
    "event=started",
    "limit=2",
    "limit=0",
    "limit=9999",
    "limit=3&before=1774900060000000000",
    "limit=3&before=1774900022000000000",
    "before=1774900010000000000",
    "before=-1",
    "run_id=run-2&event=started&before=1774900030000000000",
    "run_id=&event=",
    "run_id=run-1'%20OR%20'1'='1",
    "run_id=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "event=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "event=started&limit=1",
];

/// The requests of the feed a viewer of `prod` makes.
const SCOPED_LIST: [&str; 4] = [
    "",
    "run_id=run-4",
    "event=started",
    "limit=1&before=1774900030000000000",
];

#[tokio::test]
async fn every_kept_request_of_the_events_gets_its_kept_answer() {
    let lake = KeptLake::start().await;

    let answers = lake
        .answers("/api/events", &LIST, &SCOPED_LIST, |_, body| body)
        .await;

    assert_answers_kept("events.json", &answers);
}
