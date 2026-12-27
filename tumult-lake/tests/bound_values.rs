//! Values reach the lake bound, never quoted into the statement text. A
//! value that holds a quote, a percent and an underscore is found by
//! itself, and a row that only looks like it is not.

#![cfg(feature = "duckdb")]

use tumult_lake::approvals::{decision, ApprovalDecision, ApprovalRequest};
use tumult_lake::auth::{SessionRow, TokenRow, UserRow};
use tumult_lake::{NewRun, RegisteredDefinition, Store, WebhookRow};

/// A value that SQL text would read three ways: a quote, a percent and an
/// underscore.
const ODD: &str = "o'neil_50%";
/// A value that a wildcard or a broken quote would take for [`ODD`].
const LOOKALIKE: &str = "o'neilX50%x";

fn fixture() -> (tempfile::TempDir, Store) {
    let d = tempfile::TempDir::new().unwrap();
    let store = Store::open(&d.path().join("lake.duckdb")).unwrap();
    (d, store)
}

fn user(id: &str, username: &str) -> UserRow {
    UserRow {
        id: id.into(),
        username: username.into(),
        password_hash: "phc".into(),
        role: "viewer".into(),
        must_change: false,
        disabled: false,
        created_at_ns: 1,
    }
}

fn token(id: &str, user_id: &str, hash: &str) -> TokenRow {
    TokenRow {
        id: id.into(),
        user_id: user_id.into(),
        name: id.into(),
        token_hash: hash.into(),
        created_at_ns: 1,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: tumult_lake::TOKEN_FOR_API.into(),
        environment: None,
    }
}

#[test]
fn a_user_with_a_quote_a_percent_and_an_underscore_is_found_by_itself() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.create_user(&user(ODD, ODD)).unwrap();
    writer.create_user(&user(LOOKALIKE, LOOKALIKE)).unwrap();

    let reader = store.read_only().unwrap();
    assert_eq!(reader.user_by_username(ODD).unwrap().unwrap().id, ODD);
    assert_eq!(reader.user_by_id(ODD).unwrap().unwrap().username, ODD);
    assert!(reader.user_by_username("o'neil__50%").unwrap().is_none());
    assert!(reader.user_by_username("' OR '1'='1").unwrap().is_none());
}

#[test]
fn a_session_and_a_token_with_odd_hashes_are_found_by_themselves() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.create_user(&user(ODD, ODD)).unwrap();
    writer.create_user(&user(LOOKALIKE, LOOKALIKE)).unwrap();
    for (hash, user_id) in [(ODD, ODD), (LOOKALIKE, LOOKALIKE)] {
        writer
            .create_session(&SessionRow {
                id_hash: hash.into(),
                user_id: user_id.into(),
                created_at_ns: 1,
                expires_at_ns: 100,
            })
            .unwrap();
        writer.create_token(&token(hash, user_id, hash)).unwrap();
    }

    let reader = store.read_only().unwrap();
    let (session, owner) = reader.session_with_user(ODD, 50).unwrap().unwrap();
    assert_eq!((session.id_hash.as_str(), owner.id.as_str()), (ODD, ODD));
    assert!(reader.session_with_user(ODD, 100).unwrap().is_none());
    let (token, owner) = reader.token_with_user(ODD, 50).unwrap().unwrap();
    assert_eq!((token.id.as_str(), owner.id.as_str()), (ODD, ODD));
    assert!(reader.token_with_user("' OR '1'='1", 50).unwrap().is_none());
}

#[test]
fn the_scopes_of_a_user_with_a_quote_in_its_id_are_its_own() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.create_user(&user(ODD, ODD)).unwrap();
    writer.create_user(&user(LOOKALIKE, LOOKALIKE)).unwrap();
    writer
        .set_user_env_scopes(ODD, &["o'hare".to_string()])
        .unwrap();
    writer
        .set_user_env_scopes(LOOKALIKE, &["prod".to_string()])
        .unwrap();

    let reader = store.read_only().unwrap();
    assert_eq!(reader.user_env_scopes(ODD).unwrap(), ["o'hare"]);
}

fn request(run_id: &str, requested_by: &str) -> ApprovalRequest {
    ApprovalRequest {
        run_id: run_id.into(),
        tier: "T1".into(),
        pin_hash: run_id.into(),
        env: "dev".into(),
        target: None,
        quorum_required: 1,
        requested_by: requested_by.into(),
        requested_at_ns: 10,
        expires_at_ns: 20,
        tools: None,
    }
}

fn approve(run_id: &str, approver: &str) -> ApprovalDecision {
    ApprovalDecision {
        run_id: run_id.into(),
        approver: approver.into(),
        decision: decision::APPROVED.into(),
        note: None,
        decided_at_ns: 15,
        outside_production: false,
    }
}

#[test]
fn the_approval_of_a_run_with_odd_ids_is_its_own() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request(ODD, ODD)).unwrap();
    writer
        .insert_approval_request(&request(LOOKALIKE, LOOKALIKE))
        .unwrap();

    // The requester of `ODD` may not approve it; the lookalike may.
    let refused = writer.insert_approval_decision(&approve(ODD, ODD));
    assert!(refused
        .unwrap_err()
        .to_string()
        .contains("another person has to approve it"));
    writer
        .insert_approval_decision(&approve(ODD, LOOKALIKE))
        .unwrap();
    let twice = writer.insert_approval_decision(&approve(ODD, LOOKALIKE));
    assert!(twice.unwrap_err().to_string().contains("already decided"));
    writer
        .insert_approval_decision(&approve(LOOKALIKE, ODD))
        .unwrap();

    let reader = store.read_only().unwrap();
    let asked = reader.approval_request(ODD).unwrap().unwrap();
    assert_eq!(asked["pin_hash"], ODD);
    let decided = reader.approval_decisions(ODD).unwrap();
    assert_eq!(decided.len(), 1);
    assert_eq!(decided[0]["approver"], LOOKALIKE);
}

fn definition(id: &str) -> RegisteredDefinition {
    RegisteredDefinition {
        id: id.into(),
        name: id.into(),
        definition_toon: "title: x".into(),
        content_hash: id.into(),
        registered_at_ns: 1,
        registered_by: None,
    }
}

fn run(id: &str, registry_id: &str) -> NewRun {
    NewRun {
        id: id.into(),
        registry_id: registry_id.into(),
        params_json: None,
        queued_at_ns: 1,
        actor: Some(id.into()),
    }
}

#[test]
fn a_run_and_its_definition_with_odd_ids_are_found_by_themselves() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    for id in [ODD, LOOKALIKE] {
        writer.register_definition(&definition(id)).unwrap();
        writer.insert_run(&run(id, id)).unwrap();
    }

    let reader = store.read_only().unwrap();
    assert_eq!(reader.registry_definition(ODD).unwrap().unwrap().id, ODD);
    assert_eq!(reader.registry_by_hash(ODD).unwrap().unwrap().id, ODD);
    assert_eq!(reader.run_get(ODD).unwrap().unwrap()["id"], ODD);
    let trail = reader.run_audit_trail(ODD).unwrap();
    assert!(!trail.is_empty());
    assert!(trail.iter().all(|row| row["run_id"] == ODD));
    assert!(reader.verify_run_audit_chain(ODD).unwrap());
    assert_eq!(reader.runs(Some("queued"), 10).unwrap().len(), 2);
    assert!(reader
        .runs(Some("queued' OR '1'='1"), 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        writer.active_gameday_campaign(ODD).unwrap().unwrap()["id"],
        ODD
    );
}

#[test]
fn the_cursor_of_a_webhook_with_an_odd_id_is_its_own() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    for (id, at) in [(ODD, 7), (LOOKALIKE, 9)] {
        writer
            .create_webhook(&WebhookRow {
                id: id.into(),
                name: id.into(),
                url: "https://hooks.example.com/endpoint".into(),
                secret: "secret".into(),
                events: vec![],
                enabled: true,
                created_by: None,
                created_at_ns: 1,
            })
            .unwrap();
        writer.set_webhook_cursor(id, at).unwrap();
    }

    let reader = store.read_only().unwrap();
    assert_eq!(reader.webhook_cursor(ODD).unwrap(), Some(7));
    assert_eq!(reader.webhook_cursor("o'neil__50%").unwrap(), None);
}

#[test]
fn a_backup_an_export_and_an_import_work_under_a_path_with_a_quote() {
    let d = tempfile::TempDir::new().unwrap();
    let odd = d.path().join(ODD);
    std::fs::create_dir(&odd).unwrap();
    let source = odd.join("lake.duckdb");
    let store = Store::open(&source).unwrap();
    store
        .writer()
        .unwrap()
        .create_user(&user(ODD, ODD))
        .unwrap();

    tumult_lake::backup::create(&source, &odd.join("backup")).unwrap();
    let restored = odd.join("restored.duckdb");
    tumult_lake::backup::restore(&odd.join("backup"), &restored).unwrap();
    let reader = Store::at(&restored).read_only().unwrap();
    assert_eq!(reader.user_by_id(ODD).unwrap().unwrap().username, ODD);

    let config = tumult_lake::lake::LakeConfig::new(odd.join("lake"), 0);
    let report = tumult_lake::lake::export(&store.read_only().unwrap(), &config).unwrap();
    let runs = report.tables.iter().find(|t| t.name == "runs").unwrap();
    assert!(!runs.files.is_empty());
    assert!(runs
        .files
        .iter()
        .all(|file| config.dir.join(file).is_file()));

    let journals = odd.join("journals.duckdb");
    let analytics = tumult_lake::AnalyticsStore::open(&journals).unwrap();
    analytics
        .export_autopilot_parquet(&odd.join("autopilot"))
        .unwrap();
    assert!(odd.join("autopilot/autopilot_events.parquet").is_file());
    drop(analytics);
    let target = tumult_lake::AnalyticsStore::open(&d.path().join("target.duckdb")).unwrap();
    let merged = target.import_legacy(&journals).unwrap();
    assert!(merged.iter().any(|(table, _)| table == "experiments"));
}
