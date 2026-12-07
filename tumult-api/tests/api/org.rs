use crate::common::*;
use crate::starmap::{node, seed_services, ENTITY_ORG_YAML, PAY_TEAM_ORG_YAML};
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// POST /api/org: an org file checked with the parsers of the daemon, put in
// place of the daemon's org file when that can be written, and applied at
// once.

/// POST `body` to `/api/org`, with a bearer token when one is given.
async fn post_org(base: &str, token: Option<&str>, body: impl Into<reqwest::Body>) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .post(format!("{base}/api/org"))
        .header("content-type", "application/yaml")
        .body(body);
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

/// The unit that owns the entity `cif-0043` on the Star Map.
async fn owner_on_the_map(base: &str) -> Value {
    let (status, body) = get(base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    node(&body, "ent:cif-0043").expect("entity node")["parent"].clone()
}

/// A server on a temp org file holding `ENTITY_ORG_YAML`, with services.
async fn server_on_an_org_file(dir: &tempfile::TempDir) -> (TestServer, std::path::PathBuf) {
    let org_file = dir.path().join("org.yaml");
    std::fs::write(&org_file, ENTITY_ORG_YAML).unwrap();
    let (srv, _runtime) = spawn_server_with_org_file(org_file.clone()).await;
    seed_services(&srv).await;
    (srv, org_file)
}

/// The names in `dir`: a temporary file must not be left behind.
fn names(dir: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The new file is in place and in force at once: the map built before
/// it is not served, and no reload of the daemon is waited for.
#[tokio::test]
async fn a_posted_org_file_replaces_the_file_and_the_map_shows_the_new_owner_at_once() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, org_file) = server_on_an_org_file(&dir).await;
    assert_eq!(owner_on_the_map(&srv.base).await, "org:data/shop-team");

    let (status, body) = post_org(&srv.base, None, PAY_TEAM_ORG_YAML).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"units": 4, "assignments": 2, "functions": 0, "warnings": []})
    );
    assert_eq!(
        std::fs::read_to_string(&org_file).unwrap(),
        PAY_TEAM_ORG_YAML
    );
    assert_eq!(names(&dir), ["org.yaml"], "no temporary file is left");
    assert_eq!(owner_on_the_map(&srv.base).await, "org:data/pay-team");
}

/// A body either parser refuses is a 400 with the parser's message, and
/// neither the file nor the map changes.
#[tokio::test]
async fn an_invalid_org_file_is_refused_with_the_parser_message_and_changes_nothing() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, org_file) = server_on_an_org_file(&dir).await;

    let unknown_unit = format!(
        "{ENTITY_ORG_YAML}legal_entities:\n  - {{lei: 529900T8BM49AURSDO55, name: Firm, profile: simplified}}\n\
         functions:\n  - {{id: cif-0043, tier: critical, org_unit: data/x}}\n"
    );
    let refusals = [
        (
            unknown_unit.into_bytes(),
            "function 'cif-0043': org unit 'data/x' is not in the hierarchy",
        ),
        (
            b"nodes: [{name: data}, {name: data}]\n".to_vec(),
            "duplicate or invalid node name 'data'",
        ),
        (
            b"nodes: [{name: \xff}]\n".to_vec(),
            "the org file is not UTF-8",
        ),
    ];
    for (body, message) in refusals {
        let (status, answer) = post_org(&srv.base, None, body).await;
        assert_eq!(status, 400, "{answer}");
        let error = answer["error"].as_str().unwrap_or_default();
        assert!(error.contains(message), "{error}");
    }

    assert_eq!(std::fs::read_to_string(&org_file).unwrap(), ENTITY_ORG_YAML);
    assert_eq!(owner_on_the_map(&srv.base).await, "org:data/shop-team");
}

/// Reasons the register of information would cut are a warning: the file
/// is put in force and the answer lists it. Reasons longer than the ITS
/// takes are a 400, and the file stays as it was.
#[tokio::test]
async fn a_posted_org_file_answers_its_warnings_and_reasons_over_300_characters_are_refused() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, org_file) = server_on_an_org_file(&dir).await;
    let with_reasons = |reasons: String| {
        format!(
            "{ENTITY_ORG_YAML}legal_entities:\n  - {{lei: 529900T8BM49AURSDO55, name: Firm, profile: simplified}}\n\
             functions:\n  - {{id: cif-0043, tier: critical, reasons: {reasons}}}\n"
        )
    };

    let (status, body) = post_org(&srv.base, None, with_reasons("r".repeat(301))).await;

    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["error"],
        "invalid function register: function 'cif-0043': reasons has 301 characters; \
         the register of information takes 300 at most"
    );
    assert_eq!(std::fs::read_to_string(&org_file).unwrap(), ENTITY_ORG_YAML);

    let long = with_reasons("r".repeat(256));
    let (status, body) = post_org(&srv.base, None, long.clone()).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({
            "units": 3,
            "assignments": 2,
            "functions": 1,
            "warnings": [
                "function 'cif-0043': reasons has 256 characters; the EBA data model keeps 255, \
                 so a tool may cut the text"
            ],
        })
    );
    assert_eq!(std::fs::read_to_string(&org_file).unwrap(), long);
}

/// Only an Admin may replace the org file, and only one with no
/// environment scopes: the units and functions belong to every
/// environment.
#[tokio::test]
async fn only_an_unscoped_admin_may_replace_the_org_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, org_file) = server_on_an_org_file(&dir).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let scoped_admin = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;

    for token in [&viewer, &operator, &scoped_admin] {
        let (status, body) = post_org(&srv.base, Some(token), PAY_TEAM_ORG_YAML).await;
        assert_eq!(status, 403, "{body}");
    }
    assert_eq!(std::fs::read_to_string(&org_file).unwrap(), ENTITY_ORG_YAML);

    let (status, body) = post_org(&srv.base, Some(&admin), PAY_TEAM_ORG_YAML).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        std::fs::read_to_string(&org_file).unwrap(),
        PAY_TEAM_ORG_YAML
    );
}

/// A read-only org file, as the demo mounts it, is left as it is: 409
/// with the reason, and the map keeps its owner.
#[tokio::test]
async fn a_read_only_org_file_is_not_replaced_and_answers_409() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, org_file) = server_on_an_org_file(&dir).await;
    let mut permissions = std::fs::metadata(&org_file).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&org_file, permissions).unwrap();

    let (status, body) = post_org(&srv.base, None, PAY_TEAM_ORG_YAML).await;

    assert_eq!(status, 409, "{body}");
    let error = body["error"].as_str().unwrap_or_default();
    assert!(error.contains("the org file cannot be written"), "{error}");
    assert_eq!(std::fs::read_to_string(&org_file).unwrap(), ENTITY_ORG_YAML);
    assert_eq!(names(&dir), ["org.yaml"]);
    assert_eq!(owner_on_the_map(&srv.base).await, "org:data/shop-team");
}

/// With no org file to replace, nothing is created: 409 with the reason.
#[tokio::test]
async fn without_an_org_file_a_posted_file_answers_409() {
    let dir = tempfile::TempDir::new().unwrap();
    let (srv, org_file) = server_on_an_org_file(&dir).await;
    std::fs::remove_file(&org_file).unwrap();

    let (status, body) = post_org(&srv.base, None, PAY_TEAM_ORG_YAML).await;

    assert_eq!(status, 409, "{body}");
    let error = body["error"].as_str().unwrap_or_default();
    assert!(error.contains("there is no org file"), "{error}");
    assert!(names(&dir).is_empty(), "nothing was created");

    let srv = spawn_server().await;
    let (status, body) = post_org(&srv.base, None, PAY_TEAM_ORG_YAML).await;
    assert_eq!(status, 409, "{body}");
    let error = body["error"].as_str().unwrap_or_default();
    assert!(error.contains("the daemon reads no org file"), "{error}");
}
