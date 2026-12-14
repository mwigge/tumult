//! The learn labs of the demo stack send their runs to the Krönika of the
//! demo, as `tumult run` sends a journal (`POST /api/import/journal`). The
//! org file of the demo (demo/kronika/org.yaml) gives the labs a legal
//! entity of their own, Tumult Learning Lab, whose functions bind the lab
//! targets. These tests read that file and run on a real lake.

use std::path::Path;

use serde_json::{json, Value};
use tumult_lake::SpanRow;

use crate::common::*;

const DEMO_LEI: &str = "529900T8BM49AURSDO55";
const LAB_LEI: &str = "TMLT00LEARNLAB000165";
/// The DORA view of one past year, so the view is the same at every call.
const YEAR: &str = "2025";
/// 2025-06-02, a day inside that year.
const DAY_NS: i64 = 1_748_822_400 * NS;

/// A server with the org file of the demo stack, its register in the lake.
async fn demo_stack_server() -> TestServer {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo/kronika/org.yaml");
    let text = std::fs::read_to_string(&path).unwrap();
    let srv = spawn_server_with_org(&text).await;
    let declared = tumult_compliance::dora::register::load(&path).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    srv
}

/// The journal of a finished run of `title` on `system` in `env`, `hours`
/// after the start of `DAY_NS`.
fn journal(id: &str, title: &str, system: &str, env: &str, hours: i64) -> Value {
    let started = DAY_NS + hours * 3_600 * NS;
    json!({
        "experiment_title": title,
        "experiment_id": id,
        "status": "completed",
        "started_at_ns": started,
        "ended_at_ns": started + 60 * NS,
        "duration_ms": 60_000,
        "steady_state_before": null,
        "steady_state_after": null,
        "method_results": [],
        "rollback_results": [],
        "estimate": null,
        "baseline_result": null,
        "during_result": null,
        "post_result": null,
        "load_result": null,
        "analysis": null,
        "regulatory": null,
        "target": {"system": system, "environment": env},
    })
}

/// Send a journal as `tumult run` does, and check that it was stored.
async fn import(srv: &TestServer, journal: Value) {
    let resp = reqwest::Client::new()
        .post(format!("{}/api/import/journal", srv.base))
        .json(&json!({"journal": journal, "experiment": null}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["ingested"], true, "{body}");
}

/// The DORA view of the legal entity `lei` for `YEAR`, as the bytes the
/// API answers with.
async fn dora_view(srv: &TestServer, lei: &str) -> String {
    let path = format!("/api/dora?lei={lei}&year={YEAR}");
    let (status, _, body) = get_with(&srv.base, &path, &[]).await;
    assert_eq!(status, 200, "{body}");
    body
}

/// A run of each lab target: the shop, the DR pair and its orders app, and
/// the teaching API of the chaos lab.
async fn import_lab_runs(srv: &TestServer) {
    for (id, title, system) in [
        (
            "lab-run-chaos",
            "lab chaos latency on the teaching API",
            "chaos-target",
        ),
        ("lab-run-shop", "lab load step on the shop", "shop"),
        ("lab-run-orders", "lab restore after data loss", "dr-orders"),
        (
            "lab-run-pair",
            "lab failover of the lab pair",
            "lab-pg-primary",
        ),
    ] {
        import(srv, journal(id, title, system, "lab", 2)).await;
    }
}

/// A server with the org file of the demo and one run of the demo, which
/// the DORA view of Demo Firm counts.
async fn demo_stack_with_a_demo_run() -> TestServer {
    let srv = demo_stack_server().await;
    let empty = dora_view(&srv, DEMO_LEI).await;
    let worker = "api-worker freeze — heartbeat recovers after SIGSTOP injection";
    import(&srv, journal("demo-run", worker, "api-worker", "demo", 1)).await;
    assert_ne!(
        dora_view(&srv, DEMO_LEI).await,
        empty,
        "the demo run counts"
    );
    srv
}

#[tokio::test]
async fn lab_runs_leave_the_dora_view_of_demo_firm_byte_identical() {
    let srv = demo_stack_with_a_demo_run().await;
    let before = dora_view(&srv, DEMO_LEI).await;

    import_lab_runs(&srv).await;

    assert_eq!(dora_view(&srv, DEMO_LEI).await, before);
}

/// The trace the runner sends for the lab run `lab-run-orders` when a
/// script step runs: its root, a probe, and the `script.execute` span the
/// plugin opens under the probe, with no run id and no environment.
fn lab_trace_with_a_script_step() -> Vec<SpanRow> {
    let at = DAY_NS + 2 * 3_600 * NS;
    let span = |id: &str, parent: Option<&str>, name: &str, offset: i64| SpanRow {
        ts_ns: at + offset,
        trace_id: "d85136f7c9192fb0fd69b10f2334efcb".into(),
        span_id: id.into(),
        parent_span_id: parent.map(str::to_string),
        span_name: name.into(),
        span_kind: "Internal".into(),
        status_code: "Unset".into(),
        service_name: "tumult".into(),
        events: "[]".into(),
        ..SpanRow::default()
    };
    let root = SpanRow {
        experiment_id: Some("lab-run-orders".into()),
        experiment_name: Some("lab restore after data loss".into()),
        target_system: Some("dr-orders".into()),
        target_environment: Some("lab".into()),
        ..span("e747cb0e1096a8ff", None, "resilience.experiment", 0)
    };
    let probe = span(
        "777d1ae3961656ca",
        Some("e747cb0e1096a8ff"),
        "resilience.probe",
        NS,
    );
    let script = SpanRow {
        span_attrs: vec![(
            "script.path".into(),
            "/opt/tumult/plugins/tumult-db-postgres/probes/markers-lost.sh".into(),
        )],
        ..span(
            "bea99c9ca7edf19b",
            Some("777d1ae3961656ca"),
            "script.execute",
            2 * NS,
        )
    };
    vec![root, probe, script]
}

#[tokio::test]
async fn a_lab_run_with_a_script_step_leaves_the_dora_view_of_demo_firm_byte_identical() {
    let srv = demo_stack_with_a_demo_run().await;
    let before = dora_view(&srv, DEMO_LEI).await;

    import_lab_runs(&srv).await;
    let trace = lab_trace_with_a_script_step();
    exec_write(&srv, move |w| {
        w.insert_spans(&trace).map_err(|e| e.to_string())
    })
    .await;

    assert_eq!(dora_view(&srv, DEMO_LEI).await, before);
}

#[tokio::test]
async fn lab_runs_count_for_the_lab_entity() {
    let srv = demo_stack_with_a_demo_run().await;
    let before = dora_view(&srv, LAB_LEI).await;

    import_lab_runs(&srv).await;

    assert_ne!(dora_view(&srv, LAB_LEI).await, before);
}

#[tokio::test]
async fn the_lab_entity_is_scored_under_the_full_framework_with_its_three_functions() {
    let srv = demo_stack_server().await;
    import_lab_runs(&srv).await;

    let view: Value = serde_json::from_str(&dora_view(&srv, LAB_LEI).await).unwrap();
    assert_eq!(view["entity_name"], "Tumult Learning Lab");
    assert_eq!(view["profile"], "full");
    let functions: Vec<(&str, &str)> = view["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["entity_id"].as_str().unwrap(),
                f["tier"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        functions,
        [
            ("lab-0001", "critical"),
            ("lab-0002", "critical"),
            ("lab-0003", "important"),
        ]
    );
}

/// The user `learner` of the labs is scoped to the environment `lab`: a
/// lab run is there for it, and a run of the demo is not.
#[tokio::test]
async fn a_user_scoped_to_the_lab_reads_a_lab_run_and_not_a_demo_run() {
    let srv = demo_stack_server().await;
    import(
        &srv,
        journal("demo-run", "api-worker freeze", "api-worker", "demo", 1),
    )
    .await;
    import_lab_runs(&srv).await;
    let learner = add_scoped_token(&srv, "learner", "operator", &["lab"]).await;

    let (status, body) = get_auth(&srv.base, "/api/experiments/lab-run-chaos", &learner).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = get_auth(&srv.base, "/api/experiments/demo-run", &learner).await;
    assert_eq!(status, 404, "{body}");
}
