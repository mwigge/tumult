//! Approval storage tests (moved out of `src/approvals.rs`): canonical pin
//! hashing, request/decision round-trips, decision guards, consume and
//! break-glass stamps, expiry listing, and the run-audit hash chain.

#![cfg(feature = "duckdb")]

use std::collections::BTreeMap;

use tumult_lake::approvals::{
    approval_pin, decision, ApprovalDecision, ApprovalRequest, CanonicalPin, NewBinding,
};
use tumult_lake::{
    run_state, NewRun, Refusal, RegisteredDefinition, Store, StoreError, StoreErrorKind,
};

fn fixture() -> (tempfile::TempDir, Store) {
    let d = tempfile::TempDir::new().unwrap();
    let store = Store::open(&d.path().join("kronika.duckdb")).unwrap();
    (d, store)
}

fn params_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn pin_is_deterministic_and_order_independent() {
    let a = CanonicalPin {
        definition_toon: "title: x",
        params: &params_map(&[("a", "1"), ("b", "2")]),
        env: "staging",
        target: Some("svc-a"),
        tools: None,
    };
    let b = CanonicalPin {
        definition_toon: "title: x",
        params: &params_map(&[("b", "2"), ("a", "1")]),
        env: "staging",
        target: Some("svc-a"),
        tools: None,
    };
    assert_eq!(approval_pin(&a), approval_pin(&b));
    assert_eq!(approval_pin(&a).len(), 64);
}

#[test]
fn pin_changes_on_any_input_edit() {
    let base = approval_pin(&CanonicalPin {
        definition_toon: "title: x",
        params: &params_map(&[("a", "1")]),
        env: "staging",
        target: None,
        tools: None,
    });
    let edited_params = approval_pin(&CanonicalPin {
        definition_toon: "title: x",
        params: &params_map(&[("a", "2")]),
        env: "staging",
        target: None,
        tools: None,
    });
    let edited_toon = approval_pin(&CanonicalPin {
        definition_toon: "title: y",
        params: &params_map(&[("a", "1")]),
        env: "staging",
        target: None,
        tools: None,
    });
    let edited_env = approval_pin(&CanonicalPin {
        definition_toon: "title: x",
        params: &params_map(&[("a", "1")]),
        env: "prod",
        target: None,
        tools: None,
    });
    assert_ne!(base, edited_params);
    assert_ne!(base, edited_toon);
    assert_ne!(base, edited_env);
}

fn request(run_id: &str) -> ApprovalRequest {
    ApprovalRequest {
        run_id: run_id.into(),
        tier: "T1".into(),
        pin_hash: "abc123".into(),
        env: "dev".into(),
        target: None,
        quorum_required: 1,
        requested_by: "alice".into(),
        requested_at_ns: 10,
        expires_at_ns: 20,
        tools: None,
    }
}

fn decision(run_id: &str, approver: &str, dec: &str) -> ApprovalDecision {
    ApprovalDecision {
        run_id: run_id.into(),
        approver: approver.into(),
        decision: dec.into(),
        note: None,
        decided_at_ns: 15,
    }
}

#[test]
fn request_decision_roundtrip_and_queue() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();
    writer
        .insert_approval_decision(&decision("run-1", "bob", decision::APPROVED))
        .unwrap();

    let reader = store.read_only().unwrap();
    let req = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(req["tier"], serde_json::json!("T1"));
    assert_eq!(req["pin_hash"], serde_json::json!("abc123"));
    let decs = reader.approval_decisions("run-1").unwrap();
    assert_eq!(decs.len(), 1);
    assert_eq!(decs[0]["approver"], serde_json::json!("bob"));
}

#[test]
fn self_approval_and_duplicate_decision_are_rejected() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();

    let err = writer
        .insert_approval_decision(&decision("run-1", "alice", decision::APPROVED))
        .unwrap_err();
    assert!(err.to_string().contains("self-approval"), "{err}");

    writer
        .insert_approval_decision(&decision("run-1", "bob", decision::APPROVED))
        .unwrap();
    let err = writer
        .insert_approval_decision(&decision("run-1", "bob", decision::REJECTED))
        .unwrap_err();
    assert!(err.to_string().contains("already decided"), "{err}");

    let err = writer
        .insert_approval_decision(&decision("run-9", "bob", decision::APPROVED))
        .unwrap_err();
    assert!(err.to_string().contains("no approval request"), "{err}");
}

#[test]
fn a_refused_decision_names_its_reason_in_its_type() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();

    let own = writer
        .insert_approval_decision(&decision("run-1", "alice", decision::APPROVED))
        .unwrap_err();
    assert!(
        matches!(&own, StoreError::Refused { reason: Refusal::SelfApproval { approver } }
            if approver == "alice"),
        "{own:?}"
    );
    writer
        .insert_approval_decision(&decision("run-1", "bob", decision::APPROVED))
        .unwrap();
    let twice = writer
        .insert_approval_decision(&decision("run-1", "bob", decision::REJECTED))
        .unwrap_err();
    assert!(
        matches!(&twice, StoreError::Refused { reason: Refusal::AlreadyDecided { approver, run_id } }
            if approver == "bob" && run_id == "run-1"),
        "{twice:?}"
    );
    // The request has no run that waits for it.
    let late = writer
        .insert_pending_approval_decision(&decision("run-1", "carol", decision::APPROVED))
        .unwrap_err();
    assert!(
        matches!(
            &late,
            StoreError::Refused {
                reason: Refusal::NotAwaitingApproval
            }
        ),
        "{late:?}"
    );
    for refused in [&own, &twice, &late] {
        assert_eq!(refused.kind(), StoreErrorKind::Refused, "{refused}");
    }

    let missing = writer
        .insert_approval_decision(&decision("run-9", "bob", decision::APPROVED))
        .unwrap_err();
    assert!(matches!(&missing, StoreError::NotFound(_)), "{missing:?}");
    assert_eq!(missing.kind(), StoreErrorKind::NotFound);
}

#[test]
fn consume_and_break_glass_stamp_the_request() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();
    writer.consume_approval("run-1", 30).unwrap();
    writer
        .mark_break_glass("run-1", "admin", "prod down")
        .unwrap();

    let reader = store.read_only().unwrap();
    let req = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(req["consumed_at_ns"], serde_json::json!(30));
    assert_eq!(req["break_glass"], serde_json::json!(true));
    assert_eq!(req["break_glass_by"], serde_json::json!("admin"));
    assert_eq!(
        req["break_glass_justification"],
        serde_json::json!("prod down")
    );
}

#[test]
fn expired_pending_lists_only_stale_gated_runs() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .register_definition(&RegisteredDefinition {
            id: "reg-1".into(),
            name: "exp".into(),
            definition_toon: "title: exp".into(),
            content_hash: "h".into(),
            registered_at_ns: 1,
            registered_by: None,
        })
        .unwrap();
    for (id, expires) in [("run-stale", 20_i64), ("run-fresh", 100)] {
        writer
            .insert_run(&NewRun {
                id: id.into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 10,
                actor: Some("alice".into()),
            })
            .unwrap();
        writer
            .set_run_state(id, run_state::PENDING_APPROVAL)
            .unwrap();
        let mut req = request(id);
        req.expires_at_ns = expires;
        writer.insert_approval_request(&req).unwrap();
    }

    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.expired_pending_approvals(50).unwrap(),
        ["run-stale".to_string()]
    );
    assert_eq!(reader.approvals_queue().unwrap().len(), 2);
    assert_eq!(reader.approvals_list(10).unwrap().len(), 2);
}

#[test]
fn audit_chain_verifies_and_detects_tampering() {
    let d = tempfile::TempDir::new().unwrap();
    let db = d.path().join("kronika.duckdb");
    {
        let store = Store::open(&db).unwrap();
        let writer = store.writer().unwrap();
        writer
            .register_definition(&RegisteredDefinition {
                id: "reg-1".into(),
                name: "exp".into(),
                definition_toon: "title: exp".into(),
                content_hash: "h".into(),
                registered_at_ns: 1,
                registered_by: None,
            })
            .unwrap();
        writer
            .insert_run(&NewRun {
                id: "run-1".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 10,
                actor: Some("alice".into()),
            })
            .unwrap();
        writer
            .set_run_state("run-1", run_state::VALIDATING)
            .unwrap();
        writer.mark_run_started("run-1", None).unwrap();

        let reader = store.read_only().unwrap();
        assert!(reader.verify_run_audit_chain("run-1").unwrap());
        let trail = reader.run_audit_trail("run-1").unwrap();
        // Every v7 row carries a chain link; links chain pairwise.
        for w in trail.windows(2) {
            assert_eq!(w[0]["new_hash"], w[1]["prev_hash"]);
        }
    }
    // Tamper with the trail behind the store's back (single-writer lock
    // released by dropping the store above).
    {
        let conn = duckdb::Connection::open(&db).unwrap();
        conn.execute(
            "UPDATE run_audit SET detail = 'forged' WHERE run_id = 'run-1' AND event = 'enqueued'",
            [],
        )
        .unwrap();
    }
    let store = Store::open(&db).unwrap();
    let reader = store.read_only().unwrap();
    assert!(!reader.verify_run_audit_chain("run-1").unwrap());
}

#[test]
fn stale_decisions_cannot_change_dispatched_governance() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .insert_gated_run(
            &NewRun {
                id: "run-race".into(),
                registry_id: "registry-race".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: Some("alice".into()),
            },
            &request("run-race"),
            None,
        )
        .unwrap();
    writer.set_run_state("run-race", run_state::QUEUED).unwrap();
    writer
        .set_run_state("run-race", run_state::RUNNING)
        .unwrap();
    for choice in [decision::APPROVED, decision::REJECTED] {
        let error = writer
            .insert_pending_approval_decision(&decision("run-race", "bob", choice))
            .unwrap_err();
        assert!(
            error.to_string().contains("not awaiting approval"),
            "{error}"
        );
    }
    assert!(writer
        .mark_pending_break_glass("run-race", "admin", "late override")
        .is_err());
    let reader = store.read_only().unwrap();
    assert!(reader.approval_decisions("run-race").unwrap().is_empty());
    assert_eq!(
        reader.approval_request("run-race").unwrap().unwrap()["break_glass"],
        false
    );
    assert_eq!(
        reader.run_get("run-race").unwrap().unwrap()["state"],
        run_state::RUNNING
    );
}

/// A gated run of alice that waits, with the tool `a` bound under `pin-1`.
fn waiting(writer: &tumult_lake::Writer, run_id: &str) {
    let run = tumult_lake::NewRun {
        id: run_id.into(),
        registry_id: "reg-1".into(),
        params_json: None,
        queued_at_ns: 1,
        actor: Some("alice".into()),
    };
    let request = ApprovalRequest {
        pin_hash: "pin-1".into(),
        tools: Some(params_map(&[("a", "1")])),
        ..request(run_id)
    };
    let context = r#"{"env":"dev","target":null,"execution_hash":"hash-1"}"#;
    writer
        .insert_gated_run_with_context(&run, &request, None, Some(context))
        .unwrap();
}

fn rebinding(run_id: &str, old_pin: &str) -> NewBinding {
    NewBinding {
        run_id: run_id.into(),
        old_pin: old_pin.into(),
        pin_hash: "pin-2".into(),
        tools: params_map(&[("a", "2")]),
        tier: "T3".into(),
        execution_hash: "hash-2".into(),
        event: "approval_voided",
        detail: "the tool a changed".into(),
        actor: None,
    }
}

#[test]
fn a_pin_covers_the_tools_and_one_without_tools_is_the_pin_of_an_older_version() {
    let (params, one, two) = (
        params_map(&[]),
        params_map(&[("a", "1")]),
        params_map(&[("a", "2")]),
    );
    let pin = |tools| {
        approval_pin(&CanonicalPin {
            definition_toon: "title: x",
            params: &params,
            env: "dev",
            target: None,
            tools,
        })
    };

    // The SHA-256 of the text a build before schema v36 pinned:
    // {"definition_toon":"title: x","params":{},"env":"dev","target":null}
    assert_eq!(
        pin(None),
        "4681b37229ea6ccff8930ab730a9111d800b45cf4f22ae477e033a40d4bc22e0"
    );
    assert_ne!(pin(Some(&one)), pin(Some(&two)));
    assert_ne!(pin(None), pin(Some(&params)));
}

#[test]
fn a_run_bound_again_loses_its_approval_and_waits_and_the_same_person_may_approve_it() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let approve = || writer.insert_pending_approval_decision(&decision("run-1", "bob", "approved"));
    approve().unwrap();
    writer.set_run_state("run-1", "queued").unwrap();
    writer.claim_run("run-1").unwrap();
    // As on a request that was stored before runs had a fingerprint.
    writer
        .execute("DELETE FROM run_execution_pins", [])
        .unwrap();
    assert_eq!(writer.require_pin("run-1", "pin-1").map_err(|_| ()), Ok(()));

    writer.bind_again(&rebinding("run-1", "pin-1")).unwrap();

    assert!(writer.require_pin("run-1", "pin-1").is_err());
    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.run_get("run-1").unwrap().unwrap()["state"],
        "pending_approval"
    );
    let request = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(request["pin_hash"], "pin-2");
    assert_eq!(request["tools"], serde_json::json!({"a": "2"}));
    assert_eq!(request["tier"], "T3");
    assert_eq!(request["expires_at_ns"], 20, "the time to approve stays");
    let decisions = reader.approval_decisions("run-1").unwrap();
    assert_eq!(decisions[0]["decision"], decision::VOIDED);
    assert_eq!(
        reader.run_execution_hash("run-1").unwrap().as_deref(),
        Some("hash-2")
    );
    assert_eq!(reader.approvals_queue().unwrap()[0]["approved_count"], 0);
    assert_eq!(reader.run_people("run-1").unwrap().approved_by, None);
    assert!(reader.verify_run_audit_chain("run-1").unwrap());

    approve().unwrap();
    let people = store.read_only().unwrap().run_people("run-1").unwrap();
    assert_eq!(people.requested_by.as_deref(), Some("alice"));
    assert_eq!(people.approved_by.as_deref(), Some("bob"));
}

#[test]
fn a_break_glass_start_is_void_too_when_the_run_is_bound_again() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let approve = decision("run-1", "bob", "approved");
    writer.insert_pending_approval_decision(&approve).unwrap();
    writer
        .mark_pending_break_glass("run-1", "root", "orders are down")
        .unwrap();
    let people = |store: &Store| store.read_only().unwrap().run_people("run-1").unwrap();
    assert_eq!(people(&store).break_glass_by.as_deref(), Some("root"));
    assert_eq!(people(&store).approved_by, None, "the glass was broken");

    writer.bind_again(&rebinding("run-1", "pin-1")).unwrap();

    let request = store.read_only().unwrap().approval_request("run-1");
    let request = request.unwrap().unwrap();
    assert_eq!(request["break_glass"], false, "{request}");
    assert!(request["break_glass_justification"].is_null(), "{request}");
    assert_eq!(people(&store).break_glass_by, None);
}

/// Nothing of a run that started, or whose request was bound anew by some
/// one else, changes.
#[test]
fn a_run_that_moved_on_is_not_bound_again() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    writer
        .insert_pending_approval_decision(&decision("run-1", "bob", "approved"))
        .unwrap();
    let refused = |new: &NewBinding| {
        let error = writer.bind_again(new).unwrap_err();
        assert!(
            matches!(&error, StoreError::TransitionRefused { run_id } if run_id == "run-1"),
            "{error:?}"
        );
    };

    refused(&rebinding("run-1", "pin-0"));
    writer.set_run_state("run-1", "queued").unwrap();
    writer.claim_run("run-1").unwrap();
    writer.mark_run_started("run-1", None).unwrap();
    refused(&rebinding("run-1", "pin-1"));

    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.approval_decisions("run-1").unwrap()[0]["decision"],
        "approved"
    );
    assert_eq!(
        reader.run_get("run-1").unwrap().unwrap()["state"],
        "running"
    );
}

#[test]
fn a_request_of_an_older_version_gets_its_tools_once() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();
    let tools = params_map(&[("a", "1")]);

    assert!(writer.bind_tools("run-1", "other", "p", &tools).is_err());
    writer
        .bind_tools("run-1", "abc123", "pin-2", &tools)
        .unwrap();
    let again = writer.bind_tools("run-1", "pin-2", "pin-3", &tools);

    assert!(again.is_err(), "the tools are bound");
    let request = store.read_only().unwrap().approval_request("run-1");
    let request = request.unwrap().unwrap();
    assert_eq!(request["pin_hash"], "pin-2");
    assert_eq!(request["tools"], serde_json::json!({"a": "1"}));
}

#[test]
fn a_run_that_needs_no_approval_names_only_who_asked() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .insert_run(&tumult_lake::NewRun {
            id: "run-0".into(),
            registry_id: "reg-1".into(),
            params_json: None,
            queued_at_ns: 1,
            actor: Some("olga".into()),
        })
        .unwrap();
    writer.request_run_stop("run-0", Some("root")).unwrap();

    let people = store.read_only().unwrap().run_people("run-0").unwrap();

    assert_eq!(people.requested_by.as_deref(), Some("olga"));
    assert_eq!((people.approved_by, people.break_glass_by), (None, None));
}
