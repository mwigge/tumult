//! A re-test after a change (DORA gap G19): a new minor version of a
//! service of a critical function is a finding `retest_after_change` until
//! a passing test answers it, and the CI gate warns or fails on it by its
//! `retest` setting. The lake is real: the telemetry of the service shows
//! the new version, and the runs are stored as the runner writes their
//! journals.

use serde_json::{json, Value};
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, TargetVersion, TestKind, VersionSource,
};
use tumult_lake::SpanRow;

use crate::common::*;
use crate::risks::{store_runs, StoredRun};

/// A firm under the full framework with one critical function, which
/// payments-api supports.
const FIRM: &str = "
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Review Firm
    profile: full
functions:
  - id: cif-0001
    name: Payments
    tier: critical
    services: [payments-api]
";

const CHANGE_ROW: &str = "dora.art11.6.a.change";
const HOUR_NS: i64 = 3600 * NS;

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

/// A span of payments-api in prod `hours` ago that carries `version`.
fn span(version: &str, hours: i64) -> SpanRow {
    let ts = now_ns() - hours * HOUR_NS;
    SpanRow {
        ts_ns: ts,
        trace_id: format!("t-payments-{version}-{hours}"),
        span_id: format!("s-payments-{version}-{hours}"),
        span_name: "GET /pay".into(),
        span_kind: "Server".into(),
        service_name: "payments-api".into(),
        service_version: Some(version.into()),
        target_environment: Some("prod".into()),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// The run `name` of `kind` against payments-api in `env`, ended
/// completed `hours` ago, that recorded `version` when one is given.
fn run(name: &str, kind: TestKind, env: &str, hours: i64, version: Option<&str>) -> StoredRun {
    let started_at_ns = now_ns() - hours * HOUR_NS;
    let journal = Journal {
        experiment_title: name.into(),
        kind,
        started_at_ns,
        ended_at_ns: started_at_ns + 60 * NS,
        duration_ms: 60_000,
        target_version: version.map(|v| TargetVersion {
            version: v.into(),
            version_source: VersionSource::Observed,
            shares: Vec::new(),
        }),
        ..tumult_lake::duckdb_store::sample_journal(name, ExperimentStatus::Completed)
    };
    let definition = Experiment {
        title: name.into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
            technology: None,
            environment: Some(env.into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// The firm's register, a chaos run of payments-api six hours ago, and
/// its telemetry: 1.4.2 until four hours ago, then 1.5.0 from three hours
/// ago. The minor bump asks for a re-test, and the run came before it.
async fn bumped_server() -> TestServer {
    let srv = spawn_server().await;
    let declared = tumult_compliance::dora::register::parse(FIRM).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    store_runs(
        &srv,
        vec![run("payments-chaos", TestKind::Chaos, "prod", 6, None)],
    )
    .await;
    let spans = vec![
        span("1.4.2", 5),
        span("1.4.2", 4),
        span("1.5.0", 3),
        span("1.5.0", 2),
    ];
    exec_write(&srv, move |w| {
        w.insert_spans(&spans)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    srv
}

/// A passing dr run in staging an hour ago that recorded 1.5.0.
async fn test_the_new_version(srv: &TestServer) {
    store_runs(
        srv,
        vec![run(
            "payments-dr",
            TestKind::Dr,
            "staging",
            1,
            Some("1.5.0"),
        )],
    )
    .await;
}

/// The findings `retest_after_change` of the risk list.
async fn retest_findings(srv: &TestServer) -> Vec<Value> {
    let (status, body) = get(&srv.base, "/api/risks").await;
    assert_eq!(status, 200, "{body}");
    body["risks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["rule"] == "retest_after_change")
        .cloned()
        .collect()
}

async fn gate(srv: &TestServer, query: &str) -> Value {
    let (status, body) = get(&srv.base, &format!("/api/gate/payments-api{query}")).await;
    assert_eq!(status, 200, "{body}");
    body
}

fn reasons(body: &Value) -> Vec<&str> {
    body["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_minor_bump_of_a_critical_function_is_a_finding_until_a_passing_run_on_the_new_version() {
    let srv = bumped_server().await;

    let found = retest_findings(&srv).await;

    assert_eq!(found.len(), 1, "{found:#?}");
    let finding = &found[0];
    assert_eq!(
        finding["severity"], "high",
        "critical, inside its grace days"
    );
    assert_eq!(finding["target"], "payments-api");
    assert_eq!(finding["environment"], "prod");
    assert_eq!(finding["subject"], format!("cif-0001:{CHANGE_ROW}"));
    assert_eq!(finding["recommended_kind"], "dr");
    let detail = finding["detail"].as_str().unwrap();
    assert!(
        detail.contains("payments-api 1.4.2 to 1.5.0 in prod")
            && detail.contains("due in 29 day(s)"),
        "{detail}"
    );

    test_the_new_version(&srv).await;

    assert_eq!(retest_findings(&srv).await, Vec::<Value>::new());
}

#[tokio::test]
async fn the_gate_passes_warns_or_fails_on_an_open_retest_by_its_setting() {
    let srv = bumped_server().await;

    let off = gate(&srv, "?retest=off").await;
    assert_eq!(off["verdict"], "pass", "{off}");
    assert_eq!(off["retest"]["setting"], "off");
    assert_eq!(off["retest"]["state"], "asked", "off still names it");

    let warn = gate(&srv, "").await;
    assert_eq!(warn["verdict"], "warn", "warn is the default: {warn}");
    assert_eq!(warn["retest"]["setting"], "warn");
    assert_eq!(
        reasons(&warn)
            .iter()
            .filter(|r| r.starts_with("re-test asked for cif-0001 after payments-api 1.5.0 in prod"))
            .count(),
        1,
        "{warn}"
    );

    let fail = gate(&srv, "?retest=fail").await;
    assert_eq!(fail["verdict"], "fail", "{fail}");
    assert_eq!(reasons(&fail), reasons(&warn));

    test_the_new_version(&srv).await;

    let answered = gate(&srv, "?retest=fail").await;
    assert_eq!(answered["verdict"], "pass", "{answered}");
    assert_eq!(answered["retest"]["state"], "none");
    assert_eq!(answered["retest"]["open"], json!([]));
}

#[tokio::test]
async fn the_gate_names_the_open_retest_its_finding_and_the_dora_rows_of_the_target() {
    let srv = bumped_server().await;
    let finding_id = retest_findings(&srv).await[0]["id"].clone();

    let body = gate(&srv, "").await;

    assert_eq!(
        body["functions"],
        json!([{"id": "cif-0001", "name": "Payments", "tier": "critical"}])
    );
    let open = &body["retest"]["open"];
    assert_eq!(open.as_array().unwrap().len(), 1, "{body}");
    let retest = &open[0];
    assert_eq!(retest["function"], "cif-0001");
    assert_eq!(retest["requirement"], CHANGE_ROW);
    assert_eq!(retest["environment"], "prod");
    assert_eq!(retest["state"], "asked");
    assert_eq!(retest["kinds"], json!(["dr", "chaos"]));
    assert_eq!(retest["finding_id"], finding_id);
    assert_eq!(retest["suppression"], Value::Null);
    let change = &retest["changes"][0];
    assert_eq!(
        (&change["service"], &change["version"], &change["previous"]),
        (&json!("payments-api"), &json!("1.5.0"), &json!("1.4.2"))
    );
    assert_eq!(change["origin"], "observed");

    let dora = &body["dora"];
    assert_eq!(dora["lei"], "529900T8BM49AURSDO55");
    assert_eq!(dora["profile"], "full");
    assert!(dora["registry_version"].is_string(), "{dora}");
    let row = dora["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == CHANGE_ROW)
        .unwrap_or_else(|| panic!("no change row in {dora}"));
    let (status, article) = get(&srv.base, "/api/dora/11").await;
    assert_eq!(status, 200, "{article}");
    let shown = article["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == CHANGE_ROW)
        .unwrap();
    let cell = &shown["entities"][0];
    assert_eq!(cell["entity_id"], "cif-0001");
    assert_eq!(row["function"], "cif-0001");
    assert_eq!(
        (&row["status"], &row["reason"]),
        (&cell["status"], &cell["reason"]),
        "the gate and the DORA view say the same of the row"
    );
    let counted: u64 = dora["counts"]
        .as_object()
        .unwrap()
        .values()
        .map(|n| n.as_u64().unwrap())
        .sum();
    assert_eq!(counted, dora["rows"].as_array().unwrap().len() as u64);
}

/// payments-api changed in prod only, so a gate of staging has no open
/// re-test, and one of prod has it.
#[tokio::test]
async fn the_environment_of_the_query_narrows_the_open_retests() {
    let srv = bumped_server().await;
    store_runs(
        &srv,
        vec![run("staging-chaos", TestKind::Chaos, "staging", 6, None)],
    )
    .await;

    let staging = gate(&srv, "?env=staging&retest=fail").await;
    let prod = gate(&srv, "?env=prod&retest=fail").await;

    assert_eq!(staging["verdict"], "pass", "{staging}");
    assert_eq!(staging["retest"]["open"], json!([]));
    assert_eq!(staging["retest"]["state"], "none");
    assert_eq!(prod["verdict"], "fail", "{prod}");
    assert_eq!(prod["retest"]["open"][0]["environment"], "prod");
}

#[tokio::test]
async fn an_accepted_retest_finding_holds_no_gate() {
    let srv = bumped_server().await;
    let id = retest_findings(&srv).await[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (status, row) = post(
        &srv.base,
        &format!("/api/risks/{id}/suppress"),
        json!({"reason": "re-test booked for Friday", "expires_in_days": 7, "actor": "ops"}),
    )
    .await;
    assert_eq!(status, 201, "{row}");

    let body = gate(&srv, "?retest=fail").await;
    assert_eq!(body["verdict"], "pass", "{body}");
    let retest = &body["retest"]["open"][0];
    assert_eq!(retest["suppression"]["reason"], "re-test booked for Friday");
    assert_eq!(retest["suppression"]["expires_at_ns"], row["expires_at_ns"]);
    assert_eq!(body["retest"]["state"], "asked");
}

#[tokio::test]
async fn the_gate_previews_whether_a_new_version_would_ask_for_a_retest() {
    let srv = bumped_server().await;

    let minor = gate(&srv, "?env=prod&version=1.6.0").await;
    assert_eq!(
        minor["retest"]["preview"],
        json!({
            "version": "1.6.0",
            "previous": "1.5.0",
            "environment": "prod",
            "substantive": true,
            "rows": [CHANGE_ROW],
        })
    );

    let patch = gate(&srv, "?env=prod&version=1.5.1").await;
    assert_eq!(patch["retest"]["preview"]["substantive"], false);
    assert_eq!(patch["retest"]["preview"]["rows"], json!([]));

    store_runs(
        &srv,
        vec![run("staging-dr", TestKind::Dr, "staging", 1, Some("1.6.0"))],
    )
    .await;
    let tested = gate(&srv, "?env=prod&version=1.6.0").await;
    assert_eq!(tested["retest"]["preview"]["substantive"], true);
    assert_eq!(
        tested["retest"]["preview"]["rows"],
        json!([]),
        "a passing dr run in staging tested 1.6.0 before it reached prod"
    );

    let none = gate(&srv, "").await;
    assert_eq!(none["retest"]["preview"], Value::Null);
}

/// The target of the DR register of `system` in `env`.
async fn dr_target(srv: &TestServer, system: &str, env: &str) -> Value {
    let (status, body) = get(&srv.base, "/api/dr").await;
    assert_eq!(status, 200, "{body}");
    body["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["system"] == system && t["environment"] == env)
        .cloned()
        .unwrap_or_else(|| panic!("no target {system} in {env}: {body}"))
}

#[tokio::test]
async fn a_recorded_change_makes_a_dr_target_of_the_function_due_until_a_passing_run() {
    let srv = spawn_server().await;
    let declared = tumult_compliance::dora::register::parse(FIRM).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    store_runs(
        &srv,
        vec![
            run("payments-dr", TestKind::Dr, "prod", 6, None),
            run("payments-dr-staging", TestKind::Dr, "staging", 6, None),
        ],
    )
    .await;
    assert_eq!(
        dr_target(&srv, "payments-api", "prod").await["cause"],
        "interval"
    );
    let changed_at_ns = now_ns() - 3 * HOUR_NS;
    let (status, change) = post(
        &srv.base,
        "/api/changes",
        json!({"service": "payments-api", "environment": "prod", "version": "1.5.0",
               "changed_at_ns": changed_at_ns, "source": "ci", "reference": "abc123",
               "by": "release-bot"}),
    )
    .await;
    assert_eq!(status, 201, "{change}");

    let due = dr_target(&srv, "payments-api", "prod").await;

    assert_eq!(due["cause"], "change", "{due}");
    assert_eq!(due["state"], "due");
    let due_at_ns = changed_at_ns + 30 * 24 * HOUR_NS;
    assert_eq!(due["next_due_at_ns"], due_at_ns);
    let retest = &due["retest"];
    assert_eq!(
        (
            &retest["function"],
            &retest["requirement"],
            &retest["state"]
        ),
        (&json!("cif-0001"), &json!(CHANGE_ROW), &json!("asked"))
    );
    assert_eq!(retest["due_at_ns"], due_at_ns);
    let cause = &retest["changes"][0];
    assert_eq!(cause["id"], change["id"]);
    assert_eq!(
        (&cause["version"], &cause["origin"], &cause["reference"]),
        (&json!("1.5.0"), &json!("declared"), &json!("abc123"))
    );
    let staging = dr_target(&srv, "payments-api", "staging").await;
    assert_eq!(
        (&staging["cause"], &staging["retest"], &staging["state"]),
        (&json!("interval"), &Value::Null, &json!("ok")),
        "the change was in prod"
    );
    let (_, view) = get(&srv.base, "/api/dr").await;
    assert_eq!(view["summary"]["states"]["due"], 1, "{view}");

    store_runs(
        &srv,
        vec![run("payments-dr-after", TestKind::Dr, "prod", 1, None)],
    )
    .await;

    let answered = dr_target(&srv, "payments-api", "prod").await;
    assert_eq!(
        (&answered["cause"], &answered["retest"], &answered["state"]),
        (&json!("interval"), &Value::Null, &json!("ok")),
        "{answered}"
    );
}

#[tokio::test]
async fn a_bad_retest_setting_or_version_is_refused() {
    let srv = bumped_server().await;
    let long = format!("?version={}", "9".repeat(300));
    for query in [
        "?retest=maybe",
        "?retest=",
        "?version=1.%0A0",
        long.as_str(),
    ] {
        let (status, body) = get(&srv.base, &format!("/api/gate/payments-api{query}")).await;
        assert_eq!(status, 400, "{query}: {body}");
        assert!(body["error"].is_string(), "{body}");
    }
}

/// The firm's register and a passing dr run of payments-api in prod six
/// hours ago, with no telemetry: the team records each deploy.
async fn recorded_server() -> TestServer {
    let srv = spawn_server().await;
    let declared = tumult_compliance::dora::register::parse(FIRM).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    store_runs(
        &srv,
        vec![run("payments-dr", TestKind::Dr, "prod", 6, None)],
    )
    .await;
    srv
}

/// Record that payments-api went from `previous` to `version` in `env`
/// `hours` ago, as a CI job does.
async fn record(
    srv: &TestServer,
    version: &str,
    previous: Option<&str>,
    env: Option<&str>,
    hours: i64,
) {
    let (status, body) = post(
        &srv.base,
        "/api/changes",
        json!({"service": "payments-api", "environment": env, "version": version,
               "previous_version": previous, "changed_at_ns": now_ns() - hours * HOUR_NS,
               "source": "ci", "by": "release-bot"}),
    )
    .await;
    assert_eq!(status, 201, "{body}");
}

/// The change row of cif-0001 in a gate answer.
fn change_row(body: &Value) -> Value {
    body["dora"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == CHANGE_ROW && r["function"] == "cif-0001")
        .cloned()
        .unwrap_or_else(|| panic!("no change row in {body}"))
}

/// The versions of the changes of the one open re-test of a gate answer.
fn open_versions(body: &Value) -> Vec<&str> {
    let open = body["retest"]["open"].as_array().unwrap();
    assert_eq!(open.len(), 1, "{body}");
    open[0]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["version"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_run_between_two_deploys_of_one_day_answers_the_first_and_the_row_keeps_it() {
    let srv = recorded_server().await;
    record(&srv, "1.6.0", Some("1.5.0"), Some("prod"), 3).await;
    store_runs(
        &srv,
        vec![run("payments-dr-between", TestKind::Dr, "prod", 2, None)],
    )
    .await;
    let answered = gate(&srv, "?env=prod").await;
    assert_eq!(answered["retest"]["state"], "none", "{answered}");

    record(&srv, "1.7.0", Some("1.6.0"), Some("prod"), 1).await;
    let body = gate(&srv, "?env=prod").await;

    assert_eq!(open_versions(&body), ["1.7.0"]);
    assert_eq!(
        change_row(&body)["status"],
        change_row(&answered)["status"],
        "the row keeps the value of the run between the deploys"
    );
    assert_ne!(change_row(&body)["status"], "no_events", "{body}");
}

#[tokio::test]
async fn a_deploy_recorded_with_no_version_before_it_compares_with_the_deploy_recorded_before() {
    let srv = recorded_server().await;
    record(&srv, "2.1.1", Some("2.1.0"), Some("prod"), 3).await;
    record(&srv, "2.1.2", None, Some("prod"), 1).await;

    let body = gate(&srv, "?env=prod&retest=fail").await;

    assert_eq!(body["retest"]["open"], json!([]), "{body}");
    assert_eq!(body["retest"]["state"], "none");
    assert_eq!(body["verdict"], "pass", "a patch release holds nothing");
}

/// payments-api runs 1.5.0 in prod since three hours ago, by its
/// telemetry. The preview compares a new version with the version
/// deployed last there, seen in the telemetry or recorded.
#[tokio::test]
async fn the_gate_preview_compares_with_the_version_seen_or_recorded_last() {
    let srv = bumped_server().await;
    record(&srv, "0.9.0", None, Some("prod"), 10).await;

    let seen = gate(&srv, "?env=prod&version=1.5.1").await;
    assert_eq!(
        seen["retest"]["preview"]["previous"], "1.5.0",
        "the telemetry saw 1.5.0 after the recorded 0.9.0: {seen}"
    );

    record(&srv, "1.6.0", Some("1.5.0"), Some("prod"), 1).await;
    let patch = gate(&srv, "?env=prod&version=1.6.1").await;
    assert_eq!(
        patch["retest"]["preview"],
        json!({
            "version": "1.6.1",
            "previous": "1.6.0",
            "environment": "prod",
            "substantive": false,
            "rows": [],
        })
    );
    let minor = gate(&srv, "?version=1.7.0").await;
    assert_eq!(
        (
            &minor["retest"]["preview"]["previous"],
            &minor["retest"]["preview"]["environment"],
            &minor["retest"]["preview"]["substantive"]
        ),
        (&json!("1.6.0"), &json!("prod"), &json!(true)),
        "every environment: {minor}"
    );
    store_runs(
        &srv,
        vec![run("staging-chaos", TestKind::Chaos, "staging", 6, None)],
    )
    .await;
    let staging = gate(&srv, "?env=staging&version=1.6.1").await;
    assert_eq!(staging["retest"]["preview"]["previous"], Value::Null);
}

/// A change recorded with no environment asks for a test in any
/// environment, so the gate of prod holds it, as the DR page does.
#[tokio::test]
async fn the_gate_of_one_environment_keeps_a_retest_whose_change_names_no_environment() {
    let srv = recorded_server().await;
    record(&srv, "2.2.0", Some("2.1.2"), None, 1).await;

    let prod = gate(&srv, "?env=prod&retest=fail").await;

    assert_eq!(open_versions(&prod), ["2.2.0"]);
    assert_eq!(prod["retest"]["open"][0]["environment"], Value::Null);
    assert_eq!(prod["retest"]["state"], "asked");
    assert_eq!(prod["verdict"], "fail", "{prod}");
    let every = gate(&srv, "?retest=fail").await;
    assert_eq!(every["retest"]["open"], prod["retest"]["open"]);
}
