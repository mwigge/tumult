//! The lists of states the transitions of a run read. Each list is a set
//! of `run_state`, and each test drives one transition on a real lake from
//! every state a run can be in. A list that changes shows here.

#![cfg(feature = "duckdb")]

use tumult_lake::{run_state, NewRun, RegisteredDefinition, Store, StoreError, Writer};

/// Every state a run can be in.
const ALL: [&str; 13] = [
    run_state::QUEUED,
    run_state::VALIDATING,
    run_state::RUNNING,
    run_state::STOPPING,
    run_state::PASSED,
    run_state::DEVIATED,
    run_state::FAILED,
    run_state::ABORTED,
    run_state::ORPHANED,
    run_state::ROLLBACK_PENDING,
    run_state::PENDING_APPROVAL,
    run_state::REJECTED,
    run_state::EXPIRED,
];

/// The states from which `transition` moves a run. On a fresh lake, one
/// run waits in each state, with the one event of its enqueue in its audit
/// trail. A run moved when the transition added an event. A transition it
/// refuses adds none.
fn moved_from(transition: impl Fn(&Writer, &str) -> Result<(), StoreError>) -> Vec<&'static str> {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    let writer = store.writer().unwrap();
    writer
        .register_definition(&RegisteredDefinition {
            id: "reg-1".into(),
            name: "drill".into(),
            definition_toon: "title: drill".into(),
            content_hash: "hash-1".into(),
            registered_at_ns: 1,
            registered_by: None,
        })
        .unwrap();
    for state in ALL {
        writer
            .insert_run(&NewRun {
                id: state.into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .unwrap();
        writer
            .execute("UPDATE runs SET state = ? WHERE id = ?", [state, state])
            .unwrap();
    }
    let refused: Vec<bool> = ALL
        .iter()
        .map(|state| transition(&writer, state).is_err())
        .collect();

    let reader = store.read_only().unwrap();
    ALL.into_iter()
        .zip(refused)
        .filter(|(state, refused)| {
            let moved = reader.run_audit_trail(state).unwrap().len() > 1;
            assert!(!(*refused && moved), "{state}");
            moved
        })
        .map(|(state, _)| state)
        .collect()
}

/// The states of [`ALL`] that `keep` keeps.
fn states(keep: impl Fn(&str) -> bool) -> Vec<&'static str> {
    ALL.into_iter().filter(|state| keep(state)).collect()
}

#[test]
fn a_change_of_state_moves_a_run_from_every_state_but_a_terminal_one() {
    assert_eq!(
        run_state::TERMINAL,
        ["passed", "deviated", "failed", "aborted", "rejected", "expired"]
    );

    let moved = moved_from(|w, id| w.set_run_state(id, run_state::STOPPING));

    assert_eq!(moved, states(|s| !run_state::TERMINAL.contains(&s)));
}

#[test]
fn a_start_moves_a_run_only_from_the_states_it_starts_from() {
    assert_eq!(run_state::STARTABLE, ["queued", "validating"]);

    let moved = moved_from(|w, id| w.mark_run_started(id, None));

    assert_eq!(moved, run_state::STARTABLE);
}

#[test]
fn a_stop_request_moves_a_run_only_from_the_states_it_stops_from() {
    assert_eq!(
        run_state::STOPPABLE,
        [
            "queued",
            "validating",
            "running",
            "stopping",
            "pending_approval"
        ]
    );

    let moved = moved_from(|w, id| w.request_run_stop(id, None));

    assert_eq!(moved, run_state::STOPPABLE);
}

#[test]
fn a_failure_moves_a_run_only_from_the_states_it_fails_from() {
    assert_eq!(
        run_state::FAILABLE,
        ["queued", "validating", "running", "stopping"]
    );

    let moved = moved_from(|w, id| w.fail_run(id, "the daemon failed"));

    assert_eq!(moved, run_state::FAILABLE);
}
