//! A tier T3 run re-runs the autopilot gate at approval. The gate holds it
//! when an SLO it names is active, in freeze, and sets `freeze_holds`: the
//! approval is refused with the rule and the reason, and the run stays
//! pending. It does so with an autopilot policy and without one. In every
//! other case the approval starts the run. Each test runs on a real lake
//! in a temp dir.

use serde_json::{json, Value};
use tumult_core::slo::{EventCounts, SloDefinition};
use tumult_lake::{last_complete_day, SloDay, SloDayKey, SloStatus};

use crate::common::*;

/// One fault with a rollback and an objective that names the SLO
/// `orders-availability`. In `prod` it is tier T3.
pub(crate) const NAMING: &str = "
title: slo freeze approval experiment
nfr[1]:
  - id: errors
    kind: error_rate
    metric: during.error_rate
    operator: lte
    threshold: 0.5
    slo: orders-availability
method[1]:
  - name: action-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
rollbacks[1]:
  - name: rollback-1
    activity_type: action
    provider:
      type: native
      plugin: test
      function: noop
";

/// A policy that lets every rule pass for a run that a person asked for.
const POLICY: &str = "[autopilot]\nenabled = true\n";

/// The rule that holds a run in a frozen budget.
const RULE: &str = "slo.no_freeze_hold";

const FREEZE_HOLDS: &str = "policy:\n  freeze_holds: true\n";

/// 100 bad of 1,000 events: the budget is spent, so the SLO is in freeze.
const SPENT: u64 = 900;
/// 7 bad of 1,000 events: 30 % of the budget left, so the SLO is in care.
const CARE: u64 = 993;

/// A server whose policy lets every rule pass, with the SLO of [`NAMING`]
/// in freeze.
pub(crate) async fn server_in_freeze() -> TestServer {
    let srv = spawn_server_with_autopilot_policy(POLICY, &[]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Active, SPENT).await;
    srv
}

/// Keep the orders SLO with `policy` lines and `status`, with `good` of
/// 1,000 events on its last complete day.
async fn keep_orders_slo(srv: &TestServer, policy: &str, status: SloStatus, good: u64) {
    let yaml = format!(
        "id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
{policy}"
    );
    exec_write(srv, move |writer| {
        let slo = SloDefinition::from_yaml(&yaml).map_err(|e| e.to_string())?;
        let version = writer
            .save_slo(&slo, status, "alice", now_ns())
            .map_err(|e| e.to_string())?;
        let key = SloDayKey {
            slo_id: slo.id().to_string(),
            version,
            environment: None,
        };
        let day = SloDay {
            day: last_complete_day(now_ns()),
            counts: EventCounts::new(good, 1_000).ok_or("more good than valid events")?,
        };
        writer
            .store_slo_days(&key, &[day], now_ns())
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

/// Register `toon` and ask for a run of it in `prod`, as another person
/// than the one who approves; the run id. The run waits for approval as
/// tier T3.
async fn t3_run(srv: &TestServer, toon: &str) -> String {
    let base = srv.base.as_str();
    let (status, body) = post(base, "/api/runs/validate", json!({"toon": toon})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], true, "{body}");
    let registry_id = body["registry_id"].as_str().unwrap();
    let (status, body) = post(
        base,
        "/api/runs",
        json!({"registry_id": registry_id, "env": "prod"}),
    )
    .await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["tier"], "T3", "{body}");
    crate::runs::asked_by_another_person(srv).await;
    body["run_id"].as_str().unwrap().to_string()
}

async fn approve(base: &str, run_id: &str) -> (u16, Value) {
    let shown = crate::one_approver::shown_without_sign_in(base, run_id).await;
    post(base, &format!("/api/runs/{run_id}/approve"), shown).await
}

/// The approval of `run_id` is refused by the freeze rule, with a reason
/// that names the SLO, and the run still waits.
async fn assert_held(base: &str, run_id: &str) {
    let (status, body) = approve(base, run_id).await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body["rule"], RULE, "{body}");
    let reason = body["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains("the SLO orders-availability is in freeze and its policy holds such runs"),
        "{body}"
    );
    assert!(reason.contains("The error budget is spent"), "{body}");
    let (_, run) = get(base, &format!("/api/runs/{run_id}")).await;
    assert_eq!(run["run"]["state"], "pending_approval", "{run}");
}

/// The approval of `run_id` starts it.
async fn assert_started(base: &str, run_id: &str) {
    let (status, body) = approve(base, run_id).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "queued", "{body}");
}

#[tokio::test]
async fn an_approval_is_held_by_an_active_slo_in_freeze_that_holds_and_names_it() {
    let srv = spawn_server_with_autopilot_policy(POLICY, &[NAMING]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Active, SPENT).await;
    let run_id = t3_run(&srv, NAMING).await;

    assert_held(&srv.base, &run_id).await;
}

#[tokio::test]
async fn an_approval_is_held_by_an_slo_in_freeze_on_a_daemon_without_an_autopilot_policy() {
    let srv = spawn_server_with_definitions(&[NAMING]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Active, SPENT).await;
    let run_id = t3_run(&srv, NAMING).await;

    assert_held(&srv.base, &run_id).await;
}

#[tokio::test]
async fn an_approval_is_not_held_by_an_slo_in_freeze_without_freeze_holds() {
    let srv = spawn_server_with_autopilot_policy(POLICY, &[NAMING]).await;
    keep_orders_slo(&srv, "", SloStatus::Active, SPENT).await;
    let run_id = t3_run(&srv, NAMING).await;

    assert_started(&srv.base, &run_id).await;
}

#[tokio::test]
async fn an_approval_is_not_held_by_an_slo_in_care() {
    let srv = spawn_server_with_autopilot_policy(POLICY, &[NAMING]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Active, CARE).await;
    let run_id = t3_run(&srv, NAMING).await;

    assert_started(&srv.base, &run_id).await;
}

#[tokio::test]
async fn an_approval_is_not_held_by_a_draft_slo_in_freeze() {
    let srv = spawn_server_with_autopilot_policy(POLICY, &[NAMING]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Draft, SPENT).await;
    let run_id = t3_run(&srv, NAMING).await;

    assert_started(&srv.base, &run_id).await;
}

#[tokio::test]
async fn an_approval_of_a_run_that_names_no_slo_is_not_held() {
    let srv = spawn_server_with_autopilot_policy(POLICY, &[]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Active, SPENT).await;
    let run_id = t3_run(&srv, RUN_TOON).await;

    assert_started(&srv.base, &run_id).await;
}

/// A dry run says so before anyone asks for the run, in the same words.
#[tokio::test]
async fn a_dry_run_names_the_slo_in_freeze_that_would_hold_the_approval() {
    let srv = spawn_server_with_definitions(&[NAMING]).await;
    keep_orders_slo(&srv, FREEZE_HOLDS, SloStatus::Active, SPENT).await;
    let toon = json!({"toon": NAMING});
    let (_, body) = post(&srv.base, "/api/runs/validate", toon).await;
    let ask = json!({"registry_id": body["registry_id"], "env": "prod"});

    let (_, body) = post(&srv.base, "/api/runs/dry-run", ask).await;

    let hold = &body["refusals"][0];
    assert_eq!(hold["rule"], RULE, "{body}");
    assert_eq!(hold["stops"], "approval", "{body}");
    let reason = hold["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains("the SLO orders-availability is in freeze and its policy holds such runs"),
        "{body}"
    );
}
