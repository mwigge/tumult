//! Lesson 7 of the DR lab, Read it like an auditor, asks questions whose
//! answers are on the pages of Krönika: the DR page of the orders app, the
//! DORA view of Tumult Learning Lab, the record of the drill by hand and
//! the plan of the fix. These tests store what a lab that ran lessons 1 to
//! 6 sends to Krönika, the way the lab sends it, and check each answer of
//! the lesson (dr-lab/drlab/lessons.json) against what the API returns to
//! the user `learner`.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::common::*;
use crate::lab_evidence::{demo_stack_server, LAB_LEI};

/// The lessons of the DR lab that run Tumult, in their order.
const RUN_LESSONS: [&str; 5] = [
    "backup-restore",
    "rto-rpo",
    "missed-target",
    "switchover",
    "failover",
];
/// The lesson that misses its RPO target on purpose.
const MISSED: &str = "missed-target";
/// The RPO the run of that lesson lost, as the tests of the lab make its
/// journal (dr-lab/tests/conftest.py, `older_backup_journal`).
const MISSED_RPO_S: f64 = 17.027_896;
/// Minutes between two lessons.
const STEP_NS: i64 = 10 * 60 * NS;

fn dr_lab() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../dr-lab")
}

/// The experiment of `lesson`, filled in as the lab fills it in for a run.
fn experiment(lesson: &str) -> Value {
    let path = dr_lab().join(format!("drlab/experiments/{lesson}.toon"));
    let text = std::fs::read_to_string(path)
        .unwrap()
        .replace("\"${orders}", "\"http://dr-orders:8080")
        .replace("\"${pg_primary}", "\"http://lab-pg-primary:8008")
        .replace("\"${pg_standby}", "\"http://lab-pg-standby:8008")
        .replace("${orders}", "\"http://dr-orders:8080\"")
        .replace("${ledger}", "\"orders.ledger\"")
        .replace("${backup}", "\"backups/orders.dump\"");
    serde_json::to_value(tumult_core::engine::parse_experiment(&text).unwrap()).unwrap()
}

/// The verdict of the objective `id` of a journal.
fn verdict<'a>(journal: &'a mut Value, id: &str) -> &'a mut Value {
    journal["objectives"]["verdicts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["nfr_id"] == id)
        .unwrap_or_else(|| panic!("no verdict {id}"))
}

/// The journal a run of `lesson` writes, as the tests of the lab make it
/// (dr-lab/tests/conftest.py, `lesson_journal`). Lessons 1 to 3 are the
/// recorded restore run: lesson 2 with its RTO target of 20 s, lesson 3
/// with its RPO breached, so Tumult marks it deviated. Lessons 4 and 5
/// have journals of their own. Each journal gets the title, the target and
/// the regulatory block of the experiment of the lesson, the run id `id`,
/// and starts at `started_at_ns`.
fn journal(lesson: &str, id: &str, started_at_ns: i64, experiment: &Value) -> Value {
    let file = match lesson {
        "switchover" | "failover" => lesson,
        _ => "backup-restore",
    };
    let path = dr_lab().join(format!("tests/journals/{file}.journal.toon"));
    let recorded = tumult_core::journal::read_journal(&path).unwrap();
    let mut journal = serde_json::to_value(&recorded).unwrap();
    assert_eq!(journal["status"], "completed", "{}", journal["status"]);
    let took = recorded.ended_at_ns - recorded.started_at_ns;
    journal["experiment_id"] = json!(id);
    journal["experiment_title"] = experiment["title"].clone();
    journal["target"] = experiment["target"].clone();
    journal["regulatory"] = experiment["regulatory"].clone();
    journal["started_at_ns"] = json!(started_at_ns);
    journal["ended_at_ns"] = json!(started_at_ns + took);
    if matches!(lesson, "rto-rpo" | MISSED) {
        journal["objectives"]["rto_target_s"] = json!(20);
        verdict(&mut journal, "rto")["threshold"] = json!(20);
    }
    if lesson == MISSED {
        journal["status"] = json!("deviated");
        journal["objectives"]["rpo_measured_s"] = json!(MISSED_RPO_S);
        let rpo = verdict(&mut journal, "rpo");
        rpo["observed"] = json!(MISSED_RPO_S);
        rpo["state"] = json!("breached");
        rpo["margin"] = json!(10.0 - MISSED_RPO_S);
    }
    journal
}

/// Send a run as `tumult run` sends it, with the token of `lab-runner`,
/// and check that it was stored.
async fn send_run(srv: &TestServer, runner: &str, journal: Value, experiment: Value) {
    let body = json!({"journal": journal, "experiment": experiment});
    let (status, answer) = post_auth(&srv.base, "/api/import/journal", runner, body).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["ingested"], true, "{answer}");
}

/// What the lab holds in Krönika after lessons 1 to 6 and the plan of
/// lesson 7, and the token of `learner` to read it with.
struct Lab {
    runs: Vec<(&'static str, String)>,
    record: String,
    plan: String,
    plan_due_at_ns: i64,
    learner: String,
    runner: String,
    start_ns: i64,
}

impl Lab {
    fn run_of(&self, lesson: &str) -> &str {
        &self
            .runs
            .iter()
            .find(|(name, _)| *name == lesson)
            .unwrap()
            .1
    }
}

/// The record of the drill by hand of lesson 6, as the lab enters it
/// (dr-lab/drlab/drill.py, `record_payload`): a restore of the last backup
/// into `orders_check` that took 4.2 s against a planned RTO of 30 s.
fn drill_record(executed_at_ns: i64) -> Value {
    let restored = executed_at_ns + 3_100_000_000;
    let counted = executed_at_ns + 4_200_000_000;
    json!({
        "experiment_name": "lab dr drill: restore the last backup into orders_check",
        "exercise_type": "restore",
        "executed_at_ns": executed_at_ns,
        "hypothesis": "The last backup of the orders database restores into orders_check, and its orders can be read, within 30 s.",
        "method": "By hand in the DR lab: restore the last backup into the check database orders_check on lab-pg-primary, then count the orders it holds. The orders database stays as it is.",
        "outcome_status": "passed",
        "hypothesis_met": true,
        "findings": "The last backup restored into orders_check in 4.2 s, against a planned RTO of 30 s. 1234 orders.",
        "target_system": "dr-orders",
        "target_environment": "lab",
        "recovery_time_s": 4.2,
        "duration_s": 4.2,
        "attestation": "I did this drill by hand in the DR lab. The times are the times of the lab clock.",
        "framework_refs": ["dora.art12.2"],
        "rto_target_s": 30,
        "data_verified": true,
        "participants": [
            {"name": "learner", "role": "Restored the backup and recorded the drill"},
            {"name": "reviewer", "role": "Verifies the record"}
        ],
        "steps": [
            {
                "title": "Restore the last backup into orders_check",
                "actor": "learner",
                "started_at_ns": executed_at_ns,
                "ended_at_ns": restored,
                "result": "done",
                "note": "From orders.dump."
            },
            {
                "title": "Count the orders of orders_check",
                "actor": "learner",
                "started_at_ns": restored,
                "ended_at_ns": counted,
                "result": "done",
                "note": "1234 orders."
            }
        ],
        "actions": [],
        "scenarios": ["backup_restore"]
    })
}

/// The plan of the fix of lesson 7, as the lab makes it
/// (dr-lab/drlab/plan.py, `plan_payload`): a restore of the orders app,
/// owned by `learner`, due 30 days from now.
fn fix_plan(due_at_ns: i64) -> Value {
    json!({
        "name": "lab dr fix: restore the orders database within its RPO",
        "exercise_type": "restore",
        "target_system": "dr-orders",
        "target_environment": "lab",
        "function_id": "lab-0002",
        "scope": "Back up the orders database more often, then restore it again and check that it loses no more than 10 s of orders. A missed target lost 17.0 s.",
        "owner": "learner",
        "due_at_ns": due_at_ns,
        "rto_target_s": 20,
        "rpo_target_s": 10
    })
}

/// A lab that ran lessons 1 to 5, ten minutes apart, did the drill by hand
/// of lesson 6, which `reviewer` verified, and made the plan of lesson 7.
/// The users and their tokens are those of `lab-setup`: `lab-runner`, an
/// operator of every environment, sends the runs; `learner`, an operator
/// of the environment `lab`, enters the record and the plan; `reviewer`,
/// an approver of `lab`, verifies the record.
async fn lab_after_the_lessons(srv: &TestServer) -> Lab {
    let runner = add_scoped_token(srv, "lab-runner", "operator", &[]).await;
    let learner = add_scoped_token(srv, "learner", "operator", &["lab"]).await;
    let reviewer = add_scoped_token(srv, "reviewer", "approver", &["lab"]).await;
    let start_ns = now_ns() - 2 * 3_600 * NS;
    let mut runs = Vec::new();
    for (step, lesson) in (0_i64..).zip(RUN_LESSONS) {
        let id = format!("dr-lab-run-{lesson}");
        let definition = experiment(lesson);
        let run = journal(lesson, &id, start_ns + step * STEP_NS, &definition);
        send_run(srv, &runner, run, definition).await;
        runs.push((lesson, id));
    }

    let body = drill_record(start_ns + 5 * STEP_NS);
    let (status, made) = post_auth(&srv.base, "/api/manual/experiments", &learner, body).await;
    assert_eq!(status, 201, "{made}");
    let record = made["id"].as_str().unwrap().to_owned();
    let path = format!("/api/manual/experiments/{record}");
    let (status, done) = post_auth(&srv.base, &format!("{path}/submit"), &learner, json!({})).await;
    assert_eq!(status, 200, "{done}");
    let note = json!({"note": "Checked the times and the count."});
    let (status, done) = post_auth(&srv.base, &format!("{path}/verify"), &reviewer, note).await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["status"], "verified", "{done}");

    let plan_due_at_ns = now_ns() + 30 * 86_400 * NS;
    let body = fix_plan(plan_due_at_ns);
    let (status, made) = post_auth(&srv.base, "/api/manual/plans", &learner, body).await;
    assert_eq!(status, 201, "{made}");
    Lab {
        runs,
        record,
        plan: made["id"].as_str().unwrap().to_owned(),
        plan_due_at_ns,
        learner,
        runner,
        start_ns,
    }
}

/// The right answer of the question `id` of lesson 7 of the DR lab, as its
/// manifest holds it.
fn auditor_answer(id: &str) -> String {
    let path = dr_lab().join("drlab/lessons.json");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lesson = manifest["lessons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lesson| lesson["id"] == "auditor")
        .expect("lesson 7, auditor");
    let question = lesson["questions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|question| question["id"] == id)
        .unwrap_or_else(|| panic!("no question {id}"));
    question["answer"].as_str().unwrap().to_owned()
}

/// What `learner` reads at `path`.
async fn read(srv: &TestServer, lab: &Lab, path: &str) -> Value {
    let (status, body) = get_auth(&srv.base, path, &lab.learner).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// The DR page of the orders app in the environment `lab`, as its link in
/// the lesson opens it.
async fn dr_page(srv: &TestServer, lab: &Lab) -> Value {
    read(srv, lab, "/api/dr?target=dr-orders&environment=lab").await
}

/// The row `id` of the article document `article`.
fn requirement<'a>(article: &'a Value, id: &str) -> &'a Value {
    article["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

/// The cell of the function `function` in the row `row`.
fn cell<'a>(row: &'a Value, function: &str) -> &'a Value {
    row["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["entity_id"] == function)
        .unwrap_or_else(|| panic!("no cell of {function} in {}: {row}", row["id"]))
}

/// The article `article` of the DORA view of Tumult Learning Lab, as the
/// evidence drawer reads it.
async fn article(srv: &TestServer, lab: &Lab, article: &str) -> Value {
    read(srv, lab, &format!("/api/dora/{article}?lei={LAB_LEI}")).await
}

/// The DR page lists one test of each lesson. The run of A missed target
/// is the one test that missed a target, its RPO; every other test met
/// its targets.
#[tokio::test]
async fn the_dr_page_lists_the_run_of_a_missed_target_as_the_one_test_that_missed_a_target() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let view = dr_page(&srv, &lab).await;
    let tests = view["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 6, "{view}");
    let breached: Vec<&Value> = tests.iter().filter(|t| t["verdict"] != "met").collect();
    assert_eq!(breached.len(), 1, "{view}");
    let missed = breached[0];
    assert_eq!(missed["evidence_id"], lab.run_of(MISSED));
    assert_eq!(missed["verdict"], "breached");
    assert_eq!(missed["experiment_name"], experiment(MISSED)["title"]);
    assert!(missed["rpo_measured_s"].as_f64().unwrap() > missed["rpo_target_s"].as_f64().unwrap());
    assert!(missed["rto_measured_s"].as_f64().unwrap() <= missed["rto_target_s"].as_f64().unwrap());

    let answer = auditor_answer("missed-test");
    assert!(answer.starts_with("The run of A missed target"), "{answer}");
    assert!(answer.contains("RPO"), "{answer}");
}

/// The drill by hand sits on the DR page between the runs: its origin is
/// manual and it names `reviewer`, who verified it. A run names no one.
#[tokio::test]
async fn the_dr_page_shows_the_drill_as_a_manual_test_that_names_its_reviewer() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let view = dr_page(&srv, &lab).await;
    let tests = view["tests"].as_array().unwrap();
    let drill = tests
        .iter()
        .find(|t| t["evidence_id"] == lab.record.as_str())
        .unwrap_or_else(|| panic!("no drill in {view}"));
    assert_eq!(drill["origin"], "manual");
    assert_eq!(drill["reviewer"], "reviewer");
    assert_eq!(drill["exercise_type"], "restore");
    for run in tests
        .iter()
        .filter(|t| t["evidence_id"] != lab.record.as_str())
    {
        assert_eq!(run["origin"], "automated", "{run}");
        assert_eq!(run["reviewer"], Value::Null, "{run}");
    }

    let answer = auditor_answer("drill-record");
    assert!(
        answer.contains("manual") && answer.contains("reviewer"),
        "{answer}"
    );
}

/// In the DORA view, the rows of Art. 11(6) and Art. 12(2) hold every
/// test of the lessons in the cell of Lab orders, the function the org
/// file binds the orders app and its pair to, and in no cell of another
/// function.
#[tokio::test]
async fn the_dora_view_holds_the_tests_of_the_lessons_in_the_cell_of_lab_orders() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let view = read(&srv, &lab, &format!("/api/dora?lei={LAB_LEI}")).await;
    assert_eq!(view["entity_name"], "Tumult Learning Lab");
    let mut tests: Vec<String> = lab.runs.iter().map(|(_, id)| id.clone()).collect();
    tests.push(lab.record.clone());
    tests.sort();
    for (number, id) in [
        ("11", "dora.art11.6.a"),
        ("11", "dora.art11.6.sub2"),
        ("12", "dora.art12.2"),
    ] {
        let doc = article(&srv, &lab, number).await;
        let row = requirement(&doc, id);
        let mut held: Vec<String> = cell(row, "lab-0002")["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["evidence_id"].as_str().unwrap().to_owned())
            .collect();
        held.sort();
        assert_eq!(held, tests, "{id}");
        let holding: Vec<&str> = row["entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|cell| cell["evidence"].as_array().is_some_and(|e| !e.is_empty()))
            .map(|cell| cell["entity_id"].as_str().unwrap())
            .collect();
        assert_eq!(holding, ["lab-0002"], "{id}");
    }

    let function = view["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["entity_id"] == "lab-0002")
        .unwrap();
    let name = function["name"].as_str().unwrap();
    assert_eq!(
        auditor_answer("which-function"),
        format!("{name}, lab-0002")
    );
}

/// Art. 12(2) counts the run of A missed target as a failed test: it
/// stays in the evidence, worth half of a run that passed.
#[tokio::test]
async fn art_12_2_counts_the_run_of_a_missed_target_as_a_failed_test_worth_half() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let doc = article(&srv, &lab, "12").await;
    let evidence = cell(requirement(&doc, "dora.art12.2"), "lab-0002")["evidence"]
        .as_array()
        .unwrap()
        .clone();
    let of = |id: &str| {
        evidence
            .iter()
            .find(|e| e["evidence_id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {evidence:?}"))
            .clone()
    };
    // The drawer shows `v` as the share a record counts for.
    let missed = of(lab.run_of(MISSED));
    assert_eq!(missed["outcome"], "failed");
    assert_eq!(missed["v"].as_f64().unwrap(), 0.5);
    for lesson in RUN_LESSONS.iter().filter(|lesson| **lesson != MISSED) {
        let passed = of(lab.run_of(lesson));
        assert_eq!(passed["outcome"], "passed", "{lesson}");
        assert_eq!(passed["v"].as_f64().unwrap(), 1.0, "{lesson}");
    }

    let answer = auditor_answer("failed-test");
    assert!(
        answer.starts_with("As a failed test") && answer.contains("half"),
        "{answer}"
    );
}

/// The reason Art. 24(5) gives for the cell of Lab orders.
async fn art_24_5(srv: &TestServer, lab: &Lab) -> (f64, String) {
    let doc = article(srv, lab, "24").await;
    let found = cell(requirement(&doc, "dora.art24.5"), "lab-0002");
    (
        found["v"].as_f64().unwrap(),
        found["reason"].as_str().unwrap_or_default().to_owned(),
    )
}

/// Art. 24(5) asks that the issues tests reveal are fixed and tested
/// again. The run of A missed target failed, and no run of that test
/// passed since: the table of the DORA view shows Lab orders short, and
/// its cell is 0, with an open finding.
#[tokio::test]
async fn art_24_5_holds_lab_orders_at_0_with_the_open_finding_of_a_missed_target() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let view = read(&srv, &lab, &format!("/api/dora?lei={LAB_LEI}")).await;
    let row = view["expectations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "dora.art24.5")
        .unwrap_or_else(|| panic!("no Art. 24(5) in {view}"));
    let short: Vec<&str> = row["short"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    assert!(short.contains(&"lab-0002"), "{row}");
    let (v, reason) = art_24_5(&srv, &lab).await;
    assert_eq!(v, 0.0);
    let title = experiment(MISSED)["title"].as_str().unwrap().to_owned();
    assert!(
        reason.starts_with(&format!("open finding: {title} failed on")),
        "{reason}"
    );
    assert!(reason.ends_with("with no passing run since"), "{reason}");

    let answer = auditor_answer("open-finding");
    assert!(
        answer.starts_with("The run of A missed target failed"),
        "{answer}"
    );
    assert!(
        answer.contains("no run of that test passed since"),
        "{answer}"
    );
}

/// The plan of the fix is on the DR page: the plan that covers the orders
/// app, with its due date. It does not close the finding of Art. 24(5). A
/// later run of the same test that passes does.
#[tokio::test]
async fn the_plan_of_the_fix_leaves_the_finding_open_and_a_later_passing_run_closes_it() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let view = dr_page(&srv, &lab).await;
    let target = view["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["system"] == "dr-orders" && t["environment"] == "lab")
        .unwrap_or_else(|| panic!("no dr-orders in {view}"));
    assert_eq!(target["plan"]["id"], lab.plan.as_str(), "{target}");
    assert_eq!(target["plan"]["due_at_ns"], lab.plan_due_at_ns, "{target}");
    assert_eq!(target["interval_source"], "plan", "{target}");
    let (status, plan) = get_auth(
        &srv.base,
        &format!("/api/manual/plans/{}", lab.plan),
        &lab.learner,
    )
    .await;
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["plan"]["status"], "planned", "{plan}");
    assert_eq!(plan["plan"]["owner"], "learner", "{plan}");
    // The token of learner made it, so the plan names learner as its maker.
    assert_eq!(plan["plan"]["created_by"], "learner", "{plan}");
    let (v, reason) = art_24_5(&srv, &lab).await;
    assert_eq!(v, 0.0);
    assert!(reason.starts_with("open finding: "), "{reason}");

    // The fix done: the same test runs again and keeps its RPO target, as
    // the restore of lesson 2 does.
    let definition = experiment(MISSED);
    let again = journal(
        "rto-rpo",
        "dr-lab-run-fixed",
        lab.start_ns + 7 * STEP_NS,
        &definition,
    );
    send_run(&srv, &lab.runner, again, definition).await;
    let (v, reason) = art_24_5(&srv, &lab).await;
    assert!(v > 0.0, "{v}: {reason}");
    assert!(!reason.starts_with("open finding: "), "{reason}");

    let answer = auditor_answer("what-closes");
    assert!(
        answer.contains("later run of the same test that passes"),
        "{answer}"
    );
}
