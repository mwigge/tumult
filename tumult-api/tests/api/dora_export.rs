//! The DORA exports, each a file to save: `GET /api/dora/export/catalog`,
//! `/oscal`, `/results` and `/roi`. The catalogue, the catalog and the
//! profiles are the files the code exports; the results are the view of
//! one legal entity as OSCAL assessment results; the register of
//! information is the file of `GET /api/roi/b_06.01.csv`.

use std::collections::BTreeSet;

use reqwest::header::HeaderMap;
use serde_json::Value;
use tumult_compliance::dora::export::{self, ExportFile};
use tumult_compliance::dora::oscal_catalog::ProfileKind;
use tumult_compliance::oscal::AssessmentResultsDocument;
use tumult_core::compliance::REQUIREMENTS_VERSION;

use crate::common::*;
use crate::dora::{insert_spans, register, spine_span};

const LEI: &str = "529900T8BM49AURSDO55";
const DAY: i64 = 86_400 * NS;

/// GET `path` with a bearer token when one is given: the status, the
/// headers and the body.
async fn download(base: &str, path: &str, token: Option<&str>) -> (u16, HeaderMap, String) {
    let mut request = reqwest::Client::new().get(format!("{base}{path}"));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    (status, headers, resp.text().await.unwrap())
}

/// The headers of a JSON file to save under `name`.
fn assert_json_file(headers: &HeaderMap, name: &str) {
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(
        headers["content-disposition"],
        format!("attachment; filename=\"{name}\"").as_str()
    );
    assert_eq!(headers["x-content-type-options"], "nosniff");
}

/// `path` answers with `file`, byte for byte, as a file to save.
async fn assert_serves(base: &str, path: &str, file: &ExportFile) {
    let (status, headers, body) = download(base, path, None).await;
    assert_eq!(status, 200, "{path}: {body}");
    assert_json_file(&headers, &file.name);
    assert!(body == file.text, "{path} is not the file {}", file.name);
}

#[tokio::test]
async fn the_catalogue_downloads_as_the_file_the_code_exports() {
    let srv = spawn_server().await;
    let file = export::catalogue().unwrap();
    assert_eq!(
        file.name,
        format!("tumult-dora-catalogue-{REQUIREMENTS_VERSION}.json")
    );
    assert_serves(&srv.base, "/api/dora/export/catalog", &file).await;
}

#[tokio::test]
async fn the_oscal_catalog_and_each_profile_download_as_the_files_the_code_exports() {
    let srv = spawn_server().await;
    assert_serves(
        &srv.base,
        "/api/dora/export/oscal",
        &export::oscal(None).unwrap(),
    )
    .await;
    for kind in ProfileKind::ALL {
        let path = format!("/api/dora/export/oscal?profile={}", kind.name());
        assert_serves(&srv.base, &path, &export::oscal(Some(kind)).unwrap()).await;
    }
}

#[tokio::test]
async fn an_oscal_profile_that_is_not_one_is_a_client_error() {
    let srv = spawn_server().await;
    let (status, body) = get(&srv.base, "/api/dora/export/oscal?profile=simplified").await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["error"],
        "unknown OSCAL profile 'simplified': the profiles are core and full"
    );
}

/// The props of the result in the `ns` of Tumult, by name.
fn result_prop(doc: &AssessmentResultsDocument, name: &str) -> Option<String> {
    doc.assessment_results.results[0]
        .props
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.value.clone())
}

/// The functions the observations are about, each once.
fn observed_functions(doc: &AssessmentResultsDocument) -> Vec<String> {
    let ids: BTreeSet<String> = doc.assessment_results.results[0]
        .observations
        .iter()
        .filter_map(|o| o.props.iter().find(|p| p.name == "function-id"))
        .map(|p| p.value.clone())
        .collect();
    ids.into_iter().collect()
}

/// Read a results file: the document, and the day the view is scored at.
fn read_results(body: &str) -> (AssessmentResultsDocument, String) {
    let doc: AssessmentResultsDocument = serde_json::from_str(body).unwrap();
    let day = doc.assessment_results.metadata.last_modified[..10].to_owned();
    (doc, day)
}

#[tokio::test]
async fn the_results_download_as_oscal_named_by_the_legal_entity_and_the_day() {
    let srv = spawn_server().await;
    register(&srv).await;

    let path = format!("/api/dora/export/results?lei={LEI}");
    let (status, headers, body) = download(&srv.base, &path, None).await;

    assert_eq!(status, 200, "{body}");
    let (doc, day) = read_results(&body);
    assert_json_file(
        &headers,
        &format!("tumult-dora-results-{LEI}-{day}.oscal.json"),
    );
    assert!(body.ends_with("}\n"), "the text of an export file");
    assert!(!body.contains("\"findings\""), "no verdict is exported");
    assert_eq!(result_prop(&doc, "lei").as_deref(), Some(LEI));
    assert_eq!(
        result_prop(&doc, "registry-version").as_deref(),
        Some(REQUIREMENTS_VERSION)
    );
    assert_eq!(observed_functions(&doc), ["cif-0001", "cif-0002"]);
}

/// With a year, the view is kept to that year and scored at its end, so
/// the file is the same on every download.
#[tokio::test]
async fn the_results_of_a_past_year_are_scored_at_its_end() {
    let srv = spawn_server().await;
    register(&srv).await;
    let path = format!("/api/dora/export/results?lei={LEI}&year=2025");

    let (status, headers, body) = download(&srv.base, &path, None).await;
    let (_, _, again) = download(&srv.base, &path, None).await;

    assert_eq!(status, 200, "{body}");
    assert_json_file(
        &headers,
        &format!("tumult-dora-results-{LEI}-2025-12-31.oscal.json"),
    );
    let (doc, _) = read_results(&body);
    assert_eq!(result_prop(&doc, "year").as_deref(), Some("2025"));
    assert!(body == again, "two downloads of one past year differ");
}

#[tokio::test]
async fn results_of_an_unknown_legal_entity_or_profile_are_client_errors() {
    let srv = spawn_server().await;
    register(&srv).await;
    for path in [
        "/api/dora/export/results?lei=506700GE1G29325QX363",
        "/api/dora/export/results?profile=bogus",
        "/api/dora/export/results?year=2999",
    ] {
        let (status, body) = get(&srv.base, path).await;
        assert_eq!(status, 400, "{path}: {body}");
        assert!(body["error"].is_string(), "{path}: {body}");
    }
}

/// The results are the view a principal may see: one limited to some
/// environments gets the functions its telemetry binds to, marked
/// scoped, and an environment outside its scopes is refused.
#[tokio::test]
async fn a_scoped_principal_gets_the_results_of_its_own_view() {
    let srv = spawn_server().await;
    register(&srv).await;
    insert_spans(
        &srv,
        vec![spine_span("payments-api", "cif-0001", now_ns() - DAY)],
    )
    .await;
    let demo = add_scoped_token(&srv, "demo-viewer", "viewer", &["demo"]).await;
    let path = "/api/dora/export/results";

    let (status, _, body) = download(&srv.base, path, Some(&demo)).await;
    assert_eq!(status, 200, "{body}");
    let (doc, _) = read_results(&body);
    assert_eq!(result_prop(&doc, "scoped").as_deref(), Some("true"));
    assert_eq!(observed_functions(&doc), ["cif-0001"]);

    let (status, _, body) = download(&srv.base, &format!("{path}?env=prod"), Some(&demo)).await;
    assert_eq!(status, 403, "{body}");
}

/// Same org file as the B_06.01 tests: one legal entity, two functions.
async fn server_with_register_of_information(dir: &tempfile::TempDir) -> TestServer {
    let org_file = dir.path().join("org.yaml");
    std::fs::write(&org_file, crate::roi::ORG).unwrap();
    let (srv, _runtime) = spawn_server_with_org_file(org_file).await;
    srv
}

#[tokio::test]
async fn the_roi_export_is_the_b_06_01_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_with_register_of_information(&dir).await;

    let (status, headers, body) = download(&srv.base, "/api/dora/export/roi", None).await;
    let (_, same_headers, same) = download(&srv.base, "/api/roi/b_06.01.csv", None).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body, crate::roi::CSV);
    assert_eq!(body, same);
    assert_eq!(headers["content-type"], "text/csv; charset=utf-8");
    for name in ["content-type", "content-disposition", "x-roi-module"] {
        assert_eq!(headers[name], same_headers[name], "{name}");
    }
}

/// Every export is a read for a Viewer. One with environment scopes gets
/// the registry and its own view, not the register of information, which
/// belongs to every environment.
#[tokio::test]
async fn a_viewer_downloads_every_export_and_a_scoped_one_all_but_the_register() {
    let dir = tempfile::TempDir::new().unwrap();
    let srv = server_with_register_of_information(&dir).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "viewer", &["demo"]).await;
    let exports = [
        ("catalog", "application/json"),
        ("oscal", "application/json"),
        ("results", "application/json"),
        ("roi", "text/csv; charset=utf-8"),
    ];

    for (export, content_type) in exports {
        let path = format!("/api/dora/export/{export}");
        let (status, headers, body) = download(&srv.base, &path, Some(&viewer)).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert_eq!(headers["content-type"], content_type, "{path}");

        let (status, _, body) = download(&srv.base, &path, Some(&scoped)).await;
        let expected = if export == "roi" { 403 } else { 200 };
        assert_eq!(status, expected, "{path} for a scoped viewer: {body}");

        let (status, _, body) = download(&srv.base, &path, None).await;
        assert_eq!(status, 401, "{path} with no token: {body}");
    }
}

/// `/api/dora/{article}` takes one segment: an export is no article.
#[tokio::test]
async fn the_export_routes_are_not_read_as_an_article() {
    let srv = spawn_server().await;
    let (status, body) = get(&srv.base, "/api/dora/export").await;
    assert_eq!(status, 404, "{body}");
    let (status, _, body) = download(&srv.base, "/api/dora/export/journal", None).await;
    assert_eq!(status, 404, "{body}");
    let (status, body): (u16, Value) = get(&srv.base, "/api/dora/24").await;
    assert_eq!(status, 200, "{body}");
}
