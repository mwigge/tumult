//! `ChaosGraph` query tools: node lookup by kind and ego-neighbourhood
//! expansion over the persistent analytics store's graph tables.

use std::fmt::Write as _;
use std::path::Path;

use crate::error::ToolError;
use crate::tools::StructuredReport;

/// Open the analytics store read-write at `store_path`, erroring cleanly if
/// absent. Use only for paths that write (e.g. refreshing coverage gaps); it
/// takes the exclusive lock and so contends with a running server.
fn open_store(store_path: &str) -> Result<tumult_lake::AnalyticsStore, ToolError> {
    let path = Path::new(store_path);
    if !path.exists() {
        return Err(ToolError::NotFound(format!(
            "store not found: {store_path}"
        )));
    }
    tumult_lake::AnalyticsStore::open_for_one_write(path)
        .map_err(|e| ToolError::Store(e.to_string()))
}

/// Open the analytics store read-only, erroring cleanly if absent. Read-only
/// opens do not take the exclusive lock, so a query coexists with the running
/// MCP server (and with a CLI `tumult chaosgraph` reading the same store).
fn open_store_ro(store_path: &str) -> Result<tumult_lake::AnalyticsStore, ToolError> {
    let path = Path::new(store_path);
    if !path.exists() {
        return Err(ToolError::NotFound(format!(
            "store not found: {store_path}"
        )));
    }
    tumult_lake::AnalyticsStore::open_read_only(path).map_err(|e| ToolError::Store(e.to_string()))
}

/// `chaosgraph_query`: matching node ids + one-line summaries for a kind.
///
/// The structured object is `{kind, count, nodes:[{id,kind,label}]}`.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist, cannot be opened, or
/// the query fails.
pub fn chaosgraph_query(
    store_path: &str,
    kind: &str,
    filter: Option<&str>,
) -> Result<StructuredReport, ToolError> {
    let store = open_store_ro(store_path)?;
    let kind = kind.trim().to_ascii_lowercase();
    let nodes = tumult_query::graph_query(&store, &kind, filter)
        .map_err(|e| ToolError::Store(e.to_string()))?;

    let node_values: Vec<serde_json::Value> = nodes
        .iter()
        .map(|n| serde_json::json!({ "id": n.id, "kind": n.kind, "label": n.label }))
        .collect();

    let mut structured = serde_json::Map::new();
    structured.insert("kind".into(), serde_json::json!(kind));
    structured.insert("count".into(), serde_json::json!(nodes.len()));
    structured.insert("nodes".into(), serde_json::Value::Array(node_values));

    let mut text = format!("kind: {kind}  ({} node(s))\n", nodes.len());
    for n in &nodes {
        let _ = writeln!(text, "  {}  {}", n.id, n.label);
    }

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "narrow with filter"),
        structured,
    })
}

/// `chaosgraph_neighbors`: the ego sub-graph of a node as compact
/// `(src)-[rel]->(dst)` tuples plus the labels of every node involved.
///
/// The structured object is
/// `{node_id, depth, nodes:[{id,kind,label}], edges:[{src,rel,dst}]}`.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist, cannot be opened, the
/// query fails, or the node id is unknown.
pub fn chaosgraph_neighbors(
    store_path: &str,
    node_id: &str,
    rel: Option<&str>,
    depth: u32,
) -> Result<StructuredReport, ToolError> {
    let store = open_store_ro(store_path)?;
    let depth = i64::from(depth.max(1));
    let ego = tumult_query::graph_neighbors(&store, node_id, rel, depth)
        .map_err(|e| ToolError::Store(e.to_string()))?
        .ok_or_else(|| ToolError::NotFound(format!("node not found: {node_id}")))?;

    let node_values: Vec<serde_json::Value> = ego
        .nodes
        .iter()
        .map(|n| serde_json::json!({ "id": n.id, "kind": n.kind, "label": n.label }))
        .collect();
    let edge_values: Vec<serde_json::Value> = ego
        .edges
        .iter()
        .map(|e| serde_json::json!({ "src": e.src, "rel": e.rel, "dst": e.dst }))
        .collect();

    let mut structured = serde_json::Map::new();
    structured.insert("node_id".into(), serde_json::json!(ego.center));
    structured.insert("depth".into(), serde_json::json!(depth));
    structured.insert("nodes".into(), serde_json::Value::Array(node_values));
    structured.insert("edges".into(), serde_json::Value::Array(edge_values));

    let mut text = format!(
        "center: {}  (depth {depth}, {} node(s), {} edge(s))\nnodes:\n",
        ego.center,
        ego.nodes.len(),
        ego.edges.len()
    );
    for n in &ego.nodes {
        let _ = writeln!(text, "  {} ({}) {}", n.id, n.kind, n.label);
    }
    text.push_str("edges:\n");
    for e in &ego.edges {
        let _ = writeln!(text, "  ({})-[{}]->({})", e.src, e.rel, e.dst);
    }

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "reduce depth or add rel filter"),
        structured,
    })
}

/// The fault actions of the plugin `manifest`, one per manifest action.
pub(crate) fn plugin_actions(
    manifest: &tumult_plugin::manifest::ScriptPluginManifest,
) -> Vec<tumult_graph::AvailableAction> {
    manifest
        .actions
        .iter()
        .map(|action| tumult_graph::AvailableAction::new(&manifest.name, &action.name))
        .collect()
}

/// The fault catalog: every action of every script plugin discovery finds
/// and every function of every native plugin the runner dispatches to, the
/// list `tumult discover` shows.
pub(crate) fn fault_catalog() -> tumult_plugin::catalog::FaultCatalog {
    tumult_plugin::catalog::FaultCatalog::discover(tumult_exec::native_registry())
}

/// The faults of `catalog`, as the graph names them.
pub(crate) fn available_actions(
    catalog: &tumult_plugin::catalog::FaultCatalog,
) -> Vec<tumult_graph::AvailableAction> {
    catalog
        .faults
        .iter()
        .map(|fault| tumult_graph::AvailableAction::new(&fault.plugin, &fault.action))
        .collect()
}

/// End `text` with the hint of `catalog`, and put it in `structured` as
/// `hint`, when discovery found no script plugin.
pub(crate) fn add_catalog_hint(
    catalog: &tumult_plugin::catalog::FaultCatalog,
    text: &mut String,
    structured: &mut serde_json::Map<String, serde_json::Value>,
) {
    let Some(hint) = catalog.hint() else {
        return;
    };
    let _ = writeln!(text, "{hint}");
    structured.insert("hint".into(), serde_json::json!(hint));
}

/// `chaosgraph_coverage_gaps`: plugin-catalog actions that no stored run
/// injected, optionally filtered by fault domain (plugin) and annotated,
/// when a framework is given, with that framework's still-unevidenced articles.
///
/// An action is tested when a run ingested with its definition called that
/// function of that plugin. A run ingested without its definition keys its
/// faults by activity name, so it closes no gap.
///
/// Derived read-only by default: the gap list is computed in memory and the
/// store is opened read-only, so it coexists with a running server. Pass
/// `refresh = true` to also persist the `CoverageGap` / `FaultDomain` nodes and
/// `gap_in` edges so `chaosgraph_query`/`_neighbors` can navigate them — that
/// path takes the store's write lock and so contends with a live server.
///
/// The structured object is
/// `{count, gaps:[{id,plugin,action,domain}], framework?, unevidenced_articles?}`.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist, cannot be opened, the
/// derivation fails, or an unknown `framework` is given.
pub fn chaosgraph_coverage_gaps(
    store_path: &str,
    framework: Option<&str>,
    domain: Option<&str>,
    refresh: bool,
) -> Result<StructuredReport, ToolError> {
    // Derived read-only by default (coexists with a running server); only the
    // opt-in `refresh` persists the derived sub-graph, and it needs a writer.
    let store = if refresh {
        open_store(store_path)?
    } else {
        open_store_ro(store_path)?
    };

    // Available capabilities from the plugin catalog.
    let catalog = fault_catalog();
    let available = available_actions(&catalog);

    // Tested faults from the store, then derive the gap sub-graph in memory.
    // The response is built entirely from `delta` below; persisting it (so
    // `chaosgraph_query`/`_neighbors` can navigate the gap nodes) is opt-in.
    let tested =
        tumult_query::tested_faults(&store).map_err(|e| ToolError::Store(e.to_string()))?;
    let delta = tumult_graph::coverage_gap_delta(&available, &tested);
    if refresh {
        store
            .refresh_coverage_gaps(&delta)
            .map_err(|e| ToolError::Store(e.to_string()))?;
    }

    // Optional domain (plugin) filter, applied to the returned list only.
    let domain_filter = domain.map(str::to_ascii_lowercase);
    let mut gaps: Vec<serde_json::Value> = Vec::new();
    for node in &delta.nodes {
        if node.kind != tumult_graph::NodeKind::CoverageGap {
            continue;
        }
        let plugin = node.attrs["plugin"].as_str().unwrap_or_default();
        let action = node.attrs["action"].as_str().unwrap_or_default();
        if let Some(ref want) = domain_filter {
            if !plugin.to_ascii_lowercase().contains(want) {
                continue;
            }
        }
        gaps.push(serde_json::json!({
            "id": node.id,
            "plugin": plugin,
            "action": action,
            "domain": format!("domain:{plugin}"),
        }));
    }
    gaps.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));

    let mut structured = serde_json::Map::new();
    structured.insert("count".into(), serde_json::json!(gaps.len()));
    structured.insert("gaps".into(), serde_json::Value::Array(gaps.clone()));

    let mut text = format!("coverage gaps: {} untested action(s)", gaps.len());
    if let Some(d) = domain {
        let _ = write!(text, "  (domain filter: {d})");
    }
    text.push('\n');
    for gap in &gaps {
        let _ = writeln!(
            text,
            "  {}  (domain {})",
            gap["id"].as_str().unwrap_or_default(),
            gap["plugin"].as_str().unwrap_or_default()
        );
    }

    // Framework annotation: which of the framework's articles have no
    // `evidences` edge yet.
    if let Some(fw) = framework {
        let parsed = tumult_core::compliance::ComplianceFramework::parse(fw)
            .map_err(ToolError::InvalidInput)?;
        let evidenced = evidenced_article_ids(&store)?;
        let unevidenced: Vec<serde_json::Value> = tumult_core::compliance::CITATIONS
            .iter()
            .filter(|c| c.framework == parsed)
            .map(|c| {
                (
                    tumult_graph::compliance_article_id(c.framework, c.control_id),
                    c,
                )
            })
            .filter(|(id, _)| !evidenced.contains(id))
            .map(|(id, c)| {
                serde_json::json!({
                    "id": id,
                    "control_id": c.control_id,
                    "strength": c.strength.as_str(),
                })
            })
            .collect();

        let _ = writeln!(
            text,
            "\nframework {}: {} article(s) still unevidenced",
            parsed.as_report_str(),
            unevidenced.len()
        );
        for art in &unevidenced {
            let _ = writeln!(text, "  {}", art["id"].as_str().unwrap_or_default());
        }
        structured.insert(
            "framework".into(),
            serde_json::json!(parsed.as_report_str()),
        );
        structured.insert(
            "unevidenced_articles".into(),
            serde_json::Value::Array(unevidenced),
        );
    }
    add_catalog_hint(&catalog, &mut text, &mut structured);

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "filter by domain or framework"),
        structured,
    })
}

/// The set of `ComplianceArticle` node ids that have at least one `evidences`
/// edge pointing at them in the store.
fn evidenced_article_ids(
    store: &tumult_lake::AnalyticsStore,
) -> Result<std::collections::HashSet<String>, ToolError> {
    let rows = store
        .query("SELECT DISTINCT dst FROM graph_edges WHERE rel = 'evidences'")
        .map_err(|e| ToolError::Store(e.to_string()))?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row.into_iter().next())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_support::{catalog_guard, journal_of, script_action};
    use tumult_core::types::*;

    fn seed_store(dir: &std::path::Path) -> std::path::PathBuf {
        let db = dir.join("analytics.duckdb");
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        let exp = Experiment {
            title: "Latency drill".into(),
            method: vec![Activity {
                name: "inject-latency".into(),
                activity_type: ActivityType::Action,
                provider: Provider::Native {
                    plugin: "tumult-net".into(),
                    function: "inject_latency".into(),
                    arguments: std::collections::HashMap::from([(
                        "upstream".into(),
                        serde_json::Value::String("demo-app:8080".into()),
                    )]),
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let journal = Journal {
            target_version: None,
            target: None,
            experiment_title: "Latency drill".into(),
            experiment_id: "run-1".into(),
            status: ExperimentStatus::Completed,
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
            halt: None,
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

    #[test]
    fn query_returns_matching_nodes() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());
        let report = chaosgraph_query(db.to_str().unwrap(), "experiment", None).unwrap();
        assert_eq!(report.structured["count"], 1);
        assert_eq!(report.structured["nodes"][0]["id"], "exp:Latency drill");
    }

    #[test]
    fn neighbors_returns_ego_graph() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());
        let report =
            chaosgraph_neighbors(db.to_str().unwrap(), "exp:Latency drill", None, 1).unwrap();
        assert_eq!(report.structured["node_id"], "exp:Latency drill");
        let edges = report.structured["edges"].as_array().unwrap();
        assert!(!edges.is_empty());
        assert!(report.text.contains("injects"));
    }

    #[test]
    fn neighbors_unknown_node_errors() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());
        let err = chaosgraph_neighbors(db.to_str().unwrap(), "exp:nope", None, 1).unwrap_err();
        assert!(err.to_string().contains("node not found"));
    }

    #[test]
    fn missing_store_errors() {
        let err = chaosgraph_query("/nonexistent/x.duckdb", "experiment", None).unwrap_err();
        assert!(err.to_string().contains("store not found"));
    }

    /// Seed a store from a process-provider experiment (like the demo's
    /// demo-postgres) and confirm a service node + `targets` edge are produced.
    #[test]
    fn process_provider_experiment_yields_service_node_and_targets_edge() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("analytics.duckdb");
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        let exp = Experiment {
            title: "Demo — PostgreSQL connection kill".into(),
            method: vec![Activity {
                name: "kill-connections".into(),
                activity_type: ActivityType::Action,
                provider: Provider::Process {
                    path: "sh".into(),
                    arguments: vec![
                        "-c".into(),
                        "docker exec demo-postgres psql -U demo -c 'SELECT 1'".into(),
                    ],
                    env: std::collections::HashMap::new(),
                    timeout_s: Some(15.0),
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let journal = Journal {
            target_version: None,
            target: None,
            experiment_title: "Demo — PostgreSQL connection kill".into(),
            experiment_id: "demo-postgres-1".into(),
            status: ExperimentStatus::Completed,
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
            halt: None,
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
        drop(store);

        let services = chaosgraph_query(db.to_str().unwrap(), "service", None).unwrap();
        assert_eq!(services.structured["nodes"][0]["id"], "svc:demo-postgres");

        let ego = chaosgraph_neighbors(
            db.to_str().unwrap(),
            "exp:Demo — PostgreSQL connection kill",
            Some("targets"),
            1,
        )
        .unwrap();
        let edges = ego.structured["edges"].as_array().unwrap();
        assert!(edges
            .iter()
            .any(|e| e["dst"] == "svc:demo-postgres" && e["rel"] == "targets"));
    }

    #[test]
    fn coverage_gaps_round_trip_reports_and_persists_gaps() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("analytics.duckdb");
        // Create the store so the tool can open it.
        drop(tumult_lake::AnalyticsStore::open(&db).unwrap());

        let report = chaosgraph_coverage_gaps(db.to_str().unwrap(), None, None, false).unwrap();
        // Structured content conforms: count + gaps present.
        assert!(report.structured.contains_key("count"));
        assert!(report.structured["gaps"].is_array());
        // No framework filter → no framework annotation keys.
        assert!(!report.structured.contains_key("framework"));

        // With a framework filter, the unevidenced-articles list is present and
        // (with no runs) contains that framework's articles.
        let report =
            chaosgraph_coverage_gaps(db.to_str().unwrap(), Some("dora"), None, true).unwrap();
        assert_eq!(report.structured["framework"], "DORA");
        assert!(report.structured["unevidenced_articles"]
            .as_array()
            .is_some_and(|a| !a.is_empty()));

        // Unknown framework is rejected.
        let err =
            chaosgraph_coverage_gaps(db.to_str().unwrap(), Some("hipaa"), None, false).unwrap_err();
        assert!(err.to_string().contains("hipaa"));
    }

    /// A store at `dir` holding `runs`, each ingested with its definition
    /// when it has one.
    fn store_with(dir: &std::path::Path, runs: &[(Journal, Option<Experiment>)]) -> String {
        let db = dir.join("analytics.duckdb");
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        for (journal, definition) in runs {
            assert!(store
                .ingest_journal_with_experiment(journal, definition.as_ref())
                .unwrap());
        }
        db.to_str().unwrap().to_string()
    }

    /// The ids of the coverage gaps of the store at `db` that belong to a
    /// script plugin. The native faults are in every catalog.
    fn gap_ids(db: &str) -> Vec<String> {
        let native = tumult_exec::native_registry().plugin_names();
        let bundled = tumult_plugin::discovery::bundled();
        let report = chaosgraph_coverage_gaps(db, None, None, false).unwrap();
        report.structured["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|gap| !native.contains(&gap["plugin"].as_str().unwrap()))
            .filter(|gap| bundled.find(gap["plugin"].as_str().unwrap()).is_none())
            .map(|gap| gap["id"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn the_gaps_hold_the_native_faults_beside_the_script_actions_and_no_hint() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let db = store_with(dir.path(), &[]);

        let report = chaosgraph_coverage_gaps(&db, None, None, false).unwrap();

        let ids: Vec<&str> = report.structured["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|gap| gap["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"gap:p::do_thing"), "{ids:?}");
        assert!(ids.contains(&"gap:tumult-net::inject_latency"), "{ids:?}");
        assert!(ids.contains(&"gap:tumult-ssh::execute"), "{ids:?}");
        assert!(!report.structured.contains_key("hint"));
        assert!(!report.text.contains("hint: "), "{}", report.text);
    }

    #[test]
    fn a_plugin_left_out_gives_the_gaps_a_hint_that_says_how_to_allow_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        crate::tools::test_support::change_after_it_was_allowed(dir.path(), "p");
        let db = store_with(dir.path(), &[]);

        let report = chaosgraph_coverage_gaps(&db, None, None, false).unwrap();

        let hint = report.structured["hint"].as_str().expect("a hint");
        assert!(
            hint.starts_with("hint: a script plugin was left out; "),
            "{hint}"
        );
        // A caller of MCP gets the name of the plugin, not the folder of the
        // host.
        assert!(
            hint.contains("the plugin 'p' of an admin folder changed: ")
                && hint.contains("tumult tools allow-plugin <folder>"),
            "{hint}"
        );
        assert!(!hint.contains(&dir.path().display().to_string()), "{hint}");
        assert!(
            report.text.ends_with(&format!("{hint}\n")),
            "{}",
            report.text
        );
        assert!(!gap_ids(&db).contains(&"gap:p::do_thing".to_string()));
    }

    /// A drill whose method is `method` and whose rollbacks are `rollbacks`.
    fn drill(method: Vec<Activity>, rollbacks: Vec<Activity>) -> Experiment {
        Experiment {
            title: "Thing drill".into(),
            method,
            rollbacks,
            ..Default::default()
        }
    }

    fn run_of(method: &[&str], rollbacks: &[&str]) -> Journal {
        journal_of(
            "run-1",
            "Thing drill",
            ExperimentStatus::Completed,
            method,
            rollbacks,
        )
    }

    #[test]
    fn a_plugin_function_a_stored_run_called_is_not_a_gap() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing", "other_thing"])]);
        let definition = drill(vec![script_action("start-thing", "p", "do_thing")], vec![]);
        let db = store_with(
            dir.path(),
            &[(run_of(&["start-thing"], &[]), Some(definition))],
        );
        assert_eq!(gap_ids(&db), ["gap:p::other_thing"]);
    }

    #[test]
    fn a_run_of_one_plugin_leaves_the_action_of_the_same_name_of_another_a_gap() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"]), ("q", &["do_thing"])]);
        let definition = drill(vec![script_action("do_thing", "p", "do_thing")], vec![]);
        let db = store_with(
            dir.path(),
            &[(run_of(&["do_thing"], &[]), Some(definition))],
        );
        assert_eq!(gap_ids(&db), ["gap:q::do_thing"]);
    }

    #[test]
    fn a_process_activity_named_like_a_plugin_action_leaves_the_action_a_gap() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let process = Activity {
            name: "do_thing".into(),
            activity_type: ActivityType::Action,
            provider: Provider::Process {
                path: "true".into(),
                arguments: vec![],
                env: std::collections::HashMap::new(),
                timeout_s: None,
            },
            ..Default::default()
        };
        let db = store_with(
            dir.path(),
            &[(
                run_of(&["do_thing"], &[]),
                Some(drill(vec![process], vec![])),
            )],
        );
        assert_eq!(gap_ids(&db), ["gap:p::do_thing"]);
    }

    #[test]
    fn a_run_ingested_without_its_definition_closes_no_gap() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let db = store_with(dir.path(), &[(run_of(&["do_thing"], &[]), None)]);
        assert_eq!(gap_ids(&db), ["gap:p::do_thing"]);
    }

    #[test]
    fn a_function_that_only_runs_as_a_rollback_stays_a_gap() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing", "undo_thing"])]);
        let definition = drill(
            vec![script_action("start-thing", "p", "do_thing")],
            vec![script_action("undo_thing", "p", "undo_thing")],
        );
        let db = store_with(
            dir.path(),
            &[(run_of(&["start-thing"], &["undo_thing"]), Some(definition))],
        );
        assert_eq!(gap_ids(&db), ["gap:p::undo_thing"]);
    }

    /// The runner records no result for an action it never reached (see
    /// `hypothesis_before_fail_aborts_experiment` in tumult-core): the
    /// fault of the definition counts all the same.
    #[test]
    fn a_fault_counts_as_tested_once_a_run_of_its_definition_is_stored_even_unreached() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let definition = drill(vec![script_action("start-thing", "p", "do_thing")], vec![]);
        let aborted = journal_of("run-1", "Thing drill", ExperimentStatus::Aborted, &[], &[]);
        let db = store_with(dir.path(), &[(aborted, Some(definition))]);
        assert!(gap_ids(&db).is_empty());
    }

    #[test]
    fn the_fault_of_a_purged_run_is_a_gap_again() {
        let dir = tempfile::TempDir::new().unwrap();
        let _env = catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let definition = drill(vec![script_action("do_thing", "p", "do_thing")], vec![]);
        let db = store_with(
            dir.path(),
            &[(run_of(&["do_thing"], &[]), Some(definition))],
        );
        assert!(gap_ids(&db).is_empty());

        let store = tumult_lake::AnalyticsStore::open(std::path::Path::new(&db)).unwrap();
        assert_eq!(store.purge_older_than_days(30).unwrap(), 1);
        drop(store);
        assert_eq!(gap_ids(&db), ["gap:p::do_thing"]);
    }

    #[test]
    fn query_normalizes_kind_and_applies_the_label_filter() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());

        // Kind is trimmed and lowercased before the query.
        let report = chaosgraph_query(db.to_str().unwrap(), " Experiment ", None).unwrap();
        assert_eq!(report.structured["kind"], "experiment");
        assert_eq!(report.structured["count"], 1);

        // The filter narrows by label substring.
        let report = chaosgraph_query(db.to_str().unwrap(), "experiment", Some("latency")).unwrap();
        assert_eq!(report.structured["count"], 1);
        assert!(report.text.contains("exp:Latency drill"), "{}", report.text);

        let report =
            chaosgraph_query(db.to_str().unwrap(), "experiment", Some("no-such-label")).unwrap();
        assert_eq!(report.structured["count"], 0);
        assert!(report.structured["nodes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn neighbors_clamps_a_zero_depth_to_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());
        let report =
            chaosgraph_neighbors(db.to_str().unwrap(), "exp:Latency drill", None, 0).unwrap();
        assert_eq!(report.structured["depth"], 1, "depth 0 must clamp to 1");
        assert!(!report.structured["edges"].as_array().unwrap().is_empty());
    }

    #[test]
    fn coverage_gaps_domain_filter_narrows_the_listing() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("analytics.duckdb");
        drop(tumult_lake::AnalyticsStore::open(&db).unwrap());

        // A domain that matches no plugin yields an empty (but valid) report.
        let report = chaosgraph_coverage_gaps(
            db.to_str().unwrap(),
            None,
            Some("zzz-no-such-domain"),
            false,
        )
        .unwrap();
        assert_eq!(report.structured["count"], 0);
        assert!(report.structured["gaps"].as_array().unwrap().is_empty());
        assert!(
            report.text.contains("domain filter: zzz-no-such-domain"),
            "{}",
            report.text
        );
    }

    #[test]
    fn coverage_gaps_framework_annotation_excludes_evidenced_articles() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = dir.path().join("analytics.duckdb");
        let store = tumult_lake::AnalyticsStore::open(&db).unwrap();
        // A run whose experiment cites DORA Art. 25 records an `evidences`
        // edge to that article.
        let exp = Experiment {
            title: "DORA drill".into(),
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
            experiment_title: "DORA drill".into(),
            experiment_id: "run-dora-1".into(),
            status: ExperimentStatus::Completed,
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
            regulatory: exp.regulatory.clone(),
            halt: None,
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
        drop(store);

        let report =
            chaosgraph_coverage_gaps(db.to_str().unwrap(), Some("dora"), None, false).unwrap();
        assert_eq!(report.structured["framework"], "DORA");
        let unevidenced = report.structured["unevidenced_articles"]
            .as_array()
            .unwrap();
        assert!(
            !unevidenced.is_empty(),
            "other DORA articles remain unevidenced"
        );
        let framework = tumult_core::compliance::ComplianceFramework::parse("dora").unwrap();
        let evidenced_id = tumult_graph::compliance_article_id(framework, "Art. 25");
        assert!(
            unevidenced.iter().all(|a| a["id"] != evidenced_id),
            "the evidenced Art. 25 ({evidenced_id}) must not be listed: {unevidenced:?}"
        );
        assert!(
            report.text.contains("article(s) still unevidenced"),
            "{}",
            report.text
        );
    }
}
