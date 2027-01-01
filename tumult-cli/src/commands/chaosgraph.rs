//! `chaosgraph` subcommand: human-facing access to the `ChaosGraph` knowledge
//! graph that backs the MCP `chaosgraph_*` tools.
//!
//! `ChaosGraph` collapses each accumulated chaos run into a handful of typed
//! `(src)-[rel]->(dst)` tuples over the persistent analytics store. Until now it
//! was reachable only through the MCP server; these commands expose the exact
//! same query functions to an operator at a terminal. They read the analytics
//! store at `~/.tumult/lake.duckdb` (override with `--store`) and render a
//! readable text summary, or the underlying structured object with
//! `--format json`.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};

use tumult_mcp::tools::StructuredReport;

/// Resolve the analytics store path, defaulting to the persistent store.
/// Shared with the `topology` and `autopilot` commands.
///
/// # Errors
///
/// Returns an error if the default store path cannot be determined.
pub(crate) fn resolve_store(store: Option<&Path>) -> Result<PathBuf> {
    store.map_or_else(
        || {
            tumult_lake::AnalyticsStore::default_path()
                .map_err(|e| anyhow!("failed to determine analytics store path: {e}"))
        },
        |path| Ok(path.to_path_buf()),
    )
}

/// Render a tool report either as its readable text or as structured JSON.
/// Shared with the `topology` commands.
pub(crate) fn emit(report: &StructuredReport, json: bool) -> Result<()> {
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&report.structured)?);
    } else {
        crate::out!("{}", report.text);
    }
    Ok(())
}

/// `chaosgraph query`: list graph nodes of `kind` (e.g. `experiment`, `fault`,
/// `service`, `journal`), optionally narrowed by a label `filter` substring.
///
/// # Errors
///
/// Returns an error if the store is missing, cannot be opened, or the query
/// fails.
pub fn cmd_chaosgraph_query(
    store: Option<&Path>,
    kind: &str,
    filter: Option<&str>,
    json: bool,
) -> Result<()> {
    let path = resolve_store(store)?;
    let report = tumult_mcp::tools::chaosgraph_query(&path.to_string_lossy(), kind, filter)
        .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, json)
}

/// `chaosgraph neighbors`: the ego sub-graph around `node` — every node within
/// `depth` hops plus the connecting edges, optionally filtered to a single
/// relation with `--rel`.
///
/// # Errors
///
/// Returns an error if the store is missing, cannot be opened, the node id is
/// unknown, or the query fails.
pub fn cmd_chaosgraph_neighbors(
    store: Option<&Path>,
    node: &str,
    rel: Option<&str>,
    depth: u32,
    json: bool,
) -> Result<()> {
    let path = resolve_store(store)?;
    let report = tumult_mcp::tools::chaosgraph_neighbors(&path.to_string_lossy(), node, rel, depth)
        .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, json)
}

/// `chaosgraph coverage-gaps`: plugin-catalog actions never exercised by a
/// tested run, optionally filtered by fault `--domain` (plugin) and annotated
/// with a `--framework`'s still-unevidenced articles.
///
/// # Errors
///
/// Returns an error if the store is missing, cannot be opened, an unknown
/// framework is given, or the derivation fails.
pub fn cmd_chaosgraph_coverage_gaps(
    store: Option<&Path>,
    framework: Option<&str>,
    domain: Option<&str>,
    refresh: bool,
    json: bool,
) -> Result<()> {
    let path = resolve_store(store)?;
    let report = tumult_mcp::tools::chaosgraph_coverage_gaps(
        &path.to_string_lossy(),
        framework,
        domain,
        refresh,
    )
    .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::testing::capture;
    use tumult_core::types::{
        Activity, ActivityType, Experiment, ExperimentStatus, Journal, Provider,
    };

    fn seed_store(dir: &Path) -> PathBuf {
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
    fn query_prints_the_nodes_of_a_kind_as_text_or_json() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());

        let (result, printed) =
            capture(|| cmd_chaosgraph_query(Some(&db), "experiment", None, false));
        result.unwrap();
        assert_eq!(
            printed.stdout,
            "kind: experiment  (1 node(s))\n  exp:Latency drill  Latency drill\n"
        );

        let (result, printed) = capture(|| cmd_chaosgraph_query(Some(&db), "fault", None, true));
        result.unwrap();
        let report: serde_json::Value = serde_json::from_str(&printed.stdout).unwrap();
        assert_eq!(report["kind"], "fault");
        assert_eq!(report["count"], 1, "{report}");
        assert_eq!(report["nodes"][0]["kind"], "fault", "{report}");
    }

    #[test]
    fn a_label_filter_narrows_the_query() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());

        let (result, printed) =
            capture(|| cmd_chaosgraph_query(Some(&db), "experiment", Some("no-such"), false));

        result.unwrap();
        assert_eq!(printed.stdout, "kind: experiment  (0 node(s))\n");
    }

    #[test]
    fn neighbors_prints_the_nodes_and_edges_around_a_node() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());

        let (result, printed) =
            capture(|| cmd_chaosgraph_neighbors(Some(&db), "exp:Latency drill", None, 1, false));

        result.unwrap();
        let out = printed.stdout;
        assert!(
            out.starts_with("center: exp:Latency drill  (depth 1, "),
            "{out}"
        );
        assert!(
            out.contains("  exp:Latency drill (experiment) Latency drill\n"),
            "{out}"
        );
        assert!(out.contains("\nedges:\n  (exp:Latency drill)-["), "{out}");
    }

    #[test]
    fn coverage_gaps_are_filtered_by_fault_domain() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());

        let (result, printed) = capture(|| {
            cmd_chaosgraph_coverage_gaps(Some(&db), None, Some("no-such-domain"), false, true)
        });

        result.unwrap();
        let report: serde_json::Value = serde_json::from_str(&printed.stdout).unwrap();
        assert_eq!(report["count"], 0, "{report}");
        assert_eq!(report["gaps"], serde_json::json!([]), "{report}");
    }

    #[test]
    fn missing_store_is_a_clean_error() {
        let err = cmd_chaosgraph_query(
            Some(Path::new("/nonexistent/tumult-test.duckdb")),
            "experiment",
            None,
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("store not found"));
    }

    #[test]
    fn unknown_node_is_a_clean_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seed_store(dir.path());
        let err =
            cmd_chaosgraph_neighbors(Some(&db), "exp:does-not-exist", None, 1, false).unwrap_err();
        assert!(err.to_string().contains("node not found"));
    }
}
