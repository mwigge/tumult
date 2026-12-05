//! The evidence status in words, and the disciplines Art. 25(1) counts.
//!
//! A lake with a function register holds runs stored as the runner writes
//! their journals. The DORA score, the evidence pack (R2) and the maturity
//! gates read that lake, and each says the same thing about a row.

use serde_json::Value;
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};

use crate::common::*;
use crate::risks::{store_runs, StoredRun};

/// A firm under the full framework: a critical ledger and an important
/// payments function, each with one service.
const TWO_FUNCTIONS: &str = "
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Review Firm
    profile: full
functions:
  - id: cif-0001
    name: Ledger
    tier: critical
    org_unit: platform
    services: [ledger]
  - id: cif-0002
    name: Payments
    tier: important
    org_unit: platform
    services: [payments]
";

/// The same firm with the ledger alone.
const LEDGER_ONLY: &str = "
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Review Firm
    profile: full
functions:
  - id: cif-0001
    name: Ledger
    tier: critical
    org_unit: platform
    services: [ledger]
";

async fn register(srv: &TestServer, yaml: &str) {
    let declared = tumult_compliance::dora::register::parse(yaml).unwrap();
    let at = now_ns();
    exec_write(srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

/// The run `name` of `kind` against `system`, ended `status` `minutes`
/// ago, as the runner writes its journal.
fn run(
    name: &str,
    system: &str,
    kind: TestKind,
    status: ExperimentStatus,
    minutes: i64,
) -> StoredRun {
    let started_at_ns = now_ns() - minutes * 60 * NS;
    let journal = Journal {
        experiment_title: name.into(),
        kind,
        started_at_ns,
        ended_at_ns: started_at_ns + 30 * NS,
        duration_ms: 30_000,
        ..tumult_lake::duckdb_store::sample_journal(name, status)
    };
    let definition = Experiment {
        title: name.into(),
        target: Some(ExperimentTarget {
            system: system.into(),
            technology: None,
            environment: Some("demo".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

fn list(value: &Value) -> &Vec<Value> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("{value} is not a list"))
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{value} is not a text"))
}

fn find<'v>(items: &'v Value, key: &str, id: &str) -> &'v Value {
    list(items)
        .iter()
        .find(|item| item[key] == id)
        .unwrap_or_else(|| panic!("no {key} {id} in {items}"))
}

/// The requirement `id` of the article document `/api/dora/{article}`.
async fn requirement(srv: &TestServer, article: &str, id: &str) -> Value {
    let (status, doc) = get(&srv.base, &format!("/api/dora/{article}")).await;
    assert_eq!(status, 200, "{doc}");
    find(&doc["requirements"], "id", id).clone()
}

/// The status, its words and the value of each function of a row.
fn cells(row: &Value) -> Vec<(String, String, String, f64)> {
    list(&row["entities"])
        .iter()
        .map(|cell| {
            (
                text(&cell["entity_id"]).to_owned(),
                text(&cell["status"]).to_owned(),
                text(&cell["status_text"]).to_owned(),
                cell["v"].as_f64().unwrap(),
            )
        })
        .collect()
}

fn cell(entity: &str, status: &str, words: &str, v: f64) -> (String, String, String, f64) {
    (entity.into(), status.into(), words.into(), v)
}

/// The cells of the row of the DORA matrix of an evidence pack whose
/// first cell is `cite`, from its HTML.
fn pack_row(html: &str, cite: &str) -> Vec<String> {
    let start = html
        .find(&format!("<tr><td>{cite}</td>"))
        .unwrap_or_else(|| panic!("no row {cite} in the pack"));
    let row = &html[start..start + html[start..].find("</tr>").unwrap()];
    row.split("<td>")
        .skip(1)
        .map(|cell| cell.trim_end_matches("</td>").to_owned())
        .collect()
}

/// A DORA evidence pack of the lake, as HTML.
async fn dora_pack(srv: &TestServer) -> String {
    let client = reqwest::Client::new();
    let meta: Value = client
        .post(format!("{}/api/reports/v2/generate", srv.base))
        .json(&serde_json::json!({"type": "evidence-pack", "framework": "dora"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = text(&meta["doc_id"]);
    reqwest::get(format!("{}/api/reports/v2/{id}/html", srv.base))
        .await
        .unwrap()
        .text()
        .await
        .unwrap()
}

/// The failing conditions of the gate of `level` in `GET /api/maturity`.
fn failing(maturity: &Value, level: u64) -> Vec<String> {
    let gate = list(&maturity["gates"])
        .iter()
        .find(|gate| gate["level"] == level)
        .unwrap_or_else(|| panic!("no gate {level} in {maturity}"));
    list(&gate["failing"])
        .iter()
        .map(|line| text(line).to_owned())
        .collect()
}

/// A row of status `none` that holds evidence reads `insufficient` in the
/// score, in the evidence pack and in the gate. A row with nothing at all
/// reads `none`. The machine value stays `none`.
#[tokio::test]
async fn none_with_evidence_held_reads_insufficient_in_the_score_the_pack_and_the_gate() {
    let srv = spawn_server().await;
    register(&srv, TWO_FUNCTIONS).await;
    let runs = vec![
        run(
            "ledger-chaos",
            "ledger",
            TestKind::Chaos,
            ExperimentStatus::Completed,
            90,
        ),
        run(
            "payments-chaos",
            "payments",
            TestKind::Chaos,
            ExperimentStatus::Failed,
            60,
        ),
    ];
    store_runs(&srv, runs).await;

    let yearly = requirement(&srv, "24", "dora.art24.6").await;
    assert_eq!(
        (text(&yearly["status"]), text(&yearly["status_text"])),
        ("none", "insufficient")
    );
    assert_eq!(
        cells(&yearly),
        [
            cell("cif-0001", "existing", "existing", 1.0),
            cell("cif-0002", "none", "insufficient", 0.5),
        ]
    );
    let exit_plan = requirement(&srv, "28", "dora.art28.8").await;
    assert_eq!(
        (text(&exit_plan["status"]), text(&exit_plan["status_text"])),
        ("none", "none")
    );
    assert_eq!(
        cells(&exit_plan),
        [
            cell("cif-0001", "none", "none", 0.0),
            cell("cif-0002", "none", "none", 0.0),
        ]
    );

    let (status, dora) = get(&srv.base, "/api/dora").await;
    assert_eq!(status, 200, "{dora}");
    let actual = |id: &str| {
        let row = find(&dora["expectations"], "id", id);
        (
            text(&row["actual"]).to_owned(),
            text(&row["actual_text"]).to_owned(),
        )
    };
    assert_eq!(
        actual("dora.art24.6"),
        ("none".into(), "insufficient".into())
    );
    assert_eq!(actual("dora.art28.8"), ("none".into(), "none".into()));
    let article = |article: &str, entity: &str| {
        let cell = list(&dora["cells"])
            .iter()
            .find(|c| c["article"] == article && c["entity_id"] == entity)
            .unwrap_or_else(|| panic!("no cell {article} {entity}"));
        (
            text(&cell["status"]).to_owned(),
            text(&cell["status_text"]).to_owned(),
        )
    };
    assert_eq!(
        article("24", "cif-0002"),
        ("none".into(), "insufficient".into())
    );
    assert_eq!(article("28", "cif-0002"), ("none".into(), "none".into()));

    let pack = dora_pack(&srv).await;
    assert_eq!(
        pack_row(&pack, "Art. 24(6)"),
        [
            "Art. 24(6)",
            "Systems supporting critical or important functions tested at least yearly",
            "insufficient",
            "run ledger-chaos, run payments-chaos",
        ]
    );
    assert_eq!(
        pack_row(&pack, "Art. 28(8)"),
        ["Art. 28(8)", "Exit plan tested", "none", "no evidence"]
    );

    let (status, maturity) = get(&srv.base, "/api/maturity").await;
    assert_eq!(status, 200, "{maturity}");
    let level_3 = failing(&maturity, 3);
    assert!(
        level_3.contains(&"Art. 24(6) has insufficient evidence for cif-0002".to_string()),
        "{level_3:?}"
    );
}

/// The number of rows the gate of level 5 names short of their
/// expectation: `evidence gap on A, B, C and N more`.
fn gap_count(maturity: &Value) -> usize {
    let line = failing(maturity, 5)
        .into_iter()
        .find(|line| line.starts_with("evidence gap on "))
        .unwrap_or_else(|| panic!("no evidence gap in {maturity}"));
    let (_, more) = line.rsplit_once(" and ").unwrap();
    3 + more.trim_end_matches(" more").parse::<usize>().unwrap()
}

/// The rows of `GET /api/dora` that fall short or cannot be observed.
fn short_rows(dora: &Value) -> u64 {
    list(&dora["articles"])
        .iter()
        .map(|a| a["status"]["gap"].as_u64().unwrap() + a["status"]["unknown"].as_u64().unwrap())
        .sum()
}

/// Art. 25(1) counts disciplines. A dr run is robustness evidence, as the
/// test coverage pillar of the maturity counts it, so a dr run and a
/// robustness run are one discipline of the two the row asks for. The
/// score, the row of the evidence pack and the gate of level 5 agree; a
/// chaos run then makes two.
#[tokio::test]
async fn art_25_1_counts_a_dr_run_and_a_robustness_run_as_one_discipline() {
    let srv = spawn_server().await;
    register(&srv, LEDGER_ONLY).await;
    let runs = vec![
        run(
            "ledger-robustness",
            "ledger",
            TestKind::Robustness,
            ExperimentStatus::Completed,
            120,
        ),
        run(
            "ledger-restore",
            "ledger",
            TestKind::Dr,
            ExperimentStatus::Completed,
            90,
        ),
    ];
    store_runs(&srv, runs).await;

    let row = requirement(&srv, "25", "dora.art25.1").await;
    assert_eq!(
        (
            text(&row["status"]),
            text(&row["status_text"]),
            text(&row["standing"])
        ),
        ("none", "insufficient", "gap")
    );
    assert_eq!(cells(&row), [cell("cif-0001", "none", "insufficient", 0.5)]);
    let ledger = &row["entities"][0];
    assert_eq!(
        ledger["reason"], "1 of 2 test disciplines have evidence",
        "{ledger}"
    );
    let kinds: Vec<&str> = list(&ledger["evidence"])
        .iter()
        .map(|e| text(&e["kind"]))
        .collect();
    assert_eq!(kinds, ["dr", "robustness"]);
    let pack = dora_pack(&srv).await;
    assert_eq!(
        pack_row(&pack, "Art. 25(1)"),
        [
            "Art. 25(1)",
            "Testing programme spans more than one kind of test",
            "insufficient",
            "run ledger-restore",
        ]
    );
    let (_, dora) = get(&srv.base, "/api/dora").await;
    let (_, maturity) = get(&srv.base, "/api/maturity").await;
    assert_eq!(maturity["components"]["coverage"], 30.0, "robustness, once");
    let short = short_rows(&dora);
    assert_eq!(gap_count(&maturity) as u64, short);

    store_runs(
        &srv,
        vec![run(
            "ledger-chaos",
            "ledger",
            TestKind::Chaos,
            ExperimentStatus::Completed,
            30,
        )],
    )
    .await;

    let row = requirement(&srv, "25", "dora.art25.1").await;
    assert_eq!(
        (text(&row["status_text"]), text(&row["standing"])),
        ("existing", "meets")
    );
    assert_eq!(cells(&row), [cell("cif-0001", "existing", "existing", 1.0)]);
    assert_eq!(row["entities"][0]["reason"], Value::Null);
    let pack = dora_pack(&srv).await;
    assert_eq!(pack_row(&pack, "Art. 25(1)")[2], "existing");
    let (_, dora) = get(&srv.base, "/api/dora").await;
    let (_, maturity) = get(&srv.base, "/api/maturity").await;
    assert_eq!(
        maturity["components"]["coverage"], 60.0,
        "robustness and chaos"
    );
    assert_eq!(short_rows(&dora), short - 1, "Art. 25(1) meets");
    assert_eq!(gap_count(&maturity) as u64, short - 1);
}
