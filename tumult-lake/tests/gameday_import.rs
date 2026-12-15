//! A game day that `tumult gameday run` ran, stored as the daemon stores a
//! campaign: the registry rows of the game day and its experiments, a
//! parent run and a child run for each experiment that ran. Each test works
//! on a real lake in a temp dir.

#![cfg(feature = "duckdb")]

use serde_json::{json, Value};
use tumult_core::types::{
    ExperimentStatus, GameDay, GameDayExperiment, GameDayJournal, ScoringConfig,
};
use tumult_lake::{
    definition_hash, definition_id, gameday_envelope, run_state, CampaignRecord, CampaignRun,
    GameDayImport, ImportStep, ImportedGameDay, RegisteredDefinition, Store, StoreError, Writer,
};

const TOON: &str = "title: drill\nexperiments[2]:\n  - path: a.toon\n  - path: b.toon\n";

fn lake() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

fn gameday() -> GameDay {
    GameDay {
        title: "drill".into(),
        description: None,
        tags: vec![],
        regulatory: None,
        load: None,
        experiments: ["a.toon", "b.toon"]
            .into_iter()
            .map(|path| GameDayExperiment {
                path: path.into(),
                compliance_maps: vec![],
            })
            .collect(),
        scoring: ScoringConfig::default(),
        plan: None,
    }
}

fn steps() -> Vec<ImportStep> {
    ["a", "b"]
        .into_iter()
        .map(|name| ImportStep {
            path: format!("{name}.toon"),
            toon: format!("title: step {name}\n"),
            title: format!("step {name}"),
        })
        .collect()
}

/// The campaign `id`: one run for each of `statuses`, in order.
fn campaign(id: &str, statuses: &[ExperimentStatus]) -> CampaignRecord {
    CampaignRecord {
        id: id.into(),
        started_at_ns: 1_000,
        ended_at_ns: 2_000,
        stopped: false,
        load_impact_tolerance: None,
        runs: statuses
            .iter()
            .zip(0_i64..)
            .map(|(status, index)| CampaignRun {
                experiment_id: format!("exp-{index}"),
                status: status.clone(),
                started_at_ns: 1_100 + index,
                ended_at_ns: 1_200 + index,
            })
            .collect(),
    }
}

fn import(
    writer: &Writer,
    campaign: &CampaignRecord,
    actor: Option<&str>,
) -> Result<ImportedGameDay, StoreError> {
    let (gameday, steps) = (gameday(), steps());
    writer.import_gameday(&GameDayImport {
        gameday: &gameday,
        toon: TOON,
        steps: &steps,
        campaign,
        actor,
    })
}

fn rows(store: &Store, sql: &str) -> Vec<Value> {
    store.read_only().unwrap().query_json_rows(sql).unwrap()
}

/// The registry ids of the two experiments, as the API registers them.
fn experiment_ids() -> Vec<String> {
    steps()
        .iter()
        .map(|step| definition_id(&definition_hash(&step.toon)))
        .collect()
}

#[test]
fn a_gameday_of_the_command_line_is_stored_as_a_campaign_of_the_daemon() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let ran = campaign(
        "day-1",
        &[ExperimentStatus::Completed, ExperimentStatus::Failed],
    );

    let stored = import(&writer, &ran, Some("operator")).unwrap();

    let ids = experiment_ids();
    let resolved = vec![
        ("a.toon".to_string(), ids[0].clone()),
        ("b.toon".to_string(), ids[1].clone()),
    ];
    let envelope = gameday_envelope(TOON, &resolved, &ScoringConfig::default());
    let gameday_id = definition_id(&definition_hash(&envelope));
    assert_eq!(
        stored,
        ImportedGameDay {
            gameday_id: gameday_id.clone(),
            campaign_id: "day-1".into(),
            imported: true,
        }
    );
    let registry = rows(
        &store,
        "SELECT id, name, kind, registered_by, definition_toon FROM run_registry ORDER BY name",
    );
    assert_eq!(registry.len(), 3, "{registry:?}");
    assert_eq!(registry[0]["id"], gameday_id.as_str());
    assert_eq!(registry[0]["name"], "drill");
    assert_eq!(registry[0]["kind"], "gameday");
    assert_eq!(registry[0]["definition_toon"], envelope.as_str());
    assert_eq!(registry[1]["id"], ids[0].as_str());
    assert_eq!(registry[1]["name"], "step a");
    assert_eq!(registry[1]["kind"], Value::Null);
    assert_eq!(registry[1]["registered_by"], "operator");
    assert_eq!(registry[2]["definition_toon"], "title: step b\n");

    let runs = rows(
        &store,
        "SELECT id, registry_id, state, params_json, experiment_id, queued_at_ns, \
         started_at_ns, ended_at_ns, gameday_id FROM runs ORDER BY queued_at_ns",
    );
    assert_eq!(
        runs,
        [
            json!({"id": "day-1", "registry_id": gameday_id, "state": "failed",
                   "params_json": {"source": "cli"}, "experiment_id": null,
                   "queued_at_ns": 1_000, "started_at_ns": 1_000, "ended_at_ns": 2_000,
                   "gameday_id": null}),
            json!({"id": "day-1-1", "registry_id": ids[0], "state": "passed",
                   "params_json": null, "experiment_id": "exp-0",
                   "queued_at_ns": 1_100, "started_at_ns": 1_100, "ended_at_ns": 1_200,
                   "gameday_id": "day-1"}),
            json!({"id": "day-1-2", "registry_id": ids[1], "state": "failed",
                   "params_json": null, "experiment_id": "exp-1",
                   "queued_at_ns": 1_101, "started_at_ns": 1_101, "ended_at_ns": 1_201,
                   "gameday_id": "day-1"}),
        ]
    );
    let audit = rows(
        &store,
        "SELECT run_id, event, detail, actor FROM run_audit ORDER BY run_id",
    );
    assert_eq!(
        audit,
        ["day-1", "day-1-1", "day-1-2"]
            .iter()
            .map(|run| json!({"run_id": run, "event": "imported",
                              "detail": "tumult gameday run", "actor": "operator"}))
            .collect::<Vec<_>>()
    );
    let reader = store.read_only().unwrap();
    for run in ["day-1", "day-1-1", "day-1-2"] {
        assert!(reader.verify_run_audit_chain(run).unwrap(), "{run}");
    }
}

#[test]
fn the_same_campaign_again_stores_nothing_more() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let ran = campaign(
        "day-1",
        &[ExperimentStatus::Completed, ExperimentStatus::Completed],
    );
    let first = import(&writer, &ran, None).unwrap();

    let again = import(&writer, &ran, None).unwrap();

    assert!(first.imported);
    assert_eq!(
        again,
        ImportedGameDay {
            imported: false,
            ..first
        }
    );
    let counts = rows(
        &store,
        "SELECT (SELECT count(*) FROM run_registry) AS registry, \
         (SELECT count(*) FROM runs) AS runs, (SELECT count(*) FROM run_audit) AS audit",
    );
    assert_eq!(counts, [json!({"registry": 3, "runs": 3, "audit": 3})]);
}

#[test]
fn a_gameday_joins_the_registered_gameday_of_the_same_text() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let ids = experiment_ids();
    let resolved = vec![
        ("a.toon".to_string(), ids[0].clone()),
        ("b.toon".to_string(), ids[1].clone()),
    ];
    let envelope = gameday_envelope(TOON, &resolved, &ScoringConfig::default());
    let registered = |text: &str, name: &str| RegisteredDefinition {
        id: definition_id(&definition_hash(text)),
        name: name.into(),
        definition_toon: text.into(),
        content_hash: definition_hash(text),
        registered_at_ns: 1,
        registered_by: Some("planner".into()),
    };
    for step in steps() {
        writer
            .register_definition(&registered(&step.toon, "registered step"))
            .unwrap();
    }
    writer
        .register_gameday_definition(&registered(&envelope, "registered drill"))
        .unwrap();

    let stored = import(
        &writer,
        &campaign("day-1", &[ExperimentStatus::Completed]),
        None,
    )
    .unwrap();

    assert_eq!(
        stored.gameday_id,
        definition_id(&definition_hash(&envelope))
    );
    let registry = rows(
        &store,
        "SELECT name, registered_by FROM run_registry ORDER BY name",
    );
    assert_eq!(
        registry,
        [
            json!({"name": "registered drill", "registered_by": "planner"}),
            json!({"name": "registered step", "registered_by": "planner"}),
            json!({"name": "registered step", "registered_by": "planner"}),
        ]
    );
}

#[test]
fn a_campaign_that_stopped_is_aborted_and_keeps_the_load_it_measured() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let mut ran = campaign("day-1", &[ExperimentStatus::Completed]);
    ran.stopped = true;
    ran.load_impact_tolerance = Some(0.8);

    import(&writer, &ran, None).unwrap();

    let parent = rows(
        &store,
        "SELECT state, params_json FROM runs WHERE id = 'day-1'",
    );
    assert_eq!(
        parent,
        [json!({"state": "aborted",
                "params_json": {"source": "cli", "load_impact_tolerance": 0.8}})]
    );
}

/// The steps of the game day of these tests, each experiment in the
/// environment given for it, or in none.
fn steps_in(environments: [Option<&str>; 2]) -> Vec<ImportStep> {
    ["a", "b"]
        .into_iter()
        .zip(environments)
        .map(|(name, environment)| {
            let target = environment.map_or_else(String::new, |environment| {
                format!("target:\n  system: shop\n  environment: {environment}\n")
            });
            ImportStep {
                path: format!("{name}.toon"),
                toon: format!("title: step {name}\n{target}"),
                title: format!("step {name}"),
            }
        })
        .collect()
}

#[test]
fn a_campaign_is_in_the_environment_that_all_its_experiments_name() {
    let cases = [
        (
            [Some("lab"), Some("lab")],
            json!({"source": "cli", "env": "lab"}),
        ),
        ([Some("lab"), Some("demo")], json!({"source": "cli"})),
        ([None, Some("lab")], json!({"source": "cli"})),
        ([None, None], json!({"source": "cli"})),
    ];
    for (environments, params) in cases {
        let (_dir, store) = lake();
        let writer = store.writer().unwrap();
        let (gameday, steps) = (gameday(), steps_in(environments));
        let ran = campaign(
            "day-1",
            &[ExperimentStatus::Completed, ExperimentStatus::Completed],
        );

        writer
            .import_gameday(&GameDayImport {
                gameday: &gameday,
                toon: TOON,
                steps: &steps,
                campaign: &ran,
                actor: None,
            })
            .unwrap();

        let parent = rows(&store, "SELECT params_json FROM runs WHERE id = 'day-1'");
        assert_eq!(parent, [json!({"params_json": params})], "{environments:?}");
    }
}

#[test]
fn a_campaign_of_more_runs_than_experiments_is_refused_and_stores_nothing() {
    let (_dir, store) = lake();
    let writer = store.writer().unwrap();
    let ran = campaign(
        "day-1",
        &[
            ExperimentStatus::Completed,
            ExperimentStatus::Completed,
            ExperimentStatus::Completed,
        ],
    );

    let refused = import(&writer, &ran, None).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "internal store error: the campaign day-1 holds 3 runs and its GameDay 2 experiments"
    );
    let counts = rows(
        &store,
        "SELECT (SELECT count(*) FROM run_registry) AS registry, \
         (SELECT count(*) FROM runs) AS runs",
    );
    assert_eq!(counts, [json!({"registry": 0, "runs": 0})]);
}

#[test]
fn the_campaign_of_a_gameday_journal_is_what_ran() {
    let run = |id: &str, status: &str, start: i64| {
        json!({"experiment_title": "step", "experiment_id": id, "status": status,
               "started_at_ns": start, "ended_at_ns": start + 5, "duration_ms": 5,
               "method_results": [], "rollback_results": []})
    };
    // The load part of the score of the command, and where it stopped.
    let journal = |load: Value, stopped: Value| -> GameDayJournal {
        serde_json::from_value(json!({
            "gameday_id": "gd-1", "title": "drill", "started_at_ns": 10, "ended_at_ns": 90,
            "duration_s": 0.08,
            "experiment_journals": [run("e-1", "completed", 20), run("e-2", "failed", 40)],
            "load_result": null, "regulatory": null, "stopped": stopped,
            "resilience_score": {"pass_rate": 0.5, "load_impact_tolerance": load,
                                 "compliance_coverage": 1.0, "overall": 0.6},
        }))
        .unwrap()
    };
    let stop = json!({"experiment": "c.toon", "position": 3, "reason": "cancelled"});

    let measured = CampaignRecord::of(&journal(json!(0.7), stop));
    let failed_load = CampaignRecord::of(&journal(json!(0.0), Value::Null));
    let unmeasured = CampaignRecord::of(&journal(Value::Null, Value::Null));

    assert_eq!(
        measured,
        CampaignRecord {
            id: "gd-1".into(),
            started_at_ns: 10,
            ended_at_ns: 90,
            stopped: true,
            load_impact_tolerance: Some(0.7),
            runs: vec![
                CampaignRun {
                    experiment_id: "e-1".into(),
                    status: ExperimentStatus::Completed,
                    started_at_ns: 20,
                    ended_at_ns: 25,
                },
                CampaignRun {
                    experiment_id: "e-2".into(),
                    status: ExperimentStatus::Failed,
                    started_at_ns: 40,
                    ended_at_ns: 45,
                },
            ],
        }
    );
    assert!(!failed_load.stopped);
    assert_eq!(failed_load.load_impact_tolerance, Some(0.0));
    assert_eq!(unmeasured.load_impact_tolerance, None);
}

#[test]
fn a_run_ends_in_the_state_of_its_journal() {
    let cases = [
        (ExperimentStatus::Completed, run_state::PASSED),
        (ExperimentStatus::Deviated, run_state::DEVIATED),
        (ExperimentStatus::Failed, run_state::FAILED),
        (ExperimentStatus::Aborted, run_state::ABORTED),
        (ExperimentStatus::Interrupted, run_state::ABORTED),
        (ExperimentStatus::Halted, run_state::ABORTED),
    ];
    for (status, state) in cases {
        assert_eq!(run_state::of_status(&status), state, "{status:?}");
    }
}

#[test]
fn a_campaign_takes_the_outcome_of_its_steps() {
    use run_state::{campaign_outcome, ABORTED, DEVIATED, FAILED, ORPHANED, PASSED};
    // A failed or orphaned step fails the campaign, whatever passed.
    assert_eq!(campaign_outcome(&[PASSED, FAILED], 0.0), FAILED);
    assert_eq!(campaign_outcome(&[PASSED, ORPHANED], 0.0), FAILED);
    // Three of four passed: at the threshold of 0.75 it passed.
    assert_eq!(
        campaign_outcome(&[PASSED, PASSED, PASSED, ABORTED], 0.75),
        PASSED
    );
    assert_eq!(
        campaign_outcome(&[PASSED, PASSED, PASSED, ABORTED], 0.8),
        DEVIATED
    );
    // One of four is a share of 0.25.
    assert_eq!(
        campaign_outcome(&[PASSED, ABORTED, ABORTED, ABORTED], 0.3),
        DEVIATED
    );
    assert_eq!(
        campaign_outcome(&[PASSED, ABORTED, ABORTED, ABORTED], 0.25),
        PASSED
    );
    // No step: a share of 0.
    assert_eq!(campaign_outcome(&[], 0.1), DEVIATED);
    assert_eq!(campaign_outcome(&[], 0.0), PASSED);
}

#[test]
fn a_definition_is_keyed_by_the_sha_256_of_its_text() {
    let hash = definition_hash("abc");
    assert_eq!(
        hash,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(definition_id(&hash), "reg-ba7816bf8f01");
    assert_eq!(definition_id("abc"), "reg-abc");
}

#[test]
fn the_envelope_of_a_gameday_holds_its_text_its_steps_and_its_scoring() {
    let envelope = gameday_envelope(
        TOON,
        &[("a.toon".to_string(), "reg-1".to_string())],
        &ScoringConfig::default(),
    );
    let read: Value = serde_json::from_str(&envelope).unwrap();
    assert_eq!(
        read,
        json!({
            "toon": TOON,
            "experiments": [{"path": "a.toon", "registry_id": "reg-1"}],
            "scoring": {"pass_threshold": 0.75, "mttr_target_s": 30.0, "recovery_required": false},
        })
    );
}
