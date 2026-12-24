//! The activation rule of an SLO. A save keeps the SLO as a draft; an
//! approver activates it, and an approver retires it. Each step that
//! changes the SLO or its status is a new version, and a step that changes
//! nothing adds none, so a retry is safe. The person who saved a draft may
//! not activate it while sign-in is on.

#![cfg(feature = "duckdb")]

use tumult_core::slo::SloDefinition;
use tumult_lake::{Approval, Refusal, SloSaved, SloStatus, Store, StoreError, StoreErrorKind};

const ORDERS: &str = "\
id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
objective:
  target: 0.995
  window_days: 28
";

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

/// The orders SLO with the target `target`.
fn orders(target: f64) -> SloDefinition {
    let yaml = ORDERS.replace("target: 0.995", &format!("target: {target}"));
    SloDefinition::from_yaml(&yaml).unwrap()
}

fn draft(store: &Store, slo: &SloDefinition, author: &str, at_ns: i64) -> SloSaved {
    store
        .writer()
        .unwrap()
        .save_slo_draft(slo, author, at_ns)
        .unwrap()
}

fn activate(
    store: &Store,
    by: &str,
    approval: Approval,
    at_ns: i64,
) -> Result<SloSaved, StoreError> {
    store
        .writer()
        .unwrap()
        .activate_slo("orders-availability", by, approval, at_ns)
}

fn retire(store: &Store, by: &str, at_ns: i64) -> Result<SloSaved, StoreError> {
    store
        .writer()
        .unwrap()
        .retire_slo("orders-availability", by, at_ns)
}

/// Each version of the orders SLO: its number, status, target and author.
fn history(store: &Store) -> Vec<(i64, SloStatus, f64, String)> {
    store
        .read_only()
        .unwrap()
        .slo_versions("orders-availability")
        .unwrap()
        .into_iter()
        .map(|kept| {
            (
                kept.version,
                kept.status,
                kept.definition.target(),
                kept.created_by,
            )
        })
        .collect()
}

fn saved(version: i64, status: SloStatus, added: bool) -> SloSaved {
    SloSaved {
        version,
        status,
        added,
    }
}

#[test]
fn a_save_keeps_the_slo_as_a_draft_and_a_retry_adds_no_version() {
    let (_dir, store) = fixture();

    let first = draft(&store, &orders(0.995), "alice", 1);
    let retry = draft(&store, &orders(0.995), "alice", 2);

    assert_eq!(first, saved(1, SloStatus::Draft, true));
    assert_eq!(retry, saved(1, SloStatus::Draft, false));
    assert_eq!(
        history(&store),
        [(1, SloStatus::Draft, 0.995, "alice".to_string())]
    );
}

#[test]
fn an_approver_activates_a_draft_as_a_new_version_with_the_same_definition() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);

    let active = activate(&store, "bo", Approval::SecondPerson, 2).unwrap();

    assert_eq!(active, saved(2, SloStatus::Active, true));
    assert_eq!(
        history(&store),
        [
            (1, SloStatus::Draft, 0.995, "alice".to_string()),
            (2, SloStatus::Active, 0.995, "bo".to_string()),
        ]
    );
}

#[test]
fn activating_an_active_slo_again_adds_no_version() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);
    activate(&store, "bo", Approval::SecondPerson, 2).unwrap();

    let again = activate(&store, "alice", Approval::SecondPerson, 3).unwrap();

    assert_eq!(again, saved(2, SloStatus::Active, false));
    assert_eq!(history(&store).len(), 2);
}

#[test]
fn a_save_that_does_not_change_an_active_slo_keeps_it_active() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);
    activate(&store, "bo", Approval::SecondPerson, 2).unwrap();

    let same = draft(&store, &orders(0.995), "alice", 3);

    assert_eq!(same, saved(2, SloStatus::Active, false));
    assert_eq!(history(&store).len(), 2);
}

#[test]
fn a_change_to_an_active_slo_is_a_draft_until_it_is_activated_again() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);
    activate(&store, "bo", Approval::SecondPerson, 2).unwrap();

    let changed = draft(&store, &orders(0.999), "alice", 3);
    let active = activate(&store, "bo", Approval::SecondPerson, 4).unwrap();

    assert_eq!(changed, saved(3, SloStatus::Draft, true));
    assert_eq!(active, saved(4, SloStatus::Active, true));
    assert_eq!(
        history(&store)[2..],
        [
            (3, SloStatus::Draft, 0.999, "alice".to_string()),
            (4, SloStatus::Active, 0.999, "bo".to_string()),
        ]
    );
}

#[test]
fn the_person_who_saved_a_draft_may_not_activate_it() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);

    let own = activate(&store, "alice", Approval::SecondPerson, 2).unwrap_err();

    assert!(
        matches!(&own, StoreError::Refused { reason: Refusal::SloSavedBy { approver, slo_id } }
            if approver == "alice" && slo_id == "orders-availability"),
        "{own:?}"
    );
    assert_eq!(
        own.to_string(),
        "alice saved this draft of the SLO orders-availability, so another person has to activate it. Ask a user with the approver or the admin role."
    );
    assert_eq!(
        history(&store).len(),
        1,
        "a refused activation adds no version"
    );
}

#[test]
fn while_sign_in_is_off_the_one_open_identity_saves_and_activates() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "anonymous", 1);

    let active = activate(&store, "anonymous", Approval::Open, 2).unwrap();

    assert_eq!(active, saved(2, SloStatus::Active, true));
}

#[test]
fn a_retired_slo_is_not_activated_until_it_is_saved_again() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);
    retire(&store, "bo", 2).unwrap();

    let refused = activate(&store, "bo", Approval::SecondPerson, 3).unwrap_err();
    let back = draft(&store, &orders(0.995), "alice", 4);
    let active = activate(&store, "bo", Approval::SecondPerson, 5).unwrap();

    assert_eq!(refused.kind(), StoreErrorKind::Refused, "{refused}");
    assert!(
        refused
            .to_string()
            .contains("orders-availability is retired"),
        "{refused}"
    );
    assert_eq!(back, saved(3, SloStatus::Draft, true));
    assert_eq!(active, saved(4, SloStatus::Active, true));
}

#[test]
fn an_approver_retires_a_draft_or_an_active_slo_and_a_second_retire_adds_none() {
    let (_dir, store) = fixture();
    draft(&store, &orders(0.995), "alice", 1);
    activate(&store, "bo", Approval::SecondPerson, 2).unwrap();

    let retired = retire(&store, "bo", 3).unwrap();
    let again = retire(&store, "bo", 4).unwrap();

    assert_eq!(retired, saved(3, SloStatus::Retired, true));
    assert_eq!(again, saved(3, SloStatus::Retired, false));
    let statuses: Vec<SloStatus> = history(&store).into_iter().map(|v| v.1).collect();
    assert_eq!(
        statuses,
        [SloStatus::Draft, SloStatus::Active, SloStatus::Retired]
    );

    let (_other_dir, other) = fixture();
    draft(&other, &orders(0.995), "alice", 1);
    assert_eq!(
        retire(&other, "alice", 2).unwrap(),
        saved(2, SloStatus::Retired, true),
        "the author of a draft may retire it"
    );
}

#[test]
fn a_decision_on_an_slo_the_lake_does_not_keep_is_not_found() {
    let (_dir, store) = fixture();

    let activated = activate(&store, "bo", Approval::SecondPerson, 1).unwrap_err();
    let retired = retire(&store, "bo", 1).unwrap_err();

    for error in [activated, retired] {
        assert_eq!(error.kind(), StoreErrorKind::NotFound, "{error}");
        assert!(
            error.to_string().contains("no SLO orders-availability"),
            "{error}"
        );
    }
}

#[test]
fn a_status_reads_and_writes_as_its_lower_case_word() {
    for (status, word) in [
        (SloStatus::Draft, "draft"),
        (SloStatus::Active, "active"),
        (SloStatus::Retired, "retired"),
    ] {
        let json = serde_json::to_string(&status).unwrap();
        assert_eq!(json, format!("\"{word}\""));
        assert_eq!(serde_json::from_str::<SloStatus>(&json).unwrap(), status);
        assert_eq!(status.as_str(), word);
    }
    assert!(serde_json::from_str::<SloStatus>("\"paused\"").is_err());
}

#[test]
fn the_writer_reads_the_newest_version_before_it_changes_an_slo() {
    let (_dir, store) = fixture();
    let writer = store.writer().unwrap();
    assert_eq!(writer.newest_slo("orders-availability").unwrap(), None);
    writer.save_slo_draft(&orders(0.995), "alice", 1).unwrap();
    writer
        .activate_slo("orders-availability", "bo", Approval::SecondPerson, 2)
        .unwrap();

    let newest = writer.newest_slo("orders-availability").unwrap().unwrap();

    assert_eq!(
        (newest.version, newest.status, newest.created_by.as_str()),
        (2, SloStatus::Active, "bo")
    );
    assert_eq!(newest.definition, orders(0.995));
}
