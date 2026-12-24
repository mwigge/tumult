//! The SLOs a team keeps in the lake: `GET /api/slos`, `GET /api/slos/{id}`,
//! `POST /api/slos`, `POST /api/slo/check` and the decisions
//! `POST /api/slos/{id}/activate` and `/retire`. An operator saves a draft,
//! an approver who did not save it activates it, and a viewer reads each SLO
//! with its attainment, its error budget left and its burn rate. An SLO that
//! breaks a rule is refused and nothing is stored. A caller with
//! environment scopes sees and changes only the SLOs of its environments.

use serde_json::{json, Value};
use tumult_lake::SpanRow;

use crate::common::*;

const DAY_NS: i64 = 86_400 * NS;

/// An availability SLO of the orders service in `environment`.
fn orders(environment: &str, target: f64) -> Value {
    json!({
        "id": "orders-availability",
        "name": "Orders answer",
        "service": "orders-api",
        "environment": environment,
        "sli": {"kind": "availability", "source": "spans", "operations": ["GET /orders"]},
        "objective": {"target": target, "window_days": 28},
        "criticality": "major",
        "alerting": [{"name": "page", "long": "1h", "short": "5m", "burn_rate": 5.0}],
    })
}

/// `count` server spans of `GET /orders` of the orders service in
/// `environment`, three days ago, of which `failed` failed.
fn spans(environment: &str, count: usize, failed: usize) -> Vec<SpanRow> {
    let at = now_ns() - 3 * DAY_NS;
    (0..count)
        .map(|n| SpanRow {
            ts_ns: at + i64::try_from(n).unwrap(),
            trace_id: format!("trace-{environment}-{n}"),
            span_id: format!("span-{environment}-{n}"),
            span_name: "GET /orders".into(),
            span_kind: "Server".into(),
            duration_ns: NS / 50,
            status_code: if n < failed { "Error" } else { "Ok" }.into(),
            service_name: "orders-api".into(),
            target_environment: Some(environment.into()),
            span_attrs: vec![("http.route".into(), "GET /orders".into())],
            events: "[]".into(),
            ..SpanRow::default()
        })
        .collect()
}

async fn insert_spans(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// POST `body` with no token, as a client of a daemon without users.
async fn post_open(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

/// The SLOs that `token` reads in the list.
async fn listed(srv: &TestServer, token: &str) -> Vec<Value> {
    let (status, body) = get_auth(&srv.base, "/api/slos", token).await;
    assert_eq!(status, 200, "{body}");
    body["slos"].as_array().unwrap().clone()
}

fn close(found: &Value, want: f64) -> bool {
    found
        .as_f64()
        .is_some_and(|found| (found - want).abs() < 1e-9)
}

#[tokio::test]
async fn an_operator_saves_a_draft_and_a_viewer_reads_its_numbers_at_once() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;
    insert_spans(&srv, spans("prod", 200, 10)).await;

    let (status, saved) = post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;

    assert_eq!(status, 201, "{saved}");
    assert_eq!(
        saved,
        json!({"id": "orders-availability", "version": 1, "status": "draft", "added": true})
    );
    let slos = listed(&srv, &viewer).await;
    assert_eq!(slos.len(), 1, "{slos:?}");
    let slo = &slos[0];
    for (field, want) in [
        ("id", json!("orders-availability")),
        ("name", json!("Orders answer")),
        ("service", json!("orders-api")),
        ("environment", json!("prod")),
        ("kind", json!("availability")),
        ("window_days", json!(28)),
        ("criticality", json!("major")),
        ("status", json!("draft")),
        ("version", json!(1)),
        ("saved_by", json!("ada")),
    ] {
        assert_eq!(slo[field], want, "{field}: {slo}");
    }
    let evaluation = &slo["evaluation"];
    assert_eq!(
        (&evaluation["good"], &evaluation["valid"]),
        (&json!(190), &json!(200)),
        "the days of the window are counted when the SLO is saved: {evaluation}"
    );
    assert!(close(&evaluation["attainment"], 0.95), "{evaluation}");
    assert!(close(&evaluation["budget_left"], 0.5), "{evaluation}");
    assert!(close(&evaluation["burn_rate"], 0.5), "{evaluation}");
    assert_eq!(evaluation["met"], json!(true), "{evaluation}");
    assert_eq!(evaluation["covered_days"], json!(28), "{evaluation}");
}

#[tokio::test]
async fn a_retried_save_adds_no_version_and_a_change_adds_one() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;

    let (_, first) = post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    let (again_status, again) =
        post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    let (changed_status, changed) =
        post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.95)).await;

    assert_eq!(first["version"], json!(1), "{first}");
    assert_eq!(again_status, 200, "{again}");
    assert_eq!(
        again,
        json!({"id": "orders-availability", "version": 1, "status": "draft", "added": false})
    );
    assert_eq!(changed_status, 201, "{changed}");
    assert_eq!(changed["version"], json!(2), "{changed}");
}

#[tokio::test]
async fn only_an_operator_saves_and_only_an_approver_decides() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let approver = add_scoped_token(&srv, "bo", "approver", &[]).await;

    let (status, body) = post_auth(&srv.base, "/api/slos", &viewer, orders("prod", 0.9)).await;
    assert_eq!(status, 403, "{body}");
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    for path in [
        "/api/slos/orders-availability/activate",
        "/api/slos/orders-availability/retire",
    ] {
        let (status, body) = post_auth(&srv.base, path, &operator, json!({})).await;
        assert_eq!(status, 403, "{path}: {body}");
    }

    let (status, active) = post_auth(
        &srv.base,
        "/api/slos/orders-availability/activate",
        &approver,
        json!({}),
    )
    .await;

    assert_eq!(status, 200, "{active}");
    assert_eq!(
        active,
        json!({"id": "orders-availability", "version": 2, "status": "active", "added": true})
    );
    let slos = listed(&srv, &viewer).await;
    assert_eq!(
        (
            &slos[0]["status"],
            &slos[0]["version"],
            &slos[0]["saved_by"]
        ),
        (&json!("active"), &json!(2), &json!("bo"))
    );
}

#[tokio::test]
async fn the_approver_who_saved_a_draft_may_not_activate_it() {
    let srv = spawn_server().await;
    let author = add_scoped_token(&srv, "ada", "approver", &[]).await;
    let second = add_scoped_token(&srv, "bo", "approver", &[]).await;
    post_auth(&srv.base, "/api/slos", &author, orders("prod", 0.9)).await;
    let activate = "/api/slos/orders-availability/activate";

    let (own_status, own) = post_auth(&srv.base, activate, &author, json!({})).await;
    let (status, active) = post_auth(&srv.base, activate, &second, json!({})).await;

    assert_eq!(own_status, 403, "{own}");
    assert_eq!(
        own["error"],
        json!("ada saved this draft of the SLO orders-availability, so another person has to activate it. Ask a user with the approver or the admin role."),
        "the words of the SLO flow, not of a run approval"
    );
    assert_eq!(status, 200, "{active}");
    assert_eq!(active["status"], json!("active"));
}

#[tokio::test]
async fn while_sign_in_is_off_the_open_identity_saves_and_activates() {
    let srv = spawn_server().await;

    let (saved_status, saved) = post_open(&srv.base, "/api/slos", orders("prod", 0.9)).await;
    let (status, active) = post_open(
        &srv.base,
        "/api/slos/orders-availability/activate",
        json!({}),
    )
    .await;

    assert_eq!(saved_status, 201, "{saved}");
    assert_eq!(status, 200, "{active}");
    assert_eq!(active["status"], json!("active"));
}

#[tokio::test]
async fn an_slo_that_breaks_a_rule_is_refused_and_nothing_is_stored() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let mut unknown_field = orders("prod", 0.9);
    unknown_field["owner"] = json!("team-a");

    for (body, says) in [
        (
            orders("prod", 1.5),
            "objective.target must be above 0 and below 1",
        ),
        (unknown_field, "unknown field `owner`"),
        (json!({"id": "orders"}), "missing field `name`"),
    ] {
        for path in ["/api/slos", "/api/slo/check"] {
            let (status, answer) = post_auth(&srv.base, path, &operator, body.clone()).await;
            assert_eq!(status, 400, "{path}: {answer}");
            let error = answer["error"].as_str().unwrap();
            assert!(error.contains(says), "{path}: {error}");
        }
    }
    assert_eq!(listed(&srv, &operator).await, Vec::<Value>::new());
}

#[tokio::test]
async fn the_check_gives_the_file_of_a_valid_slo_and_stores_nothing() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;

    let (status, answer) =
        post_auth(&srv.base, "/api/slo/check", &viewer, orders("prod", 0.9)).await;

    assert_eq!(status, 200, "{answer}");
    let yaml = answer["yaml"].as_str().unwrap();
    let read = tumult_core::slo::SloDefinition::from_yaml(yaml).unwrap();
    assert_eq!(
        (read.id(), read.target(), read.environment()),
        ("orders-availability", 0.9, Some("prod"))
    );
    assert_eq!(listed(&srv, &viewer).await, Vec::<Value>::new());
}

#[tokio::test]
async fn an_slo_the_lake_does_not_keep_is_not_found() {
    let srv = spawn_server().await;
    let approver = add_scoped_token(&srv, "bo", "approver", &[]).await;

    let (status, body) = get_auth(&srv.base, "/api/slo/checkout-latency", &approver).await;
    assert_eq!(status, 404, "{body}");
    for decision in ["activate", "retire"] {
        let path = format!("/api/slo/checkout-latency/{decision}");
        let (status, body) = post_auth(&srv.base, &path, &approver, json!({})).await;
        assert_eq!(status, 404, "{path}: {body}");
        assert!(
            body["error"].as_str().unwrap().contains("checkout-latency"),
            "{body}"
        );
    }
}

#[tokio::test]
async fn a_retired_slo_is_saved_again_before_it_is_activated() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let approver = add_scoped_token(&srv, "bo", "approver", &[]).await;
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    let (_, retired) = post_auth(
        &srv.base,
        "/api/slos/orders-availability/retire",
        &approver,
        json!({}),
    )
    .await;

    let (status, refused) = post_auth(
        &srv.base,
        "/api/slos/orders-availability/activate",
        &approver,
        json!({}),
    )
    .await;

    assert_eq!(retired["status"], json!("retired"), "{retired}");
    assert_eq!(status, 409, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("is retired"),
        "{refused}"
    );
}

#[tokio::test]
async fn the_detail_holds_the_file_the_days_the_alerts_and_every_version() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let approver = add_scoped_token(&srv, "bo", "approver", &[]).await;
    insert_spans(&srv, spans("prod", 200, 10)).await;
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    post_auth(
        &srv.base,
        "/api/slos/orders-availability/activate",
        &approver,
        json!({}),
    )
    .await;

    let (status, detail) = get_auth(&srv.base, "/api/slos/orders-availability", &operator).await;

    assert_eq!(status, 200, "{detail}");
    assert_eq!(detail["slo"]["status"], json!("active"), "{detail}");
    assert_eq!(detail["spec"], orders("prod", 0.9), "{detail}");
    let yaml = detail["yaml"].as_str().unwrap();
    assert!(yaml.contains("id: orders-availability"), "{yaml}");
    let days = detail["days"].as_array().unwrap();
    assert_eq!(
        days.len(),
        28,
        "every day of the window is counted: {days:?}"
    );
    let counted: Vec<&Value> = days.iter().filter(|day| day["valid"] != json!(0)).collect();
    assert_eq!(counted.len(), 1, "{days:?}");
    assert_eq!(
        (&counted[0]["good"], &counted[0]["valid"]),
        (&json!(190), &json!(200))
    );
    let spans_day = chrono::DateTime::from_timestamp((now_ns() - 3 * DAY_NS) / NS, 0)
        .unwrap()
        .date_naive()
        .to_string();
    assert_eq!(counted[0]["day"], json!(spans_day), "a day is its UTC date");
    let evaluation = &detail["slo"]["evaluation"];
    assert_eq!(
        (&evaluation["from_day"], &evaluation["to_day"]),
        (&days[0]["day"], &days[27]["day"]),
        "the window runs from its first day to its last"
    );
    assert_eq!(
        detail["alerts"],
        json!([{
            "name": "page",
            "long": "1h",
            "short": "5m",
            "burn_rate": 5.0,
            "firing": null,
            "long_burn_rate": null,
        }]),
        "daily counts cannot tell an hour"
    );
    let versions: Vec<(Value, Value, Value)> = detail["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["version"].clone(),
                v["status"].clone(),
                v["saved_by"].clone(),
            )
        })
        .collect();
    assert_eq!(
        versions,
        [
            (json!(2), json!("active"), json!("bo")),
            (json!(1), json!("draft"), json!("ada")),
        ],
        "newest first"
    );
}

/// The detail of `id` as `token` reads it.
async fn detail_of(srv: &TestServer, id: &str, token: &str) -> Value {
    let (status, detail) = get_auth(&srv.base, &format!("/api/slos/{id}"), token).await;
    assert_eq!(status, 200, "{detail}");
    detail
}

/// The ticket alert of the guide: 3 days and 6 hours at a burn rate of 1.
fn ticket() -> Value {
    json!({"name": "ticket", "long": "3d", "short": "6h", "burn_rate": 1.0})
}

#[tokio::test]
async fn an_alert_reads_its_long_window_when_days_cannot_tell_its_short_one() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    insert_spans(&srv, spans("prod", 200, 10)).await;
    // 5 % of the requests failed three days ago. At 90 % that is half of
    // the budget, a burn rate of 0.5; at 99 % a burn rate of 5.
    let mut quiet = orders("prod", 0.9);
    quiet["alerting"].as_array_mut().unwrap().push(ticket());
    let mut burning = orders("prod", 0.99);
    burning["id"] = json!("orders-strict");
    burning["alerting"] = json!([ticket()]);
    for body in [quiet, burning] {
        let (status, saved) = post_auth(&srv.base, "/api/slos", &operator, body).await;
        assert_eq!(status, 201, "{saved}");
    }

    let quiet = detail_of(&srv, "orders-availability", &operator).await;
    let burning = detail_of(&srv, "orders-strict", &operator).await;

    let page = &quiet["alerts"][0];
    assert_eq!(
        (&page["firing"], &page["long_burn_rate"]),
        (&Value::Null, &Value::Null),
        "days cannot tell an hour: {page}"
    );
    let below = &quiet["alerts"][1];
    assert_eq!(below["firing"], json!(false), "{below}");
    assert!(close(&below["long_burn_rate"], 0.5), "{below}");
    let above = &burning["alerts"][0];
    assert_eq!(
        above["firing"],
        Value::Null,
        "the long window burns at the rate, and days cannot tell 6 hours: {above}"
    );
    assert!(close(&above["long_burn_rate"], 5.0), "{above}");
}

/// An SLO whose operations match no entry span of its service says so, with
/// the entry spans the service has in the window. An SLO whose operations
/// match, or that names none, says nothing: also when its spans came after
/// its days were counted, or are gone after they were.
#[tokio::test]
async fn an_slo_whose_operations_match_no_entry_span_says_so() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let mut late = orders("prod", 0.9);
    late["id"] = json!("orders-late");
    post_auth(&srv.base, "/api/slos", &operator, late).await;
    insert_spans(&srv, spans("prod", 200, 10)).await;
    let mut unmatched = orders("prod", 0.9);
    unmatched["id"] = json!("orders-by-route");
    unmatched["sli"]["operations"] = json!(["/orders", "POST /orders"]);
    let mut every = orders("prod", 0.9);
    every["id"] = json!("orders-every-operation");
    every["sli"].as_object_mut().unwrap().remove("operations");
    let mut quiet = unmatched.clone();
    quiet["id"] = json!("orders-quiet");
    quiet["environment"] = json!("staging");
    let mut quiet_every = every.clone();
    quiet_every["id"] = json!("orders-quiet-every-operation");
    quiet_every["environment"] = json!("staging");
    for slo in [orders("prod", 0.9), unmatched, every, quiet, quiet_every] {
        let (status, saved) = post_auth(&srv.base, "/api/slos", &operator, slo).await;
        assert_eq!(status, 201, "{saved}");
    }

    let found = detail_of(&srv, "orders-by-route", &operator).await;

    assert_eq!(
        found["unmatched_operations"],
        json!({"operations": ["/orders", "POST /orders"], "service_valid": 200}),
        "{found}"
    );
    assert_eq!(
        detail_of(&srv, "orders-quiet", &operator).await["unmatched_operations"],
        json!({"operations": ["/orders", "POST /orders"], "service_valid": 0}),
        "no entry span of the service in its environment"
    );
    for id in [
        "orders-availability",
        "orders-every-operation",
        "orders-quiet-every-operation",
        "orders-late",
    ] {
        let detail = detail_of(&srv, id, &operator).await;
        assert_eq!(
            detail["unmatched_operations"],
            Value::Null,
            "{id}: {detail}"
        );
    }
    exec_write(&srv, |w| {
        w.execute("DELETE FROM spans", [])
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .await;
    let kept = detail_of(&srv, "orders-availability", &operator).await;
    assert_eq!(kept["unmatched_operations"], Value::Null, "{kept}");
}

#[tokio::test]
async fn a_scoped_caller_reads_and_changes_only_the_slos_of_its_environments() {
    let srv = spawn_server().await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;
    let stager = add_scoped_token(&srv, "stager", "approver", &["staging"]).await;
    post_auth(&srv.base, "/api/slos", &admin, orders("prod", 0.9)).await;
    let mut staged = orders("staging", 0.9);
    staged["id"] = json!("staged-orders");

    let (status, saved) = post_auth(&srv.base, "/api/slos", &stager, staged).await;
    assert_eq!(status, 201, "{saved}");
    let mut no_environment = orders("staging", 0.9);
    no_environment["id"] = json!("orders-anywhere");
    no_environment
        .as_object_mut()
        .unwrap()
        .remove("environment");
    for body in [
        orders("staging", 0.95),
        orders("prod", 0.95),
        no_environment.clone(),
    ] {
        let (status, answer) = post_auth(&srv.base, "/api/slos", &stager, body.clone()).await;
        assert_eq!(status, 403, "{body}: {answer}");
    }
    // An SLO that names no environment reads every one.
    let (status, answer) = post_auth(&srv.base, "/api/slos", &admin, no_environment).await;
    assert_eq!(status, 201, "{answer}");

    let ids: Vec<Value> = listed(&srv, &stager)
        .await
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    assert_eq!(ids, [json!("staged-orders")]);
    for id in ["orders-availability", "orders-anywhere"] {
        let (status, body) = get_auth(&srv.base, &format!("/api/slos/{id}"), &stager).await;
        assert_eq!(status, 404, "{id}: {body}");
    }
    let (status, body) = post_auth(
        &srv.base,
        "/api/slos/orders-availability/retire",
        &stager,
        json!({}),
    )
    .await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(listed(&srv, &admin).await.len(), 3);
}

#[tokio::test]
async fn an_slo_in_use_is_a_star_map_node_that_measures_its_service() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let approver = add_scoped_token(&srv, "bo", "approver", &[]).await;
    insert_spans(&srv, spans("prod", 3, 0)).await;
    let mut retired = orders("prod", 0.9);
    retired["id"] = json!("orders-retired");
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    post_auth(&srv.base, "/api/slos", &operator, retired).await;
    post_auth(
        &srv.base,
        "/api/slos/orders-retired/retire",
        &approver,
        json!({}),
    )
    .await;

    let (status, map) = get_auth(&srv.base, "/api/starmap?range=7d", &operator).await;

    assert_eq!(status, 200, "{map}");
    let nodes = map["nodes"].as_array().unwrap();
    let slos: Vec<&Value> = nodes.iter().filter(|n| n["kind"] == "slo").collect();
    assert_eq!(slos.len(), 1, "a retired SLO is not on the map: {slos:?}");
    assert_eq!(slos[0]["id"], json!("slo:orders-availability"));
    assert_eq!(slos[0]["label"], json!("Orders answer"));
    assert_eq!(
        slos[0]["slo"],
        json!({
            "status": "draft",
            "target": 0.9,
            "window_days": 28,
            "attainment": 1.0,
            "budget_left": 1.0,
        }),
        "the node says how the SLO stands, as its page does"
    );
    let service = nodes
        .iter()
        .find(|n| n["id"] == "svc:orders-api")
        .unwrap_or_else(|| panic!("no service node: {nodes:?}"));
    assert_eq!(service["slo_count"], json!(1));
    let measures: Vec<(&Value, &Value)> = map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["rel"] == "measures")
        .map(|e| (&e["from"], &e["to"]))
        .collect();
    assert_eq!(
        measures,
        [(&json!("slo:orders-availability"), &json!("svc:orders-api"))]
    );
}

#[tokio::test]
async fn the_list_and_the_page_give_the_test_advice_of_the_window() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    // 19 bad of 200 at a target of 90 %: 5 % of the budget is left. The
    // spans are of three days ago, so the last day burns nothing.
    insert_spans(&srv, spans("prod", 200, 19)).await;
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;

    let listed = listed(&srv, &operator).await;
    let detail = detail_of(&srv, "orders-availability", &operator).await;

    let advice = &listed[0]["test_advice"];
    assert_eq!(advice["band"], json!("protect"), "{advice}");
    assert!(close(&advice["budget_left"], 0.05), "{advice}");
    assert!(close(&advice["burn_rate"], 0.0), "{advice}");
    assert!(
        close(&listed[0]["evaluation"]["burn_rate"], 0.95),
        "{listed:?}"
    );
    assert_eq!(
        advice["reason"],
        json!(
            "5 % of the error budget is left, under 20 %: run only safe tests and fix \
             reliability first."
        )
    );
    assert_eq!(&detail["slo"]["test_advice"], advice, "{detail}");
}

#[tokio::test]
async fn the_advice_reads_the_thresholds_of_the_policy_of_the_slo() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    // 10 bad of 200 at a target of 90 %: half of the budget is left.
    insert_spans(&srv, spans("prod", 200, 10)).await;
    let mut slo = orders("prod", 0.9);
    slo["policy"] = json!({"room_budget_left": 0.8, "freeze_holds": true});
    let (status, saved) = post_auth(&srv.base, "/api/slos", &operator, slo).await;
    assert_eq!(status, 201, "{saved}");

    let detail = detail_of(&srv, "orders-availability", &operator).await;

    assert_eq!(
        detail["slo"]["test_advice"]["band"],
        json!("care"),
        "{detail}"
    );
    let policy = &detail["spec"]["policy"];
    assert_eq!(policy["room_budget_left"], json!(0.8), "{detail}");
    assert_eq!(policy["protect_budget_left"], json!(0.2), "{detail}");
    assert_eq!(policy["freeze_holds"], json!(true), "{detail}");
    let yaml = detail["yaml"].as_str().unwrap();
    assert!(yaml.contains("freeze_holds: true"), "{yaml}");
}

#[tokio::test]
async fn a_retired_slo_gives_no_advice_and_says_it_is_retired() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    let approver = add_scoped_token(&srv, "bo", "approver", &[]).await;
    // 19 bad of 200 at a target of 90 %: a band to give while in use.
    insert_spans(&srv, spans("prod", 200, 19)).await;
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;
    let (status, retired) = post_auth(
        &srv.base,
        "/api/slos/orders-availability/retire",
        &approver,
        json!({}),
    )
    .await;
    assert_eq!(status, 200, "{retired}");

    let listed = listed(&srv, &operator).await;
    let detail = detail_of(&srv, "orders-availability", &operator).await;

    let no_advice = json!({
        "band": null,
        "reason": "The SLO is retired, so it gives no test advice.",
        "budget_left": null,
        "burn_rate": null,
    });
    assert_eq!(listed[0]["status"], json!("retired"), "{listed:?}");
    assert_eq!(listed[0]["test_advice"], no_advice, "{listed:?}");
    assert_eq!(detail["slo"]["test_advice"], no_advice, "{detail}");
    assert_eq!(listed[0]["evaluation"]["valid"], json!(200), "{listed:?}");
}

#[tokio::test]
async fn an_slo_with_no_event_in_its_window_has_advice_with_no_band() {
    let srv = spawn_server().await;
    let operator = add_scoped_token(&srv, "ada", "operator", &[]).await;
    post_auth(&srv.base, "/api/slos", &operator, orders("prod", 0.9)).await;

    let listed = listed(&srv, &operator).await;

    assert_eq!(
        listed[0]["test_advice"],
        json!({
            "band": null,
            "reason": "The window holds no event yet, so its error budget cannot be read.",
            "budget_left": null,
            "burn_rate": null,
        })
    );
}
