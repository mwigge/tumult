//! Daemon-run storage tests (moved out of `src/runs.rs`): registry
//! round-trips, the run state machine with its audit trail, active-run
//! reconciliation joins, and the v4 → v5 index-free migration.

#![cfg(feature = "duckdb")]

use tumult_lake::{
    rollback_status, run_state, NewRun, RegisteredDefinition, Store, CURRENT_SCHEMA_VERSION,
};

fn fixture() -> (tempfile::TempDir, Store) {
    let d = tempfile::TempDir::new().unwrap();
    let store = Store::open(&d.path().join("kronika.duckdb")).unwrap();
    (d, store)
}

fn def(id: &str, hash: &str) -> RegisteredDefinition {
    RegisteredDefinition {
        id: id.into(),
        name: "latency drill".into(),
        definition_toon: "title: latency drill".into(),
        content_hash: hash.into(),
        registered_at_ns: 1,
        registered_by: Some("test".into()),
    }
}

#[test]
fn registry_roundtrip_and_hash_dedup_lookup() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.register_definition(&def("reg-1", "hash-1")).unwrap();

    let reader = store.read_only().unwrap();
    let by_id = reader.registry_definition("reg-1").unwrap().unwrap();
    assert_eq!(by_id.definition_toon, "title: latency drill");
    let by_hash = reader.registry_by_hash("hash-1").unwrap().unwrap();
    assert_eq!(by_hash.id, "reg-1");
    assert!(reader.registry_by_hash("nope").unwrap().is_none());
}

#[test]
fn run_state_machine_and_audit_trail() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.register_definition(&def("reg-1", "hash-1")).unwrap();
    writer
        .insert_run(&NewRun {
            id: "run-1".into(),
            registry_id: "reg-1".into(),
            params_json: Some(r#"{"env":"staging"}"#.into()),
            queued_at_ns: 10,
            actor: Some("alice".into()),
        })
        .unwrap();
    writer
        .set_run_state("run-1", run_state::VALIDATING)
        .unwrap();
    writer.mark_run_started("run-1", None).unwrap();
    writer
        .set_run_state_with(
            "run-1",
            run_state::STOPPING,
            Some("stop_requested"),
            None,
            Some("alice"),
        )
        .unwrap();
    writer
        .finish_run(
            "run-1",
            run_state::ABORTED,
            Some("exp-1"),
            Some(rollback_status::COMPLETED),
            None,
        )
        .unwrap();

    let reader = store.read_only().unwrap();
    let run = reader.run_get("run-1").unwrap().unwrap();
    assert_eq!(run["state"], serde_json::json!("aborted"));
    assert_eq!(run["experiment_id"], serde_json::json!("exp-1"));
    assert_eq!(run["definition_name"], serde_json::json!("latency drill"));
    assert_eq!(
        run["rollback_status"],
        serde_json::json!(rollback_status::COMPLETED)
    );
    assert!(run["started_at_ns"].as_i64().unwrap() > 0);
    assert!(run["ended_at_ns"].as_i64().unwrap() > 0);

    let audit = reader.run_audit_trail("run-1").unwrap();
    let events: Vec<&str> = audit.iter().filter_map(|e| e["event"].as_str()).collect();
    assert_eq!(
        events,
        [
            "enqueued",
            "validating",
            "started",
            "stop_requested",
            "aborted"
        ]
    );
    // The user-initiated transitions carry the actor; system events don't.
    let by_event = |e: &str| audit.iter().find(|r| r["event"] == e).unwrap();
    assert_eq!(by_event("enqueued")["actor"], serde_json::json!("alice"));
    assert_eq!(
        by_event("stop_requested")["actor"],
        serde_json::json!("alice")
    );
    assert!(by_event("started")["actor"].is_null());

    // Active listing is empty for a terminal run; runs() lists it.
    assert!(reader.active_runs().unwrap().is_empty());
    assert_eq!(reader.runs(None, 10).unwrap().len(), 1);
    assert_eq!(reader.runs(Some(run_state::ABORTED), 10).unwrap().len(), 1);
    assert!(reader
        .runs(Some(run_state::RUNNING), 10)
        .unwrap()
        .is_empty());
}

#[test]
fn active_runs_joins_definition_for_reconciliation() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer.register_definition(&def("reg-1", "hash-1")).unwrap();
    writer
        .insert_run(&NewRun {
            id: "run-9".into(),
            registry_id: "reg-1".into(),
            params_json: None,
            queued_at_ns: 5,
            actor: None,
        })
        .unwrap();
    writer.mark_run_started("run-9", Some("exp-9")).unwrap();

    let reader = store.read_only().unwrap();
    let active = reader.active_runs().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["id"], serde_json::json!("run-9"));
    assert_eq!(active[0]["state"], serde_json::json!("running"));
    assert_eq!(
        active[0]["definition_toon"],
        serde_json::json!("title: latency drill")
    );
}

/// The v4 run tables (primary keys + secondary indexes) as a raw DDL
/// fixture, so the v4 → v5 rebuild can be exercised end to end.
const V4_RUN_TABLE_DDL: &str = "
CREATE TABLE schema_meta (key VARCHAR PRIMARY KEY, value BIGINT NOT NULL);
INSERT INTO schema_meta (key, value) VALUES ('version', 4);
CREATE TABLE run_registry (
    id               VARCHAR PRIMARY KEY,
    name             VARCHAR NOT NULL,
    definition_toon  VARCHAR NOT NULL,
    content_hash     VARCHAR NOT NULL,
    registered_at_ns BIGINT NOT NULL,
    registered_by    VARCHAR
);
CREATE INDEX idx_run_registry_hash ON run_registry (content_hash);
CREATE TABLE runs (
    id              VARCHAR PRIMARY KEY,
    registry_id     VARCHAR NOT NULL,
    state           VARCHAR NOT NULL,
    params_json     JSON,
    experiment_id   VARCHAR,
    rollback_status VARCHAR,
    error           VARCHAR,
    queued_at_ns    BIGINT NOT NULL,
    started_at_ns   BIGINT,
    ended_at_ns     BIGINT
);
CREATE INDEX idx_runs_state ON runs (state);
CREATE INDEX idx_runs_registry ON runs (registry_id);
CREATE TABLE run_audit (
    run_id  VARCHAR NOT NULL,
    at_ns   BIGINT NOT NULL,
    event   VARCHAR NOT NULL,
    detail  VARCHAR
);
CREATE INDEX idx_run_audit_run ON run_audit (run_id, at_ns);
";

#[test]
fn v4_store_migrates_to_index_free_run_tables() {
    let d = tempfile::TempDir::new().unwrap();
    let db = d.path().join("kronika.duckdb");
    // Build a v4-era store with a raw connection (Store::open would
    // migrate immediately).
    {
        let conn = duckdb::Connection::open(&db).unwrap();
        conn.execute_batch(V4_RUN_TABLE_DDL).unwrap();
        conn.execute_batch(
            "INSERT INTO run_registry VALUES ('reg-old','old exp','title: old','h',1,NULL);
                 INSERT INTO runs (id, registry_id, state, queued_at_ns) \
                 VALUES ('run-old', 'reg-old', 'running', 1);
                 INSERT INTO run_audit VALUES ('run-old', 1, 'enqueued', NULL);",
        )
        .unwrap();
    }

    let store = Store::open(&db).unwrap();
    let writer = store.writer().unwrap();
    assert_eq!(writer.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);

    // Data survived the rebuild…
    let reader = store.read_only().unwrap();
    let run = reader.run_get("run-old").unwrap().unwrap();
    assert_eq!(run["state"], serde_json::json!("running"));
    assert_eq!(
        reader.registry_definition("reg-old").unwrap().unwrap().name,
        "old exp"
    );
    assert_eq!(reader.run_audit_trail("run-old").unwrap().len(), 1);

    // …and — the whole point — UPDATEs work without any ART index.
    writer
        .set_run_state("run-old", run_state::ORPHANED)
        .unwrap();
    let reader = store.read_only().unwrap();
    let run = reader.run_get("run-old").unwrap().unwrap();
    assert_eq!(run["state"], serde_json::json!("orphaned"));

    // No indexes remain on the run tables.
    let index_rows = reader
        .query_json_rows(
            "SELECT index_name, table_name FROM duckdb_indexes() \
             WHERE table_name IN ('runs', 'run_registry', 'run_audit')",
        )
        .unwrap();
    assert!(index_rows.is_empty(), "{index_rows:?}");

    // Re-opening is a no-op (version already current, no rebuild attempted).
    drop(store);
    let store = Store::open(&db).unwrap();
    let writer = store.writer().unwrap();
    assert_eq!(writer.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let reader = store.read_only().unwrap();
    assert!(reader.run_get("run-old").unwrap().is_some());
}

/// The columns of `table` in their order, with their types.
fn columns_of(store: &Store, table: &str) -> Vec<serde_json::Value> {
    store
        .read_only()
        .unwrap()
        .query_json_rows(&format!(
            "SELECT column_name, data_type FROM duckdb_columns() \
             WHERE table_name = '{table}' ORDER BY column_index"
        ))
        .unwrap()
}

/// The v5 rebuild names the columns it copies. The first open of a v4
/// lake must still end with the v12 columns `kind` and `gameday_id`, in
/// the place a new lake has them, and not only after a second open.
#[test]
fn the_first_open_of_a_v4_lake_keeps_the_gameday_columns() {
    let d = tempfile::TempDir::new().unwrap();
    let db = d.path().join("kronika.duckdb");
    {
        let conn = duckdb::Connection::open(&db).unwrap();
        conn.execute_batch(V4_RUN_TABLE_DDL).unwrap();
        conn.execute_batch(
            "INSERT INTO run_registry VALUES ('reg-old','old exp','title: old','h',1,NULL);
             INSERT INTO runs (id, registry_id, state, queued_at_ns) \
             VALUES ('run-old', 'reg-old', 'running', 1);",
        )
        .unwrap();
    }

    let store = Store::open(&db).unwrap();

    let (_fresh_dir, fresh) = fixture();
    for table in ["run_registry", "runs"] {
        assert_eq!(
            columns_of(&store, table),
            columns_of(&fresh, table),
            "{table}"
        );
    }
    let writer = store.writer().unwrap();
    writer
        .register_gameday_definition(&def("gd-1", "hash-gd"))
        .unwrap();
    writer.set_run_gameday("run-old", "gd-1").unwrap();
    let reader = store.read_only().unwrap();
    let rows = reader
        .query_json_rows(
            "SELECT r.gameday_id, g.kind FROM runs r \
             JOIN run_registry g ON g.id = r.gameday_id WHERE r.id = 'run-old'",
        )
        .unwrap();
    assert_eq!(
        rows,
        vec![serde_json::json!({"gameday_id": "gd-1", "kind": "gameday"})]
    );
}

#[test]
fn execution_pin_is_private_and_portable_audit_remains_verifiable() {
    for gated in [false, true] {
        let (dir, store) = fixture();
        let writer = store.writer().unwrap();
        let hash = "a".repeat(64);
        let run = NewRun {
            id: "private-pin".into(),
            registry_id: "definition".into(),
            params_json: None,
            queued_at_ns: 1,
            actor: Some("alice".into()),
        };
        let context =
            serde_json::json!({"env":"staging","target":"db","execution_hash":hash}).to_string();
        if gated {
            let request = tumult_lake::ApprovalRequest {
                run_id: run.id.clone(),
                tier: "T1".into(),
                pin_hash: "public-approval-pin".into(),
                env: "staging".into(),
                target: Some("db".into()),
                quorum_required: 1,
                requested_by: "alice".into(),
                requested_at_ns: 1,
                expires_at_ns: i64::MAX,
                tools: None,
            };
            writer
                .insert_gated_run_with_context(&run, &request, None, Some(&context))
                .unwrap();
        } else {
            writer
                .insert_run_with_context(&run, Some(&context))
                .unwrap();
        }
        let reader = store.read_only().unwrap();
        let audit = reader.run_audit_trail(&run.id).unwrap();
        assert!(
            !serde_json::to_string(&audit).unwrap().contains(&hash),
            "public audit exposes a fast secret verifier"
        );
        assert!(reader.verify_run_audit_chain(&run.id).unwrap());
        assert_eq!(
            reader
                .query_json_rows("SELECT execution_hash FROM run_execution_pins")
                .unwrap()[0]["execution_hash"],
            hash
        );
        let cfg = tumult_lake::lake::LakeConfig::new(dir.path().join("archive"), 0);
        let report = tumult_lake::lake::export(&reader, &cfg).unwrap();
        assert!(!report.tables.iter().any(|t| t.name == "run_execution_pins"));
        let file = tumult_lake::lake::committed_file(&cfg, "run_audit").unwrap();
        let archived = reader
            .query_json_rows(&format!(
                "SELECT * FROM read_parquet('{}') ORDER BY at_ns ASC",
                file.display()
            ))
            .unwrap();
        assert_eq!(
            archived, audit,
            "portable audit must preserve the exact verifiable chain"
        );
    }
}

/// A run asked for through an agent keeps the agent in the same
/// transaction as the run: when the audit row of the agent can not be
/// written, no run is kept, so no caller is told of a run that is not
/// there, nor of a failure while the run waits.
#[test]
fn a_run_and_the_agent_that_asked_for_it_are_kept_together_or_not_at_all() {
    for gated in [false, true] {
        let (dir, store) = fixture();
        drop(store);
        let path = dir.path().join("kronika.duckdb");
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "ALTER TABLE run_audit RENAME TO run_audit_kept;
             CREATE TABLE run_audit (run_id VARCHAR NOT NULL, at_ns BIGINT NOT NULL,
               event VARCHAR NOT NULL CHECK (event <> 'through_agent'), detail VARCHAR,
               actor VARCHAR, prev_hash VARCHAR, new_hash VARCHAR);",
        )
        .unwrap();
        drop(conn);
        let store = Store::open(&path).unwrap();
        let writer = store.writer().unwrap();
        let run = NewRun {
            id: format!("asked-{gated}"),
            registry_id: "definition".into(),
            params_json: None,
            queued_at_ns: 1,
            actor: Some("olga".into()),
        };
        let agent = Some("client code (as stated)");

        let kept = if gated {
            let request = tumult_lake::ApprovalRequest {
                run_id: run.id.clone(),
                tier: "T1".into(),
                pin_hash: "pin".into(),
                env: "staging".into(),
                target: None,
                quorum_required: 1,
                requested_by: "olga".into(),
                requested_at_ns: 1,
                expires_at_ns: i64::MAX,
                tools: None,
            };
            writer.insert_gated_run_by_agent(&run, &request, None, None, agent)
        } else {
            writer.insert_run_by_agent(&run, None, agent)
        };

        assert!(kept.is_err(), "the audit row of the agent is refused");
        let reader = store.read_only().unwrap();
        assert!(
            reader.run_audit_trail(&run.id).unwrap().is_empty(),
            "{gated}"
        );
        assert!(
            reader.run_get(&run.id).unwrap().is_none(),
            "no run is kept ({gated})"
        );
    }
}

#[test]
fn a_run_asked_for_through_an_agent_has_the_agent_in_its_trail() {
    let (_dir, store) = fixture();
    let writer = store.writer().unwrap();
    let run = NewRun {
        id: "asked".into(),
        registry_id: "definition".into(),
        params_json: None,
        queued_at_ns: 1,
        actor: Some("olga".into()),
    };

    writer
        .insert_run_by_agent(&run, None, Some("client code (as stated)"))
        .unwrap();

    let reader = store.read_only().unwrap();
    let trail = serde_json::to_value(reader.run_audit_trail("asked").unwrap()).unwrap();
    let events: Vec<_> = trail
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["event"].clone(), e["detail"].clone(), e["actor"].clone()))
        .collect();
    assert_eq!(
        events,
        [
            ("enqueued".into(), serde_json::Value::Null, "olga".into()),
            (
                "through_agent".into(),
                "client code (as stated)".into(),
                "olga".into()
            ),
        ]
    );
    assert!(reader.verify_run_audit_chain("asked").unwrap());
}

/// The table has no key, so the write looks for the run itself.
#[test]
fn a_run_with_the_id_of_another_is_refused_and_leaves_the_first_as_it_is() {
    let (_dir, store) = fixture();
    let writer = store.writer().unwrap();
    let run = |at| NewRun {
        id: "asked".into(),
        registry_id: "definition".into(),
        params_json: None,
        queued_at_ns: at,
        actor: Some("olga".into()),
    };
    writer.insert_run_by_agent(&run(1), None, None).unwrap();
    let request = tumult_lake::ApprovalRequest {
        run_id: "asked".into(),
        tier: "T3".into(),
        pin_hash: "pin".into(),
        env: "dev".into(),
        target: None,
        quorum_required: 1,
        requested_by: "olga".into(),
        requested_at_ns: 1,
        expires_at_ns: i64::MAX,
        tools: None,
    };

    let again = writer.insert_run_by_agent(&run(2), None, None);
    let gated = writer.insert_gated_run_by_agent(&run(3), &request, None, None, None);

    for refused in [again, gated] {
        assert!(
            matches!(
                &refused,
                Err(tumult_lake::StoreError::Refused {
                    reason: tumult_lake::Refusal::AlreadyAsked { run_id }
                }) if run_id == "asked"
            ),
            "{refused:?}"
        );
    }
    let reader = store.read_only().unwrap();
    assert_eq!(reader.run_get("asked").unwrap().unwrap()["queued_at_ns"], 1);
    assert_eq!(reader.run_audit_trail("asked").unwrap().len(), 1);
    assert!(reader.approval_request("asked").unwrap().is_none());
}
