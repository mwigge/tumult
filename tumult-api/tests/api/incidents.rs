//! `POST /api/incidents/import`, `GET /api/incidents`,
//! `GET /api/incidents/{lei}/{ref}` and the links of an incident: files of
//! `tumult.incidents/v1`, of Finansinspektionen (FI, Sweden) and of the
//! CSSF (Luxembourg) go into the lake, and each role reads them back.

use std::path::Path;

use serde_json::{json, Value};
use tumult_lake::Store;

use crate::common::*;

/// The first legal entity of the register: the register is kept in the
/// order of the LEI.
const LEI: &str = "529900T8BM49AURSDO55";
/// A second legal entity of the register.
const OTHER_LEI: &str = "7245000TESTPARENT034";
/// A LEI with valid check digits that the register does not name.
const UNREGISTERED_LEI: &str = "5299000SUBMITTERSE43";
const ROWS: &str = "DYN-ROWS-Initial_report_affectedEntities";

/// Two legal entities under the full profile.
const REGISTER: &str = "
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - {lei: 529900T8BM49AURSDO55, name: Demo Firm, profile: full}
  - {lei: 7245000TESTPARENT034, name: Other Firm, profile: full}
functions:
  - {id: cif-0001, lei: 529900T8BM49AURSDO55, name: Payments, tier: critical, org_unit: platform, services: [payments-api]}
";

/// One incident of `LEI` with an initial report: a description, a
/// contact person, a record and a link.
const TUMULT_FILE: &str = r#"{
  "format": "tumult.incidents/v1",
  "lei": "529900T8BM49AURSDO55",
  "period": {"from": "2026-01-01", "to": "2026-12-31"},
  "incidents": [{
    "reports": [{
      "submitted_at": "2026-03-02T12:30:00Z",
      "its": {
        "1.1": "initial_notification",
        "1.8": "kim@example.com",
        "2.1": "INC-1",
        "2.2": "2026-03-02T08:10:00Z",
        "2.4": "Card payments failed."
      },
      "records": [{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}]
    }],
    "tumult": {"functions": ["cif-0001"]}
  }]
}"#;

/// A server with the register of [`REGISTER`] in its lake.
async fn registered() -> TestServer {
    let srv = spawn_server().await;
    let declared = tumult_compliance::dora::register::parse(REGISTER).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    srv
}

/// The bytes of a fixture of the adapters, such as `fi-se-v2/initial.json`.
fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tumult-core/tests/fixtures/incidents")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The JSON of a fixture, to change before it is sent.
fn fixture_json(name: &str) -> Value {
    serde_json::from_slice(&fixture(name)).unwrap()
}

/// A file of `tumult.incidents/v1` of `lei` with one initial report of
/// each incident of `references`.
fn tumult_file(lei: &str, references: &[&str]) -> String {
    let incidents: Vec<Value> = references
        .iter()
        .map(|reference| {
            json!({"reports": [{
                "submitted_at": "2026-03-02T12:30:00Z",
                "its": {"1.1": "initial_notification", "2.1": reference},
            }]})
        })
        .collect();
    json!({
        "format": "tumult.incidents/v1",
        "lei": lei,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": incidents,
    })
    .to_string()
}

/// Send a request with a bearer token when one is given; the status and
/// the JSON answer.
async fn send(request: reqwest::RequestBuilder, token: Option<&str>) -> (u16, Value) {
    let request = match token {
        Some(token) => request.bearer_auth(token),
        None => request,
    };
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, body)
}

/// POST `body` to `/api/incidents/import?{query}` as `token`.
async fn import_as(
    base: &str,
    token: Option<&str>,
    query: &str,
    body: impl Into<reqwest::Body>,
) -> (u16, Value) {
    let request = reqwest::Client::new()
        .post(format!("{base}/api/incidents/import?{query}"))
        .header("content-type", "application/octet-stream")
        .body(body);
    send(request, token).await
}

async fn import(base: &str, query: &str, body: impl Into<reqwest::Body>) -> (u16, Value) {
    import_as(base, None, query, body).await
}

/// Import `body` and assert that the daemon took it.
async fn imported(base: &str, query: &str, body: impl Into<reqwest::Body>) -> Value {
    let (status, answer) = import(base, query, body).await;
    assert_eq!(status, 200, "{answer}");
    answer
}

async fn read_as(base: &str, token: Option<&str>, path: &str) -> (u16, Value) {
    send(reqwest::Client::new().get(format!("{base}{path}")), token).await
}

/// The answer of a read that must succeed.
async fn read(base: &str, path: &str) -> Value {
    let (status, body) = read_as(base, None, path).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// What an import did: the LEI, the reference and the outcome of each
/// incident.
fn outcomes(answer: &Value) -> Vec<(String, String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_string();
    answer["imports"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|import| {
            import["incidents"]
                .as_array()
                .unwrap()
                .iter()
                .map(|incident| {
                    (
                        text(&import["lei"]),
                        text(&incident["reference"]),
                        text(&incident["outcome"]),
                    )
                })
        })
        .collect()
}

fn outcome(lei: &str, reference: &str, outcome: &str) -> (String, String, String) {
    (lei.into(), reference.into(), outcome.into())
}

/// The references of the incidents of a list answer.
fn references(list: &Value) -> Vec<&str> {
    list["incidents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|incident| incident["reference"].as_str().unwrap())
        .collect()
}

/// The kind and the target of each link of an incident.
fn links(incident: &Value) -> Vec<(&str, &str)> {
    incident["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| {
            (
                link["kind"].as_str().unwrap(),
                link["target"].as_str().unwrap(),
            )
        })
        .collect()
}

fn keys(object: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = object
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[tokio::test]
async fn a_tumult_file_is_imported_and_the_answer_says_created_for_each_incident() {
    let srv = registered().await;

    let answer = imported(&srv.base, "format=tumult", TUMULT_FILE).await;

    assert_eq!(answer["source_format"], "tumult-v1");
    assert_eq!(answer["file_sha256"], tumult_auth::sha256_hex(TUMULT_FILE));
    let imports = answer["imports"].as_array().unwrap();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0]["lei"], LEI);
    assert_eq!(
        imports[0]["period"],
        json!({"from": "2026-01-01", "to": "2026-12-31"})
    );
    assert_eq!(imports[0]["dropped"], json!(["1.8"]), "a contact person");
    assert_eq!(
        imports[0]["incidents"],
        json!([{"reference": "INC-1", "outcome": "created"}])
    );
    let import_id = imports[0]["import_id"].as_str().unwrap();
    let stored = Store::at(&srv.db_path)
        .read_only()
        .unwrap()
        .incident_imports(LEI)
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].import.import_id, import_id);
    assert_eq!(stored[0].import.imported_by, "anonymous");
    assert_eq!(
        stored[0].import.file_sha256,
        tumult_auth::sha256_hex(TUMULT_FILE)
    );
}

#[tokio::test]
async fn the_same_file_imported_twice_says_duplicate_and_keeps_one_version() {
    let srv = registered().await;
    let first = imported(&srv.base, "format=tumult", TUMULT_FILE).await;

    let again = imported(&srv.base, "format=tumult", TUMULT_FILE).await;

    assert_eq!(outcomes(&again), [outcome(LEI, "INC-1", "duplicate")]);
    assert_ne!(
        again["imports"][0]["import_id"], first["imports"][0]["import_id"],
        "each import has its own id"
    );
    let list = read(&srv.base, "/api/incidents").await;
    assert_eq!(references(&list), ["INC-1"]);
    assert_eq!(list["incidents"][0]["versions"], 1);
}

#[tokio::test]
async fn a_new_stage_of_a_kept_incident_says_updated() {
    let srv = registered().await;
    let initial = imported(
        &srv.base,
        "format=fi-se-v2",
        fixture("fi-se-v2/initial.json"),
    )
    .await;

    let intermediate = imported(
        &srv.base,
        "format=fi-se-v2",
        fixture("fi-se-v2/intermediate.json"),
    )
    .await;

    assert_eq!(
        outcomes(&initial),
        [outcome(LEI, "INC-2026-042", "created")]
    );
    assert_eq!(
        outcomes(&intermediate),
        [outcome(LEI, "INC-2026-042", "updated")]
    );
    assert_eq!(intermediate["source_format"], "fi-se-v2");
    let list = read(&srv.base, "/api/incidents").await;
    let incident = &list["incidents"][0];
    assert_eq!(incident["stage"], "intermediate");
    assert_eq!(incident["versions"], 2);
    assert_eq!(incident["major"], true);
    assert_eq!(
        incident["submitted_at"], "2026-03-04T23:59:59Z",
        "the last second of the reporting day"
    );
}

#[tokio::test]
async fn the_links_and_the_time_of_the_request_go_onto_the_incident_of_a_report() {
    let srv = registered().await;

    let answer = imported(
        &srv.base,
        "format=fi-se-v2&submitted_at=2026-03-02T12:30:00Z\
         &link=function%3Dcif-0001&link=test%3Ddb-failover",
        fixture("fi-se-v2/initial.json"),
    )
    .await;

    let list = read(&srv.base, "/api/incidents").await;
    let incident = &list["incidents"][0];
    assert_eq!(incident["submitted_at"], "2026-03-02T12:30:00Z");
    assert_eq!(
        links(incident),
        [("function", "cif-0001"), ("test", "db-failover")]
    );
    let link = &incident["links"][0];
    assert_eq!(link["added_by"], "anonymous");
    assert_eq!(link["import_id"], answer["imports"][0]["import_id"]);
    assert!(link["added_at"].as_str().unwrap().ends_with('Z'), "{link}");
}

#[tokio::test]
async fn a_link_of_the_request_goes_onto_each_incident_of_a_tumult_file() {
    let srv = registered().await;

    imported(
        &srv.base,
        "format=tumult&link=service%3Dpayments-api",
        tumult_file(LEI, &["INC-1", "INC-2"]),
    )
    .await;

    let list = read(&srv.base, "/api/incidents").await;
    assert_eq!(references(&list), ["INC-1", "INC-2"]);
    for incident in list["incidents"].as_array().unwrap() {
        assert_eq!(links(incident), [("service", "payments-api")], "{incident}");
    }
}

#[tokio::test]
async fn a_cssf_file_of_a_later_section_takes_the_lei_and_the_reference_of_the_request() {
    let srv = registered().await;

    let answer = imported(
        &srv.base,
        &format!("format=cssf-dictir-v1&lei={LEI}&reference=INC-2026-042"),
        fixture("cssf-dictir-v1/final-only.json"),
    )
    .await;

    assert_eq!(answer["source_format"], "cssf-dictir-v1");
    assert_eq!(outcomes(&answer), [outcome(LEI, "INC-2026-042", "created")]);
    let detail = read(&srv.base, &format!("/api/incidents/{LEI}/INC-2026-042")).await;
    assert_eq!(detail["incident"]["stage"], "final");
    assert_eq!(detail["incident"]["submitted_at"], "2026-03-30T14:12:05Z");
}

#[tokio::test]
async fn a_report_of_two_affected_entities_is_imported_once_for_each_lei_given() {
    let srv = registered().await;
    let mut report = fixture_json("fi-se-v2/initial.json");
    report[ROWS] = json!([
        {"affectedEntityType": ["credit_institution"], "affectedEntity-name": "Bank A",
         "affectedEntity-LEI": LEI},
        {"affectedEntityType": ["investment_firm"], "affectedEntity-name": "Firm B",
         "affectedEntity-LEI": OTHER_LEI},
    ]);
    let body = report.to_string();

    let (status, refused) = import(&srv.base, "format=fi-se-v2", body.clone()).await;
    let answer = imported(
        &srv.base,
        &format!("format=fi-se-v2&lei={LEI}&lei={OTHER_LEI}"),
        body,
    )
    .await;

    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        refused["error"],
        format!(
            "{ROWS}: names 2 affected entities ({LEI}, {OTHER_LEI}): pick one with the \
             option lei"
        )
    );
    assert_eq!(
        outcomes(&answer),
        [
            outcome(LEI, "INC-2026-042", "created"),
            outcome(OTHER_LEI, "INC-2026-042", "created"),
        ]
    );
    let other = read(&srv.base, &format!("/api/incidents?lei={OTHER_LEI}")).await;
    assert_eq!(references(&other), ["INC-2026-042"]);
}

#[tokio::test]
async fn each_refused_import_says_why_and_stores_nothing() {
    let srv = registered().await;
    let fi = || fixture("fi-se-v2/initial.json");
    let tumult = || TUMULT_FILE.as_bytes().to_vec();
    let cases: Vec<(String, Vec<u8>, &str)> = vec![
        (
            String::new(),
            tumult(),
            "format is missing: give one of tumult, fi-se-v2, cssf-dictir-v1",
        ),
        (
            "format=xml".into(),
            tumult(),
            "format 'xml' is not one of tumult, fi-se-v2, cssf-dictir-v1",
        ),
        (
            "format=tumult&format=tumult".into(),
            tumult(),
            "format is given twice",
        ),
        (
            "format=tumult&name=x".into(),
            tumult(),
            "'name' is not a field of an import; it takes format, lei, reference, \
             submitted_at and link",
        ),
        (
            format!("format=tumult&lei={LEI}"),
            tumult(),
            "lei, reference and submitted_at are for a file of an authority; a file of \
             tumult.incidents/v1 states them itself",
        ),
        (
            "format=tumult&reference=INC-1".into(),
            tumult(),
            "lei, reference and submitted_at are for a file of an authority; a file of \
             tumult.incidents/v1 states them itself",
        ),
        (
            "format=tumult&submitted_at=2026-03-02T12:30:00Z".into(),
            tumult(),
            "lei, reference and submitted_at are for a file of an authority; a file of \
             tumult.incidents/v1 states them itself",
        ),
        (
            "format=fi-se-v2&submitted_at=yesterday".into(),
            fi(),
            "submitted_at 'yesterday' is not a time like 2026-03-02T12:30:00Z",
        ),
        (
            format!("format=fi-se-v2&lei={LEI}&lei={LEI}"),
            fi(),
            "lei 529900T8BM49AURSDO55 is given twice",
        ),
        (
            "format=fi-se-v2&lei=NOT-A-LEI".into(),
            fi(),
            "options.lei: 'NOT-A-LEI' is not a LEI with valid check digits",
        ),
        (
            "format=tumult&link=cif-0001".into(),
            tumult(),
            "link 'cif-0001' is not kind=target",
        ),
        (
            "format=tumult&link=owner%3Dbob".into(),
            tumult(),
            "link 'owner=bob': the kind is one of function, service, workload, test",
        ),
        (
            "format=tumult&link=function%3D".into(),
            tumult(),
            "link 'function=' names no target",
        ),
        (
            "format=tumult".into(),
            b"\xff".to_vec(),
            "the file is not UTF-8",
        ),
        (
            "format=tumult".into(),
            b"{}".to_vec(),
            "format: is missing: a file of incidents starts with \"format\": \
             \"tumult.incidents/v1\"",
        ),
        (
            "format=tumult".into(),
            tumult_file(UNREGISTERED_LEI, &["INC-1"]).into_bytes(),
            "legal entity 5299000SUBMITTERSE43 is not in the register; add it to \
             legal_entities in the org file first",
        ),
        (
            format!("format=fi-se-v2&lei={LEI}&lei={UNREGISTERED_LEI}"),
            {
                let mut report = fixture_json("fi-se-v2/initial.json");
                let rows = report[ROWS].as_array_mut().unwrap();
                rows.push(json!({"affectedEntityType": ["investment_firm"],
                    "affectedEntity-name": "Firm C", "affectedEntity-LEI": UNREGISTERED_LEI}));
                report.to_string().into_bytes()
            },
            "legal entity 5299000SUBMITTERSE43 is not in the register; add it to \
             legal_entities in the org file first",
        ),
    ];

    for (query, body, reason) in cases {
        let (status, answer) = import(&srv.base, &query, body).await;
        assert_eq!(status, 400, "{query}: {answer}");
        assert_eq!(answer["error"], reason, "{query}");
    }

    let reader = Store::at(&srv.db_path).read_only().unwrap();
    for lei in [LEI, UNREGISTERED_LEI] {
        assert!(reader.incident_imports(lei).unwrap().is_empty(), "{lei}");
        assert!(reader.incident_versions(lei).unwrap().is_empty(), "{lei}");
    }
}

#[tokio::test]
async fn a_file_of_up_to_four_mib_is_read_and_a_larger_one_is_refused_unread() {
    let srv = registered().await;
    // The limit is written out here: a test that read the constant would
    // follow a change of it.
    let limit = 4 * 1024 * 1024;

    let (at_limit, read_answer) = import(&srv.base, "format=tumult", " ".repeat(limit)).await;
    let (over, refused) = import(&srv.base, "format=tumult", " ".repeat(limit + 1)).await;

    assert_eq!(
        at_limit, 400,
        "read and refused by the parser: {read_answer}"
    );
    assert!(
        read_answer["error"]
            .as_str()
            .unwrap()
            .contains("EOF while parsing"),
        "{read_answer}"
    );
    assert_eq!(over, 413, "{refused}");
    assert!(refused["error"].is_string(), "{refused}");
}

#[tokio::test]
async fn a_viewer_reads_ids_stages_dates_and_links_and_an_operator_reads_the_text() {
    let srv = registered().await;
    let viewer = add_user(&srv, "vicky", "vicky-password-1", "viewer", false).await;
    let operator = add_user(&srv, "olga", "olga-password-1", "operator", false).await;
    let (viewer, _) = add_token(&srv, &viewer, "vicky").await;
    let (operator, _) = add_token(&srv, &operator, "olga").await;

    let (refused, refusal) =
        import_as(&srv.base, Some(&viewer), "format=tumult", TUMULT_FILE).await;
    let (status, answer) =
        import_as(&srv.base, Some(&operator), "format=tumult", TUMULT_FILE).await;
    assert_eq!(refused, 403, "{refusal}");
    assert_eq!(status, 200, "{answer}");

    let detail = format!("/api/incidents/{LEI}/INC-1");
    let (_, list) = read_as(&srv.base, Some(&viewer), "/api/incidents").await;
    let (_, one) = read_as(&srv.base, Some(&viewer), &detail).await;
    assert_eq!(list["view"], "outline");
    assert_eq!(one["view"], "outline");
    let outline = [
        "authority_reference",
        "dates",
        "links",
        "major",
        "not_scored",
        "reference",
        "stage",
        "state",
        "submitted_at",
        "versions",
    ];
    assert_eq!(keys(&list["incidents"][0]), outline);
    let mut with_history = outline.to_vec();
    with_history.push("history");
    with_history.sort_unstable();
    assert_eq!(keys(&one["incident"]), with_history);
    assert_eq!(
        keys(&one["incident"]["history"][0]),
        [
            "authority_reference",
            "content_sha256",
            "import_id",
            "recorded_at",
            "source",
            "stage",
            "submitted_at",
            "time_given"
        ]
    );
    assert_eq!(
        list["incidents"][0]["dates"],
        json!({"2.2": "2026-03-02T08:10:00Z"})
    );
    assert_eq!(links(&list["incidents"][0]), [("function", "cif-0001")]);
    assert_eq!(list["incidents"][0]["links"][0]["added_by"], "olga");

    let (_, list) = read_as(&srv.base, Some(&operator), "/api/incidents").await;
    let (_, one) = read_as(&srv.base, Some(&operator), &detail).await;
    assert_eq!(list["view"], "full");
    let incident = &list["incidents"][0];
    assert_eq!(incident["fields"]["2.4"], "Card payments failed.");
    assert_eq!(incident["fields"].get("1.8"), None, "a contact is not kept");
    assert_eq!(
        incident["records"],
        json!([{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}])
    );
    let version = &one["incident"]["history"][0];
    assert_eq!(version["fields"]["2.4"], "Card payments failed.");
    assert_eq!(version["records"][0]["text"], "failed over to site B");
}

#[tokio::test]
async fn a_user_with_environment_scopes_is_refused_every_incident_route() {
    let srv = registered().await;
    let scoped = add_scoped_token(&srv, "sam", "admin", &["staging"]).await;
    let client = reqwest::Client::new();
    let base = &srv.base;
    let path = format!("{base}/api/incidents/{LEI}/INC-1");
    let links = format!("{path}/links");
    let requests = [
        client.get(format!("{base}/api/incidents")),
        client.get(path),
        client
            .post(format!("{base}/api/incidents/import?format=tumult"))
            .body(TUMULT_FILE),
        client
            .post(&links)
            .json(&json!({"kind": "test", "target": "db-failover"})),
        client.delete(format!("{links}?kind=test&target=db-failover")),
    ];

    for request in requests {
        let (status, body) = send(request, Some(&scoped)).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(
            body["error"],
            "you may act only in some environments, and this belongs to all of them. Ask an \
             admin who may act in every environment"
        );
    }
}

#[tokio::test]
async fn the_detail_of_an_incident_holds_each_version_in_the_order_it_was_sent() {
    let srv = registered().await;
    for stage in ["final", "initial", "intermediate"] {
        imported(
            &srv.base,
            "format=fi-se-v2",
            fixture(&format!("fi-se-v2/{stage}.json")),
        )
        .await;
    }

    let detail = read(&srv.base, &format!("/api/incidents/{LEI}/INC-2026-042")).await;
    let (status, missing) = read_as(&srv.base, None, &format!("/api/incidents/{LEI}/INC-9")).await;

    assert_eq!(detail["lei"], LEI);
    assert_eq!(detail["view"], "full");
    let incident = &detail["incident"];
    assert_eq!(incident["stage"], "final");
    assert_eq!(incident["versions"], 3);
    let history: Vec<(&str, &str)> = incident["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| {
            (
                version["stage"].as_str().unwrap(),
                version["submitted_at"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        history,
        [
            ("initial", "2026-03-02T23:59:59Z"),
            ("intermediate", "2026-03-04T23:59:59Z"),
            ("final", "2026-03-30T23:59:59Z"),
        ]
    );
    assert_eq!(incident["history"][0]["source"], "dora-its");
    assert_eq!(status, 404, "{missing}");
    assert_eq!(
        missing["error"],
        format!("no incident 'INC-9' of the legal entity {LEI}")
    );
}

#[tokio::test]
async fn a_link_is_added_once_and_removed_once() {
    let srv = registered().await;
    imported(&srv.base, "format=tumult", TUMULT_FILE).await;
    let client = reqwest::Client::new();
    let links_path = format!("{}/api/incidents/{LEI}/INC-1/links", srv.base);
    let detail = format!("/api/incidents/{LEI}/INC-1");
    let add = || {
        client
            .post(&links_path)
            .json(&json!({"kind": "test", "target": "db-failover"}))
    };
    let remove = || client.delete(format!("{links_path}?kind=test&target=db-failover"));

    let added = send(add(), None).await;
    let added_again = send(add(), None).await;
    let linked = read(&srv.base, &detail).await;
    let removed = send(remove(), None).await;
    let removed_again = send(remove(), None).await;
    let unlinked = read(&srv.base, &detail).await;

    let warnings = json!([unmatched("db-failover")]);
    assert_eq!(
        added,
        (200, json!({"added": true, "warnings": warnings.clone()}))
    );
    assert_eq!(
        added_again,
        (200, json!({"added": false, "warnings": warnings}))
    );
    assert_eq!(
        links(&linked["incident"]),
        [("function", "cif-0001"), ("test", "db-failover")]
    );
    let link = &linked["incident"]["links"][1];
    assert_eq!(link["added_by"], "anonymous");
    assert_eq!(link["import_id"], Value::Null);
    assert_eq!(removed, (200, json!({"removed": true})));
    assert_eq!(removed_again, (200, json!({"removed": false})));
    assert_eq!(links(&unlinked["incident"]), [("function", "cif-0001")]);
}

#[tokio::test]
async fn each_refused_change_of_a_link_says_why() {
    let srv = registered().await;
    imported(&srv.base, "format=tumult", TUMULT_FILE).await;
    let client = reqwest::Client::new();
    let base = format!("{}/api/incidents/{LEI}", srv.base);
    let no_incident = format!("no incident 'INC-9' of the legal entity {LEI}");
    let kinds = "the kind is one of function, service, workload, test";
    let cases = [
        (
            client
                .post(format!("{base}/INC-9/links"))
                .json(&json!({"kind": "test", "target": "db-failover"})),
            404,
            no_incident.clone(),
        ),
        (
            client.delete(format!("{base}/INC-9/links?kind=test&target=db-failover")),
            404,
            no_incident,
        ),
        (
            client
                .post(format!("{base}/INC-1/links"))
                .json(&json!({"kind": "owner", "target": "bob"})),
            400,
            format!("kind 'owner': {kinds}"),
        ),
        (
            client.delete(format!("{base}/INC-1/links?kind=owner&target=bob")),
            400,
            format!("kind 'owner': {kinds}"),
        ),
        (
            client
                .post(format!("{base}/INC-1/links"))
                .json(&json!({"kind": "test", "target": " "})),
            400,
            "the target is empty".to_string(),
        ),
    ];

    for (request, status, reason) in cases {
        let (got, body) = send(request, None).await;
        assert_eq!(got, status, "{body}");
        assert_eq!(body["error"], reason);
    }
    let (status, body) = send(
        client
            .post(format!("{base}/INC-1/links"))
            .json(&json!({"kind": "test", "target": "x", "by": "bob"})),
        None,
    )
    .await;
    assert_eq!(status, 422, "a field the route does not know: {body}");
    let (status, body) = send(client.delete(format!("{base}/INC-1/links?kind=test")), None).await;
    assert_eq!(status, 400, "no target: {body}");
    let detail = read(&srv.base, &format!("/api/incidents/{LEI}/INC-1")).await;
    assert_eq!(links(&detail["incident"]), [("function", "cif-0001")]);
}

/// Why a link to `target` is refused: it is no function of `lei` in the
/// register of [`REGISTER`], where `LEI` has `cif-0001` and `OTHER_LEI`
/// has none.
fn no_function(lei: &str, target: &str) -> String {
    let fix = if lei == LEI {
        "link one of its functions (cif-0001), or add it to functions in the org file first"
    } else {
        "it has no function there: add one to functions in the org file first"
    };
    format!("function '{target}' is not in the register of the legal entity {lei}: {fix}")
}

#[tokio::test]
async fn an_import_refuses_a_function_link_the_register_does_not_hold_and_says_what_to_fix() {
    let srv = registered().await;
    let mut unknown: Value = serde_json::from_str(TUMULT_FILE).unwrap();
    unknown["incidents"][0]["tumult"]["functions"] = json!(["cif-9999"]);
    let malformed = "ict.entity.id 'Bad Id' is malformed: must start with a lower-case letter \
                     (expected lower-case groups joined by '-', e.g. cif-0042)";
    let cases: Vec<(&str, String, String)> = vec![
        (
            "format=tumult",
            unknown.to_string(),
            format!("incident INC-1: {}", no_function(LEI, "cif-9999")),
        ),
        (
            "format=tumult&link=function%3Dcif-9999",
            tumult_file(LEI, &["INC-2"]),
            format!("incident INC-2: {}", no_function(LEI, "cif-9999")),
        ),
        (
            "format=tumult&link=function%3Dcif-0001",
            tumult_file(OTHER_LEI, &["INC-3"]),
            format!("incident INC-3: {}", no_function(OTHER_LEI, "cif-0001")),
        ),
        (
            "format=tumult&link=function%3DBad%20Id",
            tumult_file(LEI, &["INC-4"]),
            format!("link 'function=Bad Id': {malformed}"),
        ),
        (
            "format=fi-se-v2&link=function%3Dcif-9999",
            String::from_utf8(fixture("fi-se-v2/initial.json")).unwrap(),
            format!("incident INC-2026-042: {}", no_function(LEI, "cif-9999")),
        ),
    ];

    for (query, body, reason) in cases {
        let (status, answer) = import(&srv.base, query, body).await;
        assert_eq!(status, 400, "{query}: {answer}");
        assert_eq!(answer["error"], reason, "{query}");
    }
    let reader = Store::at(&srv.db_path).read_only().unwrap();
    for lei in [LEI, OTHER_LEI] {
        assert!(reader.incident_imports(lei).unwrap().is_empty(), "{lei}");
        assert!(reader.incident_links(lei).unwrap().is_empty(), "{lei}");
    }
}

#[tokio::test]
async fn a_link_to_a_function_the_register_does_not_hold_is_refused_and_a_stored_one_still_goes() {
    let srv = registered().await;
    imported(&srv.base, "format=tumult", TUMULT_FILE).await;
    let client = reqwest::Client::new();
    let links_path = format!("{}/api/incidents/{LEI}/INC-1/links", srv.base);
    let add = |target: &str| {
        client
            .post(&links_path)
            .json(&json!({"kind": "function", "target": target}))
    };
    let malformed = "ict.entity.id 'NOT A FUNCTION' is malformed: must start with a lower-case \
                     letter (expected lower-case groups joined by '-', e.g. cif-0042)";

    let (bad_id, bad_id_answer) = send(add("NOT A FUNCTION"), None).await;
    let (unknown, unknown_answer) = send(add("cif-9999"), None).await;
    let (remove, removed) = send(
        client.delete(format!(
            "{links_path}?kind=function&target=NOT%20A%20FUNCTION"
        )),
        None,
    )
    .await;

    assert_eq!(bad_id, 400, "{bad_id_answer}");
    assert_eq!(bad_id_answer["error"], malformed);
    assert_eq!(unknown, 400, "{unknown_answer}");
    assert_eq!(unknown_answer["error"], no_function(LEI, "cif-9999"));
    assert_eq!(
        (remove, removed),
        (200, json!({"removed": false})),
        "a removal is not checked, so a link stored before the check can go"
    );
    let detail = read(&srv.base, &format!("/api/incidents/{LEI}/INC-1")).await;
    assert_eq!(links(&detail["incident"]), [("function", "cif-0001")]);
}

/// What the daemon says of a test link that no run or manual record
/// names yet.
fn unmatched(test: &str) -> String {
    format!(
        "test '{test}' matches no run or manual record yet: a test link names an experiment \
         by its title, and the incident closes once a run of that title passes"
    )
}

#[tokio::test]
async fn a_test_link_that_matches_no_run_is_kept_with_a_warning_and_a_matching_one_is_not() {
    let srv = registered().await;
    crate::risks::store_runs(
        &srv,
        vec![passed_run("payments-failover", now_ns() - 60 * MINUTE)],
    )
    .await;
    let client = reqwest::Client::new();
    let links_path = format!("{}/api/incidents/{LEI}/INC-1/links", srv.base);
    let add = |target: &str| {
        client
            .post(&links_path)
            .json(&json!({"kind": "test", "target": target}))
    };

    let answer = imported(
        &srv.base,
        "format=tumult&link=test%3Ddb-failover&link=test%3Dpayments-failover",
        TUMULT_FILE,
    )
    .await;
    let unknown = send(add("orders-failover"), None).await;
    let known = send(add("payments-failover"), None).await;

    assert_eq!(answer["warnings"], json!([unmatched("db-failover")]));
    assert_eq!(
        unknown,
        (
            200,
            json!({"added": true, "warnings": [unmatched("orders-failover")]})
        )
    );
    assert_eq!(known, (200, json!({"added": false, "warnings": []})));
    let detail = read(&srv.base, &format!("/api/incidents/{LEI}/INC-1")).await;
    assert_eq!(
        links(&detail["incident"]),
        [
            ("function", "cif-0001"),
            ("test", "db-failover"),
            ("test", "payments-failover"),
            ("test", "orders-failover"),
        ],
        "a warned link is kept: its run may come later"
    );
}

#[tokio::test]
async fn the_list_is_of_the_first_registered_entity_unless_the_request_names_one() {
    let srv = registered().await;
    imported(&srv.base, "format=tumult", tumult_file(LEI, &["INC-1"])).await;
    imported(
        &srv.base,
        "format=tumult",
        tumult_file(OTHER_LEI, &["INC-7"]),
    )
    .await;

    let first = read(&srv.base, "/api/incidents").await;
    let other = read(&srv.base, &format!("/api/incidents?lei={OTHER_LEI}")).await;
    let (status, refused) = read_as(&srv.base, None, "/api/incidents?entity=x").await;

    assert_eq!(first["lei"], LEI);
    assert_eq!(references(&first), ["INC-1"]);
    assert_eq!(other["lei"], OTHER_LEI);
    assert_eq!(references(&other), ["INC-7"]);
    assert_eq!(status, 400, "{refused}");
}

#[tokio::test]
async fn with_no_registered_entity_the_list_names_none_and_is_empty() {
    let srv = spawn_server().await;

    let list = read(&srv.base, "/api/incidents").await;

    assert_eq!(
        list,
        json!({"lei": null, "view": "full", "incidents": [],
            "from_tools": {"incidents": [], "truncated": false}})
    );
}

const MINUTE: i64 = 60 * NS;
const DAY: i64 = 24 * 60 * MINUTE;

/// A time as an incident file writes it: UTC, to the second, with `Z`.
fn utc(ns: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(ns)
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// The day of `ns`, as a period names it.
fn day(ns: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(ns)
        .format("%Y-%m-%d")
        .to_string()
}

/// A run of the experiment `name` on `payments-api`, a service of
/// `cif-0001`, that passed at `at_ns`.
fn passed_run(name: &str, at_ns: i64) -> crate::risks::StoredRun {
    use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget};
    let mut journal = tumult_lake::duckdb_store::sample_journal(name, ExperimentStatus::Completed);
    journal.experiment_title = name.into();
    journal.started_at_ns = at_ns;
    journal.ended_at_ns = at_ns + MINUTE;
    let definition = Experiment {
        title: name.into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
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

/// A file of `INC-1` of `cif-0001`, linked to the test
/// `payments-failover`. It occurred at `t0` and services were back three
/// hours later. The initial notification was on time; the intermediate
/// report was sent 90 minutes after its deadline, 72 hours after the
/// initial notification.
fn late_file(t0: i64) -> String {
    let at = |minutes: i64| utc(t0 + minutes * MINUTE);
    json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": day(t0), "to": day(now_ns())},
        "incidents": [{
            "reports": [
                {
                    "submitted_at": at(120),
                    "its": {
                        "1.1": "initial_notification",
                        "2.1": "INC-1",
                        "3.2": at(0),
                        "2.2": at(10),
                        "2.3": at(60),
                        "3.3": at(180),
                    },
                },
                {
                    "submitted_at": at(120 + 72 * 60 + 90),
                    "its": {"1.1": "intermediate_report", "2.1": "INC-1"},
                },
            ],
            "tumult": {"functions": ["cif-0001"], "tests": ["payments-failover"]},
        }],
    })
    .to_string()
}

#[tokio::test]
async fn each_incident_says_whether_a_test_closed_it_ran_before_it_and_how_late_its_reports_were() {
    let srv = registered().await;
    let t0 = now_ns() - 30 * DAY;
    let t0 = t0 - t0 % MINUTE;
    imported(&srv.base, "format=tumult", late_file(t0)).await;
    let open = read(&srv.base, "/api/incidents").await;

    crate::risks::store_runs(
        &srv,
        vec![passed_run("payments-failover", now_ns() - 60 * MINUTE)],
    )
    .await;
    let list = read(&srv.base, "/api/incidents").await;
    let detail = read(&srv.base, &format!("/api/incidents/{LEI}/INC-1")).await;

    let deadline = chrono::DateTime::from_timestamp_nanos(t0 + (120 + 72 * 60) * MINUTE)
        .format("%Y-%m-%d %H:%M UTC");
    let late = json!([format!(
        "INC-1: intermediate report sent 1 h 30 min after its deadline ({deadline})"
    )]);
    assert_eq!(
        open["incidents"][0]["state"],
        json!({"closed": false, "tested_before": false, "late": late, "time_not_given": []}),
        "no test passed after it yet"
    );
    let closed =
        json!({"closed": true, "tested_before": false, "late": late, "time_not_given": []});
    assert_eq!(list["incidents"][0]["state"], closed);
    assert_eq!(detail["incident"]["state"], closed);
    assert_eq!(detail["incident"]["not_scored"], Value::Null);
}

/// Whether the file of each report of the detail `detail` gave the time
/// it was sent.
fn times_given(detail: &Value) -> Vec<Value> {
    detail["incident"]["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| version["time_given"].clone())
        .collect()
}

#[tokio::test]
async fn a_report_whose_file_gives_only_a_day_or_no_time_of_its_own_is_never_called_late() {
    let fi_srv = registered().await;
    for stage in ["initial", "intermediate", "final"] {
        let name = format!("fi-se-v2/{stage}.json");
        imported(&fi_srv.base, "format=fi-se-v2", fixture(&name)).await;
    }
    let cssf_srv = registered().await;
    imported(
        &cssf_srv.base,
        "format=cssf-dictir-v1",
        fixture("cssf-dictir-v1/all-sections.json"),
    )
    .await;
    let timed_srv = registered().await;
    imported(
        &timed_srv.base,
        "format=fi-se-v2&submitted_at=2026-03-02T14:00:00Z",
        fixture("fi-se-v2/initial.json"),
    )
    .await;

    let path = format!("/api/incidents/{LEI}/INC-2026-042");
    let fi = read(&fi_srv.base, &path).await;
    let cssf = read(&cssf_srv.base, &path).await;
    let timed = read(&timed_srv.base, &path).await;

    let not_given = |sent: &str| {
        json!([format!(
            "INC-2026-042: initial notification sent by {sent}, time not given (deadline \
             2026-03-02 13:00 UTC)"
        )])
    };
    assert_eq!(fi["incident"]["state"]["late"], json!([]));
    assert_eq!(
        fi["incident"]["state"]["time_not_given"],
        not_given("2026-03-02 23:59 UTC")
    );
    assert_eq!(times_given(&fi), [false, false, false]);
    assert_eq!(cssf["incident"]["state"]["late"], json!([]));
    assert_eq!(
        cssf["incident"]["state"]["time_not_given"],
        not_given("2026-03-30 14:12 UTC")
    );
    assert_eq!(times_given(&cssf), [false, false, true]);
    assert_eq!(
        timed["incident"]["state"]["late"][0],
        "INC-2026-042: initial notification sent 1 h after its deadline (2026-03-02 13:00 UTC)",
        "a time the request gives is the time of the report"
    );
    assert_eq!(timed["incident"]["state"]["time_not_given"], json!([]));
    assert_eq!(times_given(&timed), [true]);
}

#[tokio::test]
async fn a_report_sent_after_now_is_refused_and_nothing_is_stored() {
    let srv = registered().await;
    let tomorrow = utc(now_ns() + DAY);
    let future = json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": day(now_ns() + DAY)},
        "incidents": [{"reports": [{
            "submitted_at": tomorrow,
            "its": {"1.1": "initial_notification", "2.1": "FUT-1"},
        }]}],
    });
    let cases = [
        ("format=tumult".to_string(), future.to_string().into_bytes()),
        (
            format!("format=fi-se-v2&submitted_at={tomorrow}"),
            fixture("fi-se-v2/initial.json"),
        ),
    ];

    for (query, body) in cases {
        let (status, answer) = import(&srv.base, &query, body).await;
        assert_eq!(status, 400, "{query}: {answer}");
        let error = answer["error"].as_str().unwrap();
        let start =
            format!("incidents[0].reports[0].submitted_at: is {tomorrow}, after the time now (");
        assert!(error.starts_with(&start), "{query}: {error}");
        assert!(
            error.ends_with("): give the time the report was sent"),
            "{query}: {error}"
        );
    }
    let reader = Store::at(&srv.db_path).read_only().unwrap();
    assert!(reader.incident_imports(LEI).unwrap().is_empty());
}

#[tokio::test]
async fn an_incident_the_score_does_not_read_yet_says_why() {
    let srv = registered().await;
    let mut tomorrow = fixture_json("fi-se-v2/initial.json");
    tomorrow["reportingDate"] = json!(day(now_ns() + DAY));
    imported(&srv.base, "format=fi-se-v2", tomorrow.to_string()).await;
    imported(
        &srv.base,
        "format=tumult",
        tumult_file(OTHER_LEI, &["INC-7"]),
    )
    .await;
    let only_lei = tumult_compliance::dora::register::parse(
        "
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - {lei: 529900T8BM49AURSDO55, name: Demo Firm, profile: full}
",
    )
    .unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&only_lei.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;

    let own = read(&srv.base, &format!("/api/incidents/{LEI}/INC-2026-042")).await;
    let gone = read(&srv.base, &format!("/api/incidents?lei={OTHER_LEI}")).await;

    assert_eq!(own["incident"]["state"], Value::Null);
    assert_eq!(
        own["incident"]["not_scored"],
        format!(
            "its first report counts as sent at {} 23:59 UTC, after now",
            day(now_ns() + DAY)
        )
    );
    assert_eq!(gone["incidents"][0]["state"], Value::Null);
    assert_eq!(
        gone["incidents"][0]["not_scored"],
        "the legal entity is not in the register"
    );
}

#[tokio::test]
async fn the_list_says_whether_the_incident_feed_is_connected_and_names_the_last_import() {
    let srv = registered().await;
    let before = read(&srv.base, "/api/incidents").await;

    imported(&srv.base, "format=tumult", TUMULT_FILE).await;
    let none = json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": "2026-07-01", "to": "2026-12-31"},
        "incidents": [],
    });
    let last = imported(&srv.base, "format=tumult", none.to_string()).await;
    let after = read(&srv.base, "/api/incidents").await;
    let unregistered = read(&srv.base, &format!("/api/incidents?lei={UNREGISTERED_LEI}")).await;

    assert_eq!(
        before["feed"],
        json!({
            "connected": false,
            "reason": tumult_compliance::dora::loader::FEED_NO_INCIDENT_IMPORT,
            "last_import": null,
        })
    );
    let feed = &after["feed"];
    assert_eq!(feed["connected"], true, "{feed}");
    assert_eq!(feed["reason"], Value::Null);
    let import = &feed["last_import"];
    assert_eq!(import["import_id"], last["imports"][0]["import_id"]);
    assert_eq!(import["source_format"], "tumult-v1");
    assert_eq!(import["imported_by"], "anonymous");
    assert_eq!(
        import["period"],
        json!({"from": "2026-07-01", "to": "2026-12-31"})
    );
    assert_eq!(import["incidents"], 0, "the file said there was none");
    assert!(
        import["imported_at"].as_str().unwrap().ends_with('Z'),
        "{import}"
    );
    assert_eq!(
        references(&after),
        ["INC-1"],
        "an empty file keeps the rest"
    );
    assert_eq!(unregistered["incidents"], json!([]));
    assert_eq!(unregistered["feed"], Value::Null, "not scored");
}
