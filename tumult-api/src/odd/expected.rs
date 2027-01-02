//! `GET /api/alerts/expected?environment=&service=` (Viewer): the services
//! that are expected to pass the limit of an SLO in the next seven days, the
//! soonest first, and the test to run before that.
//!
//! * `expected`: the rows of `ahead` of `GET /api/odd-behaviour` with the
//!   reach `expected`, each with a `test`: the one that an alert about slow
//!   answers leads to, or why there is none and what to do. With `run_again`
//!   a run did it already, so its experiment is there.
//! * `with_limit`, `without_limit` and `past` count the services with a
//!   forecast of their slowest answers, by whether an SLO sets a limit, and
//!   those that are past it. `has_hours` says whether a tool sent any hours.
//!
//! This is a forecast and no alert. It is worked out for each request: nothing
//! is stored or sent, and no test starts.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_intelligence::generator::{NoTest, TestState};

use super::{behaviour_of, SLOWEST_ANSWERS};
use crate::auth::Principal;
use crate::drafts::read_lake;
use crate::error::ApiError;
use crate::handlers::alerts::suggestions::{no_test, refused_of};
use crate::handlers::risks::envs_for;
use crate::sql_util::{internal, now_ns};
use crate::ApiState;

/// The symptom of a service whose slowest answers pass their limit, as an
/// alert about them has it.
const SLOW: &str = "slow";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExpectedQuery {
    environment: Option<String>,
    service: Option<String>,
}

/// The text `name` of `row`.
fn text<'a>(row: &'a Value, name: &str) -> &'a str {
    row[name].as_str().unwrap_or_default()
}

/// What the rows `ahead` say: the expected ones, and how many services there
/// are of each kind.
fn sorted_out(ahead: &[Value]) -> (Vec<Value>, Value) {
    let of_answers = || ahead.iter().filter(|row| row["series"] == SLOWEST_ANSWERS);
    let services = |is_one: fn(&Value) -> bool| {
        let rows = of_answers().filter(|row| is_one(row));
        let named = rows.map(|row| (text(row, "environment"), text(row, "service")));
        named.collect::<BTreeSet<_>>().len()
    };
    let counts = json!({
        "with_limit": services(|row| !row["limit"].is_null()),
        "without_limit": services(|row| row["limit"].is_null()),
        "past": services(|row| row["reach"]["state"] == "past"),
    });
    let mut expected: Vec<Value> = of_answers()
        .filter(|row| row["reach"]["state"] == "expected")
        .cloned()
        .collect();
    expected.sort_by_key(|row| row["reach"]["day_ns"].as_i64());
    (expected, counts)
}

/// That a run did the test already, `when`.
fn run_again(when: &str) -> Value {
    let mut told = no_test(
        &format!("A run of Tumult did this test {when}."),
        "Run it again before that day: the service is expected to be slower then.",
    );
    told["run_again"] = json!(true);
    told
}

/// What came of the search for a test, without one of `refused`, which the
/// daemon would not run.
fn told_of(state: &TestState, refused: &BTreeMap<String, NoTest>) -> Value {
    match state {
        TestState::Tested { at_ns } => {
            let on = chrono::DateTime::from_timestamp_nanos(*at_ns).format("%Y-%m-%d");
            run_again(&format!("on {on}, and it passed"))
        }
        TestState::RunAgain => run_again("before"),
        TestState::NoTest(no) => no_test(&no.why_not, &no.what_to_do),
        TestState::Missing(tests) => {
            // One environment was asked for, so there is one test.
            let Some(test) = tests.first() else {
                return Value::Null;
            };
            if let Some(no) = refused.get(&test.id) {
                return no_test(&no.why_not, &no.what_to_do);
            }
            json!({ "can_make": true, "candidate": test.id, "summary": test.summary })
        }
    }
}

/// Give each of `rows` its test, as `envs` may see it. A made-up service has no
/// real target, so nobody looks for one.
async fn add_tests(
    state: &ApiState,
    envs: Vec<String>,
    rows: &mut [Value],
    now_ns: i64,
) -> Result<(), ApiError> {
    for row in rows.iter_mut().filter(|row| row["made_up"] == true) {
        row["test"] = no_test(
            "The numbers of this service are made up for this demo, so there is no real service \
             to test.",
            "Connect your own tool. Then you see your own services here, with a test.",
        );
    }
    let real = || rows.iter().filter(|row| row["made_up"] != true);
    let asked: Vec<(String, String)> = real()
        .map(|row| {
            let of = |name| text(row, name).to_string();
            (of("service"), of("environment"))
        })
        .collect();
    if asked.is_empty() {
        return Ok(());
    }
    let lake = read_lake(state, envs).await?;
    let found = tokio::task::spawn_blocking(move || {
        let tests = asked
            .iter()
            .map(|(service, environment)| lake.test_of(SLOW, service, environment, now_ns));
        tests.collect::<Option<Vec<TestState>>>()
    })
    .await
    .map_err(|e| internal(format!("the generator failed: {e}")))?
    .ok_or_else(|| internal(format!("the table of symptoms has no row {SLOW}")))?;
    let to_make = found.iter().flat_map(|test| match test {
        TestState::Missing(tests) => tests.as_slice(),
        _ => &[],
    });
    let refused = refused_of(state, to_make).await?;
    let real = rows.iter_mut().filter(|row| row["made_up"] != true);
    for (row, test) in real.zip(&found) {
        row["test"] = told_of(test, &refused);
    }
    Ok(())
}

/// `GET /api/alerts/expected`: see the module docs.
pub(crate) async fn expected(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<ExpectedQuery>,
) -> Result<Json<Value>, ApiError> {
    let envs = envs_for(&principal, query.environment)?;
    let now = now_ns();
    let behaviour = behaviour_of(&state, envs.clone(), query.service, now).await?;
    let ahead = behaviour["ahead"].as_array().map_or(&[][..], Vec::as_slice);
    let (mut rows, mut answer) = sorted_out(ahead);
    add_tests(&state, envs, &mut rows, now).await?;
    let too_little = behaviour["too_little"]
        .as_array()
        .is_some_and(|all| !all.is_empty());
    answer["has_hours"] = json!(too_little || behaviour["compared"]["series"] != 0);
    answer["as_of_ns"] = json!(now);
    answer["expected"] = json!(rows);
    Ok(Json(answer))
}
