//! Schema v25: the DR history of the lake and its due register.
//!
//! The view `dr_tests` holds one row per DR test: every run of kind `dr`,
//! and every submitted or verified manual record of a type that counts as
//! DR. The due register says, per target, when its last DR test ran, when
//! the next one is due and whether it is `ok`, `due`, `overdue` or
//! `never_tested`.

#![cfg(feature = "duckdb")]

use serde_json::{json, Value};
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, NfrCriticality, NfrKind, NfrOperator,
    NfrState, NfrVerdict, ObjectiveOutcome, PostResult, TestKind,
};
use tumult_lake::duckdb_store::sample_journal;
use tumult_lake::{
    DrScope, DrTestFilter, DrTestPosition, ExerciseDetail, ExerciseType, IctFunction,
    IctFunctionService, IctLegalEntity, IctRegister, ManualOutcome, NewExercisePlan,
    NewManualExperiment, PlannedTest, Store, Writer, CURRENT_SCHEMA_VERSION,
    DEFAULT_DR_EXERCISE_TYPES,
};

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
/// The time the register is read at.
const AS_OF: i64 = 1_800_000_000 * S;

fn temp_store() -> (tempfile::TempDir, Store) {
    let d = tempfile::TempDir::new().unwrap();
    let store = Store::open(&d.path().join("kronika.duckdb")).unwrap();
    (d, store)
}

/// What a DR run saw and how its RTO of 10 s came out.
#[derive(Clone, Copy)]
enum Seen {
    /// Out, and back 4 s later.
    Met,
    /// Out, and back 14 s later.
    Late,
    /// Out, and never back while the post phase watched.
    NeverBack,
    /// No probe saw an outage.
    NoOutage,
}

/// The post phase of a run that saw `seen`, its method ending at `end_ns`.
fn post(seen: Seen, end_ns: i64) -> PostResult {
    let (outage, back): (Option<i64>, Option<i64>) = match seen {
        Seen::Met => (Some(1), Some(3)),
        Seen::Late => (Some(1), Some(13)),
        Seen::NeverBack => (Some(1), None),
        Seen::NoOutage => (None, None),
    };
    let outage_started_at_ns = outage.map(|s| end_ns - s * S);
    let recovered_at_ns = back.map(|s| end_ns + s * S);
    #[allow(clippy::cast_precision_loss)]
    let mttr_s = outage_started_at_ns
        .zip(recovered_at_ns)
        .map(|(from, to)| (to - from) as f64 / 1e9);
    PostResult {
        started_at_ns: end_ns,
        ended_at_ns: end_ns + 30 * S,
        duration_s: 30.0,
        samples: 30,
        probes: vec![],
        recovery_time_s: 29.1,
        full_recovery: back.is_some() || outage.is_none(),
        mttr_s,
        impact_observed: Some(outage.is_some()),
        outage_started_at_ns,
        recovered_at_ns,
    }
}

/// The verdict of the run on its RTO of 10 s.
fn rto_verdict(seen: Seen, post: &PostResult) -> NfrVerdict {
    let (observed, state, recovered, reason) = match seen {
        Seen::Met => (post.mttr_s, NfrState::Met, Some(true), None),
        Seen::Late => (post.mttr_s, NfrState::Breached, Some(true), None),
        Seen::NeverBack => (Some(30.1), NfrState::Breached, Some(false), None),
        Seen::NoOutage => (
            None,
            NfrState::Inconclusive,
            None,
            Some(NfrVerdict::NO_OUTAGE_OBSERVED.to_string()),
        ),
    };
    NfrVerdict {
        nfr_id: "rto".into(),
        kind: NfrKind::Rto,
        metric: "recovery.mttr_s".into(),
        operator: NfrOperator::Lte,
        threshold: 10.0,
        observed,
        state,
        margin: None,
        criticality: NfrCriticality::Blocking,
        recovered,
        reason,
    }
}

/// A run of `kind` against `target` in `prod` that started `days_ago`
/// days before [`AS_OF`], ended with `status` and saw `seen`, with an
/// RTO of 10 s. `target` `None` declares no target.
fn run(
    id: &str,
    kind: TestKind,
    target: Option<&str>,
    days_ago: i64,
    status: ExperimentStatus,
    seen: Seen,
) -> (Journal, Experiment) {
    let mut journal = sample_journal(id, status);
    journal.kind = kind;
    journal.experiment_title = format!("{id} run");
    journal.started_at_ns = AS_OF - days_ago * DAY;
    journal.ended_at_ns = journal.started_at_ns + 60 * S;
    let post = post(seen, journal.started_at_ns + 20 * S);
    journal.objectives = Some(ObjectiveOutcome {
        rto_target_s: Some(10.0),
        rto_measured_s: post.mttr_s,
        verdicts: vec![rto_verdict(seen, &post)],
        ..ObjectiveOutcome::default()
    });
    journal.post_result = Some(post);
    let definition = Experiment {
        title: journal.experiment_title.clone(),
        target: target.map(|system| ExperimentTarget {
            system: system.into(),
            technology: None,
            environment: Some("prod".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    (journal, definition)
}

/// A DR run against `target` that started `days_ago` days before
/// [`AS_OF`] and recovered within its RTO.
fn dr_run(id: &str, target: &str, days_ago: i64) -> (Journal, Experiment) {
    run(
        id,
        TestKind::Dr,
        Some(target),
        days_ago,
        ExperimentStatus::Completed,
        Seen::Met,
    )
}

fn ingest(writer: &Writer, runs: &[(Journal, Experiment)]) {
    for (journal, definition) in runs {
        assert!(writer.ingest_journal(journal, Some(definition)).unwrap());
    }
}

/// A manual exercise of `exercise` against `target` in `prod`, run
/// `days_ago` days before [`AS_OF`].
fn exercise(
    name: &str,
    exercise: ExerciseType,
    target: &str,
    days_ago: i64,
) -> NewManualExperiment {
    NewManualExperiment {
        experiment_name: name.into(),
        exercise_type: exercise,
        executed_at_ns: AS_OF - days_ago * DAY,
        hypothesis: "The standby takes the writes within its RTO".into(),
        method: "Stop the primary and promote the standby".into(),
        outcome: ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some(target.into()),
        target_environment: Some("prod".into()),
        blast_radius: None,
        recovery_time_s: None,
        duration_s: None,
        entered_by: "carol".into(),
        attestation: "I attest this record reflects the exercise as executed.".into(),
        renewal_due_ns: None,
        framework_refs: vec![],
        exercise: ExerciseDetail::default(),
    }
}

/// Where a manual record ends up.
#[derive(Clone, Copy)]
enum Review {
    Draft,
    Submitted,
    Verified,
    Rejected,
}

fn record(writer: &Writer, new: &NewManualExperiment, review: Review) -> String {
    let id = writer.create_manual_draft(new).unwrap();
    if matches!(review, Review::Draft) {
        return id;
    }
    writer.submit_manual(&id, None, "carol").unwrap();
    match review {
        Review::Verified => writer.verify_manual(&id, "bob", None).unwrap(),
        Review::Rejected => writer.reject_manual(&id, "bob", "no logs").unwrap(),
        Review::Draft | Review::Submitted => {}
    }
    id
}

/// A plan of `exercise` against `target` in `prod`, due `due_in_days`
/// days after [`AS_OF`].
fn plan(
    name: &str,
    exercise: ExerciseType,
    target: &str,
    due_in_days: i64,
    interval_days: Option<i32>,
) -> NewExercisePlan {
    NewExercisePlan {
        name: name.into(),
        exercise_type: exercise,
        target_system: Some(target.into()),
        target_environment: Some("prod".into()),
        function_id: None,
        scope: None,
        owner: "alice".into(),
        planned_at_ns: None,
        due_at_ns: AS_OF + due_in_days * DAY,
        interval_days,
        rto_target_s: None,
        rpo_target_s: None,
    }
}

/// The register of one function, `cif-0001`, whose service glob `bill*`
/// takes in the target `billing` and whose test plan asks for a DR test
/// every 180 days.
fn register() -> IctRegister {
    IctRegister {
        legal_entities: vec![IctLegalEntity {
            lei: "529900T8BM49AURSDO55".into(),
            name: "Demo Firm".into(),
            profile: "full".into(),
            ..IctLegalEntity::default()
        }],
        functions: vec![IctFunction {
            function_id: "cif-0001".into(),
            lei: "529900T8BM49AURSDO55".into(),
            name: "Billing".into(),
            licensed_activity: "payment services".into(),
            tier: "critical".into(),
            test_plan: vec![
                PlannedTest {
                    kind: "chaos".into(),
                    interval_days: 30,
                },
                PlannedTest {
                    kind: "dr".into(),
                    interval_days: 180,
                },
            ],
            active: true,
            ..IctFunction::default()
        }],
        services: vec![IctFunctionService {
            function_id: "cif-0001".into(),
            kind: "service".into(),
            pattern: "bill*".into(),
        }],
    }
}

fn default_scope() -> DrScope {
    DrScope {
        dr_types: DEFAULT_DR_EXERCISE_TYPES
            .iter()
            .map(|t| t.as_str().to_string())
            .collect(),
        envs: vec![],
    }
}

/// The rows of the view, keyed by evidence id.
fn view_rows(store: &Store) -> Vec<Value> {
    store
        .read_only()
        .unwrap()
        .query_json_rows("SELECT * FROM dr_tests ORDER BY evidence_id")
        .unwrap()
}

fn row_of<'a>(rows: &'a [Value], evidence_id: &str) -> &'a Value {
    rows.iter()
        .find(|r| r["evidence_id"] == evidence_id)
        .unwrap_or_else(|| panic!("no row of {evidence_id} in {rows:?}"))
}

fn evidence_ids(rows: &[Value]) -> Vec<&str> {
    let mut ids: Vec<&str> = rows
        .iter()
        .map(|r| r["evidence_id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn the_schema_is_at_version_36() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 37);
}

#[test]
fn the_view_holds_each_dr_run_with_the_verdict_its_numbers_give() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    let completed = || ExperimentStatus::Completed;
    let deviated = || ExperimentStatus::Deviated;
    ingest(
        &writer,
        &[
            run(
                "met",
                TestKind::Dr,
                Some("ledger"),
                3,
                completed(),
                Seen::Met,
            ),
            run(
                "late",
                TestKind::Dr,
                Some("ledger"),
                2,
                deviated(),
                Seen::Late,
            ),
            run(
                "never-back",
                TestKind::Dr,
                Some("ledger"),
                1,
                deviated(),
                Seen::NeverBack,
            ),
            run(
                "no-outage",
                TestKind::Dr,
                Some("ledger"),
                1,
                completed(),
                Seen::NoOutage,
            ),
            run(
                "chaos",
                TestKind::Chaos,
                Some("ledger"),
                1,
                completed(),
                Seen::Met,
            ),
        ],
    );

    let rows = view_rows(&store);

    assert_eq!(
        evidence_ids(&rows),
        ["late", "met", "never-back", "no-outage"],
        "a chaos run is no DR test"
    );
    assert_eq!(
        row_of(&rows, "met"),
        &json!({
            "test_id": "automated:met",
            "origin": "automated",
            "experiment_name": "met run",
            "exercise_type": null,
            "target_system": "ledger",
            "target_environment": "prod",
            "executed_at_ns": AS_OF - 3 * DAY,
            "outcome": "completed",
            "rto_target_s": 10.0,
            "rto_measured_s": 4.0,
            "recovered": true,
            "no_outage": false,
            "rpo_target_s": null,
            "rpo_measured_s": null,
            "data_verified": null,
            "verdict": "met",
            "evidence_id": "met",
            "reviewer": null,
            "plan_id": null,
        })
    );
    let verdict = |id: &str| {
        let row = row_of(&rows, id);
        (
            row["verdict"].as_str().unwrap().to_string(),
            row["rto_measured_s"].clone(),
            row["recovered"].clone(),
        )
    };
    assert_eq!(
        verdict("late"),
        ("breached".into(), json!(14.0), json!(true))
    );
    // A run that never recovered measured no RTO: the view does not
    // turn the time it watched into one.
    assert_eq!(
        verdict("never-back"),
        ("not_recovered".into(), Value::Null, json!(false))
    );
    assert_eq!(
        verdict("no-outage"),
        ("not_measured".into(), Value::Null, Value::Null)
    );
    assert_eq!(
        row_of(&rows, "no-outage")["no_outage"],
        true,
        "the row says why it measured nothing"
    );
    assert_eq!(row_of(&rows, "never-back")["no_outage"], false);
    assert_eq!(row_of(&rows, "late")["outcome"], "deviated");
}

#[test]
fn the_view_holds_a_manual_dr_record_once_it_is_submitted_with_its_facts() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    let plan_id = writer
        .create_manual_plan(
            &plan(
                "ledger failover",
                ExerciseType::Failover,
                "ledger",
                10,
                Some(365),
            ),
            "alice",
        )
        .unwrap();
    let mut failover = exercise("ledger failover", ExerciseType::Failover, "ledger", 5);
    failover.recovery_time_s = Some(600.0);
    failover.exercise = ExerciseDetail {
        rto_target_s: Some(900.0),
        rpo_target_s: Some(60.0),
        rpo_measured_s: Some(90.0),
        data_verified: Some(false),
        plan_id: Some(plan_id.clone()),
        ..ExerciseDetail::default()
    };
    let verified = record(&writer, &failover, Review::Verified);
    let mut restore = exercise("ledger restore", ExerciseType::Restore, "ledger", 4);
    restore.recovery_time_s = Some(300.0);
    restore.exercise.rto_target_s = Some(900.0);
    let submitted = record(&writer, &restore, Review::Submitted);
    let draft = record(
        &writer,
        &exercise("ledger drill", ExerciseType::Drill, "ledger", 3),
        Review::Draft,
    );
    let rejected = record(
        &writer,
        &exercise("ledger backup", ExerciseType::Backup, "ledger", 2),
        Review::Rejected,
    );
    let tabletop = record(
        &writer,
        &exercise("ledger tabletop", ExerciseType::Tabletop, "ledger", 1),
        Review::Verified,
    );

    let rows = view_rows(&store);

    let mut expected = vec![verified.as_str(), submitted.as_str()];
    expected.sort_unstable();
    assert_eq!(
        evidence_ids(&rows),
        expected,
        "a draft {draft}, a rejected record {rejected} and a tabletop {tabletop} are left out"
    );
    assert_eq!(
        row_of(&rows, &verified),
        &json!({
            "test_id": format!("manual:{verified}"),
            "origin": "manual",
            "experiment_name": "ledger failover",
            "exercise_type": "failover",
            "target_system": "ledger",
            "target_environment": "prod",
            "executed_at_ns": AS_OF - 5 * DAY,
            "outcome": "passed",
            "rto_target_s": 900.0,
            "rto_measured_s": 600.0,
            "recovered": true,
            "no_outage": null,
            "rpo_target_s": 60.0,
            "rpo_measured_s": 90.0,
            "data_verified": false,
            "verdict": "breached",
            "evidence_id": verified,
            "reviewer": "bob",
            "plan_id": plan_id,
        })
    );
    let restore_row = row_of(&rows, &submitted);
    assert_eq!(restore_row["verdict"], "met", "{restore_row}");
    assert_eq!(restore_row["reviewer"], Value::Null, "{restore_row}");
}

#[test]
fn a_reader_counts_the_manual_types_the_house_maps_to_dr_and_keeps_to_its_environments() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    let tabletop = record(
        &writer,
        &exercise("ledger tabletop", ExerciseType::Tabletop, "ledger", 1),
        Review::Verified,
    );
    let failover = record(
        &writer,
        &exercise("ledger failover", ExerciseType::Failover, "ledger", 1),
        Review::Verified,
    );
    let mut staging = run(
        "staging-run",
        TestKind::Dr,
        Some("ledger"),
        1,
        ExperimentStatus::Completed,
        Seen::Met,
    );
    if let Some(target) = staging.1.target.as_mut() {
        target.environment = Some("staging".into());
    }
    ingest(&writer, &[staging, dr_run("prod-run", "ledger", 1)]);
    let reader = store.read_only().unwrap();
    let ids = |scope: &DrScope| {
        let rows = reader.dr_tests(scope).unwrap();
        evidence_ids(&rows)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };

    let house = DrScope {
        dr_types: vec!["tabletop".into()],
        envs: vec![],
    };
    let mut expected = vec!["prod-run".to_string(), "staging-run".into(), tabletop];
    expected.sort_unstable();
    assert_eq!(ids(&house), expected);
    let mut expected = vec!["prod-run".to_string(), "staging-run".into(), failover];
    expected.sort_unstable();
    assert_eq!(ids(&default_scope()), expected);
    let staging_only = DrScope {
        envs: vec!["staging".into()],
        ..default_scope()
    };
    assert_eq!(ids(&staging_only), ["staging-run"]);
}

/// The register of `store` at [`AS_OF`], keyed by target.
fn register_of(store: &Store, scope: &DrScope) -> Vec<Value> {
    store
        .read_only()
        .unwrap()
        .dr_due_register(scope, AS_OF)
        .unwrap()
}

fn due_of<'a>(rows: &'a [Value], target: &str) -> &'a Value {
    rows.iter()
        .find(|r| r["target_system"] == target)
        .unwrap_or_else(|| panic!("no register row of {target} in {rows:?}"))
}

/// The ids of what [`seed_register`] stored that the register names.
struct Seeded {
    catalog: String,
    ledger: String,
    payments_plan: String,
    archive_plan: String,
}

/// A lake for the register at [`AS_OF`]. `orders` was DR tested 10 days
/// ago, and an aborted run since. `billing` 200 days ago, bound to a
/// function that asks for a DR test every 180 days. `payments-db` 100 days
/// ago, with a planned failover every 90 days. `catalog` had a restore 350
/// days ago and `ledger` a failover 400 days ago. `search` declares an RTO
/// on a chaos run, and `archive` has a planned backup, both never DR
/// tested. `drafts` has only a draft and a rejected record, `audit` only a
/// planned tabletop, and one DR run names no target.
fn seed_register(writer: &Writer) -> Seeded {
    writer.sync_ict_register(&register(), AS_OF).unwrap();
    ingest(
        writer,
        &[
            dr_run("orders-10", "orders", 10),
            // An aborted run proves nothing: it is no last test.
            run(
                "orders-aborted",
                TestKind::Dr,
                Some("orders"),
                1,
                ExperimentStatus::Aborted,
                Seen::Met,
            ),
            dr_run("billing-200", "billing", 200),
            dr_run("payments-100", "payments-db", 100),
            // A chaos run that declares an RTO: its target needs a DR test.
            run(
                "search-chaos",
                TestKind::Chaos,
                Some("search"),
                1,
                ExperimentStatus::Completed,
                Seen::Met,
            ),
        ],
    );
    ingest(
        writer,
        &[run(
            "nowhere",
            TestKind::Dr,
            None,
            1,
            ExperimentStatus::Completed,
            Seen::Met,
        )],
    );
    let catalog = record(
        writer,
        &exercise("catalog restore", ExerciseType::Restore, "catalog", 350),
        Review::Verified,
    );
    let ledger = record(
        writer,
        &exercise("ledger failover", ExerciseType::Failover, "ledger", 400),
        Review::Submitted,
    );
    let mut draft = exercise("drafts drill", ExerciseType::Drill, "drafts", 1);
    draft.exercise.rto_target_s = Some(60.0);
    record(writer, &draft, Review::Draft);
    record(
        writer,
        &exercise("drafts failover", ExerciseType::Failover, "drafts", 1),
        Review::Rejected,
    );
    let payments_plan = writer
        .create_manual_plan(
            &plan(
                "payments-db failover",
                ExerciseType::Failover,
                "payments-db",
                5,
                Some(90),
            ),
            "alice",
        )
        .unwrap();
    let archive_plan = writer
        .create_manual_plan(
            &plan("archive backup", ExerciseType::Backup, "archive", 20, None),
            "alice",
        )
        .unwrap();
    writer
        .create_manual_plan(
            &plan(
                "audit tabletop",
                ExerciseType::Tabletop,
                "audit",
                20,
                Some(30),
            ),
            "alice",
        )
        .unwrap();
    Seeded {
        catalog,
        ledger,
        payments_plan,
        archive_plan,
    }
}

#[test]
fn the_register_says_when_the_next_dr_test_of_each_target_is_due() {
    let (_d, store) = temp_store();
    let Seeded {
        catalog,
        ledger,
        payments_plan,
        archive_plan,
    } = seed_register(&store.writer().unwrap());

    let rows = register_of(&store, &default_scope());

    let targets: Vec<&str> = rows
        .iter()
        .map(|r| r["target_system"].as_str().unwrap())
        .collect();
    assert_eq!(
        targets,
        [
            "archive",
            "billing",
            "catalog",
            "ledger",
            "orders",
            "payments-db",
            "search"
        ],
        "a draft, a rejected record, a plan that is no DR and a run with no target add no target"
    );
    assert_eq!(
        due_of(&rows, "orders"),
        &json!({
            "target_system": "orders",
            "target_environment": "prod",
            "last_test_at_ns": AS_OF - 10 * DAY,
            "last_test_id": "automated:orders-10",
            "interval_days": 365,
            "interval_source": "default",
            "next_due_at_ns": AS_OF + 355 * DAY,
            "state": "ok",
            "plan_id": null,
            "plan_due_at_ns": null,
        })
    );
    let state = |target: &str| {
        let row = due_of(&rows, target);
        (
            row["state"].as_str().unwrap().to_string(),
            row["interval_days"].as_i64().unwrap(),
            row["interval_source"].as_str().unwrap().to_string(),
            row["next_due_at_ns"].as_i64(),
        )
    };
    assert_eq!(
        state("catalog"),
        ("due".into(), 365, "default".into(), Some(AS_OF + 15 * DAY))
    );
    assert_eq!(
        due_of(&rows, "catalog")["last_test_id"],
        format!("manual:{catalog}")
    );
    assert_eq!(
        state("ledger"),
        (
            "overdue".into(),
            365,
            "default".into(),
            Some(AS_OF - 35 * DAY)
        )
    );
    assert_eq!(
        due_of(&rows, "ledger")["last_test_id"],
        format!("manual:{ledger}"),
        "a submitted record is a DR test"
    );
    assert_eq!(
        state("billing"),
        (
            "overdue".into(),
            180,
            "function".into(),
            Some(AS_OF - 20 * DAY)
        )
    );
    assert_eq!(
        state("payments-db"),
        ("overdue".into(), 90, "plan".into(), Some(AS_OF - 10 * DAY))
    );
    assert_eq!(due_of(&rows, "payments-db")["plan_id"], payments_plan);
    assert_eq!(
        due_of(&rows, "payments-db")["plan_due_at_ns"],
        AS_OF + 5 * DAY
    );
    assert_eq!(
        state("search"),
        ("never_tested".into(), 365, "default".into(), None)
    );
    assert_eq!(
        state("archive"),
        ("never_tested".into(), 365, "default".into(), None)
    );
    assert_eq!(due_of(&rows, "archive")["plan_id"], archive_plan);
    assert_eq!(due_of(&rows, "archive")["target_environment"], "prod");
}

#[test]
fn a_run_that_saw_no_outage_is_no_last_dr_test_of_its_target() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    let no_outage = |id: &str, target: &str, days_ago: i64| {
        run(
            id,
            TestKind::Dr,
            Some(target),
            days_ago,
            ExperimentStatus::Completed,
            Seen::NoOutage,
        )
    };
    ingest(
        &writer,
        &[
            dr_run("vault-340", "vault", 340),
            no_outage("vault-5", "vault", 5),
            no_outage("cache-3", "cache", 3),
            no_outage("cache-2", "cache", 2),
        ],
    );
    // A manual record counts as it did, with or without a recovery time.
    let files = record(
        &writer,
        &exercise("files restore", ExerciseType::Restore, "files", 10),
        Review::Verified,
    );

    let rows = register_of(&store, &default_scope());

    let vault = due_of(&rows, "vault");
    assert_eq!(vault["state"], "due", "{vault}");
    assert_eq!(vault["last_test_id"], "automated:vault-340");
    assert_eq!(vault["next_due_at_ns"], AS_OF + 25 * DAY);
    let cache = due_of(&rows, "cache");
    assert_eq!(cache["state"], "never_tested", "{cache}");
    assert_eq!(cache["last_test_at_ns"], Value::Null);
    let files_row = due_of(&rows, "files");
    assert_eq!(files_row["state"], "ok", "{files_row}");
    assert_eq!(files_row["last_test_id"], format!("manual:{files}"));
    // The view keeps every one of those runs.
    assert_eq!(
        evidence_ids(&view_rows(&store))
            .into_iter()
            .filter(|id| id.starts_with("vault") || id.starts_with("cache"))
            .collect::<Vec<_>>(),
        ["cache-2", "cache-3", "vault-340", "vault-5"]
    );
}

/// A DR run against `target` that started `days_ago` days before
/// [`AS_OF`] and ended with `status` before its method: no fault ran, so
/// it read no objective and watched no recovery.
fn stopped_run(
    id: &str,
    target: &str,
    days_ago: i64,
    status: ExperimentStatus,
) -> (Journal, Experiment) {
    let (mut journal, definition) = dr_run(id, target, days_ago);
    journal.status = status;
    journal.method_results.clear();
    journal.objectives = None;
    journal.post_result = None;
    (journal, definition)
}

#[test]
fn a_run_that_was_aborted_or_interrupted_is_no_dr_test() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    ingest(
        &writer,
        &[
            dr_run("ledger-met", "ledger", 3),
            run(
                "ledger-late",
                TestKind::Dr,
                Some("ledger"),
                2,
                ExperimentStatus::Deviated,
                Seen::Late,
            ),
            stopped_run("ledger-aborted", "ledger", 1, ExperimentStatus::Aborted),
            stopped_run(
                "ledger-interrupted",
                "ledger",
                1,
                ExperimentStatus::Interrupted,
            ),
            stopped_run("vault-aborted", "vault", 1, ExperimentStatus::Aborted),
        ],
    );
    let all = DrTestFilter::default();

    let tests = page_of(&store, &default_scope(), &all, None, 100);
    let counts = store
        .read_only()
        .unwrap()
        .dr_test_counts(&default_scope(), &all)
        .unwrap();
    let register = register_of(&store, &default_scope());

    assert_eq!(
        evidence_ids(&view_rows(&store)),
        ["ledger-late", "ledger-met"],
        "a run that proves nothing is no row of the view"
    );
    assert_eq!(
        test_ids(&tests),
        ["automated:ledger-late", "automated:ledger-met"]
    );
    assert_eq!(
        counts,
        [
            json!({"origin": "automated", "verdict": "breached", "tests": 1}),
            json!({"origin": "automated", "verdict": "met", "tests": 1}),
        ]
    );
    let ledger = due_of(&register, "ledger");
    assert_eq!(
        ledger["last_test_id"], tests[0]["test_id"],
        "the last test of the due state is the newest test counted: {ledger}"
    );
    let vault = due_of(&register, "vault");
    assert_eq!(
        (&vault["state"], &vault["last_test_id"]),
        (&json!("never_tested"), &Value::Null),
        "a target whose DR runs proved nothing still needs a DR test: {vault}"
    );
}

#[test]
fn the_register_keeps_to_the_environments_it_is_asked_for() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    let mut staging = dr_run("staging-run", "orders", 1);
    if let Some(target) = staging.1.target.as_mut() {
        target.environment = Some("staging".into());
    }
    ingest(&writer, &[staging, dr_run("prod-run", "orders", 400)]);

    let scope = |envs: &[&str]| DrScope {
        envs: envs.iter().map(|e| (*e).to_string()).collect(),
        ..default_scope()
    };
    let states = |envs: &[&str]| -> Vec<(String, String)> {
        register_of(&store, &scope(envs))
            .iter()
            .map(|r| {
                (
                    r["target_environment"].as_str().unwrap().to_string(),
                    r["state"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };

    assert_eq!(
        states(&[]),
        [
            ("prod".to_string(), "overdue".to_string()),
            ("staging".into(), "ok".into())
        ]
    );
    assert_eq!(
        states(&["staging"]),
        [("staging".to_string(), "ok".to_string())]
    );
}

/// A lake as v24 left it: the same tables, no `dr_tests` view, and the
/// version set back to 24.
fn a_v24_lake(path: &std::path::Path) {
    let store = Store::open(path).unwrap();
    let writer = store.writer().unwrap();
    ingest(&writer, &[dr_run("old-run", "ledger", 30)]);
    let mut failover = exercise("ledger failover", ExerciseType::Failover, "ledger", 20);
    failover.recovery_time_s = Some(600.0);
    record(&writer, &failover, Review::Verified);
    for sql in [
        "DROP VIEW dr_tests",
        "UPDATE schema_meta SET value = 24 WHERE key = 'version'",
        // A lake of v24 has no ledger of schema steps.
        "DROP TABLE schema_ledger",
    ] {
        writer.execute(sql, []).unwrap();
    }
    assert_eq!(writer.schema_version().unwrap(), 24);
}

#[test]
fn a_v24_lake_gains_the_dr_history_and_keeps_its_runs_and_records() {
    let d = tempfile::TempDir::new().unwrap();
    let path = d.path().join("kronika.duckdb");
    a_v24_lake(&path);
    {
        let reader = Store::at(&path).read_only().unwrap();
        assert!(
            reader.query_json_rows("SELECT * FROM dr_tests").is_err(),
            "the v24 lake has no view"
        );
    }

    // Opening twice proves the migration is idempotent.
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.writer().unwrap().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
    }
    let store = Store::open(&path).unwrap();

    let rows = view_rows(&store);
    let origins: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| {
            (
                r["origin"].as_str().unwrap(),
                r["verdict"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(origins.len(), 2, "{rows:?}");
    assert!(origins.contains(&("automated", "met")), "{rows:?}");
    assert!(origins.contains(&("manual", "not_measured")), "{rows:?}");
    let register = register_of(&store, &default_scope());
    assert_eq!(register.len(), 1, "{register:?}");
    assert_eq!(register[0]["state"], "ok");
    assert_eq!(register[0]["last_test_at_ns"], AS_OF - 20 * DAY);
}

/// The test ids of `rows`, in their order.
fn test_ids(rows: &[Value]) -> Vec<&str> {
    rows.iter()
        .map(|r| r["test_id"].as_str().unwrap())
        .collect()
}

/// A page of the DR tests of `store`, at most `limit` long.
fn page_of(
    store: &Store,
    scope: &DrScope,
    filter: &DrTestFilter,
    after: Option<&DrTestPosition>,
    limit: u32,
) -> Vec<Value> {
    store
        .read_only()
        .unwrap()
        .dr_tests_page(scope, filter, after, limit)
        .unwrap()
}

/// Where `row` stands in the order of a page.
fn position_of(row: &Value) -> DrTestPosition {
    (
        row["executed_at_ns"].as_i64().unwrap(),
        row["test_id"].as_str().unwrap().to_string(),
    )
}

#[test]
fn the_dr_tests_come_newest_first_and_a_page_goes_on_after_its_last_test() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    let Seeded {
        catalog, ledger, ..
    } = seed_register(&writer);
    // The aborted run of `orders` is no test. This one ran at the same
    // time as the run that names no target.
    ingest(&writer, &[dr_run("orders-1", "orders", 1)]);
    let all = DrTestFilter::default();
    let catalog = format!("manual:{catalog}");
    let ledger = format!("manual:{ledger}");

    let first = page_of(&store, &default_scope(), &all, None, 3);
    let after_first = position_of(first.last().unwrap());
    let second = page_of(&store, &default_scope(), &all, Some(&after_first), 3);
    let after_second = position_of(second.last().unwrap());
    let third = page_of(&store, &default_scope(), &all, Some(&after_second), 3);

    assert_eq!(
        test_ids(&first),
        [
            "automated:nowhere",
            "automated:orders-1",
            "automated:orders-10"
        ],
        "two tests of the same time come by their id"
    );
    assert_eq!(
        test_ids(&second),
        [
            "automated:payments-100",
            "automated:billing-200",
            catalog.as_str()
        ]
    );
    assert_eq!(test_ids(&third), [ledger.as_str()]);
    assert_eq!(first[2], {
        let rows = view_rows(&store);
        row_of(&rows, "orders-10").clone()
    });
    let tie = (AS_OF - DAY, "automated:nowhere".to_string());
    assert_eq!(
        test_ids(&page_of(&store, &default_scope(), &all, Some(&tie), 1)),
        ["automated:orders-1"],
        "a page goes on with the next test of the same time"
    );
}

#[test]
fn a_filter_keeps_the_dr_tests_of_one_target_in_one_period_and_scope() {
    let (_d, store) = temp_store();
    seed_register(&store.writer().unwrap());
    let ids = |scope: &DrScope, filter: &DrTestFilter| -> Vec<String> {
        test_ids(&page_of(&store, scope, filter, None, 100))
            .into_iter()
            .map(str::to_string)
            .collect()
    };

    let orders = DrTestFilter {
        target: Some("orders".into()),
        ..DrTestFilter::default()
    };
    assert_eq!(
        ids(&default_scope(), &orders),
        ["automated:orders-10"],
        "the aborted run is no test"
    );
    let period = DrTestFilter {
        from_ns: Some(AS_OF - 200 * DAY),
        to_ns: Some(AS_OF - 10 * DAY),
        ..DrTestFilter::default()
    };
    assert_eq!(
        ids(&default_scope(), &period),
        [
            "automated:orders-10",
            "automated:payments-100",
            "automated:billing-200"
        ],
        "both ends of the period are in it"
    );
    let prod = DrScope {
        envs: vec!["prod".into()],
        ..default_scope()
    };
    let recent = DrTestFilter {
        from_ns: Some(AS_OF - 10 * DAY),
        ..DrTestFilter::default()
    };
    assert_eq!(
        ids(&prod, &recent),
        ["automated:orders-10"],
        "a run with no target is in no environment"
    );
    let staging = DrScope {
        envs: vec!["staging".into()],
        ..default_scope()
    };
    assert_eq!(
        ids(&staging, &DrTestFilter::default()),
        Vec::<String>::new()
    );
}

#[test]
fn the_dr_tests_are_counted_per_origin_and_verdict() {
    let (_d, store) = temp_store();
    seed_register(&store.writer().unwrap());
    let reader = store.read_only().unwrap();

    let counts = reader
        .dr_test_counts(&default_scope(), &DrTestFilter::default())
        .unwrap();
    let orders = reader
        .dr_test_counts(
            &default_scope(),
            &DrTestFilter {
                target: Some("orders".into()),
                to_ns: Some(AS_OF - 5 * DAY),
                ..DrTestFilter::default()
            },
        )
        .unwrap();

    assert_eq!(
        counts,
        [
            json!({"origin": "automated", "verdict": "met", "tests": 4}),
            json!({"origin": "manual", "verdict": "not_measured", "tests": 2}),
        ]
    );
    assert_eq!(
        orders,
        [json!({"origin": "automated", "verdict": "met", "tests": 1})]
    );
}

#[test]
fn each_target_of_the_register_has_its_last_test_and_the_targets_it_is_held_to() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    ingest(&writer, &[dr_run("orders-10", "orders", 10)]);
    let mut failover = exercise("ledger failover", ExerciseType::Failover, "ledger", 20);
    failover.recovery_time_s = Some(600.0);
    failover.exercise.rto_target_s = Some(900.0);
    let ledger = record(&writer, &failover, Review::Verified);
    let mut ledger_plan = plan(
        "ledger failover",
        ExerciseType::Failover,
        "ledger",
        5,
        Some(90),
    );
    ledger_plan.rto_target_s = Some(300.0);
    ledger_plan.rpo_target_s = Some(30.0);
    let ledger_plan = writer.create_manual_plan(&ledger_plan, "alice").unwrap();
    let mut archive_plan = plan("archive backup", ExerciseType::Backup, "archive", 20, None);
    archive_plan.rto_target_s = Some(120.0);
    archive_plan.rpo_target_s = Some(60.0);
    writer.create_manual_plan(&archive_plan, "alice").unwrap();
    drop(writer);
    let reader = store.read_only().unwrap();

    let rows = reader.dr_targets(&default_scope(), None, AS_OF).unwrap();

    let targets: Vec<&str> = rows
        .iter()
        .map(|r| r["target_system"].as_str().unwrap())
        .collect();
    assert_eq!(targets, ["archive", "ledger", "orders"]);
    assert_eq!(
        due_of(&rows, "ledger"),
        &json!({
            "target_system": "ledger",
            "target_environment": "prod",
            "state": "ok",
            "last_test_id": format!("manual:{ledger}"),
            "last_test_at_ns": AS_OF - 20 * DAY,
            "last_test_origin": "manual",
            "last_test_verdict": "met",
            "next_due_at_ns": AS_OF + 70 * DAY,
            "interval_days": 90,
            "interval_source": "plan",
            "plan_id": ledger_plan,
            "plan_due_at_ns": AS_OF + 5 * DAY,
            "rto_target_s": 900.0,
            "rpo_target_s": 30.0,
            "rto_measured_s": 600.0,
            "rpo_measured_s": null,
            "recovered": true,
        }),
        "a target the last test sets none of comes from the plan"
    );
    let orders = due_of(&rows, "orders");
    assert_eq!(
        (
            &orders["last_test_origin"],
            &orders["last_test_verdict"],
            &orders["rto_target_s"],
            &orders["rto_measured_s"],
            &orders["recovered"],
        ),
        (
            &json!("automated"),
            &json!("met"),
            &json!(10.0),
            &json!(4.0),
            &json!(true)
        )
    );
    let archive = due_of(&rows, "archive");
    assert_eq!(
        (
            &archive["state"],
            &archive["last_test_origin"],
            &archive["rto_target_s"],
            &archive["rpo_target_s"],
            &archive["recovered"],
        ),
        (
            &json!("never_tested"),
            &Value::Null,
            &json!(120.0),
            &json!(60.0),
            &Value::Null
        ),
        "with no last test the targets are those of the plan"
    );

    let one = reader
        .dr_targets(&default_scope(), Some("ledger"), AS_OF)
        .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0]["target_system"], "ledger");
    let staging = DrScope {
        envs: vec!["staging".into()],
        ..default_scope()
    };
    assert!(reader.dr_targets(&staging, None, AS_OF).unwrap().is_empty());
}

/// A target is named when a run, a manual record or a manual plan in the
/// environments read carries it; a name nothing carries is not, and nor
/// is a target named only in another environment.
#[test]
fn a_target_is_named_by_a_run_a_record_or_a_plan_in_the_environments_read() {
    let (_d, store) = temp_store();
    let writer = store.writer().unwrap();
    ingest(&writer, &[dr_run("orders-10", "orders", 10)]);
    let failover = exercise("ledger failover", ExerciseType::Failover, "ledger", 20);
    record(&writer, &failover, Review::Verified);
    let archive = plan("archive backup", ExerciseType::Backup, "archive", 20, None);
    writer.create_manual_plan(&archive, "alice").unwrap();
    drop(writer);
    let reader = store.read_only().unwrap();
    let staging = DrScope {
        envs: vec!["staging".into()],
        ..default_scope()
    };

    for target in ["orders", "ledger", "archive"] {
        assert!(
            reader.dr_target_named(&default_scope(), target).unwrap(),
            "{target}"
        );
        assert!(
            !reader.dr_target_named(&staging, target).unwrap(),
            "{target} in staging"
        );
    }
    assert!(!reader.dr_target_named(&default_scope(), "ledgr").unwrap());
}
