use crate::common::*;
use serde_json::Value;
use tumult_lake::SpanRow;

// ---------------------------------------------------------------------------
// GET /api/roi/reconciliation and the risk `peer_not_in_register`: the
// register of information an entity filed, set against the external peers
// its functions reach.

const LEI: &str = "529900T8BM49AURSDO55";
/// The provider of `B_05.01` in the fixture register.
const CLOUD: &str = "549300CLOUDPROVIDR38";
const PATH: &str = "/api/roi/reconciliation";
const RULE: &str = "peer_not_in_register";

/// The legal entity of the fixture register, a critical function behind
/// `checkout` and a function of the tier `other` behind `reports`. The
/// gateway the checkout calls is bound to the cloud provider of the
/// register.
const ORG: &str = "\
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Bank
    profile: full
functions:
  - id: cif-0001
    name: Checkout
    tier: critical
    services: [checkout]
  - id: cif-0002
    name: Reports
    tier: other
    services: [reports]
providers:
  - code: 549300CLOUDPROVIDR38
    peers: [card-gateway]
";

const DAY_NS: i64 = 86_400 * NS;

/// The server span of `service` in the environment `demo`, two days ago:
/// inside the seven days the reconciliation reads, and older than one.
/// `caller` names the service whose span called it.
fn server_span(service: &str, caller: Option<&str>) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - 2 * DAY_NS,
        trace_id: "trace-shop".into(),
        span_id: format!("span-{service}"),
        parent_span_id: caller.map(|c| format!("span-{c}")),
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        duration_ns: NS / 100,
        status_code: "Ok".into(),
        status_message: String::new(),
        service_name: service.into(),
        service_version: Some("1.0.0".into()),
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some(service.into()),
        target_technology: Some("http".into()),
        target_environment: Some("demo".into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    }
}

/// A call of `service` to the peer `peer`, which sends no span of its own,
/// `days` days ago.
fn peer_call(service: &str, peer: &str, days: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - days * DAY_NS,
        span_id: format!("client-{service}-{peer}"),
        parent_span_id: Some(format!("span-{service}")),
        span_name: "query".into(),
        span_kind: "Client".into(),
        span_attrs: vec![("peer.service".into(), peer.into())],
        ..server_span(service, None)
    }
}

/// A server on the org file `text` in `dir`, whose lake holds the register
/// of the file and the calls of two days ago: the checkout calls
/// `card-gateway` and `payments-db`, and the reports reach `report-store`
/// through the service `archive`. The checkout called `old-db` eight days
/// ago, before the window.
async fn server_on(
    dir: &tempfile::TempDir,
    text: &str,
) -> (TestServer, std::sync::Arc<tumult_api::score::ScoreRuntime>) {
    let org_file = dir.path().join("org.yaml");
    std::fs::write(&org_file, text).unwrap();
    let (srv, runtime) = spawn_server_with_org_file(org_file).await;
    let declared = tumult_compliance::dora::register::parse(text).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map_err(|e| e.to_string())
    })
    .await;
    let spans = vec![
        server_span("checkout", None),
        server_span("reports", None),
        server_span("archive", Some("reports")),
        peer_call("checkout", "card-gateway", 2),
        peer_call("checkout", "payments-db", 2),
        peer_call("archive", "report-store", 2),
        peer_call("checkout", "old-db", 8),
    ];
    exec_write(&srv, move |w| {
        w.insert_spans(&spans).map_err(|e| e.to_string())
    })
    .await;
    (srv, runtime)
}

/// The fixture register of information: a package of `LEI` whose
/// `B_05.01` lists `CLOUD`.
fn package_folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tumult-compliance/tests/fixtures/roi/package")
}

/// The fixture package as a zip, with `change` made to the text of each
/// of its files first.
fn package_with(change: impl Fn(&str) -> String) -> Vec<u8> {
    use tumult_compliance::dora::roi::import::{pack_folder, Limits};
    let copy = tempfile::TempDir::new().unwrap();
    for folder in ["META-INF", "reports"] {
        std::fs::create_dir(copy.path().join(folder)).unwrap();
        for entry in std::fs::read_dir(package_folder().join(folder)).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let name = path.file_name().unwrap();
            std::fs::write(copy.path().join(folder).join(name), change(&text)).unwrap();
        }
    }
    pack_folder(copy.path(), &Limits::DEFAULT).unwrap()
}

/// POST `body` to `/api/roi/imports?{query}`: the answer of the import.
async fn send(srv: &TestServer, query: &str, body: Vec<u8>) -> Value {
    let resp = reqwest::Client::new()
        .post(format!("{}/api/roi/imports?{query}", srv.base))
        .header("content-type", "application/octet-stream")
        .body(body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(status, 200, "{answer}");
    answer
}

fn id_of(answer: &Value) -> String {
    answer["import_id"].as_str().unwrap().to_string()
}

/// Import the fixture register of information.
async fn import_register(srv: &TestServer) -> String {
    id_of(&send(srv, "name=package.zip", package_with(str::to_owned)).await)
}

/// The fixture package with another legal name of the cloud provider: a
/// register of the same reference date that the entity filed again.
fn fixed_package() -> Vec<u8> {
    package_with(|text| text.replace("Cloud Provider GmbH", "Cloud Provider SE"))
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The findings `peer_not_in_register` of a risk report: (peer, subject,
/// severity).
fn unregistered(report: &Value) -> Vec<(String, String, String)> {
    let mut found: Vec<(String, String, String)> = list(&report["risks"])
        .iter()
        .filter(|r| r["rule"] == RULE)
        .map(|r| {
            let text = |key: &str| r[key].as_str().unwrap_or_default().to_string();
            (text("target"), text("subject"), text("severity"))
        })
        .collect();
    found.sort();
    found
}

/// The row of Art. 28(3) of the function `entity` in the article document
/// of Art. 28.
async fn art_28_3(srv: &TestServer) -> Value {
    let (status, doc) = get(
        &srv.base,
        &format!("/api/dora/28?lei={LEI}&entity=cif-0001"),
    )
    .await;
    assert_eq!(status, 200, "{doc}");
    list(&doc["requirements"])
        .iter()
        .find(|r| r["id"] == "dora.art28.3")
        .unwrap_or_else(|| panic!("no row dora.art28.3 in {doc}"))
        .clone()
}

/// A peer that only an own pattern or a provider of the register covers is
/// in the register. Every other peer a function reaches is a risk, high
/// when a critical function reaches it. The findings do not undo the
/// reconciliation: the row of Art. 28(3) counts it.
#[tokio::test]
async fn each_peer_a_function_reaches_is_reconciled_and_one_the_register_lacks_is_a_risk() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;
    let import_id = import_register(&srv).await;

    let (status, body) = get(&srv.base, PATH).await;

    assert_eq!(status, 200, "{body}");
    let reconciled = list(&body["reconciliations"]);
    assert_eq!(reconciled.len(), 1, "{body}");
    let entity = &reconciled[0];
    assert_eq!(entity["lei"], LEI);
    assert_eq!(entity["import_id"], import_id.as_str());
    assert_eq!(entity["ref_date"], "2026-12-31");
    assert!(entity["imported_at_ns"].as_i64().unwrap() > 0);
    assert_eq!(entity["findings"], 2);
    let peers = list(&entity["peers"]);
    let covers: Vec<(&str, &str)> = peers
        .iter()
        .map(|p| (p["peer"].as_str().unwrap(), p["cover"].as_str().unwrap()))
        .collect();
    assert_eq!(
        covers,
        [
            ("card-gateway", "provider"),
            ("payments-db", "not_in_register"),
            ("report-store", "not_in_register"),
        ]
    );
    assert_eq!(peers[0]["provider"]["code"], CLOUD);
    assert_eq!(peers[0]["provider"]["name"], "Cloud Provider GmbH");
    assert_eq!(
        peers[1]["functions"],
        serde_json::json!([{"id": "cif-0001", "tier": "critical"}])
    );
    let risk_id = peers[1]["risk_id"].as_str().unwrap();

    let (status, report) = get(&srv.base, "/api/risks").await;
    assert_eq!(status, 200, "{report}");
    let high_and_medium = [
        (
            "payments-db".to_string(),
            LEI.to_string(),
            "high".to_string(),
        ),
        (
            "report-store".to_string(),
            LEI.to_string(),
            "medium".to_string(),
        ),
    ];
    assert_eq!(unregistered(&report), high_and_medium);
    assert!(
        list(&report["risks"]).iter().any(|r| r["id"] == risk_id),
        "{report}"
    );

    let row = art_28_3(&srv).await;
    assert_eq!(row["entities"][0]["state"], "known", "{row}");
    assert_eq!(row["entities"][0]["v"], 1.0, "{row}");
    assert!(
        row["help"].as_str().unwrap().contains(RULE),
        "{}",
        row["help"]
    );
    let (_, dora) = get(&srv.base, &format!("/api/dora?lei={LEI}")).await;
    assert_eq!(dora["readiness"]["register"]["connected"], true, "{dora}");

    let (_, map) = get(&srv.base, "/api/starmap").await;
    let db = list(&map["nodes"])
        .iter()
        .find(|n| n["id"] == "ext:payments-db")
        .unwrap_or_else(|| panic!("no ext:payments-db in {map}"));
    // Never tested, and not in the register: two risks on its node.
    assert_eq!(db["risks"]["open"], 2, "{db}");
    assert_eq!(map["counts"]["risks_unplaced"], 0, "{map}");
}

/// A person who binds the peers in the org file clears the risks, at the
/// next read of the file.
#[tokio::test]
async fn a_risk_clears_once_the_org_file_covers_its_peer() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, runtime) = server_on(&dir, ORG).await;
    import_register(&srv).await;
    let (_, before) = get(&srv.base, "/api/risks").await;
    assert_eq!(unregistered(&before).len(), 2, "{before}");

    let covered = format!("{ORG}own_peers: [payments-db, 'report-*']\n");
    std::fs::write(dir.path().join("org.yaml"), covered).unwrap();
    runtime.check(now_ns());

    let (_, after) = get(&srv.base, "/api/risks").await;
    assert_eq!(unregistered(&after), [], "{after}");
    let (_, body) = get(&srv.base, PATH).await;
    let peers = list(&body["reconciliations"][0]["peers"]);
    let covers: Vec<&str> = peers.iter().map(|p| p["cover"].as_str().unwrap()).collect();
    assert_eq!(covers, ["provider", "own", "own"], "{body}");
    assert_eq!(body["reconciliations"][0]["findings"], 0);
}

/// Without an imported register there is nothing to reconcile: no peer is
/// a risk, and the row of Art. 28(3) stays unknown.
#[tokio::test]
async fn without_an_imported_register_no_peer_is_a_risk_and_the_row_is_unknown() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;

    let (status, body) = get(&srv.base, PATH).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["reconciliations"], serde_json::json!([]));
    let (_, report) = get(&srv.base, "/api/risks").await;
    assert_eq!(unregistered(&report), [], "{report}");
    let row = art_28_3(&srv).await;
    assert_eq!(row["entities"][0]["state"], "unknown", "{row}");
}

/// A Viewer reads the reconciliation. A principal with environment scopes
/// does not: the register belongs to every environment.
#[tokio::test]
async fn a_viewer_reads_the_reconciliation_and_a_scoped_principal_does_not() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;
    import_register(&srv).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;

    let (status, body) = get_auth(&srv.base, &format!("{PATH}?lei={LEI}"), &viewer).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(list(&body["reconciliations"]).len(), 1, "{body}");
    let (status, body) = get_auth(&srv.base, PATH, &scoped).await;
    assert_eq!(status, 403, "{body}");
    let other = "506700GE1G29325QX363";
    let (status, body) = get_auth(&srv.base, &format!("{PATH}?lei={other}"), &viewer).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["reconciliations"], serde_json::json!([]));
}

// ---------------------------------------------------------------------------
// The register in force: of the imports of a legal entity, the one that
// holds B_05.01, then the one of the latest reference date, then the one
// sent last. The reconciliation and the row of Art. 28(3) read the same.

/// The reconciliation of `LEI`: its import, and the name of the provider
/// that covers `card-gateway`, when one does.
async fn in_force(srv: &TestServer) -> (Value, Value) {
    let (status, body) = get(&srv.base, PATH).await;
    assert_eq!(status, 200, "{body}");
    let entity = &body["reconciliations"][0];
    let gateway = list(&entity["peers"])
        .iter()
        .find(|p| p["peer"] == "card-gateway")
        .map_or(Value::Null, |p| p["provider"]["name"].clone());
    (entity["import_id"].clone(), gateway)
}

/// A table file of B_06.01 alone lists no provider. Imported after the
/// package, it does not hide the providers of the package: the
/// reconciliation and the row of Art. 28(3) still read the package.
#[tokio::test]
async fn a_table_file_imported_after_the_package_leaves_the_package_in_force() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;
    let package = import_register(&srv).await;
    let table = std::fs::read(package_folder().join("reports/b_06.01.csv")).unwrap();

    let answer = send(&srv, &format!("name=b_06.01.csv&lei={LEI}"), table).await;

    assert_eq!(answer["outcome"], "created");
    assert_eq!(
        in_force(&srv).await,
        (
            Value::from(package.as_str()),
            Value::from("Cloud Provider GmbH")
        )
    );
    assert_eq!(answer["in_force"]["import_id"], package.as_str());
    let (_, body) = get(&srv.base, PATH).await;
    assert_eq!(body["reconciliations"][0]["findings"], 2, "{body}");
    let (_, dora) = get(&srv.base, &format!("/api/dora?lei={LEI}")).await;
    assert_eq!(
        dora["readiness"]["register"]["reconciled_ns"],
        body["reconciliations"][0]["imported_at_ns"],
        "{dora}"
    );
}

/// A package of an older reference date, imported later, does not take
/// the place of the register of the newer date.
#[tokio::test]
async fn a_register_of_an_older_reference_date_imported_later_is_not_in_force() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;
    let package = import_register(&srv).await;
    let older = package_with(|text| text.replace("refPeriod,2026-12-31", "refPeriod,2025-12-31"));

    let answer = send(&srv, "name=older.zip", older).await;

    assert_eq!(answer["ref_date"], "2025-12-31");
    assert_eq!(in_force(&srv).await.0, package.as_str());
    assert_eq!(answer["in_force"]["import_id"], package.as_str());
    assert_eq!(answer["in_force"]["ref_date"], "2026-12-31");
}

/// A package sent again is in force again over another package of the
/// same reference date that came after it.
#[tokio::test]
async fn a_package_sent_again_is_in_force_again() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;
    let first = import_register(&srv).await;
    let fixed = id_of(&send(&srv, "name=fixed.zip", fixed_package()).await);
    assert_eq!(
        in_force(&srv).await,
        (Value::from(fixed), Value::from("Cloud Provider SE"))
    );

    let again = send(&srv, "name=package.zip", package_with(str::to_owned)).await;

    assert_eq!(again["outcome"], "duplicate");
    assert_eq!(again["import_id"], first.as_str());
    assert_eq!(
        in_force(&srv).await,
        (
            Value::from(first.as_str()),
            Value::from("Cloud Provider GmbH")
        )
    );
    assert_eq!(again["in_force"]["import_id"], first.as_str());
}

/// DELETE an import: the status and the answer.
async fn remove(srv: &TestServer, import_id: &str) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .delete(format!("{}/api/roi/imports/{import_id}", srv.base))
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

/// Removing the import in force puts the register before it in force
/// again. With no import left, nothing is reconciled and the row of
/// Art. 28(3) is unknown again.
#[tokio::test]
async fn removing_the_import_in_force_puts_the_one_before_it_back() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, _runtime) = server_on(&dir, ORG).await;
    let first = import_register(&srv).await;
    let fixed = id_of(&send(&srv, "name=fixed.zip", fixed_package()).await);

    let (status, removed) = remove(&srv, &fixed).await;

    assert_eq!(status, 200, "{removed}");
    assert_eq!(
        removed,
        serde_json::json!({
            "import_id": fixed,
            "lei": LEI,
            "in_force": {
                "import_id": first,
                "file_name": "package.zip",
                "ref_date": "2026-12-31",
            },
        })
    );
    assert_eq!(
        in_force(&srv).await,
        (
            Value::from(first.as_str()),
            Value::from("Cloud Provider GmbH")
        )
    );

    let (status, removed) = remove(&srv, &first).await;

    assert_eq!(status, 200, "{removed}");
    assert_eq!(removed["in_force"], Value::Null);
    let (_, body) = get(&srv.base, PATH).await;
    assert_eq!(body["reconciliations"], serde_json::json!([]));
    let row = art_28_3(&srv).await;
    assert_eq!(row["entities"][0]["state"], "unknown", "{row}");
}
