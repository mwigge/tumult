//! One compliance score. The Scores page, the Resilience trend, the gate,
//! the Star Map drawer and the digest R1 all show the compliance score.
//! On one lake they show the same number for the same group.

use crate::common::*;
use serde_json::Value;

/// Who owns which experiment, and how critical each one is.
/// `cache-stampede` of the seed has no owner.
const ORG: &str = "
nodes:
  - {name: money, kind: domain}
  - {name: data, kind: domain}
  - {name: pay-team, parent: money}
  - {name: db-team, parent: data}
assignments:
  - team: pay-team
    targets: [\"pay-*\", \"ledger-*\"]
    criticality: {ledger-restore: high}
  - team: db-team
    targets: [\"pg-*\"]
    criticality: {pg-failover: critical}
";

/// The root span of the run `id` of `name` on `target`, `ago` seconds ago,
/// that ended `status`.
fn run(id: &str, name: &str, target: &str, status: &str, ago: i64) -> tumult_lake::SpanRow {
    tumult_lake::SpanRow {
        ts_ns: now_ns() - ago * NS,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}-root"),
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: 5 * NS,
        service_name: "tumult".into(),
        experiment_id: Some(id.into()),
        experiment_name: Some(name.into()),
        outcome_status: Some(status.into()),
        target_system: Some(target.into()),
        target_environment: Some("demo".into()),
        events: "[]".into(),
        ..Default::default()
    }
}

/// The seed holds `pg-failover` (passed) and `cache-stampede` (deviated)
/// on `database`. This adds a deviated run on `payments` and two passed
/// runs on `ledger`: three targets with one, two and two experiments.
async fn seed_three_targets(srv: &TestServer) {
    exec_write(srv, |writer| {
        writer
            .insert_spans(&[
                run("pay-1", "pay-cache-loss", "payments", "deviated", 120),
                run("ledger-1", "ledger-restore", "ledger", "completed", 90),
                run("ledger-2", "ledger-failover", "ledger", "completed", 60),
            ])
            .map_err(|e| e.to_string())
    })
    .await;
}

/// The text of the cells of the row of an HTML table whose first cell is
/// `first`, tags left out.
fn row_cells(html: &str, first: &str) -> Vec<String> {
    let start = html
        .find(&format!("<tr><td>{first}</td>"))
        .unwrap_or_else(|| panic!("no row {first} in the report"));
    let end = start + html[start..].find("</tr>").expect("the end of the row");
    html[start..end]
        .split("<td")
        .skip(1)
        .map(|cell| {
            let text = cell.split_once('>').map_or("", |(_, rest)| rest);
            let mut plain = String::new();
            let mut in_tag = false;
            for c in text.chars() {
                match c {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    c if !in_tag => plain.push(c),
                    _ => {}
                }
            }
            plain.trim().to_string()
        })
        .collect()
}

/// The value of the key figure `label` of a report.
fn kpi_value(html: &str, label: &str) -> String {
    let marker = format!("<div class='kpi-label'>{label}</div><div class='kpi-value'>");
    let start = html
        .find(&marker)
        .unwrap_or_else(|| panic!("no key figure {label} in the report"))
        + marker.len();
    let end = start + html[start..].find('<').expect("the end of the value");
    html[start..end].to_string()
}

/// A score as a report prints it: one decimal.
fn printed(score: &Value) -> String {
    format!("{:.1}", score.as_f64().expect("a score"))
}

/// The HTML of a new executive digest R1 of the last 7 days.
async fn digest(srv: &TestServer) -> String {
    let resp = reqwest::Client::new()
        .post(format!("{}/api/reports/v2/generate", srv.base))
        .json(&serde_json::json!({"type": "executive-digest", "period": "7d"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let meta: Value = resp.json().await.unwrap();
    let id = meta["doc_id"].as_str().expect("a document id").to_string();
    reqwest::get(format!("{}/api/reports/v2/{id}/html", srv.base))
        .await
        .unwrap()
        .text()
        .await
        .unwrap()
}

#[tokio::test]
async fn every_place_that_shows_the_compliance_score_shows_the_same_value() {
    let srv = spawn_server_with_org(ORG).await;
    seed_three_targets(&srv).await;

    let (status, card) = get(&srv.base, "/api/scores").await;
    assert_eq!(status, 200, "{card}");
    let (status, tree) = get(&srv.base, "/api/scores/tree").await;
    assert_eq!(status, 200, "{tree}");
    let html = digest(&srv).await;

    // The mean of the five experiments, weighted by criticality:
    // pg-failover 3 x 100, cache-stampede 1 x 50, pay-cache-loss 1 x 50,
    // ledger-restore 2 x 100 and ledger-failover 1 x 100, over 8. Each
    // experiment once would give 80, and the mean of the plain target
    // means, the rule before, 75.
    assert_eq!(card["portfolio"], 87.5, "{card}");
    // The Scores page and the Resilience trend read the tree.
    assert_eq!(tree["score"], card["portfolio"], "{tree}");
    let last = tree["sparkline"]
        .as_array()
        .and_then(|points| points.last())
        .expect("a point of the trend");
    assert_eq!(last[1], card["portfolio"], "{tree}");
    // The digest names it the portfolio score.
    assert_eq!(
        kpi_value(&html, "Portfolio score"),
        printed(&card["portfolio"])
    );

    // A target: the card, the gate (and the drawer of the Star Map, which
    // shows the gate) and the digest.
    let targets = card["targets"].as_array().expect("the targets");
    assert_eq!(targets.len(), 3, "{card}");
    for target in targets {
        let name = target["target"].as_str().expect("a target name");
        let (status, gate) = get(&srv.base, &format!("/api/gate/{name}")).await;
        assert_eq!(status, 200, "{gate}");
        assert_eq!(gate["score"], target["score"], "{name}");
        assert_eq!(
            row_cells(&html, name)[3],
            printed(&target["score"]),
            "{name}"
        );
    }

    // A unit: the tree and the digest.
    let domains = tree["children"].as_array().expect("the domains");
    assert_eq!(domains.len(), 3, "{tree}");
    for domain in domains {
        let name = domain["name"].as_str().expect("a domain name");
        assert_eq!(
            row_cells(&html, name)[1],
            printed(&domain["score"]),
            "{name}"
        );
    }
}
