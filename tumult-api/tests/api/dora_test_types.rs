//! The twelve test types of DORA Art. 25(1) in `GET /api/dora` and in the
//! R2 evidence pack, over a lake with a chaos run, a load run and a
//! verified manual penetration test.

use serde_json::{json, Value};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};
use tumult_lake::{ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment};

use crate::common::*;

/// The twelve ids, in the order of the regulation.
const TYPES: [&str; 12] = [
    "vulnerability_scans",
    "open_source_analysis",
    "network_security",
    "gap_analysis",
    "physical_security",
    "questionnaires_scanning",
    "source_code_review",
    "scenario_based",
    "compatibility",
    "performance",
    "end_to_end",
    "penetration",
];

/// A passed run of `kind` against `system` in `demo`, an hour ago.
fn run(name: &str, system: &str, kind: TestKind) -> (Journal, Experiment) {
    let started_at_ns = now_ns() - 3600 * NS;
    let journal = Journal {
        experiment_title: name.into(),
        kind,
        started_at_ns,
        ended_at_ns: started_at_ns + 60 * NS,
        duration_ms: 60_000,
        ..tumult_lake::duckdb_store::sample_journal(name, ExperimentStatus::Completed)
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

/// A verified penetration test of payments-api, an hour ago.
async fn pentest(srv: &TestServer) {
    let record = NewManualExperiment {
        experiment_name: "payments pentest".into(),
        exercise_type: ExerciseType::Pentest,
        executed_at_ns: now_ns() - 3600 * NS,
        hypothesis: "no way in from outside".into(),
        method: "an outside firm attacked the API".into(),
        outcome: ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("payments-api".into()),
        target_environment: Some("demo".into()),
        blast_radius: None,
        recovery_time_s: None,
        duration_s: None,
        entered_by: "alice".into(),
        attestation: "attested".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: ExerciseDetail::default(),
    };
    exec_write(srv, move |w| {
        let id = w.create_manual_draft(&record).map_err(|e| e.to_string())?;
        w.submit_manual(&id, None, "alice")
            .map_err(|e| e.to_string())?;
        w.verify_manual(&id, "bob", None)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

/// A store with the register of `crate::dora`, a chaos run of
/// payments-api (Payments), a load run of reporting (Reporting) and a
/// verified pentest of payments-api.
async fn seeded() -> TestServer {
    let srv = spawn_server().await;
    crate::dora::register(&srv).await;
    let runs = vec![
        run("payments-kill", "payments-api", TestKind::Chaos),
        run("reporting-load", "reporting", TestKind::Performance),
    ];
    crate::risks::store_runs(&srv, runs).await;
    pentest(&srv).await;
    srv
}

/// `id: count source` of every type in a list, in its order.
fn counts(types: &Value) -> Vec<String> {
    types
        .as_array()
        .unwrap_or_else(|| panic!("{types} is not a list"))
        .iter()
        .map(|t| {
            format!(
                "{}: {} {}",
                t["id"].as_str().unwrap(),
                t["count"],
                t["source"]
            )
        })
        .collect()
}

/// What `counts` gives for the twelve types when only `held` have
/// evidence.
fn expected(held: &[(&str, u64, &str)]) -> Vec<String> {
    TYPES
        .iter()
        .map(|id| {
            let (count, source) = held
                .iter()
                .find(|(held, _, _)| held == id)
                .map_or((0, "none"), |(_, count, source)| (*count, *source));
            format!("{id}: {count} \"{source}\"")
        })
        .collect()
}

#[tokio::test]
async fn dora_lists_the_twelve_test_types_with_their_count_and_source() {
    let srv = seeded().await;

    let (status, body) = get(&srv.base, "/api/dora").await;

    assert_eq!(status, 200, "{body}");
    let block = &body["test_types"];
    assert_eq!(block["cite"], "Art. 25(1)", "{block}");
    assert_eq!(block["row"], "dora.art25.1");
    assert_eq!(block["window_days"], 365);
    assert_eq!(
        block["source_url"],
        "https://eur-lex.europa.eu/eli/reg/2022/2554/oj"
    );
    let ids: Vec<&str> = block["catalogue"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, TYPES);
    assert_eq!(
        counts(&block["entity"]),
        expected(&[
            ("scenario_based", 1, "runs"),
            ("performance", 1, "runs"),
            ("penetration", 1, "records"),
        ])
    );
    let functions = block["functions"].as_array().unwrap();
    let names: Vec<&str> = functions
        .iter()
        .map(|f| f["entity_id"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["cif-0001", "cif-0002"]);
    assert_eq!(
        counts(&functions[0]["types"]),
        expected(&[("scenario_based", 1, "runs"), ("penetration", 1, "records")])
    );
    assert_eq!(
        counts(&functions[1]["types"]),
        expected(&[("performance", 1, "runs")])
    );
    // The split of a count into runs and records is served with it.
    let penetration = &block["entity"][11];
    assert_eq!(
        (&penetration["runs"], &penetration["records"]),
        (&json!(0), &json!(1))
    );
}

/// The rows of the table under the heading `heading` of an HTML report,
/// each as the text of its cells.
fn table_rows(html: &str, heading: &str) -> Vec<Vec<String>> {
    let start = html
        .find(heading)
        .unwrap_or_else(|| panic!("no {heading} in {html}"));
    let rest = &html[start..];
    let body = &rest[rest.find("<tbody>").expect("a table body")..];
    let body = &body[..body.find("</tbody>").expect("the end of the body")];
    body.split("<tr")
        .skip(1)
        .map(|row| {
            row.split("<td")
                .skip(1)
                .map(|cell| {
                    let text = &cell[cell.find('>').unwrap() + 1..];
                    let text = &text[..text.find("</td>").unwrap()];
                    strip_tags(text)
                })
                .collect()
        })
        .collect()
}

fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

#[tokio::test]
async fn the_dora_evidence_pack_has_a_table_of_the_twelve_test_types() {
    let srv = seeded().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/api/reports/v2/generate", srv.base))
        .json(&json!({"type": "evidence-pack", "framework": "dora"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let meta: Value = resp.json().await.unwrap();
    let id = meta["doc_id"].as_str().unwrap();
    let html = reqwest::get(format!("{}/api/reports/v2/{id}/html", srv.base))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    let rows = table_rows(&html, "Art. 25(1) test types");

    let shown: Vec<String> = rows.iter().map(|row| row.join(" | ")).collect();
    assert_eq!(shown.len(), 12, "{shown:#?}");
    assert_eq!(
        shown[7],
        "Scenario-based tests | chaos and dr runs; failover, drill, restore, backup, gameday \
         and tabletop records | 1 | runs"
    );
    assert_eq!(
        shown[9],
        "Performance testing | performance and robustness runs | 1 | runs"
    );
    assert_eq!(
        shown[11],
        "Penetration testing | pentest and tlpt records | 1 | records"
    );
    assert_eq!(
        shown[1],
        "Open source analyses | left to other tools | 0 | none"
    );
}
