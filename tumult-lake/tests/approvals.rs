//! Approval storage tests (moved out of `src/approvals.rs`): canonical pin
//! hashing, request/decision round-trips, decision guards, consume and
//! break-glass stamps, expiry listing, and the run-audit hash chain.

#![cfg(feature = "duckdb")]

use std::collections::BTreeMap;

use tumult_lake::approvals::{
    approval_pin, decision, ApprovalDecision, ApprovalRequest, BoundTo, CanonicalPin, NewBinding,
    Release,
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
        outside_production: false,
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

/// The writer checks the word of the daemon once more with what it knows.
#[test]
fn the_requester_decides_only_when_the_daemon_and_the_stored_environment_allow_it() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    for (n, (env, daemon_says, allowed)) in [
        ("dev", true, true),
        ("dev", false, false),
        ("prod", true, false),
        ("devprod", true, false),
        ("", true, false),
    ]
    .into_iter()
    .enumerate()
    {
        let run_id = format!("run-{n}");
        writer
            .insert_approval_request(&ApprovalRequest {
                env: env.into(),
                requested_by: "alice".into(),
                ..request(&run_id)
            })
            .unwrap();
        for choice in [decision::APPROVED, decision::REJECTED] {
            let own = ApprovalDecision {
                outside_production: daemon_says,
                ..decision(&run_id, "alice", choice)
            };
            let decided = writer.insert_approval_decision(&own);
            // A second decision of one person is refused as such.
            let refused = matches!(
                decided,
                Err(StoreError::Refused {
                    reason: Refusal::SelfApproval { .. }
                })
            );
            assert_eq!(!refused, allowed, "{env:?} {daemon_says} {choice}");
        }
    }
}

#[test]
fn self_approval_and_duplicate_decision_are_rejected() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();

    let err = writer
        .insert_approval_decision(&decision("run-1", "alice", decision::APPROVED))
        .unwrap_err();
    assert!(
        err.to_string().contains("another person has to approve it"),
        "{err}"
    );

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
    let queue = reader.approvals_queue().unwrap();
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0]["run_id"], "run-stale");
    assert!(queue[0].get("run_id_1").is_none(), "{}", queue[0]);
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
        old: BoundTo {
            pin: old_pin.into(),
            binding: 1,
        },
        by_the_worker: true,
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

    writer.bind_again(&rebinding("run-1", "pin-1")).unwrap();

    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.run_get("run-1").unwrap().unwrap()["state"],
        "pending_approval"
    );
    let request = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(request["pin_hash"], "pin-2");
    assert_eq!(request["binding"], 2, "the binding goes up");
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

    for (pin, binding) in [("pin-0", 1), ("pin-1", 2)] {
        let error = writer
            .bind_again(&NewBinding {
                old: BoundTo {
                    pin: pin.into(),
                    binding,
                },
                ..rebinding("run-1", "pin-1")
            })
            .unwrap_err();
        assert!(is_bound_again(&error), "{error:?}");
    }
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

/// A release of `run_id` by someone who read `pin` with the number
/// `binding`.
fn release(run_id: &str, pin: &str, binding: i64) -> Release {
    Release {
        run_id: run_id.into(),
        shown: BoundTo {
            pin: pin.into(),
            binding,
        },
        missing_tools: None,
        files: None,
        held: false,
        detail: Some("read it".into()),
        actor: Some("bob".into()),
    }
}

/// The decision of `approver` on `run_id`, in the time of its request.
fn approval(run_id: &str, approver: &str) -> ApprovalDecision {
    decision(run_id, approver, decision::APPROVED)
}

/// A secret keeps the pin, so only the number tells the two bindings apart.
fn same_pin(run_id: &str) -> NewBinding {
    NewBinding {
        pin_hash: "pin-1".into(),
        ..rebinding(run_id, "pin-1")
    }
}

#[test]
fn a_release_is_stored_only_for_the_binding_that_was_read() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    writer.bind_again(&same_pin("run-1")).unwrap();
    let approve = |release: &Release| writer.approve_as_read(&approval("run-1", "bob"), release);
    let glass = |release: &Release| writer.break_glass_as_read("root", "it is down", release);

    for old in [release("run-1", "pin-1", 1), release("run-1", "pin-0", 2)] {
        for refused in [approve(&old), glass(&old)] {
            assert!(
                matches!(
                    refused,
                    Err(StoreError::Refused {
                        reason: Refusal::BoundAgain
                    })
                ),
                "{refused:?}"
            );
        }
    }
    let reader = store.read_only().unwrap();
    assert!(reader.approval_decisions("run-1").unwrap().is_empty());
    let request = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(request["break_glass"], false);

    approve(&release("run-1", "pin-1", 2)).unwrap();
    // The same person may start it again, while the queue was full.
    approve(&release("run-1", "pin-1", 2)).unwrap();
    let reader = store.read_only().unwrap();
    assert_eq!(reader.approval_decisions("run-1").unwrap().len(), 1);
    assert!(reader.verify_run_audit_chain("run-1").unwrap());
}

/// The replay of a race: the approval is stored, a changed secret binds the
/// request again under the same pin, and the first dispatch goes on.
#[test]
fn a_run_starts_only_under_an_approval_that_stands_for_its_binding() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    let in_time = |writer: &tumult_lake::Writer| {
        writer
            .execute(
                "UPDATE approval_requests SET expires_at_ns = 9223372036854775807",
                [],
            )
            .unwrap();
    };
    waiting(&writer, "run-1");
    in_time(&writer);
    let shown = |binding| BoundTo {
        pin: "pin-1".into(),
        binding,
    };
    let start = |binding| writer.begin_run_execution("run-1", "{}", Some(&shown(binding)), None);
    let queue = || {
        writer.set_run_state("run-1", "queued").unwrap();
        writer.claim_run("run-1").unwrap();
    };
    writer
        .approve_as_read(&approval("run-1", "bob"), &release("run-1", "pin-1", 1))
        .unwrap();
    writer.bind_again(&same_pin("run-1")).unwrap();
    queue();

    assert!(start(1).is_err(), "the binding of before");
    assert!(start(2).is_err(), "its approval is void");

    writer
        .insert_approval_decision(&approval("run-1", "bob"))
        .unwrap();
    start(2).unwrap();
    let run = store
        .read_only()
        .unwrap()
        .run_get("run-1")
        .unwrap()
        .unwrap();
    assert_eq!(run["state"], "running");
}

#[test]
fn the_glass_is_not_broken_where_an_approval_stands() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let glass = || writer.break_glass_as_read("root", "it is down", &release("run-1", "pin-1", 1));
    writer
        .approve_as_read(&approval("run-1", "bob"), &release("run-1", "pin-1", 1))
        .unwrap();
    let ends = |at: i64| {
        let sql = format!("UPDATE approval_requests SET expires_at_ns = {at}");
        writer.execute(&sql, []).unwrap();
    };

    ends(i64::MAX);
    let refused = glass().unwrap_err();
    assert!(
        matches!(&refused, StoreError::Refused { reason: Refusal::ApprovalStands { run_id } } if run_id == "run-1"),
        "{refused:?}"
    );
    // A rule holds the run, so the approval does not start it.
    let held = Release {
        held: true,
        ..release("run-1", "pin-1", 1)
    };
    writer
        .break_glass_as_read("root", "it is down", &held)
        .unwrap();
    glass().unwrap_err();
    // An approval that ran out starts nothing any more.
    ends(20);
    glass().unwrap();
    let people = store.read_only().unwrap().run_people("run-1").unwrap();
    assert_eq!(people.break_glass_by.as_deref(), Some("root"));
}

#[test]
fn a_rejected_run_names_no_approver() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    writer
        .approve_as_read(&approval("run-1", "bob"), &release("run-1", "pin-1", 1))
        .unwrap();
    writer
        .insert_pending_approval_decision(&decision("run-1", "carol", decision::REJECTED))
        .unwrap();

    let people = store.read_only().unwrap().run_people("run-1").unwrap();

    assert_eq!(people.approved_by, None);
    assert_eq!(people.requested_by.as_deref(), Some("alice"));
}

#[test]
fn a_request_of_an_older_version_gets_its_tools_with_its_approval() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    writer
        .execute("UPDATE approval_requests SET tools = NULL", [])
        .unwrap();
    let tools = params_map(&[("a", "1")]);
    let with_tools = Release {
        missing_tools: Some(("pin-2".into(), tools)),
        ..release("run-1", "pin-1", 1)
    };

    writer
        .approve_as_read(&approval("run-1", "bob"), &with_tools)
        .unwrap();

    let request = store.read_only().unwrap().approval_request("run-1");
    let request = request.unwrap().unwrap();
    assert_eq!(request["pin_hash"], "pin-2");
    assert_eq!(request["binding"], 2);
    assert_eq!(request["tools"], serde_json::json!({"a": "1"}));
}

#[test]
fn a_rollback_with_other_tools_than_the_approved_ones_is_in_the_audit_trail() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let note = |tools: &[(&str, &str)]| {
        writer
            .note_tools_of_rollback("run-1", &params_map(tools))
            .unwrap();
        let trail = store.read_only().unwrap().run_audit_trail("run-1").unwrap();
        trail
            .iter()
            .filter(|row| row["event"] == "rollback_tools_changed")
            .map(|row| row["detail"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };

    assert!(note(&[("a", "1")]).is_empty(), "as approved");
    assert!(note(&[]).is_empty(), "a tool of the method only");
    assert_eq!(
        note(&[("a", "2"), ("b", "1")]),
        ["the rollback uses the tools of now; not as approved: a, b"]
    );
}

/// The daemon stores the id of the evidence before the first step, so a
/// journal someone sends with it is refused in every state of the run.
#[test]
fn a_journal_with_the_id_of_a_run_of_the_daemon_is_refused_and_the_own_one_takes_its_place() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    writer.set_run_state("run-1", "queued").unwrap();
    writer.claim_run("run-1").unwrap();
    writer
        .begin_run_execution("run-1", "{}", None, Some("exp-1"))
        .unwrap();
    let journal = |title: &str| {
        let mut journal = tumult_lake::duckdb_store::sample_journal(
            "exp-1",
            tumult_core::types::ExperimentStatus::Completed,
        );
        journal.experiment_title = title.into();
        journal
    };
    let import = || writer.import_journal(&journal("forged"), None);
    let refused = |result: Result<bool, StoreError>| {
        assert!(
            matches!(
                &result,
                Err(StoreError::Refused { reason: Refusal::RunOfTheDaemon { experiment_id } })
                    if experiment_id == "exp-1"
            ),
            "{result:?}"
        );
    };
    refused(import());

    // A row that came in some other way gives way to the one of the daemon.
    assert!(writer.ingest_journal(&journal("forged"), None).unwrap());
    let steps = |store: &Store| {
        let reader = store.read_only().unwrap();
        let sql = "SELECT (SELECT title FROM experiments) AS title, \
                   (SELECT count(*) FROM activity_results) AS steps";
        reader.query_json_rows(sql).unwrap()[0].clone()
    };
    let before = steps(&store);
    assert!(writer.store_own_journal(&journal("own"), None).unwrap());
    let after = steps(&store);
    assert_eq!(after["title"], "own");
    assert_eq!(after["steps"], before["steps"], "no step is there twice");
    writer
        .finish_run("run-1", "passed", Some("exp-1"), None, None)
        .unwrap();
    refused(import());

    let mut other = journal("other");
    other.experiment_id = "exp-2".into();
    assert!(!writer.store_own_journal(&other, None).unwrap());
    assert!(!writer.import_journal(&other, None).unwrap(), "known");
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

#[test]
fn a_request_that_waits_from_an_older_lake_is_bound_for_the_first_time() {
    let (dir, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    for sql in [
        "ALTER TABLE approval_requests DROP COLUMN tools",
        "ALTER TABLE approval_requests DROP COLUMN binding",
        "UPDATE schema_meta SET value = 35 WHERE key = 'version'",
        "DELETE FROM schema_ledger WHERE step >= 36",
    ] {
        writer.execute(sql, []).unwrap();
    }
    drop((writer, store));

    let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
    let request = store.read_only().unwrap().approval_request("run-1");
    let request = request.unwrap().unwrap();

    assert_eq!(request["binding"], 1);
    assert!(request["tools"].is_null());
}

fn is_bound_again(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::Refused {
            reason: Refusal::BoundAgain
        }
    )
}

/// Another admin released the run after this one read it: it is queued, and
/// only the worker that takes it may bind it again.
#[test]
fn a_person_binds_only_a_run_that_still_waits() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let late = NewBinding {
        by_the_worker: false,
        ..rebinding("run-1", "pin-1")
    };
    writer.set_run_state("run-1", "queued").unwrap();

    let error = writer.bind_again(&late).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::Refused {
                reason: Refusal::NotAwaitingApproval
            }
        ),
        "{error:?}"
    );
    let request = store.read_only().unwrap().approval_request("run-1");
    assert_eq!(request.unwrap().unwrap()["binding"], 1);
    writer.bind_again(&rebinding("run-1", "pin-1")).unwrap();
}

#[test]
fn the_audit_detail_of_a_new_binding_gives_the_reason_and_both_pins() {
    let new = rebinding("run-1", "pin-1");
    assert_eq!(
        new.voided_for("the entry expired"),
        format!(
            "the entry expired: pin pin-1 is void, the request binds pin {}",
            new.pin_hash
        )
    );
}

/// The number is compared where the state is written: a run that was bound
/// again after its release was read stays waiting.
#[test]
fn a_run_is_queued_only_as_it_was_released() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let released = |pin: &str, binding| BoundTo {
        pin: pin.into(),
        binding,
    };
    for other in [released("pin-1", 2), released("pin-2", 1)] {
        let error = writer.queue_as_released("run-1", &other).unwrap_err();
        assert!(is_bound_again(&error), "{error:?}");
    }
    let state = || {
        let run = store.read_only().unwrap().run_get("run-1");
        run.unwrap().unwrap()["state"].clone()
    };
    assert_eq!(state(), "pending_approval");

    writer
        .queue_as_released("run-1", &released("pin-1", 1))
        .unwrap();

    assert_eq!(state(), "queued");
    let trail = store.read_only().unwrap().run_audit_trail("run-1").unwrap();
    let queued = trail.iter().filter(|e| e["event"] == "dispatch_queued");
    assert_eq!(queued.count(), 1);
    let error = writer
        .queue_as_released("run-1", &released("pin-1", 1))
        .unwrap_err();
    assert!(
        matches!(error, StoreError::TransitionRefused { .. }),
        "{error:?}"
    );
}

#[test]
fn files_are_bound_again_only_while_the_glass_is_broken() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let files = NewBinding {
        event: "request_changed",
        detail: "the file of the argument 'x' changed".into(),
        ..rebinding("run-1", "pin-1")
    };
    writer
        .execute(
            "UPDATE runs SET state = 'validating' WHERE id = 'run-1'",
            [],
        )
        .unwrap();
    assert!(is_bound_again(
        &writer.bind_files_again(&files).unwrap_err()
    ));
    writer
        .execute(
            "UPDATE runs SET state = 'pending_approval' WHERE id = 'run-1'",
            [],
        )
        .unwrap();
    let glass = Release {
        files: Some(files.clone()),
        ..release("run-1", "pin-1", 1)
    };

    writer
        .break_glass_as_read("root", "it is down", &glass)
        .unwrap();
    let later = NewBinding {
        old: BoundTo {
            pin: "pin-2".into(),
            binding: 2,
        },
        pin_hash: "pin-3".into(),
        ..files
    };
    // The worker has the run in its hands, or a stop came before it.
    for state in ["pending_approval", "queued", "aborted"] {
        writer
            .execute("UPDATE runs SET state = ? WHERE id = 'run-1'", [state])
            .unwrap();
        let error = writer.bind_files_again(&later).unwrap_err();
        assert!(
            matches!(error, StoreError::TransitionRefused { .. }),
            "{state}: {error:?}"
        );
    }
    writer
        .execute(
            "UPDATE runs SET state = 'validating' WHERE id = 'run-1'",
            [],
        )
        .unwrap();
    writer.bind_files_again(&later).unwrap();

    assert_eq!(
        later.bound(),
        BoundTo {
            pin: "pin-3".into(),
            binding: 3
        }
    );
    let reader = store.read_only().unwrap();
    let request = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(request["pin_hash"], "pin-3");
    assert_eq!(request["binding"], 3);
    assert_eq!(request["break_glass"], true);
    let trail = reader.run_audit_trail("run-1").unwrap();
    let events: Vec<&str> = trail
        .iter()
        .filter_map(|row| row["event"].as_str())
        .collect();
    let end = ["overridden", "files_bound_again", "files_bound_again"];
    assert_eq!(events[events.len() - 3..], end);
}

#[test]
fn an_approval_stands_from_the_decision_to_the_end_of_its_request() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    waiting(&writer, "run-1");
    let stands = |at: i64| {
        let reader = store.read_only().unwrap();
        reader.approval_stands("run-1", at).unwrap()
    };
    assert!(!stands(20), "no one approved it");
    writer
        .insert_approval_decision(&approval("run-1", "bob"))
        .unwrap();
    assert!(stands(20));
    assert!(!stands(21));
}

/// The list for the reports names the one whose approval counts, and no one
/// for a request that nobody approved.
#[test]
fn the_list_of_requests_names_who_approved_each() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    for run_id in ["run-1", "run-2"] {
        writer.insert_approval_request(&request(run_id)).unwrap();
    }
    writer
        .insert_approval_decision(&decision("run-1", "bob", decision::APPROVED))
        .unwrap();
    writer
        .insert_approval_decision(&decision("run-2", "carol", decision::REJECTED))
        .unwrap();

    let listed = store.read_only().unwrap().approvals_list(10).unwrap();

    let approved_by = |run_id: &str| {
        let row = listed.iter().find(|row| row["run_id"] == run_id).unwrap();
        row["approved_by"].clone()
    };
    assert_eq!(listed.len(), 2);
    assert_eq!(approved_by("run-1"), "bob");
    assert_eq!(approved_by("run-2"), serde_json::Value::Null);
}

/// `synthetic` asked while sign-in was off: nobody knows who that was, so in
/// production no approval is one of another person. A rejection is.
#[test]
fn an_approval_of_a_run_nobody_known_asked_for_is_refused_in_production() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    for (run_id, outside, choice, taken) in [
        ("run-1", false, decision::APPROVED, false),
        ("run-2", true, decision::APPROVED, true),
        ("run-3", false, decision::REJECTED, true),
    ] {
        writer
            .insert_approval_request(&ApprovalRequest {
                requested_by: "synthetic".into(),
                ..request(run_id)
            })
            .unwrap();
        let by_root = ApprovalDecision {
            outside_production: outside,
            ..decision(run_id, "root", choice)
        };
        let decided = writer.insert_approval_decision(&by_root);
        assert_eq!(decided.is_ok(), taken, "{run_id}: {decided:?}");
    }
}

/// The requester approved once more after another person: that person is the
/// one the evidence names.
#[test]
fn another_person_who_approved_is_named_before_the_requester() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.insert_approval_request(&request("run-1")).unwrap();
    for (at, approver) in [(15, "bob"), (16, "alice")] {
        let own = ApprovalDecision {
            outside_production: true,
            decided_at_ns: at,
            ..decision("run-1", approver, decision::APPROVED)
        };
        writer.insert_approval_decision(&own).unwrap();
    }

    let reader = store.read_only().unwrap();

    let people = reader.run_people("run-1").unwrap();
    assert_eq!(people.approved_by.as_deref(), Some("bob"));
    assert_eq!(reader.approvals_list(1).unwrap()[0]["approved_by"], "bob");
}

/// A run of an allowed test has no approval request. Its people name who
/// asked, and who allowed the test in place of an approver.
#[test]
fn a_run_of_an_allowed_test_keeps_why_nobody_approved_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = tumult_lake::Store::open(&dir.path().join("lake.duckdb")).unwrap();
    let writer = store.writer().unwrap();
    let add = |id: &str, env: &str, started_at_ns: Option<i64>, allowed: Option<&str>| {
        let run = tumult_lake::NewRun {
            id: id.into(),
            registry_id: "reg-1".into(),
            params_json: None,
            queued_at_ns: 1,
            actor: Some("olga".into()),
        };
        let context = serde_json::json!({ "env": env }).to_string();
        writer
            .insert_allowed_run(&run, Some(&context), None, allowed)
            .unwrap();
        if let Some(at) = started_at_ns {
            writer
                .execute(
                    "UPDATE runs SET started_at_ns = ? WHERE id = ?",
                    [at.to_string(), id.to_string()],
                )
                .unwrap();
        }
    };
    let why = "root allowed this test in dev";
    add("early", "dev", Some(10), Some(why));
    add("late", "dev", Some(30), Some(why));
    add("lab", "lab", Some(20), Some(why));
    add("queued", "dev", None, Some(why));
    add("trusted", "dev", Some(20), None);

    let reader = store.read_only().unwrap();
    let people = reader.run_people("early").unwrap();
    assert_eq!(people.requested_by.as_deref(), Some("olga"));
    assert_eq!(people.allowed.as_deref(), Some(why));
    assert_eq!(people.approved_by, None);
    assert_eq!(reader.run_people("trusted").unwrap().allowed, None);

    let listed = |limit, envs: &[&str], period| -> Vec<String> {
        let envs: Vec<String> = envs.iter().map(|env| (*env).to_string()).collect();
        let runs = reader.allowed_runs(limit, &envs, period).unwrap();
        assert!(runs.iter().all(|run| run["allowed"] == why), "{runs:?}");
        let id = |run: &serde_json::Value| run["run_id"].as_str().unwrap().to_string();
        runs.iter().map(id).collect()
    };
    let always = (i64::MIN, i64::MAX);
    assert_eq!(listed(9, &[], always), ["late", "lab", "early"]);
    assert_eq!(listed(1, &[], always), ["late"]);
    assert_eq!(listed(9, &["dev"], always), ["late", "early"]);
    assert_eq!(listed(9, &["dev", "lab"], (20, 30)), ["late", "lab"]);
    assert_eq!(listed(9, &["prod"], always), Vec::<String>::new());
}
