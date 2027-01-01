//! The list of steps: numbered in order, each SQL step in its file, and
//! each shipped step pinned to its checksum.

use std::path::Path;

use super::{Action, STEPS};

#[test]
fn the_version_of_this_build_is_the_number_of_the_last_step() {
    assert_eq!(
        STEPS.last().map(|step| step.number),
        Some(crate::CURRENT_SCHEMA_VERSION)
    );
    for pair in STEPS.windows(2) {
        assert_eq!(pair[1].number, pair[0].number + 1, "{}", pair[1].name);
    }
}

/// A file under `migrations/` that no step names would never run, and a
/// SQL step must be the text of its file.
#[test]
fn each_file_under_migrations_is_the_sql_of_its_step() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    let mut named = Vec::new();
    for step in STEPS {
        let Action::Sql(sql) = step.action else {
            continue;
        };
        let file = format!("V{}__{}.sql", step.number, step.name.replace(' ', "_"));
        assert_eq!(
            std::fs::read_to_string(folder.join(&file)).unwrap(),
            sql,
            "{file}"
        );
        named.push(file);
    }
    assert_eq!(files, named);
}

/// A step never changes once it shipped: a lake that ran it keeps this
/// checksum in its ledger, and its next open fails when the SQL differs.
/// Put a change into a new step.
#[test]
fn the_checksum_of_each_step_is_pinned() {
    let checksums: Vec<(i64, String)> = STEPS
        .iter()
        .map(|step| (step.number, step.checksum()))
        .collect();
    assert_eq!(
        checksums,
        [
            (
                26,
                "c99bb0c71f4ffb07e88312cc43380ac0b2debbb78f17322d92ac6abdbda6c7fd".to_string()
            ),
            (
                27,
                "b851682ac0b88f2dfbd8857ae53312783a5b9396e0fd0b77dea084855da2b432".to_string()
            ),
            (
                28,
                "3ce0fa29e14cc2b1908afb08520632ca8f48e146b27c48bb8e832ba55ee5cc39".to_string()
            ),
            (
                29,
                "bf0214361ca94aa39a6ed67152c7cbc195700cb29df2f52ffb603fb2d5a20209".to_string()
            ),
            (
                30,
                "f035301dbe2f6f6c153683518c488cb28068b0fdcd46b9ef482e15ee72d344c4".to_string()
            ),
            (
                31,
                "96a5de0361958cde8b6b67aef2e08db64eb9828b132e911e2d908d62c524f90e".to_string()
            ),
            (
                32,
                "675c431826393bdfbda09488758c6a1aadf02d5730fe420eda5834e3148cf2a7".to_string()
            ),
            (
                33,
                "ddcff47091011067a1a5e1defb211e127a936a6479da245d8a0124c168d1f2c2".to_string()
            ),
            (
                34,
                "e04925b348a71636d6582edccc4eeef12f6a2a998a63c7bc18899713215a2349".to_string()
            ),
            (
                35,
                "9f92c365fccdf346ed63eca0456c5b69d0ffc8c933b38abba6c6c25e245c6a12".to_string()
            ),
            (
                36,
                "c7671a65b918e74decd359f8329b61195d5ca72cfbb9ded214c3333493aad5f3".to_string()
            ),
            (
                37,
                "8fdc726cca4414fa944974a5b8e5dd648329f4d4f2c69dd2ced4a0d3901c8079".to_string()
            ),
            (
                38,
                "914a5fc4c31eaf9df0f6fb3608dd21f36688f560eeeb3716bad9d5201191ed95".to_string()
            ),
            (
                39,
                "72838c80da3420ff14a9234f778cc57eb3275a372ee33da6a74e60b0c9c08822".to_string()
            ),
            (
                40,
                "521a96b7a347854d763af234a1a401afbbba5b5a60ab4a869687b32a73da66aa".to_string()
            ),
            (
                41,
                "12b3d5830b10e914ca69a540e3799f81ea53b8650598a15517bb794180f0e058".to_string()
            ),
            (
                42,
                "2d8d8298fc62b53e3c1425af00b02965d0dfe43af5375b930da270fb50c91c59".to_string()
            ),
            (
                43,
                "8e30152559e82f394df0e78b37ecb2ef2a991ec7e3fc9b156b3fddad7cbfb2a5".to_string()
            ),
            (
                44,
                "3ff4eaa8e4e2acae30868e803b760481b5e3bfb9d8cb8013e2f58685888cac6a".to_string()
            ),
        ]
    );
}

/// The columns of every table and view of the lake at `path`, the
/// indexes and the version, one line each, in a stable order.
fn catalog(path: &Path) -> Vec<String> {
    let conn = duckdb::Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT concat_ws(' ', table_name, column_index, column_name, data_type, \
             is_nullable, column_default) FROM duckdb_columns() \
             WHERE schema_name = 'main' \
             UNION ALL SELECT concat_ws(' ', 'index', index_name, sql) FROM duckdb_indexes() \
             UNION ALL SELECT concat_ws(' ', 'version', value) FROM schema_meta \
             ORDER BY 1",
        )
        .unwrap();
    let lines = stmt.query_map([], |row| row.get(0)).unwrap();
    lines.map(Result::unwrap).collect()
}

/// A lake that the build of step 27 made runs step 28 and the steps after
/// it on its next open. The days it stored keep their values and read with
/// no inputs, and its catalog is the catalog of a new lake.
#[test]
fn a_lake_at_v27_runs_step_28_and_its_stored_days_read_with_no_inputs() {
    // A day that the build of step 27 stored, in the columns it had.
    let v27_days = "
        INSERT INTO requirement_status_daily (as_of, function_id, requirement_id, status,
            value, source, computed_at_ns)
        VALUES (DATE '2026-06-30', 'cif-0001', 'rts1774.art40', 'existing', 1.0, 'snapshot', 1);
        INSERT INTO maturity_daily (as_of, lei, level, index_value, unknown_share, source,
            computed_at_ns)
        VALUES (DATE '2026-06-30', '529900T8BM49AURSDO55', 2, 2.5, 0.25, 'snapshot', 1);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        // The steps only: the views of this build read tables of later
        // steps, and the open below makes every view again.
        super::run_steps(&conn, &STEPS[..2], None).unwrap();
        conn.execute_batch(v27_days).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    let maturity = reader
        .maturity_daily_between("529900T8BM49AURSDO55", 0, 30_000)
        .unwrap();
    assert_eq!(maturity.len(), 1);
    assert_eq!(maturity[0].level, 2);
    assert_eq!(maturity[0].inputs, crate::ScoreInputs::default());
    let status = reader.requirement_status_between(0, 30_000, 10).unwrap();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].status, "existing");
    assert_eq!(status[0].inputs, crate::ScoreInputs::default());
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 28 made runs step 29 and the steps after
/// it on its next open. The verdicts it stored keep their values and name
/// no SLO, the SLO tables are there and empty, and its catalog is the
/// catalog of a new lake.
#[test]
fn a_lake_at_v28_runs_step_29_and_its_stored_verdicts_name_no_slo() {
    // A verdict that the build of step 28 stored, in the columns it had.
    let v28_verdict = "
        INSERT INTO nfr_verdicts (experiment_id, nfr_id, kind, metric, operator, threshold,
            observed, state, margin, criticality, recovered, reason)
        VALUES ('dr-1', 'rto', 'rto', 'recovery.mttr_s', 'lte', 900.0, 42.5, 'met', 857.5,
            'blocking', TRUE, NULL);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        // The steps only: the views of this build read tables of later
        // steps, and the open below makes every view again.
        super::run_steps(&conn, &STEPS[..3], None).unwrap();
        conn.execute_batch(v28_verdict).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    let verdicts = reader
        .query_json_rows("SELECT nfr_id, observed, state, slo_id FROM nfr_verdicts")
        .unwrap();
    assert_eq!(
        verdicts,
        [serde_json::json!({
            "nfr_id": "rto",
            "observed": 42.5,
            "state": "met",
            "slo_id": null
        })]
    );
    for table in ["slo_definitions", "slo_daily", "run_slo_impacts"] {
        let count = reader
            .query_json_rows(&format!("SELECT count(*) AS n FROM {table}"))
            .unwrap();
        assert_eq!(count[0]["n"], 0, "{table}");
    }
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 29 made runs step 30 and the steps after
/// it on its next open. It keeps its rows, has no incident yet, and its
/// catalog is the catalog of a new lake, the view `incident_latest`
/// included.
#[test]
fn a_lake_at_v29_runs_step_30_and_keeps_its_rows_with_no_incident() {
    let v29_rows = "
        INSERT INTO ict_register_history (version, content_hash, register_json,
            recorded_at_ns)
        VALUES (1, 'abc', '{}', 1);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..4], None).unwrap();
        conn.execute_batch(v29_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    assert_eq!(reader.ict_register_version().unwrap(), Some(1));
    let lei = "529900T8BM49AURSDO55";
    assert!(reader.incident_imports(lei).unwrap().is_empty());
    assert!(reader.latest_incidents(lei).unwrap().is_empty());
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
    assert!(catalog(&fresh)
        .iter()
        .any(|line| line.starts_with("incident_latest ")));
}

/// A lake that the build of the step before made runs the step of the
/// recorded service changes and the steps after it on its next open. Its
/// catalog is then the catalog of a new lake, and it keeps a recorded
/// change.
#[test]
fn a_lake_of_the_build_before_runs_the_service_changes_step_and_matches_a_new_lake() {
    let at = STEPS
        .iter()
        .position(|step| step.name == "service changes")
        .unwrap();
    let before = &STEPS[..at];
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, before, None).unwrap();
        super::refresh(&conn).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();
    let change = crate::ServiceChange {
        id: "c-1".into(),
        service: "payments-api".into(),
        environment: Some("prod".into()),
        version: "1.5.0".into(),
        previous_version: Some("1.4.2".into()),
        changed_at_ns: 1_795_000_000_000_000_000,
        source: crate::ChangeSource::Ci,
        reference: Some("abc123".into()),
        substantive: None,
        recorded_by: "ci-bot".into(),
        recorded_at_ns: 1_795_000_005_000_000_000,
    };

    let store = crate::Store::open(&old).unwrap();
    store
        .writer()
        .unwrap()
        .record_service_change(&change)
        .unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    let every_step: Vec<i64> = STEPS.iter().map(|step| step.number).collect();
    assert_eq!(applied, every_step);
    let stored = reader
        .service_changes(&crate::ChangeFilter::default(), 10)
        .unwrap();
    assert_eq!(stored, [change]);
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 31 made runs step 32 alone on its next
/// open. It keeps its incidents, has no import of a register of
/// information yet, and its catalog is the catalog of a new lake.
#[test]
fn a_lake_at_v31_runs_step_32_and_keeps_its_incidents_with_no_roi_import() {
    let v31_rows = "
        INSERT INTO incident_imports (import_id, lei, source_format, file_sha256,
            period_from, period_to, imported_by, imported_at_ns, incident_count)
        VALUES ('imp-1', '529900T8BM49AURSDO55', 'tumult-v1', 'abc', DATE '2026-01-01',
            DATE '2026-12-31', 'ops', 1, 0);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..6], None).unwrap();
        conn.execute_batch(v31_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    let lei = "529900T8BM49AURSDO55";
    assert_eq!(reader.incident_imports(lei).unwrap().len(), 1);
    assert!(reader.roi_imports(None).unwrap().is_empty());
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
    for table in [
        "roi_imports",
        "roi_functions",
        "roi_providers",
        "roi_service_links",
        "roi_assessments",
    ] {
        assert!(
            catalog(&fresh)
                .iter()
                .any(|line| line.starts_with(&format!("{table} "))),
            "{table}"
        );
    }
}

/// A lake that the build of step 32 made runs step 33 alone on its next
/// open. The reports it kept read as given, as they did, and its catalog
/// is the catalog of a new lake.
#[test]
fn a_lake_at_v32_runs_step_33_and_its_kept_reports_read_as_given() {
    let v32_rows = "
        INSERT INTO incident_versions (lei, incident_ref, authority_ref, stage,
            submitted_at_ns, content_sha256, fields_json, records_json, source,
            import_id, recorded_at_ns)
        VALUES ('529900T8BM49AURSDO55', 'INC-1', NULL, 'initial', 1, 'abc',
            '{\"1.1\": \"initial_notification\", \"2.1\": \"INC-1\"}', '[]', 'dora-its',
            'imp-1', 1);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..7], None).unwrap();
        conn.execute_batch(v32_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    let versions = reader.incident_versions("529900T8BM49AURSDO55").unwrap();
    assert_eq!(versions.len(), 1);
    assert!(versions[0].report.time_given);
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 33 made runs step 34 alone on its next
/// open. The impacts it kept read with no band at their start, and its
/// catalog is the catalog of a new lake.
#[test]
fn a_lake_at_v33_runs_step_34_and_its_kept_impacts_have_no_band_at_start() {
    let v33_rows = "
        INSERT INTO run_slo_impacts (experiment_id, slo_id, bad_events, budget_burned,
            downtime_seen_s, projected_downtime_s, rts_json)
        VALUES ('run-1', 'orders-availability', 3, 0.01, 0.0, NULL, NULL);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..8], None).unwrap();
        conn.execute_batch(v33_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    let rows = reader
        .query_json_rows("SELECT slo_id, bad_events, band_at_start FROM run_slo_impacts")
        .unwrap();
    assert_eq!(
        rows,
        [serde_json::json!({
            "slo_id": "orders-availability",
            "bad_events": 3,
            "band_at_start": null,
        })]
    );
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 34 made runs step 35 alone on its next
/// open. Each token it kept is a token for the HTTP API, as it was, and
/// its catalog is the catalog of a new lake.
#[test]
fn a_lake_at_v34_runs_step_35_and_its_kept_tokens_are_tokens_for_the_api() {
    let v34_rows = "
        INSERT INTO tokens (id, user_id, name, token_hash, created_at_ns,
            last_used_at_ns, revoked, expires_at_ns)
        VALUES ('t-1', 'u-1', 'deploy', 'hash-1', 1, NULL, false, NULL);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..9], None).unwrap();
        conn.execute_batch(v34_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied: Vec<i64> = super::applied(&reader.conn)
        .unwrap()
        .iter()
        .map(|row| row.step)
        .collect();
    assert_eq!(
        applied,
        [26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44]
    );
    let rows = reader
        .query_json_rows("SELECT id, name, kind FROM tokens")
        .unwrap();
    assert_eq!(
        rows,
        [serde_json::json!({ "id": "t-1", "name": "deploy", "kind": "api" })]
    );
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 35 made runs step 36 alone on its next
/// open. The request that waits in it binds no tool, its run names no one,
/// and its catalog is the catalog of a new lake.
#[test]
fn a_lake_at_v35_runs_step_36_and_its_waiting_request_binds_no_tool_yet() {
    let v35_rows = "
        INSERT INTO approval_requests (run_id, tier, pin_hash, env, quorum_required,
            requested_by, requested_at_ns, expires_at_ns)
        VALUES ('run-1', 'T3', 'pin-1', 'dev', 1, 'olga', 1, 2);
        INSERT INTO experiments (experiment_id, title, status, started_at_ns, ended_at_ns,
            duration_ms, method_step_count, rollback_count)
        VALUES ('exp-1', 'an older run', 'completed', 1, 2, 1, 1, 0);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..10], None).unwrap();
        conn.execute_batch(v35_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let request = reader.approval_request("run-1").unwrap().unwrap();
    assert_eq!(request["pin_hash"], "pin-1");
    assert!(request["tools"].is_null(), "{request}");
    let rows = reader
        .query_json_rows("SELECT requested_by, approved_by, break_glass_by FROM experiments")
        .unwrap();
    assert_eq!(
        rows,
        [serde_json::json!({
            "requested_by": null, "approved_by": null, "break_glass_by": null
        })]
    );
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 42 made runs the steps after it on its next open.
/// Its runs name no planned outage, and its catalog is the catalog of a new
/// lake.
#[test]
fn a_lake_at_v42_gets_step_43_and_its_runs_name_no_planned_outage() {
    let v42_rows = "
        INSERT INTO experiments (experiment_id, title, status, started_at_ns, ended_at_ns,
            duration_ms, method_step_count, rollback_count)
        VALUES ('exp-1', 'an older run', 'completed', 1, 2, 1, 1, 0);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..17], None).unwrap();
        conn.execute_batch(v42_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let rows = reader
        .query_json_rows("SELECT experiment_id, planned_outages FROM experiments")
        .unwrap();
    assert_eq!(
        rows,
        [serde_json::json!({ "experiment_id": "exp-1", "planned_outages": null })]
    );
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}

/// A lake that the build of step 43 made, as 3.1.4 did, runs step 44 alone on its next open.
/// Its runs do not say where they looked from, and its catalog is the catalog
/// of a new lake. A backup of it, brought back, opens the same way.
#[test]
fn a_lake_at_v43_runs_step_44_and_its_runs_do_not_say_where_they_looked_from() {
    let v43_rows = "
        INSERT INTO experiments (experiment_id, title, status, started_at_ns, ended_at_ns,
            duration_ms, method_step_count, rollback_count)
        VALUES ('exp-1', 'an older run', 'completed', 1, 2, 1, 1, 0);
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..18], None).unwrap();
        conn.execute_batch(v43_rows).unwrap();
    }
    let bundle = dir.path().join("bundle");
    let back = dir.path().join("back.duckdb");
    crate::backup::create(&old, &bundle).unwrap();
    crate::backup::restore(&bundle, &back).unwrap();
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    for lake in [&old, &back] {
        let store = crate::Store::open(lake).unwrap();
        let reader = store.read_only().unwrap();
        let rows = reader
            .query_json_rows("SELECT experiment_id, looks FROM experiments")
            .unwrap();
        assert_eq!(
            rows,
            [serde_json::json!({ "experiment_id": "exp-1", "looks": null })]
        );
        drop(reader);
        assert_eq!(catalog(lake), catalog(&fresh));
    }
}

/// A lake that the build of step 37 made, as 3.1.3 did, runs steps 38 to 44
/// on its next open. It has no alert, the tokens it kept name no environment
/// and do what they did, and its catalog is the catalog of a new lake.
#[test]
fn a_lake_at_v37_runs_steps_38_to_44_and_keeps_its_tokens_with_no_alert() {
    let v37_rows = "
        INSERT INTO tokens (id, user_id, name, token_hash, created_at_ns,
            last_used_at_ns, revoked, expires_at_ns, kind)
        VALUES ('t-1', 'u-1', 'agent', 'hash-1', 1, NULL, false, NULL, 'mcp');
    ";
    let dir = tempfile::TempDir::new().unwrap();
    let old = dir.path().join("old.duckdb");
    {
        let conn = duckdb::Connection::open(&old).unwrap();
        super::run_steps(&conn, &STEPS[..12], None).unwrap();
        conn.execute_batch(v37_rows).unwrap();
    }
    let fresh = dir.path().join("fresh.duckdb");
    crate::Store::open(&fresh).unwrap();

    let store = crate::Store::open(&old).unwrap();

    let reader = store.read_only().unwrap();
    let applied = super::applied(&reader.conn).unwrap();
    let since: Vec<i64> = applied[12..].iter().map(|row| row.step).collect();
    assert_eq!(since, [38, 39, 40, 41, 42, 43, 44]);
    let tokens = reader.list_tokens().unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(
        (tokens[0].kind.as_str(), &tokens[0].environment),
        ("mcp", &None)
    );
    let alerts = reader.alerts(&crate::AlertFilter::default(), 10).unwrap();
    assert!(alerts.is_empty(), "{alerts:?}");
    drop(reader);
    assert_eq!(catalog(&old), catalog(&fresh));
}
