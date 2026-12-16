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
pub(crate) const LAB_LEI: &str = "TMLT00LEARNLAB000165";
/// The DORA view of one past year, so the view is the same at every call.
const YEAR: &str = "2025";
/// 2025-06-02, a day inside that year.
const DAY_NS: i64 = 1_748_822_400 * NS;

/// A server with the org file of the demo stack, its register in the lake.
pub(crate) async fn demo_stack_server() -> TestServer {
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
    send(srv, json!({"journal": journal, "experiment": null})).await;
}

/// Post `{journal, experiment}` as `tumult run` does, and check that the
/// run was stored.
async fn send(srv: &TestServer, body: Value) {
    let resp = reqwest::Client::new()
        .post(format!("{}/api/import/journal", srv.base))
        .json(&body)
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

/// The lessons of the performance lab that run, in their order.
const PERF_LESSONS: [&str; 6] = [
    "baseline",
    "tail",
    "soak",
    "saturation",
    "fault",
    "regression",
];
/// 2025-12-01, a day in the last month of `YEAR`: a run of that day is
/// inside the window of 90 days of the Art. 9 row at the end of the year.
const LATE_DAY_NS: i64 = 1_764_547_200 * NS;

/// The run of the performance lesson `lesson`, as `tumult run` sends it:
/// the journal a live run of the lesson wrote (perf-lab/tests/journals),
/// moved to `hours` after the start of `LATE_DAY_NS`, with the experiment
/// of the lesson, filled in as the lab fills it in. Its run id, and the
/// body to post.
fn perf_lab_run(lesson: &str, hours: i64) -> (String, Value) {
    perf_lab_run_at(lesson, LATE_DAY_NS + hours * 3_600 * NS, None)
}

/// The run of the performance lesson `lesson` as `perf_lab_run` builds it,
/// started at `started_at_ns`. With `advice`, each SLO the run names gets
/// it as its test advice when the run started, as `tumult run` reads it
/// from Krönika.
fn perf_lab_run_at(lesson: &str, started_at_ns: i64, advice: Option<&Value>) -> (String, Value) {
    let lab = Path::new(env!("CARGO_MANIFEST_DIR")).join("../perf-lab");
    let path = lab.join(format!("tests/journals/{lesson}.journal.toon"));
    let recorded = tumult_core::journal::read_journal(&path).unwrap();
    let mut journal = tumult_core::types::Journal {
        started_at_ns,
        ended_at_ns: started_at_ns + (recorded.ended_at_ns - recorded.started_at_ns),
        ..recorded
    };
    if let Some(given) = advice {
        for impact in &mut journal.slo_impacts {
            impact.advice_at_start = Some(serde_json::from_value(given.clone()).unwrap());
        }
    }
    let text = std::fs::read_to_string(lab.join(format!("perflab/experiments/{lesson}.toon")))
        .unwrap()
        .replace("${shop}", "http://shop:5000")
        .replace("${python}", "\"python3\"")
        .replace("${helper}", "\"shop_activity.py\"");
    let experiment = tumult_core::engine::parse_experiment(&text).unwrap();
    let id = journal.experiment_id.clone();
    (id, json!({"journal": journal, "experiment": experiment}))
}

/// One run of each lesson of the performance lab that runs, an hour apart.
/// The run id of each lesson, in lesson order.
async fn import_perf_lab_runs(srv: &TestServer) -> Vec<(&'static str, String)> {
    let mut runs = Vec::new();
    for (hours, lesson) in (0_i64..).zip(PERF_LESSONS) {
        let (id, body) = perf_lab_run(lesson, hours);
        send(srv, body).await;
        runs.push((lesson, id));
    }
    runs
}

/// The Art. 9 row of an article document of RTS 2024/1774, as the evidence
/// drawer of the DORA view reads it (`GET /api/dora/rts1774`).
fn art_9_row(article: &Value) -> &Value {
    article["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "rts1774.art9")
        .expect("the Art. 9 row")
}

/// `(run id, outcome, value)` of each record of the Art. 9 row for the
/// function `function`, sorted by run id.
fn art_9_records(article: &Value, function: &str) -> Vec<(String, String, f64)> {
    let row = art_9_row(article);
    let cell = row["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["entity_id"] == function)
        .unwrap_or_else(|| panic!("no cell of {function} in {row}"));
    let mut records: Vec<(String, String, f64)> = cell["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["evidence_id"].as_str().unwrap().to_owned(),
                e["outcome"].as_str().unwrap().to_owned(),
                e["v"].as_f64().unwrap(),
            )
        })
        .collect();
    records.sort_by(|a, b| a.0.cmp(&b.0));
    records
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

/// Lesson 7 of the performance lab reads the capacity row of RTS 2024/1774
/// Art. 9 in the DORA view of Tumult Learning Lab. The row counts the run
/// of each lesson of the lab for Checkout, the function of the shop, and
/// nothing for the other two functions. A run that kept its promises
/// passed; a run that deviated, as four lessons do on purpose, is a failed
/// test, and the house counts it at half of a run that passed.
#[tokio::test]
async fn the_art_9_row_of_the_lab_lists_the_run_of_each_lesson_of_the_performance_lab() {
    let srv = demo_stack_server().await;
    let runs = import_perf_lab_runs(&srv).await;

    let path = format!("/api/dora/rts1774?lei={LAB_LEI}&year={YEAR}");
    let (status, article) = get(&srv.base, &path).await;
    assert_eq!(status, 200, "{article}");

    let mut expected: Vec<(String, String, f64)> = runs
        .iter()
        .map(|(lesson, id)| {
            let passed = matches!(*lesson, "baseline" | "regression");
            let outcome = if passed { "passed" } else { "failed" };
            (
                id.clone(),
                outcome.to_owned(),
                if passed { 1.0 } else { 0.5 },
            )
        })
        .collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(art_9_records(&article, "lab-0001"), expected);
    assert_eq!(art_9_records(&article, "lab-0002"), []);
    assert_eq!(art_9_records(&article, "lab-0003"), []);
}

/// The right answer of the question `id` of lesson 7 of the performance
/// lab, as its manifest (perf-lab/perflab/lessons.json) holds it.
fn art_9_answer(id: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../perf-lab/perflab/lessons.json");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lesson = manifest["lessons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lesson| lesson["id"] == "art9")
        .expect("lesson 7, art9");
    let question = lesson["questions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|question| question["id"] == id)
        .unwrap_or_else(|| panic!("no question {id}"));
    question["answer"].as_str().unwrap().to_owned()
}

/// Each answer of lesson 7 is what the row shows the learner: the function
/// that holds the runs, the note of the row on which runs count and what
/// no run shows, what a failed run counts for, and the window.
#[tokio::test]
async fn the_answers_of_lesson_7_of_the_performance_lab_are_what_the_art_9_row_shows() {
    let srv = demo_stack_server().await;
    import_perf_lab_runs(&srv).await;
    let path = format!("/api/dora/rts1774?lei={LAB_LEI}&year={YEAR}");
    let (status, article) = get(&srv.base, &path).await;
    assert_eq!(status, 200, "{article}");
    let row = art_9_row(&article);

    let holding: Vec<&str> = row["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|cell| !cell["evidence"].as_array().unwrap().is_empty())
        .map(|cell| cell["entity_id"].as_str().unwrap())
        .collect();
    assert_eq!(holding, ["lab-0001"]);
    assert!(art_9_answer("function").starts_with("lab-0001, Checkout"));

    let note = row["help"].as_str().unwrap();
    for words in ["ran its whole plan", "latency, throughput or capacity"] {
        assert!(note.contains(words), "{note}");
        assert!(art_9_answer("which-runs").contains(words));
    }
    assert!(note.contains("procedures") && note.contains("are not seen from a run"));
    assert!(art_9_answer("not-seen").contains("procedures"));

    let failed: Vec<f64> = art_9_records(&article, "lab-0001")
        .into_iter()
        .filter(|(_, outcome, _)| outcome == "failed")
        .map(|(_, _, v)| v)
        .collect();
    assert_eq!(failed, [0.5; 4]);
    assert!(art_9_answer("failed").starts_with("50 %"));
    assert_eq!(
        art_9_answer("window"),
        format!("{} days", row["window_days"])
    );
}

/// Demo Firm is under the simplified framework, and Art. 9 of the RTS is in
/// its Title II, the full framework: the row does not apply to Demo Firm,
/// so the runs of the performance lab never show there.
#[tokio::test]
async fn the_art_9_row_does_not_apply_to_demo_firm() {
    let srv = demo_stack_server().await;
    import_perf_lab_runs(&srv).await;

    let view: Value = serde_json::from_str(&dora_view(&srv, DEMO_LEI).await).unwrap();
    let na: Vec<&str> = view["na"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert!(na.contains(&"rts1774.art9"), "{na:?}");
    let rows = view["expectations"].as_array().unwrap();
    assert!(rows.iter().all(|row| row["id"] != "rts1774.art9"));
}

/// The user `learner` sees the environment `lab` only. Its DORA view with
/// no legal entity named is the view of Tumult Learning Lab, the one firm
/// it has a function of, with the Art. 9 row of its runs: not an empty
/// view of Demo Firm, the first firm of the register.
#[tokio::test]
async fn a_learner_who_names_no_legal_entity_reads_the_dora_view_of_the_lab() {
    let srv = demo_stack_server().await;
    let runs = import_perf_lab_runs(&srv).await;
    let learner = add_scoped_token(&srv, "learner", "operator", &["lab"]).await;

    let (status, view) = get_auth(&srv.base, &format!("/api/dora?year={YEAR}"), &learner).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["lei"], LAB_LEI);
    assert_eq!(view["entity_name"], "Tumult Learning Lab");
    let firms: Vec<&str> = view["legal_entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|firm| firm["name"].as_str().unwrap())
        .collect();
    assert_eq!(firms, ["Tumult Learning Lab"]);
    let art9 = view["expectations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "rts1774.art9")
        .unwrap_or_else(|| panic!("no Art. 9 row in {view}"));
    let best = art9["evidence"]["id"].as_str().unwrap();
    assert!(runs.iter().any(|(_, id)| id == best), "{art9}");
}

/// Lesson 7 of the performance lab in the demo stack, as the learner meets
/// it: `lab-setup` sent the made-up traffic of the three lab targets and
/// `reviewer` activated their SLOs, then `lab-runner` sent the run of each
/// lesson that runs, ten minutes apart, the run of the SLO lesson with the
/// test advice of its SLO at the start. The traffic puts Lab orders and
/// Teaching API in the view of a user of the environment `lab`. Neither
/// holds a load run, so the row has a gap for both. Its column Evidence
/// still opens the runs of the shop, which Checkout holds.
#[tokio::test]
async fn the_art_9_row_links_the_runs_of_the_shop_while_the_lab_targets_send_traffic() {
    let srv = demo_stack_server().await;
    let pages = crate::lab_slo_traffic::set_up(&srv, now_ns() / NS).await;
    let checkout = crate::lab_slo_traffic::page(&pages, "lab-checkout-availability");
    let advice = &checkout["slo"]["test_advice"];
    let runner = add_scoped_token(&srv, "lab-runner", "operator", &[]).await;
    let reader = add_scoped_token(&srv, "lab-reader", "operator", &["lab"]).await;
    let start_ns = now_ns() - 3 * 3_600 * NS;
    let mut runs = Vec::new();
    for (step, lesson) in (0_i64..).zip(PERF_LESSONS.iter().chain(&["slo"])) {
        let started_at_ns = start_ns + step * 10 * 60 * NS;
        let (id, body) = perf_lab_run_at(lesson, started_at_ns, Some(advice));
        let (status, answer) = post_auth(&srv.base, "/api/import/journal", &runner, body).await;
        assert_eq!(
            (status, &answer["ingested"]),
            (200, &json!(true)),
            "{answer}"
        );
        runs.push(id);
    }

    let (status, view) = get_auth(&srv.base, "/api/dora", &reader).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["lei"], LAB_LEI);
    let art9 = view["expectations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "rts1774.art9")
        .unwrap_or_else(|| panic!("no Art. 9 row in {view}"));
    assert_eq!(art9["short"], json!(["lab-0002", "lab-0003"]), "{art9}");
    assert_eq!(art9["actual_text"], "insufficient", "{art9}");
    let linked = art9["evidence"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no evidence to open in {art9}"));
    assert!(runs.iter().any(|id| id == linked), "{art9}");
}
