//! Lesson 5 of the resilience lab, Read the evidence, asks questions whose
//! answers are on the pages of Krönika: the DR page of the shop, the page of
//! a run, the GameDays page and the DORA view of Tumult Learning Lab. These
//! tests store what a lab that ran lessons 1 to 4 sends to Krönika, the way
//! the lab sends it, and check each answer of the lesson
//! (resilience-lab/reslab/lessons.json) against what the API returns to the
//! user `learner`. Each run is a journal a run of the lesson wrote
//! (resilience-lab/tests/journals), moved to start two hours ago.

use std::path::{Path, PathBuf};

use chrono::Datelike;
use serde_json::{json, Value};

use crate::common::*;
use crate::lab_evidence::{demo_stack_server, LAB_LEI};

const DEMO_LEI: &str = "529900T8BM49AURSDO55";
/// The lesson whose answers these tests check.
const LESSON: &str = "read-the-evidence";
/// The lessons of the lab that run one experiment, in their order, each
/// with its experiment file.
const RUN_LESSONS: [(&str, &str); 3] = [
    ("payday-failover", "payday-failover.toon"),
    ("slow-third-party", "slow-third-party.toon"),
    ("timeout-and-fallback", "timeout-and-fallback.toon"),
];
/// The GameDay of lesson 4, its runs in order, and their experiment files.
const GAMEDAY: &str = "the-gameday.gameday.toon";
const GAMEDAY_RUNS: [&str; 2] = ["gameday-fallback.toon", "gameday-payday.toon"];
/// Minutes between two lessons.
const STEP_NS: i64 = 10 * 60 * NS;
/// The values the lab fills in for a run (reslab/engine.py `_values`).
const VALUES: [(&str, &str); 6] = [
    ("checkout", "http://shop:5000/checkout"),
    ("shop", "http://shop:5000"),
    ("orders", "http://dr-orders:8080"),
    ("payment", "http://chaos-target:5000"),
    ("pg_primary", "http://lab-pg-primary:8008"),
    ("ledger", "orders.ledger"),
];
/// The value Tumult fills in from the environment of the run, not the lab.
const TOKEN: &str = "${secrets.lab.control_token}";

fn resilience_lab() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../resilience-lab")
}

/// The experiment file `file` of the lab, with each value filled in as the
/// lab fills it in: the quoted TOON string of the value, or the value alone
/// where it opens a quoted string.
fn filled(file: &str) -> String {
    let path = resilience_lab().join("reslab/experiments").join(file);
    let mut text = std::fs::read_to_string(path).unwrap();
    for (name, value) in VALUES {
        text = text
            .replace(&format!("\"${{{name}}}"), &format!("\"{value}"))
            .replace(&format!("${{{name}}}"), &format!("\"{value}\""));
    }
    assert!(
        !text.replace(TOKEN, "").contains("${"),
        "{file} names a value the lab does not fill in"
    );
    text
}

/// The experiment of `file`, as `tumult run` sends it.
fn experiment(file: &str) -> Value {
    serde_json::to_value(tumult_core::engine::parse_experiment(&filled(file)).unwrap()).unwrap()
}

/// A journal moved to start at `started_at_ns`, with the length it had.
fn moved(journal: &mut tumult_core::types::Journal, started_at_ns: i64) {
    let took = journal.ended_at_ns - journal.started_at_ns;
    journal.started_at_ns = started_at_ns;
    journal.ended_at_ns = started_at_ns + took;
}

/// The journal a run of `lesson` wrote, moved to start at `started_at_ns`.
fn journal(lesson: &str, started_at_ns: i64) -> tumult_core::types::Journal {
    let path = resilience_lab().join(format!("tests/journals/{lesson}.journal.toon"));
    let mut journal = tumult_core::journal::read_journal(&path).unwrap();
    moved(&mut journal, started_at_ns);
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

/// The GameDay of lesson 4 as `tumult gameday run` stores it: each run as
/// `tumult run` sends it, then the GameDay with its campaign, moved to
/// start at `started_at_ns`. The run ids, in order.
async fn send_gameday(srv: &TestServer, runner: &str, started_at_ns: i64) -> Vec<String> {
    let path = resilience_lab().join("tests/journals/the-gameday.journal.toon");
    let text = std::fs::read_to_string(path).unwrap();
    let mut day: tumult_core::types::GameDayJournal = toon_format::decode_default(&text).unwrap();
    let shift = started_at_ns - day.started_at_ns;
    day.started_at_ns += shift;
    day.ended_at_ns += shift;
    let mut runs = Vec::new();
    for (run, file) in day.experiment_journals.iter_mut().zip(GAMEDAY_RUNS) {
        moved(run, run.started_at_ns + shift);
        let journal = serde_json::to_value(&*run).unwrap();
        send_run(srv, runner, journal, experiment(file)).await;
        runs.push(run.experiment_id.clone());
    }
    let experiments: serde_json::Map<String, Value> = GAMEDAY_RUNS
        .iter()
        .map(|file| ((*file).to_owned(), Value::from(filled(file))))
        .collect();
    let body = json!({
        "toon": filled(GAMEDAY),
        "experiments": experiments,
        "campaign": tumult_lake::CampaignRecord::of(&day),
    });
    let (status, answer) = post_auth(&srv.base, "/api/import/gameday", runner, body).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["imported"], true, "{answer}");
    runs
}

/// What the lab holds in Krönika after lessons 1 to 4, and the token of
/// `learner` to read it with.
struct Lab {
    runs: Vec<(&'static str, String)>,
    gameday: Vec<String>,
    learner: String,
    runner: String,
    year: i32,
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

    /// The failover run of the GameDay.
    fn day_failover(&self) -> &str {
        &self.gameday[1]
    }
}

/// A lab that ran lessons 1 to 4, ten minutes apart, starting two hours
/// ago. The users and their tokens are those of `lab-setup`: `lab-runner`,
/// an operator of every environment, sends the runs and the GameDay;
/// `learner`, an operator of the environment `lab`, reads them.
async fn lab_after_the_lessons(srv: &TestServer) -> Lab {
    let runner = add_scoped_token(srv, "lab-runner", "operator", &[]).await;
    let learner = add_scoped_token(srv, "learner", "operator", &["lab"]).await;
    let start_ns = now_ns() - 2 * 3_600 * NS;
    let mut runs = Vec::new();
    for (step, (lesson, file)) in (0_i64..).zip(RUN_LESSONS) {
        let run = journal(lesson, start_ns + step * STEP_NS);
        let id = run.experiment_id.clone();
        send_run(
            srv,
            &runner,
            serde_json::to_value(&run).unwrap(),
            experiment(file),
        )
        .await;
        runs.push((lesson, id));
    }
    let gameday = send_gameday(srv, &runner, start_ns + 3 * STEP_NS).await;
    let year = chrono::DateTime::from_timestamp(start_ns / NS, 0)
        .unwrap()
        .year();
    Lab {
        runs,
        gameday,
        learner,
        runner,
        year,
    }
}

/// The right answer of the question `id` of the lesson, as its manifest
/// holds it.
fn answer(id: &str) -> String {
    let path = resilience_lab().join("reslab/lessons.json");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lesson = manifest["lessons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lesson| lesson["id"] == LESSON)
        .expect("lesson 5, read-the-evidence");
    let question = lesson["questions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|question| question["id"] == id)
        .unwrap_or_else(|| panic!("no question {id}"));
    question["answer"].as_str().unwrap().to_owned()
}

/// The pages of Krönika the lesson links to, as the manifest holds them.
fn reading() -> Vec<String> {
    let path = resilience_lab().join("reslab/lessons.json");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lesson = manifest["lessons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lesson| lesson["id"] == LESSON)
        .expect("lesson 5, read-the-evidence");
    lesson["reading"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["kronika"].as_str().unwrap().to_owned())
        .collect()
}

/// What `learner` reads at `path`.
async fn read(srv: &TestServer, lab: &Lab, path: &str) -> Value {
    let (status, body) = get_auth(&srv.base, path, &lab.learner).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// The API call of the page of Krönika that the lesson links to, as the
/// page makes it.
fn api_of(page: &str) -> String {
    let (route, query) = page.split_once('?').unwrap_or((page, ""));
    format!("/api{route}?{query}")
}

/// The ids of the records `rows` lists, sorted.
fn ids(rows: &Value, key: &str) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[key].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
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

/// The functions of a row that hold a record.
fn holding(row: &Value) -> Vec<&str> {
    row["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|cell| cell["evidence"].as_array().is_some_and(|e| !e.is_empty()))
        .map(|cell| cell["entity_id"].as_str().unwrap())
        .collect()
}

/// The records of the function `function` in the row `row`.
fn evidence<'a>(row: &'a Value, function: &str) -> &'a Value {
    let cell = row["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["entity_id"] == function)
        .unwrap_or_else(|| panic!("no cell of {function} in {}: {row}", row["id"]));
    &cell["evidence"]
}

/// The article `article` of the DORA view of Tumult Learning Lab for the
/// year of the lessons, as the evidence drawer reads it.
async fn article(srv: &TestServer, lab: &Lab, article: &str) -> Value {
    let path = format!("/api/dora/{article}?lei={LAB_LEI}&year={}", lab.year);
    read(srv, lab, &path).await
}

/// The test of the run `id` on the DR page of the shop.
fn dr_test<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["tests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|test| test["evidence_id"] == id)
        .unwrap_or_else(|| panic!("no test {id} in {view}"))
}

/// The DR page of the shop lists each failover, Payday failover and the
/// failover run of the GameDay, and no run of a slow third party: those are
/// chaos runs, no DR tests. Payday failover met its RTO of 30 s and its RPO
/// of 5 s.
#[tokio::test]
async fn the_dr_page_of_the_shop_lists_the_failovers_and_payday_failover_met_both_targets() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;
    let page = &reading()[0];
    assert_eq!(page, "/dr?target=shop&environment=lab");

    let view = read(&srv, &lab, &api_of(page)).await;
    let failovers = sorted(vec![
        lab.run_of("payday-failover").to_owned(),
        lab.day_failover().to_owned(),
    ]);
    assert_eq!(ids(&view["tests"], "evidence_id"), failovers, "{view}");
    let payday = dr_test(&view, lab.run_of("payday-failover"));
    assert_eq!(payday["verdict"], "met", "{payday}");
    let rto = payday["rto_measured_s"].as_f64().unwrap();
    let rpo = payday["rpo_measured_s"].as_f64().unwrap();
    assert_eq!(payday["rto_target_s"].as_f64(), Some(30.0), "{payday}");
    assert_eq!(payday["rpo_target_s"].as_f64(), Some(5.0), "{payday}");
    assert!(0.0 < rto && rto < 30.0, "{payday}");
    assert!((0.0..5.0).contains(&rpo), "{payday}");

    let said = answer("failover-targets");
    assert!(said.starts_with("It met both"), "{said}");
    assert!(
        said.contains("within 30 s") && said.contains("less than 5 s"),
        "{said}"
    );
}

/// The page of the run of Payday failover, which the DR page links to,
/// shows its SLO budget: the outage burned under 1 % of the error budget
/// of the checkout, and would not meet the duration and downtime criterion
/// of RTS 2024/1772.
#[tokio::test]
async fn the_page_of_payday_failover_shows_an_outage_that_burned_under_1_percent_of_the_budget() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;
    let path = format!("/api/experiments/{}", lab.run_of("payday-failover"));

    let detail = read(&srv, &lab, &path).await;
    let slos = detail["evidence"]["slos"].as_array().unwrap();
    assert_eq!(slos.len(), 1, "{detail}");
    let slo = &slos[0];
    assert_eq!(slo["slo_id"], "lab-checkout-availability", "{slo}");
    let burned = slo["budget_burned"].as_f64().unwrap();
    assert!(0.0 < burned && burned < 0.01, "{slo}");
    assert_eq!(slo["rts"]["criterion_met"], false, "{slo}");

    let said = answer("slo-cost");
    assert!(said.contains("under 1 % of the error budget"), "{said}");
    assert!(
        said.contains("would not meet the duration and downtime criterion"),
        "{said}"
    );
}

/// The Experiments page that the lesson links to lists the runs of a slow
/// third party. The run on build 1.0.0 deviated: its p95 broke the promise
/// of 50 ms, and no checkout failed.
#[tokio::test]
async fn the_run_of_a_slow_third_party_broke_its_p95_and_no_checkout_failed() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;
    let page = &reading()[1];
    assert!(page.starts_with("/experiments?"), "{page}");

    let list = read(&srv, &lab, &api_of(page)).await;
    let listed = ids(&list["experiments"], "id");
    let slow = lab.run_of("slow-third-party");
    assert!(listed.contains(&slow.to_owned()), "{list}");
    assert!(
        listed.contains(&lab.run_of("timeout-and-fallback").to_owned()),
        "{list}"
    );
    assert!(
        !listed.contains(&lab.run_of("payday-failover").to_owned()),
        "{list}"
    );

    let detail = read(&srv, &lab, &format!("/api/experiments/{slow}")).await;
    assert_eq!(detail["experiment"]["status"], "deviated", "{detail}");
    let objectives = detail["evidence"]["objectives"].as_array().unwrap();
    let of = |id: &str| {
        objectives
            .iter()
            .find(|row| row["nfr_id"] == id)
            .unwrap_or_else(|| panic!("no objective {id} in {objectives:?}"))
            .clone()
    };
    let p95 = of("p95-at-most-50ms");
    assert_eq!(p95["state"], "breached", "{p95}");
    assert!(p95["observed"].as_f64().unwrap() > 50.0, "{p95}");
    assert_eq!(of("no-errors")["state"], "met");

    let said = answer("slow-p95");
    assert!(
        said.starts_with("The p95 of the checkout went over 50 ms"),
        "{said}"
    );
    assert!(said.contains("no checkout failed"), "{said}");
}

/// The GameDays page lists the GameDay of the lab. Its scoreboard holds the
/// campaign of the command line in the environment `lab`: a score of 0.90
/// or more, gold, with its two runs, and a load impact below 1, as the
/// shared load saw the outage of the failover.
#[tokio::test]
async fn the_gameday_page_shows_the_campaign_with_a_gold_score_and_its_two_runs() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;
    assert_eq!(reading()[2], "/gamedays");

    let list = read(&srv, &lab, "/api/gamedays").await;
    assert_eq!(list["count"], 1, "{list}");
    let id = list["gamedays"][0]["id"].as_str().unwrap();
    let scores = read(&srv, &lab, &format!("/api/gamedays/{id}/scoreboard")).await;
    let campaigns = scores["campaigns"].as_array().unwrap();
    assert_eq!(campaigns.len(), 1, "{scores}");
    let campaign = &campaigns[0];
    assert_eq!(campaign["source"], "cli", "{campaign}");
    assert_eq!(campaign["env"], "lab", "{campaign}");
    assert_eq!(campaign["state"], "passed", "{campaign}");
    assert_eq!(campaign["tier"], "gold", "{campaign}");
    assert!(
        campaign["score"]["overall"].as_f64().unwrap() >= 0.9,
        "{campaign}"
    );
    let load = campaign["score"]["load_impact_tolerance"].as_f64().unwrap();
    assert!(0.5 < load && load < 1.0, "{campaign}");
    let steps: Vec<&str> = campaign["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["experiment"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "lab resilience gameday a slow third party on build 1.5.0",
            "lab resilience gameday payday failover of the checkout",
        ],
        "{campaign}"
    );
    // The page of the GameDay lists the runs of the campaign. These runs
    // sent no trace, so only a principal with no environment scope sees
    // them in the list; in the stack their spans name the environment lab.
    let path = format!(
        "/api/runs?gameday_id={}",
        campaign["run_id"].as_str().unwrap()
    );
    let (status, runs) = get_auth(&srv.base, &path, &lab.runner).await;
    assert_eq!(status, 200, "{runs}");
    assert_eq!(
        ids(&runs["runs"], "experiment_id"),
        sorted(lab.gameday.clone())
    );

    let said = answer("gameday-score");
    assert!(
        said.starts_with("A score of 0.90 or more and gold"),
        "{said}"
    );
    assert!(
        said.contains("from the CLI") && said.contains("two runs"),
        "{said}"
    );
}

/// Art. 11(6), second subparagraph, asks for a test of the switchover. It
/// lists both failovers, which promoted the standby with the Postgres
/// plugin, under Checkout, the function the register binds the shop to,
/// and under no other function.
#[tokio::test]
async fn the_switchover_row_lists_both_failovers_under_checkout() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;
    assert_eq!(reading()[3], format!("/scores?view=dora&lei={LAB_LEI}"));

    let doc = article(&srv, &lab, "11").await;
    let row = requirement(&doc, "dora.art11.6.sub2");
    assert_eq!(holding(row), ["lab-0001"], "{row}");
    let failovers = sorted(vec![
        lab.run_of("payday-failover").to_owned(),
        lab.day_failover().to_owned(),
    ]);
    assert_eq!(ids(evidence(row, "lab-0001"), "evidence_id"), failovers);

    let view = read(
        &srv,
        &lab,
        &format!("/api/dora?lei={LAB_LEI}&year={}", lab.year),
    )
    .await;
    let checkout = view["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["entity_id"] == "lab-0001")
        .unwrap();
    let said = answer("switchover");
    assert!(
        said.starts_with("Payday failover and the failover run of the GameDay"),
        "{said}"
    );
    let name = checkout["name"].as_str().unwrap();
    assert!(said.ends_with(&format!("for {name}, lab-0001")), "{said}");
}

/// RTS 2024/1774 Art. 9 counts a run whose load ran its whole plan and
/// judged a promise on latency, throughput or capacity: the two runs of a
/// slow third party, the one on build 1.0.0 failed at half. Payday failover
/// had a load, but judged no such promise, and the runs of the GameDay had
/// no load of their own.
#[tokio::test]
async fn the_capacity_row_lists_the_two_runs_of_a_slow_third_party_and_not_the_failover() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let doc = article(&srv, &lab, "rts1774").await;
    let row = requirement(&doc, "rts1774.art9");
    assert_eq!(holding(row), ["lab-0001"], "{row}");
    let mut counted: Vec<(String, String, f64)> = evidence(row, "lab-0001")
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
    counted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected = vec![
        (
            lab.run_of("slow-third-party").to_owned(),
            "failed".to_owned(),
            0.5,
        ),
        (
            lab.run_of("timeout-and-fallback").to_owned(),
            "passed".to_owned(),
            1.0,
        ),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(counted, expected);

    let said = answer("capacity");
    assert!(
        said.starts_with("The two runs of a slow third party"),
        "{said}"
    );
    assert!(said.contains("failed and counts for 50 %"), "{said}");
    assert!(said.contains("passed and counts for 100 %"), "{said}");
}

/// The plan scenarios of RTS 2024/1774 Art. 26 for Checkout: the
/// failovers name switchover and ict_asset_failure, the runs of a slow
/// third party third_party_failure. Each of the three has a test that
/// passed; the scenarios no run names were never tested.
#[tokio::test]
async fn the_plan_scenarios_of_checkout_have_three_with_a_passing_test() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;

    let view = read(
        &srv,
        &lab,
        &format!("/api/dora?lei={LAB_LEI}&year={}", lab.year),
    )
    .await;
    let checkout = view["scenarios"]["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["entity_id"] == "lab-0001" && f["row"] == "rts1774.art26")
        .unwrap_or_else(|| panic!("no scenarios of Checkout in {}", view["scenarios"]));
    let passed: Vec<&str> = checkout["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["state"] == "passed")
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        passed,
        ["switchover", "third_party_failure", "ict_asset_failure"],
        "{checkout}"
    );
    let others: Vec<&str> = checkout["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["state"] != "passed")
        .map(|s| s["state"].as_str().unwrap())
        .collect();
    assert!(others.iter().all(|state| *state == "missing"), "{checkout}");

    let said = answer("scenarios");
    for id in passed {
        assert!(said.contains(id), "{said}");
    }
}

/// The DORA view of Demo Firm for `year`, as `token` reads it. The view of
/// the year now is read at its moment: all but that is the same at every
/// call.
pub(crate) async fn demo_view(srv: &TestServer, token: &str, year: i32) -> Value {
    let path = format!("/api/dora?lei={DEMO_LEI}&year={year}");
    let (status, mut view) = get_auth(&srv.base, &path, token).await;
    assert_eq!(status, 200, "{view}");
    view.as_object_mut().unwrap().remove("as_of_ns");
    view
}

/// The lab runs and the GameDay count under Tumult Learning Lab only: the
/// DORA view of Demo Firm stays byte for byte what it was, and the DR page
/// of the environment `demo` lists no run of the lab.
#[tokio::test]
async fn the_evidence_of_the_lessons_leaves_demo_firm_as_it_was() {
    let srv = demo_stack_server().await;
    let admin = add_scoped_token(&srv, "admin-reader", "viewer", &[]).await;
    let year = chrono::DateTime::from_timestamp((now_ns() - 2 * 3_600 * NS) / NS, 0)
        .unwrap()
        .year();
    let before = demo_view(&srv, &admin, year).await;

    let lab = lab_after_the_lessons(&srv).await;

    assert_eq!(demo_view(&srv, &admin, year).await, before);
    let (status, demo) = get_auth(&srv.base, "/api/dr?environment=demo", &admin).await;
    assert_eq!(status, 200, "{demo}");
    let listed = demo["tests"].to_string();
    for id in lab.runs.iter().map(|(_, id)| id).chain(&lab.gameday) {
        assert!(!listed.contains(id.as_str()), "{id} in {demo}");
    }
}

/// The SLO file of each lab target, as `lab-setup` mounts it.
pub(crate) const LAB_SLO_FILES: [&str; 3] = [
    "perf-lab/perflab/slos/checkout.slo.yaml",
    "dr-lab/drlab/slos/orders.slo.yaml",
    "chaos-lab/agent/slos/teaching-api.slo.yaml",
];

/// The SLO file `file` of the repository as the JSON body of
/// `POST /api/slos`, as `lab-setup` sends it.
pub(crate) fn lab_slo(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(file);
    let text = std::fs::read_to_string(path).unwrap();
    serde_json::to_value(tumult_core::slo::SloDefinition::from_yaml(&text).unwrap()).unwrap()
}

/// What `lab-setup` does with the lab SLOs at the start of the stack:
/// admin saves each one as a draft, and `reviewer`, an approver of the
/// environment `lab` alone, activates it. Each is then active in the
/// environment `lab`, `learner` reads it, and the DORA view of Tumult
/// Learning Lab counts it while that of Demo Firm stays as it was.
#[tokio::test]
async fn the_lab_slos_that_admin_saves_and_reviewer_activates_count_for_the_lab_alone() {
    let srv = demo_stack_server().await;
    let admin = add_scoped_token(&srv, "admin", "admin", &[]).await;
    let reviewer = add_scoped_token(&srv, "reviewer", "approver", &["lab"]).await;
    let learner = add_scoped_token(&srv, "learner", "operator", &["lab"]).await;
    let year = chrono::Utc::now().year();
    let demo_before = demo_view(&srv, &admin, year).await;
    // Art. 10(2) reads the active SLOs that serve a function.
    let alerts = format!("/api/dora/10?lei={LAB_LEI}&year={year}");
    let (_, lab_before) = get_auth(&srv.base, &alerts, &admin).await;

    for file in LAB_SLO_FILES {
        let slo = lab_slo(file);
        let id = slo["id"].as_str().unwrap().to_owned();
        assert_eq!(slo["environment"], "lab", "{file}");
        let (status, saved) = post_auth(&srv.base, "/api/slos", &admin, slo).await;
        assert_eq!(
            (status, &saved["status"]),
            (201, &json!("draft")),
            "{saved}"
        );
        let activate = format!("/api/slos/{id}/activate");
        let (status, done) = post_auth(&srv.base, &activate, &reviewer, json!({})).await;
        assert_eq!((status, &done["status"]), (200, &json!("active")), "{done}");
        let (status, page) = get_auth(&srv.base, &format!("/api/slos/{id}"), &learner).await;
        assert_eq!(status, 200, "{page}");
        let steps: Vec<(&str, &str)> = page["versions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["saved_by"].as_str().unwrap(),
                    v["status"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(steps, [("reviewer", "active"), ("admin", "draft")]);
    }

    assert_eq!(demo_view(&srv, &admin, year).await, demo_before);
    let (_, lab_after) = get_auth(&srv.base, &alerts, &admin).await;
    let serves = |doc: &Value| {
        evidence(requirement(doc, "dora.art10.2"), "lab-0001")
            .to_string()
            .contains("lab-checkout-availability")
    };
    assert!(!serves(&lab_before), "{lab_before}");
    assert!(serves(&lab_after), "{lab_after}");
}

/// Lesson 6, From budget to evidence: the run of its small test names the
/// SLO of the checkout, so Krönika keeps what it cost, and the DORA view
/// of Tumult Learning Lab lists it under Art. 25 for Checkout. The view of
/// Demo Firm does not cite it.
#[tokio::test]
async fn the_small_test_of_from_budget_to_evidence_is_listed_under_art_25_for_checkout() {
    let srv = demo_stack_server().await;
    let lab = lab_after_the_lessons(&srv).await;
    let run = journal("budget-small", now_ns() - 3_600 * NS);
    let id = run.experiment_id.clone();
    send_run(
        &srv,
        &lab.runner,
        serde_json::to_value(&run).unwrap(),
        experiment("budget-small.toon"),
    )
    .await;

    let detail = read(&srv, &lab, &format!("/api/experiments/{id}")).await;
    let slos = detail["evidence"]["slos"].as_array().unwrap();
    assert!(
        slos.iter()
            .any(|slo| slo["slo_id"] == "lab-checkout-availability"),
        "{detail}"
    );
    let row = requirement(&article(&srv, &lab, "25").await, "dora.art25.1").clone();
    assert!(
        ids(evidence(&row, "lab-0001"), "evidence_id").contains(&id),
        "{row}"
    );
    let path = format!("/api/dora/25?lei={DEMO_LEI}&year={}", lab.year);
    let (status, demo) = get_auth(&srv.base, &path, &lab.runner).await;
    assert_eq!(status, 200, "{demo}");
    assert!(!demo.to_string().contains(&id), "{demo}");
}

/// Lesson 6 in the demo stack: `lab-setup` sent the made-up traffic of the
/// shop, so the SLO of the checkout reads care, and `tumult run` in the
/// lab reads that advice from Krönika before its first step and keeps it
/// in the journal it sends. The tests of the SLO and Art. 25 of Tumult
/// Learning Lab then say that the small test started in care.
#[tokio::test]
async fn the_small_test_that_started_in_care_says_care_on_the_slo_page_and_under_art_25() {
    const CHECKOUT: &str = "lab-checkout-availability";
    let srv = demo_stack_server().await;
    let pages = crate::lab_slo_traffic::set_up(&srv, now_ns() / NS).await;
    let given = &crate::lab_slo_traffic::page(&pages, CHECKOUT)["slo"]["test_advice"];
    assert_eq!(given["band"], "care", "{given}");
    let runner = add_scoped_token(&srv, "lab-runner", "operator", &[]).await;
    let reader = add_scoped_token(&srv, "lab-reader", "operator", &["lab"]).await;
    let started_ns = now_ns() - 3_600 * NS;
    let mut run = journal("budget-small", started_ns);
    let impact = run
        .slo_impacts
        .iter_mut()
        .find(|impact| impact.slo_id == CHECKOUT)
        .expect("the small test names the SLO of the checkout");
    impact.advice_at_start = Some(serde_json::from_value(given.clone()).unwrap());
    let id = run.experiment_id.clone();
    send_run(
        &srv,
        &runner,
        serde_json::to_value(&run).unwrap(),
        experiment("budget-small.toon"),
    )
    .await;

    let path = format!("/api/slos/{CHECKOUT}/runs");
    let (status, tests) = get_auth(&srv.base, &path, &reader).await;
    assert_eq!(status, 200, "{tests}");
    let listed = tests["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["run_id"] == id.as_str())
        .unwrap_or_else(|| panic!("no run {id}: {tests}"));
    assert_eq!(listed["band_at_start"], "care", "{listed}");
    let year = chrono::DateTime::from_timestamp(started_ns / NS, 0)
        .unwrap()
        .year();
    let path = format!("/api/dora/25?lei={LAB_LEI}&year={year}");
    let (status, view) = get_auth(&srv.base, &path, &reader).await;
    assert_eq!(status, 200, "{view}");
    let row = requirement(&view, "dora.art25.1");
    let cited = evidence(row, "lab-0001")
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["evidence_id"] == id.as_str())
        .unwrap_or_else(|| panic!("Art. 25 lists no run {id}: {row}"));
    assert_eq!(cited["slos"][0]["slo_id"], CHECKOUT, "{cited}");
    assert_eq!(cited["slos"][0]["band_at_start"], "care", "{cited}");
}
