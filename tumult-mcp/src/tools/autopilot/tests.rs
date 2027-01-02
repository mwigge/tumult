use super::*;

use crate::error::ToolError;
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, HaltRecord, Journal, Provider,
    RegulatoryMapping, RegulatoryRequirement,
};
use tumult_lake::DecisionRecord;

const TOPOLOGY_TOML: &str = r#"
    [[service]]
    name = "gateway"
    depends_on = ["api"]
    tier = "edge"

    [[service]]
    name = "api"
    depends_on = ["db"]
    owner = "team-core"

    [[service]]
    name = "db"
    tier = "data"
"#;

/// Create an empty analytics store and return its path.
fn empty_store(dir: &std::path::Path) -> std::path::PathBuf {
    let db = dir.join("analytics.duckdb");
    drop(tumult_lake::AnalyticsStore::open(&db).unwrap());
    db
}

/// Seed a store with a guard-halted (broken) run: a DORA-mapped experiment
/// targeting `svc:db` that deviated, so the control is Broken on that
/// service and the lineage yields recommendation candidates (same recipe as
/// the topology tool tests). The run used the plugin of the test catalog on
/// `svc:db`, so that plugin is the one that fits `svc:db`.
fn seed_broken_store(dir: &std::path::Path) -> std::path::PathBuf {
    let db = dir.join("analytics.duckdb");
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let exp = Experiment {
        title: "DB failover drill".into(),
        method: vec![Activity {
            name: "kill-primary".into(),
            activity_type: ActivityType::Action,
            provider: Provider::Native {
                plugin: "test-topology-plugin".into(),
                function: "kill_primary".into(),
                arguments: std::collections::HashMap::from([(
                    "upstream".into(),
                    serde_json::Value::String("db:5432".into()),
                )]),
            },
            ..Default::default()
        }],
        regulatory: Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 25".into(),
                description: "Testing of ICT tools and systems".into(),
                evidence: "scenario-based fault injection".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..Default::default()
    };
    let journal = Journal {
        target_version: None,
        target: None,
        experiment_title: "DB failover drill".into(),
        experiment_id: "run-broken-1".into(),
        status: ExperimentStatus::Deviated,
        started_at_ns: 1,
        ended_at_ns: 2,
        duration_ms: 1,
        steady_state_before: None,
        steady_state_after: None,
        method_results: vec![],
        rollback_results: vec![],
        rollback_failures: 0,
        kind: tumult_core::types::TestKind::default(),
        objectives: None,
        probe_samples: vec![],
        estimate: None,
        baseline_result: None,
        during_result: None,
        post_result: None,
        load_result: None,
        analysis: None,
        regulatory: None,
        halt: Some(HaltRecord {
            guard_name: "p95_latency".into(),
            observed: Some("2.5s".into()),
            safe_condition: "range [0, 1s]".into(),
            breach_count: 3,
            breached_at_ns: 2,
            time_to_halt_ms: 800,
            rollback_ms: 87,
        }),
        blast_radius: None,
        slo_impacts: vec![],
        tool_policy: None,
        people: None,
        planned_outages: vec![],
        looks: None,
    };
    store
        .ingest_journal_with_experiment(&journal, Some(&exp))
        .unwrap();
    db
}

/// Point script-plugin discovery at a temp catalog with one action so the
/// recommender has a non-empty catalog regardless of the host machine.
/// Discovery stays pinned there for as long as the returned guard lives.
fn with_plugin_catalog(dir: &std::path::Path) -> crate::tools::test_support::PluginsGuard {
    let plugin_dir = dir.join("catalog").join("test-topology-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let manifest = tumult_plugin::manifest::ScriptPluginManifest {
        name: "test-topology-plugin".into(),
        version: "0.1.0".into(),
        description: "test catalog".into(),
        actions: vec![tumult_plugin::manifest::ScriptAction {
            name: "test-inject".into(),
            script: "actions/test-inject.sh".into(),
            description: "test action".into(),
            arguments: Vec::new(),
            programs: Vec::new(),
            on_a_service: tumult_plugin::manifest::OnAService::default(),
            entry_names: None,
            docker_socket: false,
        }],
        probes: vec![],
    };
    let toon = tumult_core::toon::write(&manifest).unwrap();
    std::fs::write(plugin_dir.join("plugin.toon"), toon).unwrap();
    crate::tools::test_support::plugin_path_guard(&dir.join("catalog"))
}

/// Write an enabled policy binding the test catalog's action to a trivial
/// echo experiment (playbook). Returns the policy path.
fn write_enabled_policy(dir: &std::path::Path) -> std::path::PathBuf {
    let playbook = crate::tools::test_support::write_valid_experiment(dir);
    let policy_path = dir.join("autopilot.toml");
    std::fs::write(
        &policy_path,
        format!(
            "[autopilot]\nenabled = true\n\n\
             [[autopilot.playbook]]\n\
             plugin = \"test-topology-plugin\"\n\
             action = \"test-inject\"\n\
             experiment = \"{playbook}\"\n"
        ),
    )
    .unwrap();
    policy_path
}

/// Minimal decision row for seeding the status/respond/export tests
/// directly (no recommender in the loop).
fn decision(id: &str, verdict: &str) -> DecisionRecord {
    DecisionRecord {
        id: id.into(),
        decided_at_ns: 1_000,
        trigger: "staleness".into(),
        service_id: "svc:db".into(),
        tier: Some("data".into()),
        plugin: "tumult-db".into(),
        action: "kill-primary".into(),
        article_id: "compliance:DORA/Art. 25".into(),
        score: 1.5,
        reasons: serde_json::json!(["seeded"]),
        confidence: "high".into(),
        playbook: None,
        validator: serde_json::json!({}),
        verdict: verdict.into(),
        gate_rules: serde_json::json!([]),
        gate_detail: serde_json::json!({}),
        policy_hash: "test-hash".into(),
        autonomy_score: None,
    }
}

/// A seeded decision bound to a concrete playbook file and policy hash — the
/// shape the approval re-gate needs to re-evaluate.
fn decision_bound(id: &str, verdict: &str, playbook: &str, policy_hash: &str) -> DecisionRecord {
    let mut record = decision(id, verdict);
    record.playbook = Some(playbook.into());
    record.policy_hash = policy_hash.into();
    record
}

#[test]
fn once_without_execute_records_decisions_and_graph_lineage() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = seed_broken_store(dir.path());
    crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None).unwrap();
    let _plugins = with_plugin_catalog(dir.path());
    let policy_path = write_enabled_policy(dir.path());

    let report = autopilot_once(
        db.to_str().unwrap(),
        policy_path.to_str().unwrap(),
        false,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();

    // Every gated candidate is a decision with a verdict; nothing ran.
    let decisions = report.structured["decisions"].as_array().unwrap();
    assert!(!decisions.is_empty(), "expected at least one decision");
    for d in decisions {
        let verdict = d["verdict"].as_str().unwrap();
        assert!(
            matches!(verdict, "enact" | "downgrade" | "propose" | "veto"),
            "unexpected verdict {verdict}"
        );
        assert!(d["run_status"].is_null(), "execute=false must not run");
    }
    assert_eq!(report.structured["executed"], false);
    assert_eq!(report.structured["enacted"], 0);
    assert!(report.text.contains("autopilot pass:"), "{}", report.text);

    // Audit-before-act: rows persisted and mirrored into the graph.
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let rows = tumult_query::autopilot_decisions(&store, None, 100).unwrap();
    assert_eq!(rows.len(), decisions.len(), "every decision must persist");
    let recs = tumult_query::graph_query(&store, "recommendation", None).unwrap();
    assert!(
        !recs.is_empty(),
        "each decision must mirror a recommendation node"
    );
}

#[test]
fn once_with_disabled_policy_is_an_error() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let policy_path = dir.path().join("autopilot.toml");
    std::fs::write(&policy_path, "[autopilot]\nenabled = false\n").unwrap();

    let err = autopilot_once(
        db.to_str().unwrap(),
        policy_path.to_str().unwrap(),
        false,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    assert!(err.to_string().contains("disabled"), "{err}");
}

#[test]
fn status_filters_by_verdict_and_honors_limit() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision("d-prop", "propose"))
            .unwrap();
        store
            .insert_autopilot_decision(&decision("d-veto", "veto"))
            .unwrap();
    }

    let all = autopilot_status(db.to_str().unwrap(), None, None).unwrap();
    assert_eq!(all.structured["count"], 2);

    let proposed = autopilot_status(db.to_str().unwrap(), Some("propose"), None).unwrap();
    assert_eq!(proposed.structured["count"], 1);
    let items = proposed.structured["decisions"].as_array().unwrap();
    assert_eq!(items[0]["id"], "d-prop");
    assert_eq!(items[0]["verdict"], "propose");
    assert!(proposed.text.contains("[propose]"), "{}", proposed.text);

    let limited = autopilot_status(db.to_str().unwrap(), None, Some(1)).unwrap();
    assert_eq!(limited.structured["count"], 1);
}

/// The end of a status line is what the validator found: the hollow
/// reasons, else the blockers, else nothing.
#[test]
fn a_status_line_ends_with_what_the_validator_found() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let with = |id: &str, validator: serde_json::Value| {
        let mut record = decision(id, "propose");
        record.validator = validator;
        record
    };
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        for record in [
            with(
                "d-plain",
                serde_json::json!({"enactable": true, "hollow": [], "blockers": []}),
            ),
            with(
                "d-block",
                serde_json::json!({"hollow": [], "blockers": ["no rollback declared", "2 faults"]}),
            ),
            with(
                "d-both",
                serde_json::json!({"hollow": ["no fault"], "blockers": ["no rollback declared"]}),
            ),
        ] {
            store.insert_autopilot_decision(&record).unwrap();
        }
    }

    let status = autopilot_status(db.to_str().unwrap(), None, None).unwrap();
    let line = |id: &str| {
        status
            .text
            .lines()
            .find(|l| l.starts_with(id))
            .unwrap_or_else(|| panic!("no line for {id}: {}", status.text))
    };
    assert!(
        line("d-block").ends_with(" — staleness — blockers: no rollback declared; 2 faults"),
        "{}",
        line("d-block")
    );
    assert!(
        line("d-both").ends_with(" — staleness — hollow: no fault"),
        "{}",
        line("d-both")
    );
    assert!(
        line("d-plain").ends_with(" — staleness"),
        "{}",
        line("d-plain")
    );
}

#[test]
fn respond_deny_appends_the_veto_feedback_event() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision("d-prop", "propose"))
            .unwrap();
    }

    let report = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        false,
        Some("too risky"),
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    assert_eq!(report.structured["decision_id"], "d-prop");
    assert_eq!(report.structured["action"], "human_denied");

    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("human_denied"));
    drop(store);

    // A decision takes exactly one human response.
    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    assert!(err.to_string().contains("already resolved"), "{err}");
}

#[test]
fn respond_on_unknown_decision_is_not_found() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let err = autopilot_respond(
        db.to_str().unwrap(),
        "no-such-id",
        true,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    assert!(matches!(err, ToolError::NotFound(_)), "{err}");
    assert_eq!(
        err.to_string(),
        "not found: no decision has the id or the prefix no-such-id"
    );
}

/// A store with a waiting decision for each id, the first one the newest.
fn store_with_waiting_decisions(dir: &std::path::Path, ids: &[&str]) -> std::path::PathBuf {
    let db = empty_store(dir);
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    for (age, id) in (0_i64..).zip(ids) {
        let mut record = decision(id, "propose");
        record.decided_at_ns = 1_000_000 - age;
        store.insert_autopilot_decision(&record).unwrap();
    }
    db
}

/// The latest event of each decision, in the order of `ids`.
fn latest_events(db: &std::path::Path, ids: &[&str]) -> Vec<Option<String>> {
    let store = tumult_lake::AnalyticsStore::open(db).unwrap();
    ids.iter()
        .map(|id| {
            tumult_query::autopilot_decision(&store, id)
                .unwrap()
                .unwrap()
                .last_event
        })
        .collect()
}

#[test]
fn respond_takes_the_start_of_an_id_that_names_one_decision() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = store_with_waiting_decisions(dir.path(), &["a1b2c3d4-0001", "e5f6a7b8-0002"]);

    let report = autopilot_respond(
        db.to_str().unwrap(),
        "a1b2c3d4",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect("the start of one id names that decision");
    assert_eq!(report.text, "human_denied: a1b2c3d4-0001");
    assert_eq!(report.structured["decision_id"], "a1b2c3d4-0001");
    assert_eq!(
        latest_events(&db, &["a1b2c3d4-0001", "e5f6a7b8-0002"]),
        [Some("human_denied".to_string()), None]
    );
}

#[test]
fn respond_takes_a_full_id_that_is_also_the_start_of_another() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = store_with_waiting_decisions(dir.path(), &["d1", "d10"]);

    let report = autopilot_respond(
        db.to_str().unwrap(),
        "d1",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect("a full id names its own decision");
    assert_eq!(report.structured["decision_id"], "d1");
    assert_eq!(
        latest_events(&db, &["d1", "d10"]),
        [Some("human_denied".to_string()), None]
    );
}

#[test]
fn respond_refuses_a_start_that_two_decisions_share_and_names_both() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = store_with_waiting_decisions(dir.path(), &["ab-new", "ab-old"]);

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "ab",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("a start of two ids names no decision");
    assert!(matches!(err, ToolError::InvalidInput(_)), "{err}");
    assert_eq!(
        err.to_string(),
        "invalid input: the prefix ab matches 2 decisions: ab-new, ab-old. Give more of the id"
    );
    assert_eq!(latest_events(&db, &["ab-new", "ab-old"]), [None, None]);
}

#[test]
fn respond_names_the_ten_newest_matches_and_counts_the_rest() {
    let dir = tempfile::TempDir::new().unwrap();
    let ids: Vec<String> = (1..=12).map(|n| format!("ab-{n:02}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let db = store_with_waiting_decisions(dir.path(), &ids);

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "ab",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("a start of twelve ids names no decision");
    assert_eq!(
        err.to_string(),
        "invalid input: the prefix ab matches 12 decisions: ab-01, ab-02, ab-03, ab-04, \
         ab-05, ab-06, ab-07, ab-08, ab-09, ab-10 and 2 more. Give more of the id"
    );
}

#[test]
fn respond_refuses_an_empty_id_even_with_one_decision_in_the_store() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = store_with_waiting_decisions(dir.path(), &["d-prop"]);

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("an empty id names no decision");
    assert_eq!(err.to_string(), "invalid input: a decision id is required");
    assert_eq!(latest_events(&db, &["d-prop"]), [None]);
}

#[test]
fn export_writes_both_parquet_tables() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision("d-exp", "enact"))
            .unwrap();
    }

    let out = dir.path().join("archive");
    let report = autopilot_export(db.to_str().unwrap(), out.to_str().unwrap()).unwrap();
    assert_eq!(report.structured["dir"], out.to_str().unwrap());
    assert!(out.join("autopilot_decisions.parquet").exists());
    assert!(out.join("autopilot_events.parquet").exists());
}

// ── Concurrency veto (#3) ──────────────────────────────────────

#[test]
fn once_with_enactment_in_flight_vetoes_enact_verdicts() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = seed_broken_store(dir.path());
    crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None).unwrap();
    let _plugins = with_plugin_catalog(dir.path());
    let policy_path = write_enabled_policy(dir.path());

    // The same pass that yields decisions with no enactment in flight must
    // veto every enact verdict once the ledger reads 1 — and with
    // execute=true nothing may run.
    let report = autopilot_once(
        db.to_str().unwrap(),
        policy_path.to_str().unwrap(),
        true,
        None,
        1,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    let decisions = report.structured["decisions"].as_array().unwrap();
    assert!(!decisions.is_empty(), "expected at least one decision");
    assert_eq!(
        report.structured["enacted"], 0,
        "a concurrent enactment must veto every enact verdict"
    );
    assert!(
        decisions.iter().all(|d| d["run_status"].is_null()),
        "vetoed decisions must not run: {decisions:?}"
    );
    let vetoed_on_concurrency = decisions.iter().any(|d| {
        d["verdict"] == "veto"
            && d["detail"]
                .as_str()
                .unwrap_or_default()
                .contains("no_concurrent")
    });
    assert!(
        vetoed_on_concurrency,
        "at least one decision must veto on ambient.no_concurrent_experiment: {decisions:?}"
    );
    assert!(
        !dir.path().join("autopilot-journals").exists(),
        "no playbook journal may be written when the gate vetoes"
    );
}

/// A veto names the rule that fired. Only a hollow one adds its reasons.
#[test]
fn the_line_of_a_veto_on_another_rule_is_the_rule_alone() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = seed_broken_store(dir.path());
    crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None).unwrap();
    let _plugins = with_plugin_catalog(dir.path());
    let policy_path = write_enabled_policy(dir.path());

    let report = autopilot_once(
        db.to_str().unwrap(),
        policy_path.to_str().unwrap(),
        false,
        None,
        1,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();

    let vetoes: Vec<&str> = report
        .text
        .lines()
        .filter(|l| l.contains("no_concurrent"))
        .collect();
    assert!(!vetoes.is_empty(), "{}", report.text);
    for line in vetoes {
        assert!(line.starts_with("[veto] "), "{line}");
        assert!(
            line.ends_with(" — ambient.no_concurrent_experiment"),
            "{line}"
        );
    }
}

// ── Approval re-gate (#2) ──────────────────────────────────────

#[test]
fn respond_approve_requires_policy_path() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision("d-prop", "propose"))
            .unwrap();
    }

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    assert!(err.to_string().contains("policy_path is required"), "{err}");

    // The usage error is validated before any event is appended: the
    // decision must remain unanswered.
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert!(
        !matches!(
            status.last_event.as_deref(),
            Some("human_approved" | "human_denied")
        ),
        "no response event may be recorded: {:?}",
        status.last_event
    );
}

#[test]
fn respond_approve_refused_when_policy_changed() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let playbook = crate::tools::test_support::write_valid_experiment(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision_bound("d-prop", "propose", &playbook, "old-hash"))
            .unwrap();
    }
    let policy_path = write_enabled_policy(dir.path());

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        None,
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    assert!(err.to_string().contains("approval refused"), "{err}");
    assert!(err.to_string().contains("policy changed"), "{err}");

    // The refusal is part of the audit trail, after the human response.
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("re_gate_refused"));
    drop(store);
    assert!(
        !dir.path().join("autopilot-journals").exists(),
        "a refused approval must not run the playbook"
    );
}

#[test]
fn respond_approve_refused_when_gate_now_vetoes() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let playbook = crate::tools::test_support::write_valid_experiment(dir.path());
    let policy_path = write_enabled_policy(dir.path());
    let hash = tumult_autopilot::policy_hash(&std::fs::read_to_string(&policy_path).unwrap());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision_bound("d-prop", "propose", &playbook, &hash))
            .unwrap();
    }

    // The policy hash matches, but the enactment ledger now reads 1: the
    // re-gate must veto the stale approval instead of executing it.
    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        Some("looks good"),
        Some(policy_path.to_str().unwrap()),
        1,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("approval refused by gate re-evaluation"),
        "{err}"
    );
    assert!(
        err.to_string().contains("no_concurrent_experiment"),
        "{err}"
    );

    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("re_gate_refused"));
    drop(store);
    assert!(
        !dir.path().join("autopilot-journals").exists(),
        "a vetoed re-gate must not run the playbook"
    );
}

#[test]
fn load_policy_parse_error_relays_no_file_content() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let policy_path = dir.path().join("autopilot.toml");
    // A secret-looking value in a malformed file must not be echoed back.
    std::fs::write(&policy_path, "[autopilot]\nenabled = \"hunter2-secret\n").unwrap();

    let err = autopilot_once(
        db.to_str().unwrap(),
        policy_path.to_str().unwrap(),
        false,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("invalid TOML"), "{msg}");
    assert!(
        !msg.contains("hunter2-secret"),
        "parse error must not relay file content: {msg}"
    );
}

/// An echo-backed probe whose output satisfies its tolerance — the guard
/// telemetry pre-flight runs it once and sees the safe condition hold.
fn echo_probe(name: &str) -> Activity {
    Activity {
        name: name.into(),
        activity_type: ActivityType::Probe,
        provider: Provider::Process {
            path: "echo".into(),
            arguments: vec!["hello".into()],
            env: std::collections::HashMap::new(),
            timeout_s: Some(5.0),
        },
        tolerance: Some(tumult_core::types::Tolerance::Exact {
            value: serde_json::Value::String("hello".into()),
        }),
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
        layer: None,
    }
}

/// Write an enact-eligible playbook: a steady-state probe, exactly one
/// fault, a rollback, and a guard whose pre-flight passes. Returns the path.
fn write_guarded_playbook(dir: &std::path::Path) -> String {
    write_playbook(dir, "playbook.toon", &guarded_playbook())
}

/// Write `exp` as `name` in `dir`; returns the path.
fn write_playbook(dir: &std::path::Path, name: &str, exp: &Experiment) -> String {
    let path = dir.join(name);
    std::fs::write(&path, tumult_core::toon::write(exp).unwrap()).unwrap();
    path.to_str().unwrap().to_string()
}

/// The enact-eligible playbook of [`write_guarded_playbook`].
fn guarded_playbook() -> Experiment {
    let fault = Activity {
        name: "inject".into(),
        activity_type: ActivityType::Action,
        ..echo_probe("inject")
    };
    let rollback = Activity {
        name: "rollback".into(),
        activity_type: ActivityType::Action,
        tolerance: None,
        ..echo_probe("rollback")
    };
    Experiment {
        title: "enact-eligible playbook".into(),
        steady_state_hypothesis: Some(tumult_core::types::Hypothesis {
            title: "target observable".into(),
            probes: vec![echo_probe("steady-probe")],
        }),
        method: vec![fault],
        guards: vec![tumult_core::types::Guard {
            name: "guard".into(),
            probe: echo_probe("guard-probe"),
            min_breaches: 1,
            back_within_s: None,
        }],
        rollbacks: vec![rollback],
        ..Default::default()
    }
}

/// A store with the proposed decision `d-prop`, and the policy under which
/// an approval of it runs the guarded playbook. Returns the store and the
/// policy.
fn approvable_decision(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let db = empty_store(dir);
    let playbook = write_guarded_playbook(dir);
    // A policy under which the decision's class is enact-eligible: tier
    // listed, class pretrusted (no autonomy record needed), guard required
    // and present with a passing telemetry pre-flight.
    let policy_path = dir.join("autopilot.toml");
    std::fs::write(
        &policy_path,
        format!(
            "[autopilot]\nenabled = true\nenact_tiers = [\"data\"]\n\n\
             [[autopilot.playbook]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
             experiment = \"{playbook}\"\n\n\
             [[autopilot.pretrusted]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
             tier = \"data\"\n"
        ),
    )
    .unwrap();
    let hash = tumult_autopilot::policy_hash(&std::fs::read_to_string(&policy_path).unwrap());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision_bound("d-prop", "propose", &playbook, &hash))
            .unwrap();
    }
    (db, policy_path)
}

#[test]
fn respond_approve_with_gate_passing_reruns_gate_and_executes() {
    let dir = tempfile::TempDir::new().unwrap();
    let (db, policy_path) = approvable_decision(dir.path());

    let report = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        Some("approved for enact"),
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    assert_eq!(report.structured["action"], "human_approved");
    assert!(report.text.contains("ran "), "{}", report.text);

    // Audit order: approved → re-gate passed → run completed.
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("run_completed"));
    drop(store);
    assert!(
        dir.path()
            .join("autopilot-journals")
            .join("d-prop.journal.toon")
            .exists(),
        "an approved, gate-passing decision must run its playbook"
    );
}

/// Each decision has its own journal. One that is already at its path is
/// the evidence of another run and is kept: the run is refused.
#[test]
fn an_approved_run_keeps_a_journal_that_is_already_at_the_path_of_its_decision() {
    let dir = tempfile::TempDir::new().unwrap();
    let (db, policy_path) = approvable_decision(dir.path());
    let journals = dir.path().join("autopilot-journals");
    std::fs::create_dir_all(&journals).unwrap();
    let journal = journals.join("d-prop.journal.toon");
    std::fs::write(&journal, "the journal of another run").unwrap();

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        Some("approved for enact"),
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("the journal of another run must be kept");

    assert!(matches!(err, ToolError::AlreadyExists(_)), "got: {err}");
    assert_eq!(
        std::fs::read_to_string(&journal).unwrap(),
        "the journal of another run"
    );
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("run_failed"));
}

// ── Approval of a broken-control decision ─────────────────────

const HOUR_NS: i64 = 3_600_000_000_000;

/// A store with a broken control on `svc:db`, a catalog with one script
/// action, and a policy that binds `playbook` to that action on the data
/// tier. With `pretrust` the class needs no earned autonomy. Returns the
/// store, the policy and the guard that keeps discovery on the catalog.
fn broken_store_with_policy(
    dir: &std::path::Path,
    playbook: &str,
    pretrust: bool,
) -> (
    std::path::PathBuf,
    std::path::PathBuf,
    crate::tools::test_support::PluginsGuard,
) {
    let db = seed_broken_store(dir);
    crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None).unwrap();
    let env = crate::tools::test_support::catalog_guard(
        dir,
        &[("test-topology-plugin", &["test-inject"])],
    );
    let mut policy = format!(
        "[autopilot]\nenabled = true\nenact_tiers = [\"data\"]\n\n\
         [[autopilot.playbook]]\nplugin = \"test-topology-plugin\"\naction = \"test-inject\"\n\
         experiment = \"{playbook}\"\n"
    );
    if pretrust {
        policy.push_str(
            "\n[[autopilot.pretrusted]]\nplugin = \"test-topology-plugin\"\n\
             action = \"test-inject\"\ntier = \"data\"\n",
        );
    }
    let policy_path = dir.join("autopilot.toml");
    std::fs::write(&policy_path, policy).unwrap();
    (db, policy_path, env)
}

/// One pass at the clock `now`, recorded as `autopilot_once` records it.
/// Returns the id and the verdict of the broken-control decision.
fn record_broken_control_decision(
    db: &std::path::Path,
    policy_path: &std::path::Path,
    now: i64,
) -> (String, Verdict) {
    let policy = load_policy(policy_path.to_str().unwrap()).unwrap();
    let store = tumult_lake::AnalyticsStore::open(db).unwrap();
    let assembled = engine::assemble_candidates(
        &store,
        &policy,
        now,
        true,
        3,
        0,
        None,
        &crate::tools::test_support::tools_in(db.parent().unwrap()),
    )
    .unwrap();
    for item in &assembled {
        engine::persist_decision(&store, &policy, item, now).unwrap();
    }
    let broken = assembled
        .iter()
        .find(|a| matches!(a.candidate.trigger, Trigger::BrokenControl { .. }))
        .expect("the broken control on svc:db must yield a broken-control candidate");
    assert_eq!(broken.candidate.service_id, "svc:db");
    (broken.candidate.id.clone(), broken.decision.verdict.clone())
}

#[test]
fn an_approved_broken_control_decision_runs_once_the_hold_that_kept_it_back_has_passed() {
    let dir = tempfile::TempDir::new().unwrap();
    let playbook = write_guarded_playbook(dir.path());
    let (db, policy_path, _env) = broken_store_with_policy(dir.path(), &playbook, true);
    // An autopilot run on svc:db a month ago. The pass came an hour after
    // it, so the cooldown held the decision back.
    let last_run = now_ns() - 30 * 24 * HOUR_NS;
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        let mut earlier = decision("d-earlier", "enact");
        earlier.decided_at_ns = last_run;
        store.insert_autopilot_decision(&earlier).unwrap();
        store
            .append_autopilot_event("d-earlier", last_run, "run_started", &serde_json::json!({}))
            .unwrap();
    }
    let (id, verdict) = record_broken_control_decision(&db, &policy_path, last_run + HOUR_NS);
    let Verdict::Downgrade { reasons } = verdict else {
        panic!("the cooldown must downgrade the decision: {verdict:?}");
    };
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert!(reasons[0].contains("cooldown active"), "{reasons:?}");

    // Now the cooldown has passed and the control is still broken: the
    // approval revalidates the break, and the playbook runs.
    let report = autopilot_respond(
        db.to_str().unwrap(),
        &id,
        true,
        Some("the cooldown has passed"),
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    assert!(report.text.contains("ran "), "{}", report.text);
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, &id)
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("run_completed"));
    drop(store);
    assert!(dir
        .path()
        .join("autopilot-journals")
        .join(format!("{id}.journal.toon"))
        .exists());
}

#[test]
fn an_approved_decision_of_another_trigger_into_a_broken_service_is_vetoed() {
    let dir = tempfile::TempDir::new().unwrap();
    // `d-prop` is a staleness decision on svc:db, and svc:db has a break.
    let (db, policy_path) = approvable_decision(dir.path());
    seed_broken_store(dir.path());
    crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None).unwrap();

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        None,
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("only the revalidation of the break may inject into a broken service");
    assert!(
        err.to_string().contains("ambient.no_open_deviation"),
        "{err}"
    );
    assert!(!dir.path().join("autopilot-journals").exists());
}

#[test]
fn an_approval_does_not_stand_in_for_the_autonomy_a_broken_control_decision_lacks() {
    let dir = tempfile::TempDir::new().unwrap();
    let playbook = write_guarded_playbook(dir.path());
    let (db, policy_path, _env) = broken_store_with_policy(dir.path(), &playbook, false);
    let (id, verdict) = record_broken_control_decision(&db, &policy_path, now_ns());
    let Verdict::Downgrade { reasons } = verdict else {
        panic!("unearned autonomy must downgrade the decision: {verdict:?}");
    };
    assert!(
        reasons.iter().any(|r| r.contains("autonomy not earned")),
        "{reasons:?}"
    );

    let err = autopilot_respond(
        db.to_str().unwrap(),
        &id,
        true,
        None,
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("an approval clears a hold that has passed, not unearned autonomy");
    let msg = err.to_string();
    assert!(msg.contains("autonomy not earned"), "{msg}");
    assert!(!msg.contains("no_open_deviation"), "{msg}");
    assert!(!dir.path().join("autopilot-journals").exists());
}

#[test]
fn a_new_approve_after_a_refused_re_gate_is_accepted_and_judged_again() {
    let dir = tempfile::TempDir::new().unwrap();
    let (db, policy_path) = approvable_decision(dir.path());

    // Another enactment is in flight: the re-gate refuses.
    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        None,
        Some(policy_path.to_str().unwrap()),
        1,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("the re-gate must refuse while another enactment runs");
    assert!(
        err.to_string().contains("no_concurrent_experiment"),
        "{err}"
    );

    // That enactment is over: the same approval is judged again and runs.
    let report = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        None,
        Some(policy_path.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    assert!(report.text.contains("ran "), "{}", report.text);
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert_eq!(status.last_event.as_deref(), Some("run_completed"));
}

// ── Which runs count for the budget and the cooldown ──────────

/// A store where service `db` (tier `data`) changed an hour ago, and a
/// policy whose trusted playbook checks it again. `limits` goes into the
/// `[autopilot]` table.
fn changed_db_with_policy(
    dir: &std::path::Path,
    limits: &str,
) -> (std::path::PathBuf, LoadedPolicy) {
    let db = empty_store(dir);
    crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None).unwrap();
    let mut exp = guarded_playbook();
    exp.regulatory = Some(RegulatoryMapping {
        frameworks: vec!["DORA".into()],
        requirements: vec![RegulatoryRequirement {
            id: "Art. 25".into(),
            description: "Testing of ICT tools and systems".into(),
            evidence: "scenario-based fault injection".into(),
        }],
        tester: None,
        scenarios: Vec::new(),
    });
    let playbook = write_playbook(dir, "regulated.toon", &exp);
    let policy = LoadedPolicy::parse(&format!(
        "[autopilot]\nenabled = true\nenact_tiers = [\"data\"]\n{limits}\n\
         [[autopilot.playbook]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
         service = \"db\"\nexperiment = \"{playbook}\"\n\n\
         [[autopilot.pretrusted]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
         tier = \"data\"\n"
    ))
    .unwrap();
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    store
        .record_change_event("db", now_ns() - HOUR_NS, "deploy", None)
        .unwrap();
    (db, policy)
}

/// Store an enact decision on `service` from `hours_ago`. With `started`,
/// its run started at that time too.
fn past_enact(db: &std::path::Path, id: &str, service: &str, hours_ago: i64, started: bool) {
    let at = now_ns() - hours_ago * HOUR_NS;
    let store = tumult_lake::AnalyticsStore::open(db).unwrap();
    let mut record = decision(id, "enact");
    record.service_id = service.into();
    record.decided_at_ns = at;
    store.insert_autopilot_decision(&record).unwrap();
    if started {
        store
            .append_autopilot_event(id, at, "run_started", &serde_json::json!({}))
            .unwrap();
    }
}

/// The verdict the gate gives the change on `db` now.
fn verdict_on_db(db: &std::path::Path, policy: &LoadedPolicy) -> Verdict {
    let store = tumult_lake::AnalyticsStore::open(db).unwrap();
    engine::assemble_candidates(
        &store,
        policy,
        now_ns(),
        true,
        3,
        0,
        None,
        &crate::tools::test_support::tools_in(db.parent().unwrap()),
    )
    .unwrap()
    .into_iter()
    .find(|a| a.candidate.service_id == "svc:db")
    .expect("the change on db yields a candidate")
    .decision
    .verdict
}

#[test]
fn only_a_run_that_started_in_the_last_day_spends_the_daily_budget() {
    let dir = tempfile::TempDir::new().unwrap();
    let (db, policy) =
        changed_db_with_policy(dir.path(), "max_runs_per_day = 1\ncooldown_hours = 0\n");
    past_enact(&db, "recorded-only", "svc:api", 1, false);
    past_enact(&db, "ran-yesterday", "svc:api", 25, true);
    assert_eq!(verdict_on_db(&db, &policy), Verdict::Enact);

    past_enact(&db, "ran-today", "svc:api", 2, true);
    assert_eq!(
        verdict_on_db(&db, &policy),
        Verdict::Veto {
            rule: tumult_autopilot::gate::RULE_DAILY_BUDGET.into()
        }
    );
}

#[test]
fn only_a_run_that_started_on_the_service_starts_its_cooldown() {
    let dir = tempfile::TempDir::new().unwrap();
    let (db, policy) = changed_db_with_policy(dir.path(), "cooldown_hours = 12\n");
    past_enact(&db, "recorded-only", "svc:db", 1, false);
    past_enact(&db, "ran-on-api", "svc:api", 1, true);
    assert_eq!(verdict_on_db(&db, &policy), Verdict::Enact);

    // An approved decision is a propose or a downgrade, and its run counts.
    let at = now_ns() - 2 * HOUR_NS;
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let mut approved = decision("approved", "downgrade");
    approved.decided_at_ns = at - HOUR_NS;
    store.insert_autopilot_decision(&approved).unwrap();
    store
        .append_autopilot_event("approved", at, "run_started", &serde_json::json!({}))
        .unwrap();
    drop(store);
    let Verdict::Downgrade { reasons } = verdict_on_db(&db, &policy) else {
        panic!("the approved run must hold the next one back");
    };
    assert_eq!(
        reasons,
        ["cooldown active: 2.0h since the last autopilot run on svc:db, policy requires 12h"]
    );
}

// ── What a playbook is, as the gate reads it ──────────────────

/// One pass that decides and records, then the recorded decisions of the
/// catalog action with the line each got. Panics when there is none.
fn pass_decisions_of_the_catalog_action(
    db: &std::path::Path,
    policy_path: &std::path::Path,
) -> Vec<(DecisionRecord, String)> {
    let report = autopilot_once(
        db.to_str().unwrap(),
        policy_path.to_str().unwrap(),
        true,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(db.parent().unwrap()),
    )
    .unwrap();
    let store = tumult_lake::AnalyticsStore::open(db).unwrap();
    let rows: Vec<_> = tumult_query::autopilot_decisions(&store, None, 100)
        .unwrap()
        .into_iter()
        .map(|d| d.record)
        .filter(|r| r.plugin == "test-topology-plugin")
        .map(|r| {
            let line = report
                .text
                .lines()
                .find(|l| l.contains(&format!("[{}] {} ", r.verdict, r.service_id)))
                .unwrap_or_else(|| panic!("no line for {}: {}", r.service_id, report.text))
                .to_string();
            (r, line)
        })
        .collect();
    assert!(
        !rows.is_empty(),
        "no decision of the catalog action: {}",
        report.text
    );
    rows
}

/// Every decision of the catalog action is a veto whose one hollow reason
/// says the playbook cannot be read, and says why (`because`).
fn assert_unreadable_playbook_veto(
    db: &std::path::Path,
    policy_path: &std::path::Path,
    because: &str,
) {
    for (record, line) in pass_decisions_of_the_catalog_action(db, policy_path) {
        assert_eq!(record.verdict, "veto", "{line}");
        let hollow = record.validator["hollow"].as_array().unwrap();
        assert_eq!(hollow.len(), 1, "the only hollow reason: {hollow:?}");
        let reason = hollow[0].as_str().unwrap();
        assert!(reason.starts_with("playbook unreadable: "), "{reason}");
        assert!(reason.contains(because), "{reason}");
        assert_eq!(record.validator["blockers"], serde_json::json!([]));
        assert!(
            line.contains("— validator.not_hollow: playbook unreadable: "),
            "{line}"
        );
        assert!(line.contains(because), "{line}");
    }
    let status = autopilot_status(db.to_str().unwrap(), None, None).unwrap();
    assert!(
        status
            .text
            .lines()
            .filter(|l| l.contains("test-topology-plugin"))
            .all(|l| l.contains("playbook unreadable: ")),
        "{}",
        status.text
    );
}

#[test]
fn a_playbook_that_is_not_there_is_vetoed_as_unreadable_and_does_not_run() {
    let dir = tempfile::TempDir::new().unwrap();
    let missing = dir.path().join("no-such-playbook.toon");
    let (db, policy_path, _env) =
        broken_store_with_policy(dir.path(), missing.to_str().unwrap(), true);

    assert_unreadable_playbook_veto(&db, &policy_path, "no-such-playbook.toon");
    assert!(!dir.path().join("autopilot-journals").exists());
}

#[test]
fn a_playbook_that_does_not_parse_is_vetoed_as_unreadable_with_the_parse_error() {
    let dir = tempfile::TempDir::new().unwrap();
    let bad = dir.path().join("bad.toon");
    std::fs::write(&bad, "title: \"unterminated").unwrap();
    let (db, policy_path, _env) = broken_store_with_policy(dir.path(), bad.to_str().unwrap(), true);

    assert_unreadable_playbook_veto(&db, &policy_path, "The reader of the file says: ");
    assert!(!dir.path().join("autopilot-journals").exists());
}

#[test]
fn a_playbook_with_a_rollback_and_no_guard_is_not_read_as_having_no_rollback() {
    let dir = tempfile::TempDir::new().unwrap();
    let unguarded = Experiment {
        guards: vec![],
        ..guarded_playbook()
    };
    let playbook = write_playbook(dir.path(), "unguarded.toon", &unguarded);
    let (db, policy_path, _env) = broken_store_with_policy(dir.path(), &playbook, true);

    for (record, line) in pass_decisions_of_the_catalog_action(&db, &policy_path) {
        assert!(!line.contains("no rollback declared"), "{line}");
        assert_eq!(
            record.validator["blockers"],
            serde_json::json!([]),
            "{line}"
        );
        assert_ne!(record.verdict, "propose", "{line}");
    }
}

#[test]
fn a_steady_state_without_a_probe_is_hollow() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut no_probe = guarded_playbook();
    no_probe.steady_state_hypothesis = Some(tumult_core::types::Hypothesis {
        title: "nothing observed".into(),
        probes: vec![],
    });
    let playbook = write_playbook(dir.path(), "no-probe.toon", &no_probe);
    let (db, policy_path, _env) = broken_store_with_policy(dir.path(), &playbook, true);

    for (record, line) in pass_decisions_of_the_catalog_action(&db, &policy_path) {
        assert_eq!(record.verdict, "veto", "{line}");
        assert!(line.contains("no steady-state probe"), "{line}");
    }
}

#[test]
fn a_change_event_skips_a_playbook_that_cannot_be_read() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let missing = dir.path().join("no-such-playbook.toon");
    let policy = LoadedPolicy::parse(&format!(
        "[autopilot]\nenabled = true\n\n\
         [[autopilot.playbook]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
         service = \"db\"\nexperiment = \"{}\"\n",
        missing.display()
    ))
    .unwrap();
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let now = now_ns();
    store
        .record_change_event("db", now - 1_000, "deploy", None)
        .unwrap();

    let out = engine::assemble_candidates(
        &store,
        &policy,
        now,
        true,
        3,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    assert!(
        out.iter().all(|a| a.candidate.service_id != "svc:db"),
        "a playbook that cannot be read names no article to revalidate"
    );
}

// ── Engine helpers ─────────────────────────────────────────────

use tumult_autopilot::{Candidate, ConfidenceTier, GateDecision, Trigger, Verdict};

#[test]
fn elapsed_days_measures_whole_days_and_saturates() {
    const DAY: i64 = 86_400_000_000_000;
    assert_eq!(engine::elapsed_days(2 * DAY, DAY), 1);
    assert_eq!(engine::elapsed_days(DAY - 1, 0), 0);
    // The largest representable age (i64::MAX ns ≈ 292 years) fits a u32.
    assert_eq!(engine::elapsed_days(i64::MAX, 0), 106_751);
    // A negative age (a clock reading before the evidence) maps to the
    // u32::MAX sentinel: treated as maximally stale.
    assert_eq!(engine::elapsed_days(0, DAY), u32::MAX);
}

#[test]
fn elapsed_hours_measures_fractional_hours_and_saturates() {
    const HOUR: i64 = 3_600_000_000_000;
    let hours = engine::elapsed_hours(5 * HOUR, 2 * HOUR);
    assert!((hours - 3.0).abs() < 1e-9, "got {hours}");
    let saturated = engine::elapsed_hours(0, HOUR);
    assert!(
        saturated.abs() < 1e-9,
        "now before then saturates to zero: {saturated}"
    );
}

#[test]
fn confidence_is_high_for_broken_controls_and_strong_scores() {
    assert_eq!(engine::confidence_for(0.1, true), ConfidenceTier::High);
    assert_eq!(engine::confidence_for(1.0, false), ConfidenceTier::High);
    assert_eq!(
        engine::confidence_for(0.99, false),
        ConfidenceTier::Directional
    );
}

#[test]
fn inspect_experiment_reports_structural_facts_or_why_the_file_cannot_be_read() {
    use tumult_core::types::StructuralFacts;
    let dir = tempfile::TempDir::new().unwrap();

    let missing = dir.path().join("missing.toon");
    let error = engine::inspect_experiment(None, missing.to_str().unwrap())
        .expect_err("a file that is not there has no facts");
    assert!(error.contains("No such file"), "{error}");
    let bad = dir.path().join("bad.toon");
    std::fs::write(&bad, "title: \"unterminated").unwrap();
    let error = engine::inspect_experiment(None, bad.to_str().unwrap())
        .expect_err("a file that does not parse has no facts");
    assert!(error.contains("The reader of the file says: "), "{error}");

    // Plain experiment: one fault, no hypothesis, rollback, or guard.
    let plain = crate::tools::test_support::write_valid_experiment(dir.path());
    assert_eq!(
        engine::inspect_experiment(None, &plain),
        Ok(StructuralFacts {
            has_steady_state: false,
            has_rollback: false,
            has_guard: false,
            fault_count: 1,
        })
    );

    // Enact-eligible playbook: steady-state, rollback + guard, one fault.
    let guarded = write_guarded_playbook(dir.path());
    assert_eq!(
        engine::inspect_experiment(None, &guarded),
        Ok(StructuralFacts {
            has_steady_state: true,
            has_rollback: true,
            has_guard: true,
            fault_count: 1,
        })
    );

    // A rollback is a rollback, with or without a guard.
    let unguarded = Experiment {
        guards: vec![],
        ..guarded_playbook()
    };
    let unguarded = write_playbook(dir.path(), "unguarded.toon", &unguarded);
    assert_eq!(
        engine::inspect_experiment(None, &unguarded),
        Ok(StructuralFacts {
            has_steady_state: true,
            has_rollback: true,
            has_guard: false,
            fault_count: 1,
        })
    );
}

/// Write a playbook whose only guard runs `probe`; returns the path.
fn write_playbook_with_guard(dir: &std::path::Path, probe: Activity) -> String {
    let exp = Experiment {
        title: "guard preflight playbook".into(),
        guards: vec![tumult_core::types::Guard {
            name: "guard".into(),
            probe,
            min_breaches: 1,
            back_within_s: None,
        }],
        ..Default::default()
    };
    let toon = tumult_core::toon::write(&exp).unwrap();
    let path = dir.join("guard-preflight.toon");
    std::fs::write(&path, toon).unwrap();
    path.to_str().unwrap().to_string()
}

#[test]
fn preflight_guard_telemetry_is_none_without_a_guard() {
    let dir = tempfile::TempDir::new().unwrap();
    let missing = dir.path().join("missing.toon");
    assert_eq!(
        engine::preflight_guard_telemetry(
            None,
            missing.to_str().unwrap(),
            &crate::tools::test_support::tools_in(dir.path())
        ),
        None,
        "an unreadable playbook cannot be pre-flighted"
    );
    let plain = crate::tools::test_support::write_valid_experiment(dir.path());
    assert_eq!(
        engine::preflight_guard_telemetry(
            None,
            &plain,
            &crate::tools::test_support::tools_in(dir.path())
        ),
        None,
        "no guard means no telemetry to verify"
    );
}

#[test]
fn preflight_guard_telemetry_passes_when_the_probe_meets_its_tolerance() {
    let dir = tempfile::TempDir::new().unwrap();
    let playbook = write_playbook_with_guard(dir.path(), echo_probe("guard-probe"));
    assert_eq!(
        engine::preflight_guard_telemetry(
            None,
            &playbook,
            &crate::tools::test_support::tools_in(dir.path())
        ),
        Some(true)
    );
}

#[test]
fn preflight_guard_telemetry_fails_when_the_probe_fails() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut failing = echo_probe("guard-probe");
    failing.provider = Provider::Process {
        path: "false".into(),
        arguments: vec![],
        env: std::collections::HashMap::new(),
        timeout_s: Some(5.0),
    };
    let playbook = write_playbook_with_guard(dir.path(), failing);
    assert_eq!(
        engine::preflight_guard_telemetry(
            None,
            &playbook,
            &crate::tools::test_support::tools_in(dir.path())
        ),
        Some(false),
        "a failing guard probe means the run would be blind"
    );
}

#[test]
fn preflight_guard_telemetry_fails_when_the_probe_has_no_tolerance() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut no_tolerance = echo_probe("guard-probe");
    no_tolerance.tolerance = None;
    let playbook = write_playbook_with_guard(dir.path(), no_tolerance);
    assert_eq!(
        engine::preflight_guard_telemetry(
            None,
            &playbook,
            &crate::tools::test_support::tools_in(dir.path())
        ),
        Some(false),
        "a guard without a tolerance cannot be judged"
    );
}

#[test]
fn latest_evidence_ns_picks_the_newest_matching_edge() {
    let edge = |src: &str, rel: &str, dst: &str, ts: i64| tumult_graph::EdgeRecord {
        src: src.into(),
        rel: rel.into(),
        dst: dst.into(),
        run_id: "run".into(),
        ts,
        attrs: "{}".into(),
    };
    let inputs = crate::tools::topology::inputs::TopologyInputs {
        edges: vec![
            edge("exp-1", "evidences", "art", 100),
            edge("exp-1", "evidences", "art", 300),
            // Wrong rel, wrong dst, and an experiment outside the cell.
            edge("exp-1", "targets", "art", 900),
            edge("exp-1", "evidences", "other-art", 900),
            edge("exp-2", "evidences", "art", 900),
        ],
        services: vec![],
        services_with_attrs: vec![],
        articles: vec![],
        deviation_attrs: std::collections::HashMap::new(),
        depends_on: vec![],
    };
    let cell = tumult_graph::lineage::LineageCell {
        article_id: "art".into(),
        service_id: "svc:a".into(),
        status: tumult_graph::lineage::ControlServiceStatus::Evidenced,
        evidence_strength: None,
        cause: None,
        experiments: vec!["exp-1".into()],
    };
    assert_eq!(engine::latest_evidence_ns(&inputs, &cell), Some(300));

    let never_evidenced = tumult_graph::lineage::LineageCell {
        experiments: vec![],
        ..cell
    };
    assert_eq!(engine::latest_evidence_ns(&inputs, &never_evidenced), None);
}

#[test]
fn playbook_article_resolves_the_first_regulatory_citation() {
    let dir = tempfile::TempDir::new().unwrap();

    let exp = Experiment {
        title: "regulated playbook".into(),
        regulatory: Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 25".into(),
                description: "Testing of ICT tools and systems".into(),
                evidence: "scenario-based fault injection".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..Default::default()
    };
    let path = dir.path().join("regulated.toon");
    std::fs::write(&path, tumult_core::toon::write(&exp).unwrap()).unwrap();
    let article = engine::playbook_article(None, path.to_str().unwrap())
        .unwrap()
        .expect("a DORA requirement must resolve to an article");
    assert!(article.starts_with("compliance:DORA/"), "{article}");
    assert!(article.contains("Art"), "{article}");

    let missing = dir.path().join("missing.toon");
    assert!(
        engine::playbook_article(None, missing.to_str().unwrap()).is_err(),
        "a file that is not there is an error, not an experiment with no article"
    );

    let plain = crate::tools::test_support::write_valid_experiment(dir.path());
    assert_eq!(
        engine::playbook_article(None, &plain),
        Ok(None),
        "an experiment without regulatory mapping evidences no article"
    );
}

fn candidate_with(id: &str, trigger: Trigger) -> Candidate {
    Candidate {
        id: id.into(),
        service_id: "svc:db".into(),
        tier: Some("data".into()),
        plugin: "tumult-db".into(),
        action: "kill-primary".into(),
        article_id: "compliance:DORA/Art.25".into(),
        score: 1.5,
        reasons: vec!["seeded".into()],
        confidence: ConfidenceTier::High,
        playbook_experiment: None,
        experiment_has_guard: false,
        experiment_has_rollback: false,
        experiment_has_steady_state: false,
        experiment_fault_count: 0,
        playbook_error: None,
        trigger,
    }
}

#[test]
fn a_stored_trigger_reads_back_as_a_broken_control_only_from_a_broken_control_record() {
    let article = "compliance:DORA/Art.25";
    let broken = Trigger::BrokenControl {
        article_id: article.into(),
    };
    assert_eq!(
        engine::trigger_of_record(engine::trigger_token(&broken), article),
        broken
    );
    let others = [
        Trigger::Staleness {
            article_id: article.into(),
            age_days: 42,
        },
        Trigger::Manual,
        Trigger::ChangeEvent {
            source: "deploy".into(),
            detail: None,
        },
        Trigger::Risk {
            risk_id: "risk-1".into(),
            rule: "latest_run_failed".into(),
        },
    ];
    for trigger in others {
        assert_eq!(
            engine::trigger_of_record(engine::trigger_token(&trigger), article),
            Trigger::Manual,
            "{trigger:?}"
        );
    }
    assert_eq!(
        engine::trigger_of_record("a-kind-of-a-later-build", article),
        Trigger::Manual,
        "an unknown kind is not exempt"
    );
}

#[test]
fn an_open_deviation_blocks_every_trigger_but_the_revalidation_of_the_break() {
    use tumult_graph::lineage::ControlServiceStatus::{Broken, Evidenced};
    let cell = |service: &str, status| tumult_graph::lineage::LineageCell {
        article_id: "compliance:DORA/Art.25".into(),
        service_id: service.into(),
        status,
        evidence_strength: None,
        cause: None,
        experiments: vec![],
    };
    let lineage = [cell("svc:db", Broken), cell("svc:api", Evidenced)];
    let broken_control = Trigger::BrokenControl {
        article_id: "compliance:DORA/Art.11".into(),
    };
    let change = Trigger::ChangeEvent {
        source: "deploy".into(),
        detail: None,
    };

    assert!(!engine::open_deviation_blocks(
        &lineage,
        "svc:db",
        &broken_control
    ));
    assert!(engine::open_deviation_blocks(&lineage, "svc:db", &change));
    assert!(engine::open_deviation_blocks(
        &lineage,
        "svc:db",
        &Trigger::Manual
    ));
    assert!(
        !engine::open_deviation_blocks(&lineage, "svc:api", &change),
        "a break on another service does not block"
    );
}

#[test]
fn persist_decision_records_every_verdict_and_trigger_shape() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let policy = LoadedPolicy::parse("[autopilot]\nenabled = true\n").unwrap();

    let cases: [(Trigger, Verdict, &str, &str); 4] = [
        (
            Trigger::Staleness {
                article_id: "compliance:DORA/Art.25".into(),
                age_days: 42,
            },
            Verdict::Enact,
            "staleness",
            "enact",
        ),
        (
            Trigger::BrokenControl {
                article_id: "compliance:DORA/Art.25".into(),
            },
            Verdict::Veto {
                rule: "ambient.no_concurrent_experiment".into(),
            },
            "broken_control",
            "veto",
        ),
        (
            Trigger::Manual,
            Verdict::Downgrade {
                reasons: vec!["cooldown active".into()],
            },
            "manual",
            "downgrade",
        ),
        (
            Trigger::ChangeEvent {
                source: "deploy".into(),
                detail: None,
            },
            Verdict::Propose {
                reasons: vec!["no playbook".into()],
            },
            "change_event",
            "propose",
        ),
    ];

    for (i, (trigger, verdict, want_trigger, want_verdict)) in cases.into_iter().enumerate() {
        let id = format!("d-{i}");
        let assembled = engine::Assembled {
            candidate: candidate_with(&id, trigger),
            decision: GateDecision {
                verdict,
                rules_evaluated: vec![("rule.a".into(), true)],
            },
            autonomy_score: Some(0.75),
        };
        #[allow(clippy::cast_possible_wrap)]
        engine::persist_decision(&store, &policy, &assembled, 1_000 + i as i64).unwrap();

        let status = tumult_query::autopilot_decision(&store, &id)
            .unwrap()
            .expect("the decision must be persisted before any action");
        let record = status.record;
        assert_eq!(record.trigger, want_trigger);
        assert_eq!(record.verdict, want_verdict);
        assert_eq!(record.autonomy_score, Some(0.75));
        assert_eq!(record.policy_hash, policy.policy_hash());
        match want_verdict {
            "veto" => assert_eq!(
                record.gate_detail["rule"], "ambient.no_concurrent_experiment",
                "a veto records the violated rule"
            ),
            "downgrade" => assert_eq!(
                record.gate_detail["reasons"],
                serde_json::json!(["cooldown active"]),
                "a downgrade records its reasons"
            ),
            "propose" => assert_eq!(
                record.gate_detail["reasons"],
                serde_json::json!(["no playbook"])
            ),
            _ => assert_eq!(record.gate_detail, serde_json::json!({})),
        }

        // Every decision mirrors a `rec:<id>` recommendation node into the graph.
        let nodes = tumult_query::graph_query(&store, "recommendation", None).unwrap();
        assert!(
            nodes.iter().any(|n| n.id == format!("rec:{id}")),
            "decision {id} must mirror a graph node: {:?}",
            nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>()
        );
    }
}

/// A policy with a playbook bound to service `db` whose experiment, in
/// `dir`, carries a DORA regulatory mapping: the article a change of `db`
/// revalidates.
fn regulated_db_policy(dir: &std::path::Path) -> LoadedPolicy {
    let exp = Experiment {
        title: "regulated playbook".into(),
        regulatory: Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 25".into(),
                description: "Testing of ICT tools and systems".into(),
                evidence: "scenario-based fault injection".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..Default::default()
    };
    let playbook = dir.join("regulated.toon");
    std::fs::write(&playbook, tumult_core::toon::write(&exp).unwrap()).unwrap();

    let policy_text = format!(
        "[autopilot]\nenabled = true\n\n\
         [[autopilot.playbook]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
         service = \"db\"\nexperiment = \"{}\"\n",
        playbook.display()
    );
    LoadedPolicy::parse(&policy_text).unwrap()
}

#[test]
fn change_event_yields_a_revalidation_candidate_for_the_changed_service() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let policy = regulated_db_policy(dir.path());

    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let now = now_ns();
    store
        .record_change_event("db", now - 1_000, "deploy", Some("v2 rollout"))
        .unwrap();

    let out = engine::assemble_candidates(
        &store,
        &policy,
        now,
        true,
        3,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();
    let matching: Vec<_> = out
        .iter()
        .filter(|a| a.candidate.service_id == "svc:db")
        .collect();
    assert_eq!(
        matching.len(),
        1,
        "one change-event candidate per changed service: {:?}",
        out.iter()
            .map(|a| a.candidate.service_id.as_str())
            .collect::<Vec<_>>()
    );
    let candidate = &matching[0].candidate;
    assert!(
        matches!(candidate.trigger, Trigger::ChangeEvent { .. }),
        "expected a change-event trigger: {:?}",
        candidate.trigger
    );
    assert_eq!(candidate.confidence, ConfidenceTier::High);
    assert!(
        candidate.article_id.starts_with("compliance:DORA/"),
        "the candidate revalidates the playbook's article: {}",
        candidate.article_id
    );
    assert!(
        candidate.reasons.iter().any(|r| r.contains("deploy")),
        "the reason names the change source: {:?}",
        candidate.reasons
    );
}

#[test]
fn a_change_recorded_by_ci_yields_a_revalidation_candidate_for_the_changed_service() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let policy = regulated_db_policy(dir.path());
    let now = now_ns();
    let lake = tumult_lake::Store::open(&db).unwrap();
    lake.writer()
        .unwrap()
        .record_service_change(&tumult_lake::ServiceChange {
            id: "c-1".into(),
            service: "db".into(),
            environment: Some("prod".into()),
            version: "2.0.0".into(),
            previous_version: None,
            changed_at_ns: now - 1_000,
            source: tumult_lake::ChangeSource::Ci,
            reference: Some("abc123".into()),
            substantive: None,
            recorded_by: "ci-bot".into(),
            recorded_at_ns: now - 900,
        })
        .unwrap();
    drop(lake);
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();

    let out = engine::assemble_candidates(
        &store,
        &policy,
        now,
        true,
        3,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .unwrap();

    let matching: Vec<_> = out
        .iter()
        .filter(|a| a.candidate.service_id == "svc:db")
        .collect();
    assert_eq!(matching.len(), 1, "one candidate for the changed service");
    let candidate = &matching[0].candidate;
    assert_eq!(
        candidate.trigger,
        Trigger::ChangeEvent {
            source: "ci".into(),
            detail: Some("2.0.0 in prod (abc123)".into()),
        }
    );
    assert!(
        candidate.article_id.starts_with("compliance:DORA/"),
        "{}",
        candidate.article_id
    );
}

#[test]
fn notify_change_records_the_event_and_rejects_a_missing_store() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());

    let report = autopilot_notify_change(db.to_str().unwrap(), "db", "deploy", Some("v2")).unwrap();
    assert_eq!(report.structured["service"], "db");
    assert_eq!(report.structured["source"], "deploy");
    assert!(
        report.text.contains("change event recorded"),
        "{}",
        report.text
    );

    let err = autopilot_notify_change(
        dir.path().join("missing.duckdb").to_str().unwrap(),
        "db",
        "deploy",
        None,
    )
    .expect_err("a missing store must be reported");
    assert!(matches!(err, ToolError::NotFound(_)), "got: {err}");
}

/// Others wait for a holder that says `short`, and are refused soon by one
/// that says `long`. A long share that joins the lock takes `short` out.
#[test]
fn a_change_event_holds_the_lake_for_one_write_only() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let word = || std::fs::read_to_string(tumult_lake::lock_path(&db)).unwrap();
    let _short = tumult_lake::AnalyticsStore::open_for_one_write(&db).unwrap();
    assert_eq!(word(), "short");

    autopilot_notify_change(db.to_str().unwrap(), "db", "deploy", None).unwrap();

    assert_eq!(word(), "short");
}

#[test]
fn respond_rejects_a_decision_that_is_not_proposable() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision("d-enact", "enact"))
            .unwrap();
    }

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-enact",
        false,
        None,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("an enacted decision takes no human response");
    let msg = err.to_string();
    assert!(msg.contains("enact"), "must name the verdict: {msg}");
    assert!(
        msg.contains("only propose/downgrade take a human response"),
        "{msg}"
    );
}

#[test]
fn once_with_a_missing_policy_file_is_not_found() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    let missing = dir.path().join("no-such-policy.toml");

    let err = autopilot_once(
        db.to_str().unwrap(),
        missing.to_str().unwrap(),
        false,
        None,
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("a missing policy file must fail before any store work");
    assert!(matches!(err, ToolError::NotFound(_)), "got: {err}");
    assert!(err.to_string().contains("no-such-policy.toml"), "{err}");
}

#[test]
fn respond_approve_with_a_missing_policy_file_fails_before_any_event() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = empty_store(dir.path());
    {
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        store
            .insert_autopilot_decision(&decision("d-prop", "propose"))
            .unwrap();
    }
    let missing = dir.path().join("no-such-policy.toml");

    let err = autopilot_respond(
        db.to_str().unwrap(),
        "d-prop",
        true,
        None,
        Some(missing.to_str().unwrap()),
        0,
        None,
        &crate::tools::test_support::tools_in(dir.path()),
    )
    .expect_err("an unloadable policy must refuse the approval");
    assert!(err.to_string().contains("no-such-policy.toml"), "{err}");

    // The usage error must not burn the decision's one human response.
    let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
    let status = tumult_query::autopilot_decision(&store, "d-prop")
        .unwrap()
        .unwrap();
    assert!(
        !matches!(
            status.last_event.as_deref(),
            Some("human_approved" | "human_denied")
        ),
        "no human event may be appended on a usage error: {:?}",
        status.last_event
    );
}

#[test]
fn status_on_a_missing_store_is_not_found() {
    let dir = tempfile::TempDir::new().unwrap();
    let missing = dir.path().join("missing.duckdb");
    let err = autopilot_status(missing.to_str().unwrap(), None, None)
        .expect_err("a missing store must be reported");
    assert!(matches!(err, ToolError::NotFound(_)), "got: {err}");
}

// ── A playbook over MCP stays in the workspace ────────────────

/// Call `tool` of an MCP server whose workspace is `workspace`. Gives the
/// text of the answer and whether it is an error.
fn over_mcp(
    workspace: &std::path::Path,
    tool: &str,
    arguments: serde_json::Value,
) -> (String, bool) {
    use rmcp::model::{CallToolRequestParams, ContentBlock};

    let handler = crate::handler::TumultHandler::with_auth(
        workspace.to_path_buf(),
        crate::handler::McpAuth::none(),
    )
    .with_tool_policy(crate::handler::test_support::operator_policy_of(workspace));
    let serde_json::Value::Object(arguments) = arguments else {
        panic!("the arguments are an object");
    };
    let params = CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments);
    let result = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
        .block_on(
            handler.handle_call_tool_request(params, crate::handler::test_support::stub_runtime()),
        )
        .expect("the call gives a result");
    let text = result
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.text.as_str()),
            _ => None,
        })
        .collect();
    (text, result.is_error == Some(true))
}

/// A folder `workspace` next to a playbook outside of it, `outside.toon`,
/// and a link to that playbook in the workspace. The guard and the fault
/// of the playbook each leave a file next to the workspace.
struct OutsidePlaybook {
    dir: tempfile::TempDir,
}

impl OutsidePlaybook {
    fn new() -> Self {
        let dir = tempfile::TempDir::new().unwrap();
        let mut playbook = guarded_playbook();
        playbook.guards[0].probe = marking(echo_probe("guard-probe"), &dir.path().join("probed"));
        playbook.method[0] = marking(playbook.method[0].clone(), &dir.path().join("ran"));
        playbook.regulatory = Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 25".into(),
                description: "Testing of ICT tools and systems".into(),
                evidence: "scenario-based fault injection".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        });
        let outside = write_playbook(dir.path(), "outside.toon", &playbook);
        let workspace = dir.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        std::os::unix::fs::symlink(outside, workspace.join("linked.toon")).unwrap();
        Self { dir }
    }

    fn workspace(&self) -> std::path::PathBuf {
        self.dir.path().join("workspace")
    }

    /// The ways a policy can name the playbook outside the workspace.
    fn names(&self) -> [String; 3] {
        let outside = self.dir.path().join("outside.toon");
        [
            outside.to_str().unwrap().to_string(),
            "../outside.toon".into(),
            "linked.toon".into(),
        ]
    }

    /// Neither the guard probe nor the fault of the playbook ran.
    fn assert_untouched(&self, answer: &str) {
        for mark in ["probed", "ran"] {
            assert!(!self.dir.path().join(mark).exists(), "{mark}: {answer}");
        }
    }
}

/// `activity`, which first leaves the file `mark`.
fn marking(activity: Activity, mark: &std::path::Path) -> Activity {
    Activity {
        provider: Provider::Process {
            path: "sh".into(),
            arguments: vec![
                "-c".into(),
                format!("touch '{}'; echo hello", mark.display()),
            ],
            env: std::collections::HashMap::new(),
            timeout_s: Some(5.0),
        },
        ..activity
    }
}

#[test]
fn a_pass_over_mcp_neither_probes_nor_runs_a_playbook_outside_the_workspace() {
    for at in 0..3 {
        let fenced = OutsidePlaybook::new();
        let name = &fenced.names()[at];
        let workspace = fenced.workspace();
        let (db, policy_path, _env) = broken_store_with_policy(&workspace, name, true);

        let (answer, _) = over_mcp(
            &workspace,
            "tumult_autopilot_run",
            serde_json::json!({
                "policy_path": policy_path, "store_path": db, "execute": true,
            }),
        );

        fenced.assert_untouched(&answer);
        assert!(answer.contains("[veto] svc:db"), "{name}: {answer}");
        assert!(
            answer.contains("a path inside the workspace"),
            "{name}: {answer}"
        );
    }
}

#[test]
fn a_change_over_mcp_does_not_read_a_playbook_outside_the_workspace() {
    for at in 0..3 {
        let fenced = OutsidePlaybook::new();
        let name = &fenced.names()[at];
        let workspace = fenced.workspace();
        let db = empty_store(&workspace);
        crate::tools::topology_import(db.to_str().unwrap(), Some(TOPOLOGY_TOML), None, None)
            .unwrap();
        tumult_lake::AnalyticsStore::open(&db)
            .unwrap()
            .record_change_event("db", now_ns() - HOUR_NS, "deploy", None)
            .unwrap();
        let policy_path = workspace.join("autopilot.toml");
        std::fs::write(
            &policy_path,
            format!(
                "[autopilot]\nenabled = true\nenact_tiers = [\"data\"]\n\n\
                 [[autopilot.playbook]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
                 service = \"db\"\nexperiment = \"{name}\"\n\n\
                 [[autopilot.pretrusted]]\nplugin = \"tumult-db\"\naction = \"kill-primary\"\n\
                 tier = \"data\"\n"
            ),
        )
        .unwrap();

        let (answer, _) = over_mcp(
            &workspace,
            "tumult_autopilot_run",
            serde_json::json!({
                "policy_path": policy_path, "store_path": db, "execute": true,
            }),
        );

        fenced.assert_untouched(&answer);
        assert!(answer.contains("autopilot pass"), "{name}: {answer}");
        assert!(!answer.contains("svc:db"), "{name}: {answer}");
    }
}

/// The decision may come from a pass of the CLI, which reads any file its
/// user names. An approval over MCP keeps the rule of MCP.
#[test]
fn an_approval_over_mcp_does_not_run_a_playbook_outside_the_workspace() {
    for at in 0..3 {
        let fenced = OutsidePlaybook::new();
        let name = &fenced.names()[at];
        let workspace = fenced.workspace();
        let (db, policy_path) = approvable_decision(&workspace);
        let hash = tumult_autopilot::policy_hash(&std::fs::read_to_string(&policy_path).unwrap());
        tumult_lake::AnalyticsStore::open(&db)
            .unwrap()
            .insert_autopilot_decision(&decision_bound("d-outside", "propose", name, &hash))
            .unwrap();

        let (answer, refused) = over_mcp(
            &workspace,
            "tumult_autopilot_respond",
            serde_json::json!({
                "decision_id": "d-outside", "approve": true,
                "policy_path": policy_path, "store_path": db,
            }),
        );

        fenced.assert_untouched(&answer);
        assert!(refused, "{name}: {answer}");
        assert!(answer.contains("approval refused"), "{name}: {answer}");
    }
}

#[test]
fn a_relative_playbook_over_mcp_starts_at_the_workspace() {
    let dir = tempfile::TempDir::new().unwrap();
    let (db, policy_path) = approvable_decision(dir.path());
    let hash = tumult_autopilot::policy_hash(&std::fs::read_to_string(&policy_path).unwrap());
    tumult_lake::AnalyticsStore::open(&db)
        .unwrap()
        .insert_autopilot_decision(&decision_bound(
            "d-relative",
            "propose",
            "playbook.toon",
            &hash,
        ))
        .unwrap();

    let (answer, refused) = over_mcp(
        dir.path(),
        "tumult_autopilot_respond",
        serde_json::json!({
            "decision_id": "d-relative", "approve": true,
            "policy_path": policy_path, "store_path": db,
        }),
    );

    assert!(!refused, "{answer}");
    assert!(
        answer.contains("ran playbook.toon -> completed"),
        "{answer}"
    );
}
