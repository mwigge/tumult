//! The DORA exports, each a file to save: `GET /api/dora/export/catalog`,
//! `/oscal`, `/results` and `/roi`. The catalogue, the catalog and the
//! profiles are the files the code exports; the results are the view of
//! one legal entity as OSCAL assessment results; the register of
//! information is the file of `GET /api/roi/b_06.01.csv`.

use std::collections::BTreeSet;

use reqwest::header::HeaderMap;
use serde_json::{json, Value};
use tumult_compliance::dora::export::{self, ExportFile};
use tumult_compliance::dora::oscal_catalog::ProfileKind;
use tumult_compliance::oscal::{AssessmentResultsDocument, Observation, Property, Resource};
use tumult_core::compliance::REQUIREMENTS_VERSION;
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal, TestKind};

use crate::common::*;
use crate::dora::{insert_spans, register, spine_span};
use crate::risks::{store_runs, StoredRun};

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

/// The value of the Tumult prop `name`.
fn prop<'a>(props: &'a [Property], name: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.value.as_str())
}

/// The observation of `row` for `function`.
fn observation<'a>(
    doc: &'a AssessmentResultsDocument,
    row: &str,
    function: &str,
) -> &'a Observation {
    doc.assessment_results.results[0]
        .observations
        .iter()
        .find(|o| {
            prop(&o.props, "requirement-id") == Some(row)
                && prop(&o.props, "function-id") == Some(function)
        })
        .unwrap_or_else(|| panic!("no observation of {row} for {function}"))
}

/// The link of an observation to the article view of its row and
/// function.
fn article_link(observation: &Observation) -> &str {
    observation
        .relevant_evidence
        .iter()
        .filter_map(|e| e.href.as_deref())
        .find(|href| href.starts_with("/api/dora/"))
        .unwrap_or_else(|| panic!("no article view in {}", observation.title))
}

/// The back matter resources an observation cites.
fn cited<'a>(doc: &'a AssessmentResultsDocument, observation: &Observation) -> Vec<&'a Resource> {
    let resources = &doc
        .assessment_results
        .back_matter
        .as_ref()
        .expect("back matter")
        .resources;
    observation
        .relevant_evidence
        .iter()
        .filter_map(|e| e.href.as_deref()?.strip_prefix('#'))
        .map(|uuid| {
            resources
                .iter()
                .find(|r| r.uuid.to_string() == uuid)
                .unwrap_or_else(|| panic!("no resource {uuid}"))
        })
        .collect()
}

/// The cell of `row` for `function` in an article view.
fn article_cell<'a>(view: &'a Value, row: &str, function: &str) -> &'a Value {
    view["requirements"]
        .as_array()
        .unwrap_or_else(|| panic!("no rows in {view}"))
        .iter()
        .filter(|r| r["id"] == row)
        .flat_map(|r| r["entities"].as_array().into_iter().flatten())
        .find(|cell| cell["entity_id"] == function)
        .unwrap_or_else(|| panic!("no cell of {row} for {function}"))
}

/// A chaos run of `payments-api`, a service of `cif-0001`, in `env`, that
/// passed `days_ago` days ago.
fn passed_run(id: &str, env: &str, days_ago: i64) -> StoredRun {
    let started_at_ns = now_ns() - days_ago * DAY;
    let journal = Journal {
        experiment_title: id.into(),
        kind: TestKind::Chaos,
        started_at_ns,
        ended_at_ns: started_at_ns + 60 * NS,
        ..tumult_lake::duckdb_store::sample_journal(id, ExperimentStatus::Completed)
    };
    let definition = Experiment {
        title: id.into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
            technology: None,
            environment: Some(env.into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// A results file narrowed to `demo` shows the view of `demo`. Each
/// observation links the article view of that same view, so the cell
/// it links holds the same status and value. The only run is in `prod`,
/// so it counts in the wider view only.
#[tokio::test]
async fn a_results_file_narrowed_to_an_environment_links_the_article_views_of_that_environment() {
    let srv = spawn_server().await;
    register(&srv).await;
    insert_spans(
        &srv,
        vec![spine_span("payments-api", "cif-0001", now_ns() - DAY)],
    )
    .await;
    store_runs(&srv, vec![passed_run("prod-pod-kill", "prod", 2)]).await;

    let path = "/api/dora/export/results?env=demo";
    let (status, _, body) = download(&srv.base, path, None).await;
    assert_eq!(status, 200, "{body}");
    let (doc, _) = read_results(&body);

    let observations = &doc.assessment_results.results[0].observations;
    assert!(!observations.is_empty());
    for observation in observations {
        let row = prop(&observation.props, "requirement-id").unwrap();
        let function = prop(&observation.props, "function-id").unwrap();
        let href = article_link(observation);
        let (status, view) = get(&srv.base, href).await;
        assert_eq!(status, 200, "{href}: {view}");
        let cell = article_cell(&view, row, function);
        assert_eq!(
            prop(&observation.props, "evidence-status"),
            cell["status"].as_str(),
            "{row} of {function}: {href}"
        );
        let value = prop(&observation.props, "value").map(|v| v.parse::<f64>().unwrap());
        assert_eq!(value, cell["v"].as_f64(), "{row} of {function}: {href}");
    }
}

/// A file of `tumult.incidents/v1` with the incident `INC-1` of
/// `cif-0001`: it occurred three days ago and its initial notification
/// went out three hours later.
fn incident_file() -> String {
    let utc = |ns: i64| {
        chrono::DateTime::from_timestamp_nanos(ns)
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    };
    let occurred = now_ns() - 3 * DAY;
    let hour = 3600 * NS;
    json!({
        "format": "tumult.incidents/v1",
        "lei": LEI,
        "period": {"from": "2026-01-01", "to": "2026-12-31"},
        "incidents": [{
            "reports": [{
                "submitted_at": utc(occurred + 3 * hour),
                "its": {
                    "1.1": "initial_notification",
                    "2.1": "INC-1",
                    "3.2": utc(occurred),
                    "2.2": utc(occurred + hour),
                    "2.3": utc(occurred + 2 * hour),
                },
            }],
            "tumult": {"functions": ["cif-0001"]},
        }],
    })
    .to_string()
}

/// An auditor follows a row of an incident to the incident behind it: the
/// incident rows of the results cite the imported incident with a link
/// to it, every link of the back matter answers, and the article view
/// the observation links lists the same incident.
#[tokio::test]
async fn the_results_cite_an_imported_incident_and_each_link_of_their_evidence_answers() {
    let srv = spawn_server().await;
    register(&srv).await;
    let resp = reqwest::Client::new()
        .post(format!("{}/api/incidents/import?format=tumult", srv.base))
        .header("content-type", "application/octet-stream")
        .body(incident_file())
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status().as_u16(),
        200,
        "{}",
        resp.text().await.unwrap()
    );

    let (status, _, body) = download(&srv.base, "/api/dora/export/results", None).await;
    assert_eq!(status, 200, "{body}");
    let (doc, _) = read_results(&body);

    let initial = observation(&doc, "dora.art19.4.a", "cif-0001");
    let records: Vec<(Option<&str>, Option<&str>, Vec<&str>)> = cited(&doc, initial)
        .into_iter()
        .map(|r| {
            (
                prop(&r.props, "source"),
                prop(&r.props, "evidence-id"),
                r.rlinks.iter().map(|l| l.href.as_str()).collect(),
            )
        })
        .collect();
    let link = format!("/api/incidents/{LEI}/INC-1");
    assert_eq!(
        records,
        [(Some("incident"), Some("INC-1"), vec![link.as_str()])]
    );
    let resources = &doc
        .assessment_results
        .back_matter
        .as_ref()
        .unwrap()
        .resources;
    for href in resources.iter().flat_map(|r| &r.rlinks).map(|l| &l.href) {
        if !href.starts_with("/api/") {
            continue;
        }
        let (status, _, body) = download(&srv.base, href, None).await;
        assert_eq!(status, 200, "{href}: {body}");
    }
    let href = article_link(initial);
    let (status, view) = get(&srv.base, href).await;
    assert_eq!(status, 200, "{href}: {view}");
    let listed: Vec<(&str, &str)> = article_cell(&view, "dora.art19.4.a", "cif-0001")["evidence"]
        .as_array()
        .unwrap_or_else(|| panic!("no evidence in {view}"))
        .iter()
        .map(|e| {
            (
                e["source"].as_str().unwrap_or_default(),
                e["evidence_id"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(listed, [("incident", "INC-1")]);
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
