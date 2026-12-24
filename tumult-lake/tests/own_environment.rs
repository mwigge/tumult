//! The writer of the lake refuses a decision of the requester when its own
//! process runs in production, whatever it is told. The test changes the
//! environment of the process, so it is a binary of its own.

#![cfg(feature = "duckdb")]

use tumult_core::environment::{ENVIRONMENT_VARIABLE, PRODUCTION_VARIABLE};
use tumult_lake::approvals::{decision, ApprovalDecision, ApprovalRequest};
use tumult_lake::Store;
use tumult_test_utils::EnvGuard;

/// Whether alice may approve the run `run_id` that she asked for in
/// `customer-a`, on the word that it is outside production.
fn may_approve(store: &Store, run_id: &str) -> bool {
    let writer = store.writer().unwrap();
    writer
        .insert_approval_request(&ApprovalRequest {
            run_id: run_id.into(),
            tier: "T1".into(),
            pin_hash: "pin".into(),
            env: "customer-a".into(),
            target: None,
            quorum_required: 1,
            requested_by: "alice".into(),
            requested_at_ns: 1,
            expires_at_ns: 9,
            tools: None,
        })
        .unwrap();
    let own = ApprovalDecision {
        run_id: run_id.into(),
        approver: "alice".into(),
        decision: decision::APPROVED.into(),
        note: None,
        decided_at_ns: 2,
        outside_production: true,
    };
    writer.insert_approval_decision(&own).is_ok()
}

#[test]
fn a_writer_in_production_takes_no_decision_of_the_requester() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    let mut env = EnvGuard::lock();
    env.remove(PRODUCTION_VARIABLE);
    env.set(ENVIRONMENT_VARIABLE, "dev");
    assert!(may_approve(&store, "run-1"));
    env.set(ENVIRONMENT_VARIABLE, "production");
    assert!(!may_approve(&store, "run-2"));
    // The operator lists the name of the environment of the run.
    env.set(ENVIRONMENT_VARIABLE, "dev");
    env.set(PRODUCTION_VARIABLE, "customer-a");
    assert!(!may_approve(&store, "run-3"));
}
