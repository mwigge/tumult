//! Records an older version left half signed off. Before 3.1.2 a house
//! could ask for two approvals of an exercise type: the first one wrote a
//! sign-off and a `signoff` audit row, and the record stayed submitted.

use super::chain::{append_audit, insert_signoff, NewSignoff, Trail};
use super::hash::rehash;
use super::{AuditVerdict, ExerciseDetail, ExerciseType, ManualOutcome, NewManualExperiment};
use crate::{Store, Writer};

struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
    writer: Writer,
}

impl Lake {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a directory");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a lake");
        let writer = store.writer().expect("a writer");
        Self {
            _dir: dir,
            store,
            writer,
        }
    }

    /// A failover that alice entered and submitted, with the first of two
    /// approvals by `by`, as an older version wrote it. Returns the id of
    /// the record and of the sign-off.
    fn half_signed(&self, by: &str) -> (String, String) {
        let id = self
            .writer
            .create_manual_draft(&failover())
            .expect("a draft");
        self.writer
            .submit_manual(&id, None, "alice")
            .expect("a submitted record");
        let conn = &self.writer.conn;
        let seal = rehash(conn, &id).expect("the seal");
        let signoff = insert_signoff(
            conn,
            &NewSignoff {
                subject_id: &id,
                subject_kind: "record",
                role: "reviewer",
                signed_by: by,
                decision: "approved",
                note: None,
                signed_hash: &seal,
            },
        )
        .expect("a sign-off");
        append_audit(
            conn,
            Trail::Record,
            &id,
            by,
            "signoff",
            &serde_json::json!({
                "signoff_id": signoff,
                "decision": "approved",
                "approvals": 1,
                "required": 2,
                "note": null,
            }),
            Some(&seal),
            &seal,
        )
        .expect("an audit row");
        (id, signoff)
    }

    fn audit_verify(&self, id: &str) -> AuditVerdict {
        self.store
            .read_only()
            .expect("a reader")
            .verify_manual_record(id)
            .expect("a verdict")
            .expect("the record")
    }

    /// The status of the record and who reviewed it.
    fn standing(&self, id: &str) -> (String, Option<String>) {
        let reader = self.store.read_only().expect("a reader");
        let detail = reader
            .manual_experiment_detail(id)
            .expect("a read")
            .expect("the record");
        let text = |key: &str| detail.experiment[key].as_str().map(str::to_string);
        (text("status").expect("a status"), text("reviewed_by"))
    }
}

fn failover() -> NewManualExperiment {
    NewManualExperiment {
        experiment_name: "payments-db failover".into(),
        exercise_type: ExerciseType::Failover,
        executed_at_ns: 1_774_900_000_000_000_000,
        hypothesis: "The standby takes the writes within 900 s".into(),
        method: "Stop the primary and promote the standby".into(),
        outcome: ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("payments-db".into()),
        target_environment: Some("production".into()),
        blast_radius: None,
        recovery_time_s: Some(600.0),
        duration_s: None,
        entered_by: "alice".into(),
        attestation: "I attest this record reflects the exercise as executed.".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: ExerciseDetail::default(),
    }
}

#[test]
fn a_record_with_one_of_two_approvals_is_verified_by_the_same_user_or_another() {
    for next in ["bob", "carol"] {
        let lake = Lake::new();
        let (id, _) = lake.half_signed("bob");
        assert!(lake.audit_verify(&id).ok, "{:?}", lake.audit_verify(&id));
        assert_eq!(lake.standing(&id), ("submitted".into(), None));

        lake.writer
            .verify_manual(&id, next, None)
            .unwrap_or_else(|e| panic!("{next} approves after bob: {e}"));

        assert_eq!(lake.standing(&id), ("verified".into(), Some(next.into())));
        let verdict = lake.audit_verify(&id);
        assert!(verdict.ok, "{next}: {verdict:?}");
        let reader = lake.store.read_only().expect("a reader");
        let detail = reader.manual_experiment_detail(&id);
        let signoffs = detail.expect("a read").expect("the record").signoffs;
        assert_eq!(signoffs.len(), 2, "both approvals are kept");
        assert_eq!(signoffs[1]["prev_hash"], signoffs[0]["link_hash"]);
    }
}

#[test]
fn a_record_with_one_of_two_approvals_may_still_be_rejected() {
    let lake = Lake::new();
    let (id, _) = lake.half_signed("bob");

    lake.writer
        .reject_manual(&id, "bob", "the promotion log is missing")
        .expect("a reject");

    assert_eq!(lake.standing(&id), ("rejected".into(), Some("bob".into())));
    assert!(lake.audit_verify(&id).ok, "{:?}", lake.audit_verify(&id));
}

/// The last audit row of a half signed record leaves the seal as it was,
/// so only the sign-off it names shows that the row was deleted.
#[test]
fn the_audit_verify_finds_a_deleted_audit_row_of_a_half_signed_record() {
    let lake = Lake::new();
    let (id, signoff) = lake.half_signed("bob");
    lake.writer
        .execute(
            &format!(
                "DELETE FROM manual_experiment_audit \
                 WHERE experiment_id = '{id}' AND action = 'signoff'"
            ),
            [],
        )
        .expect("a deleted row");

    let verdict = lake.audit_verify(&id);

    assert!(!verdict.ok, "{verdict:?}");
    let names_it = verdict
        .problems
        .iter()
        .any(|p| p.table == "manual_signoffs" && p.row == signoff);
    assert!(names_it, "{verdict:?}");
}
