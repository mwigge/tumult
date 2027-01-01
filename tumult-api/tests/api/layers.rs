//! How each service was seen in the last 30 days, `GET /api/coverage/layers`,
//! and the two gaps that ask for something to do.

use crate::common::*;
use crate::looks::{look, run, sent, write, Sent};
use serde_json::{json, Value};
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, Layer, LoadResult, LoadTool, Look,
};
use tumult_lake::{MetricGaugeRow, SpanRow};

pub(crate) const DAY: i64 = 86_400 * NS;

const OUTSIDE: Layer = Layer::Black;
const TOLD: Layer = Layer::Grey;
const INSIDE: Layer = Layer::White;

/// The looks of a run whose checks looked from `layers`.
pub(crate) fn from(layers: &[Layer]) -> Option<Vec<Look>> {
    Some(layers.iter().map(|l| look("c", Some(*l), None)).collect())
}

/// The looks of a run with a check from `layer` and one that does not say it.
fn and_not_said(layer: Layer) -> Option<Vec<Look>> {
    Some(vec![
        look("c", Some(layer), None),
        look("my script", None, None),
    ])
}

/// A run that ended as `status`, `days` ago.
fn ended(status: ExperimentStatus, days: i64, looks: Option<Vec<Look>>) -> Journal {
    let mut journal = run("r", looks);
    journal.status = status;
    journal.started_at_ns -= days * DAY;
    journal.ended_at_ns -= days * DAY;
    journal
}

pub(crate) fn passed(looks: Option<Vec<Look>>) -> Journal {
    ended(ExperimentStatus::Completed, 2, looks)
}

fn failed(looks: Option<Vec<Look>>) -> Journal {
    ended(ExperimentStatus::Deviated, 2, looks)
}

/// The same run, of another test.
fn of_another_test(mut journal: Journal) -> Journal {
    journal.experiment_title = "Another test".into();
    journal
}

fn with_load(mut journal: Journal) -> Journal {
    journal.load_result = Some(LoadResult {
        tool: LoadTool::K6,
        started_at_ns: journal.started_at_ns,
        ended_at_ns: journal.ended_at_ns,
        duration_s: 30.0,
        vus: 1,
        throughput_rps: 1.0,
        latency_p50_ms: 1.0,
        latency_p95_ms: 1.0,
        latency_p99_ms: 1.0,
        error_rate: 0.0,
        total_requests: 1,
        thresholds_met: true,
        samples: vec![],
        execution: tumult_core::types::LoadExecution::default(),
    });
    journal
}

/// Store `runs` as runs on `target` in `environment`.
pub(crate) async fn store(
    srv: &TestServer,
    target: &str,
    environment: Option<&str>,
    runs: Vec<Journal>,
) {
    let definition = Experiment {
        title: target.into(),
        target: Some(ExperimentTarget {
            system: target.into(),
            technology: None,
            environment: environment.map(Into::into),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    let prefix = format!("{target}-{}", environment.unwrap_or("none"));
    exec_write(srv, move |w| {
        for (i, mut journal) in runs.into_iter().enumerate() {
            journal.experiment_id = format!("{prefix}-{i}");
            w.ingest_journal(&journal, Some(&definition))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

/// A metric point or a span of `service` in staging, an hour ago.
pub(crate) async fn send(srv: &TestServer, service: &str, layer: Layer) {
    let ts_ns = now_ns() - 3_600 * NS;
    let service = service.to_string();
    exec_write(srv, move |w| {
        let environment = Some("staging".to_string());
        if layer == INSIDE {
            return w
                .insert_spans(&[SpanRow {
                    ts_ns,
                    trace_id: format!("t-{service}"),
                    span_id: "s".into(),
                    service_name: service,
                    target_environment: environment,
                    events: "[]".into(),
                    ..SpanRow::default()
                }])
                .map_err(|e| e.to_string());
        }
        w.insert_metric_gauges(&[MetricGaugeRow {
            ts_ns,
            metric_name: "m".into(),
            resource_attrs: vec![
                ("service.name".into(), service),
                ("deployment.environment.name".into(), "staging".into()),
            ],
            ..MetricGaugeRow::default()
        }])
        .map_err(|e| e.to_string())
    })
    .await;
}

async fn layers(srv: &TestServer) -> Value {
    let (status, body) = get(&srv.base, "/api/coverage/layers").await;
    assert_eq!(status, 200, "{body}");
    body
}

/// The row of `target` in `environment`.
pub(crate) fn row<'a>(body: &'a Value, target: &str, environment: Option<&str>) -> &'a Value {
    body["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["target"] == target && row["environment"] == json!(environment))
        .unwrap_or_else(|| panic!("no row of {target} in {body}"))
}

/// The states of a row, from outside to inside, and the rules of its gaps.
pub(crate) fn said(row: &Value) -> (Vec<&str>, Vec<&str>) {
    let places = row["places"].as_array().unwrap();
    let layers: Vec<&str> = places
        .iter()
        .map(|p| p["layer"].as_str().unwrap())
        .collect();
    assert_eq!(layers, ["black", "grey", "white"]);
    let texts = |list: &'static str, key: &'static str| {
        row[list]
            .as_array()
            .unwrap()
            .iter()
            .map(move |one| one[key].as_str().unwrap())
            .collect()
    };
    (texts("places", "state"), texts("gaps", "rule"))
}

const OUTSIDE_GAP: &str = "never_from_outside";
const WHY_GAP: &str = "nothing_says_why";

/// A case: its name, its runs, what the service sent, and what the table says.
pub(crate) struct Case {
    pub(crate) target: &'static str,
    pub(crate) runs: Vec<Journal>,
    pub(crate) sends: &'static [Layer],
    pub(crate) states: [&'static str; 3],
    pub(crate) gaps: &'static [&'static str],
}

/// One case for each rule of when a missing layer is a gap.
#[allow(clippy::too_many_lines)] // a table
pub(crate) fn cases() -> Vec<Case> {
    let case = |target, runs, sends, states, gaps| Case {
        target,
        runs,
        sends,
        states,
        gaps,
    };
    let aborted = |looks| ended(ExperimentStatus::Aborted, 2, looks);
    let long_ago = |looks| ended(ExperimentStatus::Completed, 40, looks);
    let before = |looks| ended(ExperimentStatus::Completed, 3, looks);
    vec![
        case(
            "only-health",
            vec![passed(from(&[TOLD]))],
            &[],
            ["gap", "checked", "none"],
            &[OUTSIDE_GAP],
        ),
        case(
            "another-test-looked-from-outside",
            vec![passed(from(&[TOLD])), passed(from(&[OUTSIDE]))],
            &[],
            ["checked", "checked", "none"],
            &[],
        ),
        case(
            "no-check-at-all",
            vec![passed(from(&[]))],
            &[],
            ["gap", "none", "none"],
            &[OUTSIDE_GAP],
        ),
        case(
            "only-a-wait",
            vec![passed(from(&[Layer::Nothing]))],
            &[],
            ["gap", "none", "none"],
            &[OUTSIDE_GAP],
        ),
        case(
            "load-test",
            vec![with_load(passed(from(&[TOLD])))],
            &[],
            ["checked", "checked", "none"],
            &[],
        ),
        case(
            "old-run",
            vec![passed(None)],
            &[],
            ["not_recorded", "not_recorded", "not_recorded"],
            &[],
        ),
        case(
            "old-run-failed",
            vec![failed(None)],
            &[],
            ["not_recorded", "not_recorded", "not_recorded"],
            &[],
        ),
        case(
            "one-old-run-among-new",
            vec![of_another_test(before(None)), failed(from(&[INSIDE]))],
            &[],
            ["not_recorded", "not_recorded", "checked"],
            &[],
        ),
        case(
            "not-said",
            vec![failed(and_not_said(INSIDE))],
            &[],
            ["not_said", "not_said", "checked"],
            &[],
        ),
        case(
            "not-said-and-old",
            vec![of_another_test(before(None)), passed(and_not_said(TOLD))],
            &[],
            ["not_said", "checked", "not_said"],
            &[],
        ),
        case(
            "old-run-and-ran-again",
            vec![before(None), passed(from(&[TOLD]))],
            &[],
            ["gap", "checked", "none"],
            &[OUTSIDE_GAP],
        ),
        case(
            "not-said-and-ran-again",
            vec![before(and_not_said(INSIDE)), passed(from(&[OUTSIDE]))],
            &[],
            ["checked", "none", "checked"],
            &[],
        ),
        case(
            "ran-again-with-an-older-tumult",
            vec![before(from(&[TOLD])), passed(None)],
            &[],
            ["not_recorded", "checked", "not_recorded"],
            &[],
        ),
        case(
            "old-run-and-aborted-again",
            vec![before(None), aborted(from(&[]))],
            &[],
            ["not_recorded", "not_recorded", "not_recorded"],
            &[],
        ),
        case(
            "only-an-old-run-long-ago",
            vec![long_ago(None)],
            &[],
            ["none", "none", "none"],
            &[],
        ),
        case(
            "long-ago-and-aborted-with-an-older-tumult",
            vec![long_ago(from(&[TOLD])), aborted(None)],
            &[],
            ["not_recorded", "stale", "not_recorded"],
            &[],
        ),
        case(
            "old-run-failed-and-passed-again",
            vec![
                ended(ExperimentStatus::Failed, 3, None),
                passed(from(&[OUTSIDE])),
            ],
            &[],
            ["checked", "gap", "none"],
            &[WHY_GAP],
        ),
        case(
            "failed-without-a-word",
            vec![failed(from(&[OUTSIDE]))],
            &[],
            ["checked", "gap", "none"],
            &[WHY_GAP],
        ),
        case(
            "failed-and-both",
            vec![failed(from(&[]))],
            &[],
            ["gap", "gap", "none"],
            &[OUTSIDE_GAP, WHY_GAP],
        ),
        case(
            "failed-with-a-status-check",
            vec![failed(from(&[OUTSIDE, TOLD]))],
            &[],
            ["checked", "checked", "none"],
            &[],
        ),
        case(
            "failed-with-a-trace-check",
            vec![failed(from(&[OUTSIDE, INSIDE]))],
            &[],
            ["checked", "none", "checked"],
            &[],
        ),
        case(
            "failed-with-metrics",
            vec![failed(from(&[OUTSIDE]))],
            &[TOLD],
            ["checked", "recorded", "none"],
            &[],
        ),
        case(
            "failed-with-traces",
            vec![failed(from(&[OUTSIDE]))],
            &[INSIDE],
            ["checked", "none", "recorded"],
            &[],
        ),
        case(
            "passed-without-a-word",
            vec![passed(from(&[OUTSIDE]))],
            &[],
            ["checked", "none", "none"],
            &[],
        ),
        case(
            "aborted",
            vec![aborted(from(&[TOLD]))],
            &[],
            ["none", "checked", "none"],
            &[],
        ),
        case(
            "long-ago",
            vec![long_ago(from(&[OUTSIDE]))],
            &[],
            ["stale", "none", "none"],
            &[],
        ),
        case(
            "outside-long-ago",
            vec![long_ago(from(&[OUTSIDE, TOLD])), passed(from(&[INSIDE]))],
            &[],
            ["gap", "stale", "checked"],
            &[OUTSIDE_GAP],
        ),
        case(
            "older-than-the-release-long-ago",
            vec![long_ago(None), passed(from(&[TOLD]))],
            &[],
            ["gap", "checked", "none"],
            &[OUTSIDE_GAP],
        ),
        case(
            "failed-long-ago",
            vec![
                ended(ExperimentStatus::Failed, 40, from(&[OUTSIDE])),
                passed(from(&[OUTSIDE])),
            ],
            &[],
            ["checked", "none", "none"],
            &[],
        ),
    ]
}

#[tokio::test]
async fn a_service_has_a_gap_only_by_the_two_rules() {
    let srv = spawn_server().await;
    for case in cases() {
        store(&srv, case.target, Some("staging"), case.runs).await;
        for layer in case.sends {
            send(&srv, case.target, *layer).await;
        }
    }

    let body = layers(&srv).await;

    for case in cases() {
        let found = said(row(&body, case.target, Some("staging")));
        assert_eq!(
            found,
            (case.states.to_vec(), case.gaps.to_vec()),
            "{}",
            case.target
        );
    }
}

#[tokio::test]
async fn a_row_says_when_and_what_to_do_and_the_rows_with_most_gaps_come_first() {
    let srv = spawn_server().await;
    store(&srv, "a-fine", None, vec![passed(from(&[OUTSIDE]))]).await;
    store(&srv, "one", None, vec![passed(from(&[]))]).await;
    store(&srv, "two", None, vec![failed(from(&[]))]).await;
    let checked = ended(ExperimentStatus::Completed, 1, from(&[TOLD]));
    let at_ns = checked.started_at_ns;
    store(
        &srv,
        "orders",
        Some("staging"),
        vec![passed(from(&[TOLD])), checked],
    )
    .await;
    send(&srv, "orders", TOLD).await;

    let body = layers(&srv).await;

    let order: Vec<&str> = body["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["target"].as_str().unwrap())
        // The target of the runs every test server has.
        .filter(|target| *target != "database")
        .collect();
    assert_eq!(order, ["two", "one", "orders", "a-fine"]);
    assert_eq!(body["days"], 30);
    let orders = row(&body, "orders", Some("staging"));
    let told = &orders["places"][1];
    assert_eq!(told["checked_ns"], at_ns, "the newest check");
    assert!(told["recorded_ns"].as_i64().unwrap() > at_ns, "{told}");
    assert_eq!(orders["places"][0]["checked_ns"], Value::Null);
    assert_eq!(
        orders["gaps"],
        json!([{
            "rule": "never_from_outside",
            "text": "In the last 30 days, no test of orders in staging used it as a user does.",
            "what_to_do": "Add a check of a page or a request.",
            "guide": "https://tumult.rs/guides/add-an-outside-check.html",
        }])
    );
    assert_eq!(
        row(&body, "two", None)["gaps"][1],
        json!({
            "rule": "nothing_says_why",
            "text": "A test of two failed in the last 30 days, and Tumult has no metrics, logs or \
                     traces of \"two\".",
            "what_to_do": "Send telemetry under that name, or add a check of its status.",
            "guide": "https://tumult.rs/guides/read-the-evidence.html#when-nothing-says-why",
        })
    );
}

/// What a person reads says each kind of gap once. The page has the same
/// sentences, pinned in `web/src/lib/layer-table.test.ts`.
#[tokio::test]
async fn each_kind_of_gap_is_told_once_with_the_names_of_its_services() {
    use tumult_api::handlers::layers::{gaps_together, Seen};
    let srv = spawn_server().await;
    let told = |envs: &[&str]| {
        let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
        let reader = tumult_lake::Store::at(&srv.db_path).read_only().unwrap();
        let seen = Seen::read(&reader, now_ns(), &envs).unwrap();
        let mut targets = seen.targets();
        // The target of the runs every test server has.
        targets.retain(|service| service.target != "database");
        gaps_together(&targets)
            .iter()
            .map(|gap| format!("{} {} {}", gap.text, gap.what_to_do, gap.guide))
            .collect::<Vec<_>>()
    };
    assert!(told(&["demo"]).is_empty());
    store(&srv, "host", Some("demo"), vec![failed(from(&[]))]).await;
    let one = told(&["demo"]);
    assert_eq!(one.len(), 2);
    assert!(
        one[0].contains("no test of host in demo used it"),
        "{one:?}"
    );
    store(&srv, "worker", Some("demo"), vec![failed(from(&[]))]).await;
    store(
        &srv,
        "fine",
        Some("demo"),
        vec![passed(from(&[OUTSIDE, TOLD]))],
    )
    .await;

    assert_eq!(
        told(&["demo"]),
        [
            "In the last 30 days, no test used these 2 services in demo as a user does: host, \
             worker. Add a check of a page or a request. \
             https://tumult.rs/guides/add-an-outside-check.html",
            "Tests of these 2 services in demo failed in the last 30 days, and Tumult has no \
             metrics, logs or traces of them: host, worker. Send telemetry under these names, or \
             add a check of their status. \
             https://tumult.rs/guides/read-the-evidence.html#when-nothing-says-why",
        ]
    );

    store(&srv, "cart", None, vec![passed(from(&[TOLD]))]).await;
    store(&srv, "cart", Some("prod"), vec![passed(from(&[TOLD]))]).await;
    assert!(
        told(&[])[0].contains(
            "these 4 services as a user does: host (demo), worker (demo), \
             cart (no environment), cart (prod)."
        ),
        "{:?}",
        told(&[])
    );
}

/// The same test in another environment, or on another service, says nothing
/// of this one. The page of the old run has the gap once the test ran again.
#[tokio::test]
async fn an_old_run_counts_until_the_same_test_ran_again_there() {
    let srv = spawn_server().await;
    let old = || ended(ExperimentStatus::Completed, 3, None);
    let again = || passed(from(&[TOLD]));
    store(&srv, "orders", Some("staging"), vec![old()]).await;
    store(&srv, "orders", Some("prod"), vec![old(), again()]).await;
    store(&srv, "cart", Some("staging"), vec![again()]).await;

    let body = layers(&srv).await;

    let states = |environment| said(row(&body, "orders", Some(environment))).0;
    assert_eq!(states("staging"), ["not_recorded"; 3]);
    assert_eq!(states("prod"), ["gap", "checked", "none"]);
    assert!(gaps_of(&srv, "orders-staging-0").await.is_empty());
    assert_eq!(gaps_of(&srv, "orders-prod-0").await, [OUTSIDE_GAP]);
}

/// Signals count for the target by the rules of the page of a run: under its
/// name or for its name, in its environment or in none, never from Tumult.
#[tokio::test]
async fn only_what_the_target_sent_in_its_environment_is_recorded() {
    let srv = spawn_server().await;
    let targets = [
        "by-name",
        "by-system",
        "no-env",
        "other-env",
        "of-tumult",
        "silent",
    ];
    for target in targets {
        store(
            &srv,
            target,
            Some("staging"),
            vec![passed(from(&[OUTSIDE]))],
        )
        .await;
    }
    let for_target = |service, system| Sent {
        system: Some(system),
        ..sent(service, Some("staging"), 0)
    };
    let signals = [
        sent("by-name", Some("staging"), 0),
        for_target("pod-7d9f", "by-system"),
        sent("no-env", None, 0),
        sent("other-env", Some("prod"), 0),
        for_target("tumultd", "of-tumult"),
    ];
    exec_write(&srv, move |w| {
        let at_ns = now_ns() - 3_600 * NS;
        signals.iter().for_each(|sent| write(w, at_ns, sent));
        // Older than the month that is read.
        write(w, at_ns - 31 * DAY, &sent("silent", Some("staging"), 0));
        Ok(())
    })
    .await;

    let body = layers(&srv).await;

    for (target, state) in [
        ("by-name", "recorded"),
        ("by-system", "recorded"),
        ("no-env", "recorded"),
        ("other-env", "none"),
        ("of-tumult", "none"),
        ("silent", "none"),
    ] {
        let (states, gaps) = said(row(&body, target, Some("staging")));
        assert_eq!(states, ["checked", state, state], "{target}");
        assert!(gaps.is_empty(), "{target}");
    }
}

#[tokio::test]
async fn a_viewer_sees_only_the_services_of_his_environments() {
    let srv = spawn_server().await;
    for (target, environment) in [
        ("orders", Some("staging")),
        ("orders", Some("prod")),
        ("secret-ledger", Some("prod")),
        ("nowhere", None),
    ] {
        store(&srv, target, environment, vec![passed(from(&[TOLD]))]).await;
    }
    exec_write(&srv, |w| {
        write(w, now_ns() - NS, &sent("orders", None, 0));
        Ok(())
    })
    .await;
    let token = add_scoped_token(&srv, "sam", "viewer", &["staging"]).await;

    let (status, body) = get_auth(&srv.base, "/api/coverage/layers", &token).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["targets"].as_array().unwrap().len(), 1, "{body}");
    assert!(!body.to_string().contains("secret-ledger"), "{body}");
    // A signal that names no environment is in no scope.
    assert_eq!(
        said(row(&body, "orders", Some("staging"))).0,
        ["gap", "checked", "none"]
    );
    let (status, _) = get_auth(&srv.base, "/api/coverage/layers?env=prod", &token).await;
    assert_eq!(status, 403);
    let (_, own) = get_auth(&srv.base, "/api/coverage/layers?env=staging", &token).await;
    assert_eq!(own["targets"], body["targets"]);
}

/// The same run with and without a gap has the same scores.
#[tokio::test]
async fn a_gap_changes_no_score() {
    let srv = spawn_server().await;
    let seen = failed(from(&[OUTSIDE, TOLD]));
    let gaps = Journal {
        looks: from(&[]),
        ..seen.clone()
    };
    store(&srv, "seen", None, vec![seen]).await;
    store(&srv, "gaps", None, vec![gaps]).await;
    let of = |list: &Value, target: &str| {
        let rows = list.as_array().unwrap();
        let found = rows.iter().find(|row| row["target"] == target);
        found
            .unwrap_or_else(|| panic!("no {target} in {list}"))
            .clone()
    };

    let (_, body) = get(&srv.base, "/api/posture").await;
    let (_, scores) = get(&srv.base, "/api/scores").await;

    let posture = &body["posture"]["targets"];
    for key in ["score", "components"] {
        assert_eq!(of(posture, "seen")[key], of(posture, "gaps")[key], "{key}");
    }
    let scores = &scores["targets"];
    assert_eq!(of(scores, "seen")["score"], of(scores, "gaps")["score"]);
}

/// The gaps on the page of the run `id`.
async fn gaps_of(srv: &TestServer, id: &str) -> Vec<String> {
    let (status, page) = get(&srv.base, &format!("/api/experiments/{id}")).await;
    assert_eq!(status, 200, "{page}");
    page["looks"]["gaps"]
        .as_array()
        .unwrap_or_else(|| panic!("no gaps in {}", page["looks"]))
        .iter()
        .map(|gap| gap["rule"].as_str().unwrap().to_string())
        .collect()
}

/// The page of a run says what the table says of its target. That nothing
/// says why it failed is only for a run that failed, and a run older than the
/// table asks for nothing.
#[tokio::test]
async fn the_page_of_a_run_has_the_gaps_of_its_target() {
    let srv = spawn_server().await;
    let old = ended(ExperimentStatus::Failed, 40, from(&[]));
    let runs = vec![failed(from(&[])), passed(from(&[])), old];
    store(&srv, "orders", Some("staging"), runs).await;
    store(&srv, "sends", Some("staging"), vec![failed(from(&[]))]).await;
    send(&srv, "sends", INSIDE).await;
    store(
        &srv,
        "seen",
        None,
        vec![passed(from(&[TOLD])), passed(from(&[OUTSIDE]))],
    )
    .await;

    assert_eq!(
        gaps_of(&srv, "orders-staging-0").await,
        [OUTSIDE_GAP, WHY_GAP]
    );
    assert_eq!(gaps_of(&srv, "orders-staging-1").await, [OUTSIDE_GAP]);
    assert!(gaps_of(&srv, "orders-staging-2").await.is_empty());
    assert_eq!(gaps_of(&srv, "sends-staging-0").await, [OUTSIDE_GAP]);
    assert!(gaps_of(&srv, "seen-none-0").await.is_empty());
}

/// A person who tests by hand runs no check, so there is nothing to say.
#[tokio::test]
async fn a_manual_exercise_has_no_row() {
    let srv = spawn_server().await;
    let record = crate::risks::manual_record(
        "ledger-drill",
        tumult_lake::ExerciseType::Drill,
        "ledger",
        tumult_lake::ManualOutcome::Failed,
    );
    crate::risks::add_verified(&srv, record).await;

    let body = layers(&srv).await;

    assert!(!body.to_string().contains("ledger"), "{body}");
}

/// The Star Map asks for services that no run tested too: what they send is
/// recorded, and nothing is asked of them.
#[tokio::test]
async fn a_service_that_no_run_tested_says_what_it_sends_and_has_no_gap() {
    use tumult_api::handlers::layers::{PlaceState, Seen};
    let srv = spawn_server().await;
    store(&srv, "orders", Some("staging"), vec![failed(from(&[]))]).await;
    send(&srv, "cart", INSIDE).await;
    let reader = tumult_lake::Store::at(&srv.db_path).read_only().unwrap();

    let seen = Seen::read(&reader, now_ns(), &[]).unwrap();

    let states = |target, environment| {
        let service = seen.of(target, environment);
        (service.places.map(|place| place.state), service.gaps.len())
    };
    let sends = [PlaceState::None, PlaceState::None, PlaceState::Recorded];
    assert_eq!(states("cart", Some("staging")), (sends, 0));
    assert_eq!(states("cart", None), (sends, 0));
    assert_eq!(states("cart", Some("prod")), ([PlaceState::None; 3], 0));
    assert_eq!(
        Some(seen.of("orders", Some("staging"))),
        seen.targets().into_iter().find(|s| s.target == "orders")
    );
}

/// The words of the page, which has them in `web/src/lib/layer.ts`.
#[test]
fn each_state_has_the_word_of_the_page() {
    use tumult_api::handlers::layers::PlaceState;
    let page = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/src/lib/layer.ts");
    let page = std::fs::read_to_string(page).unwrap();
    for state in [
        PlaceState::Checked,
        PlaceState::Recorded,
        PlaceState::Stale,
        PlaceState::Gap,
        PlaceState::NotSaid,
        PlaceState::NotRecorded,
        PlaceState::None,
    ] {
        let name = serde_json::to_value(state).unwrap();
        let line = format!("{}: {{ word: '{}',", name.as_str().unwrap(), state.word());
        assert!(page.contains(&line), "{line}");
    }
}
