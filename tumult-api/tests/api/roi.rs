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
