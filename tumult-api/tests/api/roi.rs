use crate::common::*;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// GET /api/roi/b_06.01.csv: the function register of the org file as
// template B_06.01 of the register of information, or 409 with the list of
// what to fix.

const LEI: &str = "529900T8BM49AURSDO55";
const OTHER_LEI: &str = "506700GE1G29325QX363";

/// One legal entity with two functions the register of information takes:
/// one assessed, one never assessed.
pub(crate) const ORG: &str = "\
nodes:
  - {name: platform, kind: domain}
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Bank
    profile: full
functions:
  - id: cif-0042
    name: Checkout
    tier: critical
    licensed_activities: [payment-services]
    impact: high
    reasons: customer payments
    last_assessed: 2026-09-01
    rto_s: 7200
    rpo_s: 5400
    roi_code: F1
  - id: cif-0043
    name: Ledger
    tier: other
    licensed_activities: [eba_TA:x162]
    roi_code: F2
";

/// `ORG` as B_06.01: RTO and RPO in whole hours rounded up, and the
/// function never assessed with `eba_BT:x21` and `9999-12-31`.
pub(crate) const CSV: &str = "\
c0010,c0020,c0030,c0040,c0050,c0060,c0070,c0080,c0090,c0100
F1,eba_TA:x28,Checkout,529900T8BM49AURSDO55,eba_BT:x28,customer payments,2026-09-01,2,2,eba_ZZ:x793
F2,eba_TA:x162,Ledger,529900T8BM49AURSDO55,eba_BT:x21,,9999-12-31,0,0,eba_ZZ:x799
";

const PATH: &str = "/api/roi/b_06.01.csv";

/// A server whose org file, in `dir`, holds `text`.
async fn server_on(dir: &tempfile::TempDir, text: &str) -> TestServer {
    let org_file = dir.path().join("org.yaml");
    std::fs::write(&org_file, text).unwrap();
    let (srv, _runtime) = spawn_server_with_org_file(org_file).await;
    srv
}

/// GET `path` with a bearer token when one is given: the status, the
/// headers and the body.
async fn download(
    base: &str,
    path: &str,
    token: Option<&str>,
) -> (u16, reqwest::header::HeaderMap, String) {
    let mut request = reqwest::Client::new().get(format!("{base}{path}"));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    (status, headers, resp.text().await.unwrap())
}

/// The status and the JSON body of a refused export.
async fn refusal(base: &str, path: &str) -> (u16, Value) {
    let (status, _, body) = download(base, path, None).await;
    let body = serde_json::from_str(&body).unwrap_or(Value::String(body));
    (status, body)
}

#[tokio::test]
async fn the_register_downloads_as_a_b_06_01_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;

    let (status, headers, body) = download(&srv.base, PATH, None).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body, CSV);
    assert_eq!(headers["content-type"], "text/csv; charset=utf-8");
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"b_06.01.csv\""
    );
    assert_eq!(headers["x-roi-module"], "dora/4.0");
    assert_eq!(headers["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn a_named_legal_entity_downloads_its_rows_and_an_undeclared_one_is_refused() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;

    let (status, _, body) = download(&srv.base, &format!("{PATH}?lei={LEI}"), None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, CSV);

    let (status, body) = refusal(&srv.base, &format!("{PATH}?lei={OTHER_LEI}")).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body,
        json!({
            "error": "the function register is not exported as B_06.01: 1 fault to fix",
            "faults": [format!("legal entity '{OTHER_LEI}' is not declared in the org file")],
        })
    );
}

/// The authority would reject the file, so none of it is sent: the answer
/// lists every fault.
#[tokio::test]
async fn a_register_with_faults_is_refused_with_the_list_of_what_to_fix() {
    let dir = tempfile::TempDir::new().unwrap();
    let faulty = ORG
        .replace("    roi_code: F1\n", "")
        .replace("    licensed_activities: [eba_TA:x162]\n", "");
    let srv = server_on(&dir, &faulty).await;

    let (status, body) = refusal(&srv.base, PATH).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body,
        json!({
            "error": "the function register is not exported as B_06.01: 2 faults to fix",
            "faults": [
                "function 'cif-0042': no roi_code; B_06.01 needs the code of the function in \
                 your register of information, such as F1",
                "function 'cif-0043': no licensed activity; B_06.01 needs one: an eba_TA code, \
                 payment-services or supporting-function",
            ],
        })
    );
}

/// The export reads the org file as it is now: a file the parser refuses
/// is not exported from the register the daemon kept.
#[tokio::test]
async fn an_org_file_the_parser_refuses_is_not_exported() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;
    std::fs::write(
        dir.path().join("org.yaml"),
        ORG.replace("tier: other", "tier: minor"),
    )
    .unwrap();

    let (status, body) = refusal(&srv.base, PATH).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["faults"],
        json!([
            "invalid function register: function 'cif-0043': unknown tier 'minor' \
                (critical|important|other)"
        ])
    );
}

#[tokio::test]
async fn no_org_file_is_refused_with_the_reason() {
    let srv = spawn_server().await;
    let (status, body) = refusal(&srv.base, PATH).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["faults"],
        json!(["the daemon reads no org file, so there is no function register to export"])
    );

    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;
    std::fs::remove_file(dir.path().join("org.yaml")).unwrap();
    let (status, body) = refusal(&srv.base, PATH).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["faults"],
        json!([
            "there is no org file at the path the daemon reads (KRONIKA_ORG_FILE, or \
                org.yaml next to the lake)"
        ])
    );
}

/// A file that is there and cannot be read says why, not that it is
/// missing.
#[tokio::test]
async fn an_org_file_that_is_not_utf8_is_refused_with_the_reason() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;
    std::fs::write(dir.path().join("org.yaml"), b"functions: \xff\n").unwrap();

    let (status, body) = refusal(&srv.base, PATH).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body["faults"],
        json!(["cannot read the org file: stream did not contain valid UTF-8"])
    );
}

/// A Viewer may download the register. One with environment scopes may
/// not: the register belongs to every environment, and a part of it is a
/// file the authority rejects.
#[tokio::test]
async fn a_viewer_downloads_the_register_and_a_scoped_principal_does_not() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;

    let (status, _, body) = download(&srv.base, PATH, Some(&viewer)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, CSV);

    let (status, _, body) = download(&srv.base, PATH, Some(&scoped)).await;
    assert_eq!(status, 403, "{body}");

    let (status, _, body) = download(&srv.base, PATH, None).await;
    assert_eq!(status, 401, "{body}");
}

// ---------------------------------------------------------------------------
// POST /api/roi/imports and GET /api/roi/imports: the register an entity
// files goes into the lake, and each role lists the imports.

const IMPORTS: &str = "/api/roi/imports";

/// The register of information of the reader tests: a package of `LEI`.
fn package_folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tumult-compliance/tests/fixtures/roi/package")
}

/// The fixture package as one zip.
fn package_zip() -> Vec<u8> {
    use tumult_compliance::dora::roi::import::{pack_folder, Limits};
    pack_folder(&package_folder(), &Limits::DEFAULT).unwrap()
}

fn fixture_table(name: &str) -> Vec<u8> {
    std::fs::read(package_folder().join("reports").join(name)).unwrap()
}

/// A server whose lake keeps the register of [`ORG`]: one legal entity.
async fn registered() -> TestServer {
    let srv = spawn_server().await;
    let declared = tumult_compliance::dora::register::parse(ORG).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map_err(|e| e.to_string())
    })
    .await;
    srv
}

/// POST `body` to `/api/roi/imports?{query}` as `token`: the status and
/// the JSON answer.
async fn import_as(
    base: &str,
    token: Option<&str>,
    query: &str,
    body: impl Into<reqwest::Body>,
) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .post(format!("{base}{IMPORTS}?{query}"))
        .header("content-type", "application/octet-stream")
        .body(body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (status, body)
}

async fn import(base: &str, query: &str, body: impl Into<reqwest::Body>) -> (u16, Value) {
    import_as(base, None, query, body).await
}

/// The imports the daemon lists for `query`.
async fn listed(base: &str, query: &str) -> Vec<Value> {
    let (status, body) = get(base, &format!("{IMPORTS}{query}")).await;
    assert_eq!(status, 200, "{body}");
    body["imports"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_package_is_imported_and_listed_with_its_dates_and_counts() {
    let srv = registered().await;
    let zip = package_zip();

    let (status, answer) = import(&srv.base, "name=package.zip", zip.clone()).await;

    assert_eq!(status, 200, "{answer}");
    let import_id = answer["import_id"].as_str().unwrap().to_string();
    assert_eq!(import_id.len(), 36, "{answer}");
    let sha256 = {
        use sha2::Digest;
        sha2::Sha256::digest(&zip)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    assert_eq!(
        answer,
        json!({
            "import_id": import_id,
            "outcome": "created",
            "lei": LEI,
            "scope": "IND",
            "ref_date": "2026-12-31",
            "module": "dora/4.0",
            "file_name": "package.zip",
            "file_sha256": sha256,
            "rows": {"b_06.01": 2, "b_05.01": 2, "b_02.02": 2, "b_07.01": 1},
            "redacted_rows": 3,
            "skipped": ["b_01.01.csv"],
            "warnings": [],
            "in_force": {
                "import_id": import_id,
                "file_name": "package.zip",
                "ref_date": "2026-12-31",
            },
        })
    );
    let imports = listed(&srv.base, "").await;
    assert_eq!(imports.len(), 1);
    let kept = &imports[0];
    assert!(kept["imported_at_ns"].as_i64().unwrap() > 0);
    assert_eq!(
        kept,
        &json!({
            "import_id": import_id,
            "lei": LEI,
            "scope": "IND",
            "ref_date": "2026-12-31",
            "module": "dora/4.0",
            "file_name": "package.zip",
            "file_sha256": sha256,
            "imported_at_ns": kept["imported_at_ns"],
            "rows": {"b_06.01": 2, "b_05.01": 2, "b_02.02": 2, "b_07.01": 1},
            "warnings": 0,
        })
    );
    assert_eq!(listed(&srv.base, &format!("?lei={LEI}")).await.len(), 1);
    assert!(listed(&srv.base, &format!("?lei={OTHER_LEI}"))
        .await
        .is_empty());
}

/// The same package again keeps no row twice. It is listed again, under
/// the id of the first import, with the time it was sent again.
#[tokio::test]
async fn the_same_package_again_is_a_duplicate_listed_again_under_the_first_id() {
    let srv = registered().await;
    let (_, first) = import(&srv.base, "name=package.zip", package_zip()).await;

    let (status, again) = import(&srv.base, "name=again.zip", package_zip()).await;

    assert_eq!(status, 200, "{again}");
    assert_eq!(again["outcome"], "duplicate");
    assert_eq!(again["import_id"], first["import_id"]);
    assert_eq!(again["in_force"]["import_id"], first["import_id"]);
    assert_eq!(again["in_force"]["file_name"], "again.zip");
    let imports = listed(&srv.base, "").await;
    let sent: Vec<(&Value, &Value)> = imports
        .iter()
        .map(|kept| (&kept["import_id"], &kept["file_name"]))
        .collect();
    assert_eq!(
        sent,
        [
            (&first["import_id"], &json!("package.zip")),
            (&first["import_id"], &json!("again.zip")),
        ]
    );
    assert_eq!(imports[1]["rows"], imports[0]["rows"]);
}

#[tokio::test]
async fn a_table_file_is_imported_for_the_legal_entity_it_names_with_its_warnings() {
    let srv = registered().await;
    let table = "c0010,c0040,c0050\nF1,529900T8BM49AURSDO55,eba_BT:x30\n";

    let (status, answer) = import(
        &srv.base,
        &format!("name=b_06.01.csv&lei={LEI}"),
        table.to_string(),
    )
    .await;

    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["outcome"], "created");
    assert_eq!(answer["scope"], Value::Null);
    assert_eq!(answer["ref_date"], Value::Null);
    assert_eq!(answer["module"], Value::Null);
    assert_eq!(
        answer["rows"],
        json!({"b_06.01": 1, "b_05.01": 0, "b_02.02": 0, "b_07.01": 0})
    );
    assert_eq!(answer["redacted_rows"], 0);
    assert_eq!(answer["skipped"], json!([]));
    assert_eq!(
        answer["warnings"],
        json!([
            "b_06.01.csv: no column c0020, c0030, c0060, c0070, c0080, c0090, c0100; their cells read as empty",
            "b_06.01.csv line 2: c0050 'eba_BT:x30' is not a criticality of the EBA list",
        ])
    );
    let imports = listed(&srv.base, "").await;
    assert_eq!(imports[0]["warnings"], 2);
    assert_eq!(imports[0]["scope"], Value::Null);
}

/// The reader refuses a file it cannot read safely, and the lake keeps
/// nothing of it.
#[tokio::test]
async fn a_file_the_reader_refuses_is_400_and_nothing_is_kept() {
    let srv = registered().await;

    let (status, unknown) = import(
        &srv.base,
        &format!("name=b_06.01.csv&lei={LEI}"),
        "c0010,c0040,c0999\nF1,x,y\n",
    )
    .await;
    let (no_lei, refused) =
        import(&srv.base, "name=b_06.01.csv", fixture_table("b_06.01.csv")).await;
    let (no_name, nameless) = import(&srv.base, "", package_zip()).await;

    assert_eq!(status, 400, "{unknown}");
    assert_eq!(
        unknown["error"],
        "b_06.01.csv: column 'c0999' is not a column of B_06.01"
    );
    assert_eq!(no_lei, 400, "{refused}");
    assert_eq!(
        refused["error"],
        "a table file does not name its legal entity: give its LEI"
    );
    assert_eq!(no_name, 400, "{nameless}");
    assert_eq!(
        nameless["error"],
        "name is missing: give the name of the file, such as b_06.01.csv or the name of the \
         report package"
    );
    assert!(listed(&srv.base, "").await.is_empty());
}

#[tokio::test]
async fn a_legal_entity_the_register_does_not_name_is_refused() {
    let srv = spawn_server().await;

    let (status, answer) = import(&srv.base, "name=package.zip", package_zip()).await;

    assert_eq!(status, 400, "{answer}");
    assert_eq!(
        answer["error"],
        format!(
            "legal entity {LEI} is not in the register; add it to legal_entities in the org \
             file first"
        )
    );
    assert!(listed(&srv.base, "").await.is_empty());
}

#[tokio::test]
async fn a_body_over_64_mib_is_refused_before_it_is_read() {
    let srv = registered().await;
    let too_large = vec![b'x'; 64 * 1024 * 1024 + 1];

    let (status, body) = import(&srv.base, "name=b_06.01.csv", too_large).await;

    assert_eq!(status, 413, "{body}");
}

/// An Operator imports and a Viewer lists. A Viewer may not import, and a
/// principal with environment scopes may do neither: the register belongs
/// to every environment.
#[tokio::test]
async fn an_operator_imports_a_viewer_lists_and_a_scoped_principal_does_neither() {
    let srv = registered().await;
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;

    let (as_viewer, _) = import_as(&srv.base, Some(&viewer), "name=p.zip", package_zip()).await;
    let (as_scoped, _) = import_as(&srv.base, Some(&scoped), "name=p.zip", package_zip()).await;
    let (as_operator, answer) =
        import_as(&srv.base, Some(&operator), "name=p.zip", package_zip()).await;

    assert_eq!(as_viewer, 403);
    assert_eq!(as_scoped, 403);
    assert_eq!(as_operator, 200, "{answer}");
    let (status, body) = get_auth(&srv.base, IMPORTS, &viewer).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["imports"].as_array().unwrap().len(), 1);
    let (status, _) = get_auth(&srv.base, IMPORTS, &scoped).await;
    assert_eq!(status, 403);
}

/// An admin adds a legal entity to the org file. An import for it is taken
/// at once, before the daemon writes the new register to the lake at its
/// next reload.
#[tokio::test]
async fn a_legal_entity_added_to_the_org_file_takes_an_import_at_once() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_on(&dir, ORG).await;
    let added = ORG
        .replace(
            "legal_entities:\n",
            &format!(
                "legal_entities:\n  - lei: {OTHER_LEI}\n    name: Demo Pay\n    profile: full\n"
            ),
        )
        .replace("    tier: ", &format!("    lei: {LEI}\n    tier: "));
    let posted = reqwest::Client::new()
        .post(format!("{}/api/org", srv.base))
        .body(added)
        .send()
        .await
        .unwrap();
    let status = posted.status().as_u16();
    assert_eq!(status, 200, "{}", posted.text().await.unwrap());

    let (status, answer) = import(
        &srv.base,
        &format!("name=b_06.01.csv&lei={OTHER_LEI}"),
        fixture_table("b_06.01.csv"),
    )
    .await;

    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["outcome"], "created");
    assert_eq!(answer["lei"], OTHER_LEI);
}

/// The DORA view names each function by the `roi_code` that the export
/// writes in `c0010`, not by the code the lake numbers it with.
#[tokio::test]
async fn the_dora_view_names_each_function_by_the_code_the_export_writes() {
    let dir = tempfile::TempDir::new().unwrap();
    let org = ORG
        .replace("roi_code: F1", "roi_code: F9")
        .replace("roi_code: F2", "roi_code: F12");
    let srv = server_on(&dir, &org).await;
    let declared = tumult_compliance::dora::register::parse(&org).unwrap();
    let at = now_ns();
    exec_write(&srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map_err(|e| e.to_string())
    })
    .await;

    let (status, doc) = get(&srv.base, &format!("/api/dora?lei={LEI}")).await;
    let (exported, _, csv) = download(&srv.base, PATH, None).await;

    assert_eq!(status, 200, "{doc}");
    assert_eq!(exported, 200, "{csv}");
    let named: Vec<(&Value, &Value)> = doc["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (&f["entity_id"], &f["roi_code"]))
        .collect();
    assert_eq!(
        named,
        [
            (&json!("cif-0042"), &json!("F9")),
            (&json!("cif-0043"), &json!("F12")),
        ]
    );
    let written: Vec<&str> = csv
        .lines()
        .skip(1)
        .filter_map(|row| row.split(',').next())
        .collect();
    assert_eq!(written, ["F9", "F12"]);
}

/// DELETE `path` with a bearer token when one is given: the status and
/// the JSON answer.
async fn remove_as(base: &str, path: &str, token: Option<&str>) -> (u16, Value) {
    let mut request = reqwest::Client::new().delete(format!("{base}{path}"));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// An Operator removes an import. A Viewer and a principal with
/// environment scopes may not, and an id the lake does not keep is a 404.
#[tokio::test]
async fn an_operator_removes_an_import_and_a_viewer_or_a_scoped_principal_does_not() {
    let srv = registered().await;
    let (_, answer) = import(&srv.base, "name=p.zip", package_zip()).await;
    let import_id = answer["import_id"].as_str().unwrap().to_string();
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;
    let path = format!("{IMPORTS}/{import_id}");

    let (as_viewer, _) = remove_as(&srv.base, &path, Some(&viewer)).await;
    let (as_scoped, _) = remove_as(&srv.base, &path, Some(&scoped)).await;
    let (unknown, missing) = remove_as(
        &srv.base,
        &format!("{IMPORTS}/no-such-import"),
        Some(&operator),
    )
    .await;
    let (as_operator, removed) = remove_as(&srv.base, &path, Some(&operator)).await;

    assert_eq!(as_viewer, 403);
    assert_eq!(as_scoped, 403);
    assert_eq!(unknown, 404, "{missing}");
    assert_eq!(
        missing["error"],
        "no register of information was imported as no-such-import"
    );
    assert_eq!(as_operator, 200, "{removed}");
    assert_eq!(
        removed,
        json!({ "import_id": import_id, "lei": LEI, "in_force": null })
    );
    let (status, body) = get_auth(&srv.base, IMPORTS, &viewer).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["imports"], json!([]));
}
