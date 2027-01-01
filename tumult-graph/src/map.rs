//! Mapping a [`Journal`] (optionally enriched with its [`Experiment`]) into a
//! deduplicated [`GraphDelta`].
//!
//! The mapping is deterministic and idempotent: the same inputs always produce
//! the same nodes/edges, and no node/edge appears twice in the returned delta.
//!
//! Two levels of fidelity are supported:
//!
//! * **Journal + Experiment** (the richest, used by `tumult_run_experiment`):
//!   faults are `plugin::function`, services are extracted from the injecting
//!   activity's provider arguments, and `Fault -[observed_on]-> Service` edges
//!   are added.
//! * **Journal only** (a journal ingested without its definition, such as an
//!   API import with no experiment): faults fall back to the injecting
//!   activity's name; no service is known. The run keeps the target the
//!   journal records, when it records one.

use serde_json::Value;
use tumult_core::types::{
    ActivityType, Experiment, ExperimentStatus, Journal, Provider, RegulatoryMapping,
};

use crate::compliance::regulatory_citations;
use crate::model::{Edge, EdgeRel, GraphDelta, Node, NodeKind};
use crate::service::{service_from_arguments, service_from_process};

/// Turn a run into its graph delta. Pass `Some(experiment)` for the full
/// `Fault = plugin::function` + `Service` model; pass `None` for the
/// journal-only fallback (faults keyed by injecting-activity name).
#[must_use]
pub fn journal_to_graph(journal: &Journal, experiment: Option<&Experiment>) -> GraphDelta {
    let mut builder = Builder::default();

    // ── Experiment node (stable identity by title) ───────────────
    let exp_id = format!("exp:{}", journal.experiment_title);
    builder.push_node(Node {
        id: exp_id.clone(),
        kind: NodeKind::Experiment,
        label: journal.experiment_title.clone(),
        attrs: serde_json::json!({}),
    });

    // ── Journal (run) node + Experiment -[yielded]-> Journal ─────
    let [run_id, dev_id] = run_node_ids(&journal.experiment_id);
    let status = journal.status.to_string();
    builder.push_node(Node {
        id: run_id.clone(),
        kind: NodeKind::Journal,
        label: status.clone(),
        attrs: run_attrs(journal, &status, experiment),
    });
    builder.push_edge(&exp_id, EdgeRel::Yielded, &run_id);

    // ── Deviation node when the run did not complete cleanly ─────
    // Enriched with halt detail and failing actions; where attribution is
    // unambiguous, `caused_by` edges point at the responsible fault(s).
    if journal.status != ExperimentStatus::Completed {
        let detail = crate::attribution::deviation_detail(journal, experiment);
        builder.push_node(Node {
            id: dev_id.clone(),
            kind: NodeKind::Deviation,
            label: journal.status.to_string(),
            attrs: detail.attrs,
        });
        builder.push_edge(&run_id, EdgeRel::Exhibited, &dev_id);
        for fault_id in &detail.caused_by_fault_ids {
            builder.push_edge(&dev_id, EdgeRel::CausedBy, fault_id);
        }
    }

    // ── Faults + services ────────────────────────────────────────
    match experiment {
        Some(exp) => map_from_experiment(&mut builder, &exp_id, exp),
        None => map_from_journal(&mut builder, &exp_id, journal),
    }

    // ── Compliance articles (from a declared regulatory mapping) ──
    // Prefer the experiment definition; fall back to the journal. Only
    // requirement ids that resolve to a specific registry citation produce
    // edges — unresolved ids are skipped (no guessing).
    let regulatory = experiment
        .and_then(|e| e.regulatory.as_ref())
        .or(journal.regulatory.as_ref());
    if let Some(mapping) = regulatory {
        map_compliance(
            &mut builder,
            &exp_id,
            mapping,
            journal.status == ExperimentStatus::Completed,
        );
    }

    builder.finish()
}

/// The id of the fault node of `function` of `plugin`, as a run ingested
/// with its definition keys it.
#[must_use]
pub fn plugin_fault_id(plugin: &str, function: &str) -> String {
    format!("fault:{plugin}::{function}")
}

/// The graph nodes that belong to run `experiment_id` alone: its journal
/// node and, when it did not complete, its deviation node. Every other node
/// a run adds is shared with the other runs.
#[must_use]
pub fn run_node_ids(experiment_id: &str) -> [String; 2] {
    [
        format!("run:{experiment_id}"),
        format!("dev:{experiment_id}"),
    ]
}

/// What the run node says about its run. A run that left no trace is
/// placed by its target. The target is the one the journal records, as the
/// journal says what ran; a journal written before 3.0.2 records none, and
/// then the target the definition declares is used.
fn run_attrs(journal: &Journal, status: &str, experiment: Option<&Experiment>) -> Value {
    let mut attrs = serde_json::json!({
        "status": status,
        "started_at_ns": journal.started_at_ns,
        "duration_ms": journal.duration_ms,
    });
    let declared = experiment.and_then(|e| e.target.as_ref());
    let Some(target) = journal.target.as_ref().or(declared) else {
        return attrs;
    };
    attrs["target_system"] = Value::from(target.system.as_str());
    let optional = [
        ("target_technology", &target.technology),
        ("target_environment", &target.environment),
    ];
    for (key, value) in optional {
        if let Some(value) = value {
            attrs[key] = Value::from(value.as_str());
        }
    }
    attrs
}

/// Richest path: derive `Fault` and `Service` nodes from the experiment's
/// action activities. Native providers give `Fault = plugin::function` and a
/// service from provider arguments; process providers give `Fault =
/// activity name` and, where a container/host/URL can be extracted with
/// confidence, a service too.
fn map_from_experiment(builder: &mut Builder, exp_id: &str, exp: &Experiment) {
    for activity in &exp.method {
        if activity.activity_type != ActivityType::Action {
            continue;
        }
        let (fault_id, service) = match &activity.provider {
            Provider::Native {
                plugin,
                function,
                arguments,
            }
            | Provider::Script {
                plugin,
                function,
                arguments,
                ..
            } => {
                let fault_id = plugin_fault_id(plugin, function);
                builder.push_node(Node {
                    id: fault_id.clone(),
                    kind: NodeKind::Fault,
                    label: format!("{plugin}::{function}"),
                    attrs: serde_json::json!({ "plugin": plugin, "function": function }),
                });
                (fault_id, service_from_arguments(arguments))
            }
            Provider::Process {
                path, arguments, ..
            } => {
                // Process providers have no plugin::function; key the fault by
                // the activity name and record the executable for context.
                let fault_id = format!("fault:{}", activity.name);
                builder.push_node(Node {
                    id: fault_id.clone(),
                    kind: NodeKind::Fault,
                    label: activity.name.clone(),
                    attrs: serde_json::json!({ "process": path }),
                });
                (fault_id, service_from_process(path, arguments))
            }
        };
        builder.push_edge(exp_id, EdgeRel::Injects, &fault_id);

        if let Some(service) = service {
            let svc_id = format!("svc:{service}");
            builder.push_node(Node {
                id: svc_id.clone(),
                kind: NodeKind::Service,
                label: service,
                attrs: serde_json::json!({}),
            });
            builder.push_edge(exp_id, EdgeRel::Targets, &svc_id);
            builder.push_edge(&fault_id, EdgeRel::ObservedOn, &svc_id);
        }
    }
}

/// Map a declared [`RegulatoryMapping`] onto `maps_to_compliance` (declared
/// intent) and, when the run completed, `evidences` (run-produced evidence)
/// edges from the experiment to the matching [`NodeKind::ComplianceArticle`]
/// nodes. The citation `strength` is carried on each edge's attrs.
fn map_compliance(
    builder: &mut Builder,
    exp_id: &str,
    mapping: &RegulatoryMapping,
    completed: bool,
) {
    for citation in regulatory_citations(mapping) {
        let article_id =
            crate::compliance::compliance_article_id(citation.framework, citation.control_id);
        let attrs = serde_json::json!({
            "strength": citation.strength.as_str(),
            "framework": citation.framework.as_report_str(),
            "control_id": citation.control_id,
        });
        builder.push_edge_with_attrs(
            exp_id,
            EdgeRel::MapsToCompliance,
            &article_id,
            attrs.clone(),
        );
        if completed {
            builder.push_edge_with_attrs(exp_id, EdgeRel::Evidences, &article_id, attrs);
        }
    }
}

/// Journal-only fallback: faults are the names of the action method results.
fn map_from_journal(builder: &mut Builder, exp_id: &str, journal: &Journal) {
    for result in &journal.method_results {
        if result.activity_type != ActivityType::Action {
            continue;
        }
        let fault_id = format!("fault:{}", result.name);
        builder.push_node(Node {
            id: fault_id.clone(),
            kind: NodeKind::Fault,
            label: result.name.clone(),
            attrs: serde_json::json!({ "activity": result.name }),
        });
        builder.push_edge(exp_id, EdgeRel::Injects, &fault_id);
    }
}

/// Accumulates nodes/edges while deduplicating by id / `(src, rel, dst)`.
#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
    seen_nodes: std::collections::HashSet<String>,
    edges: Vec<Edge>,
    seen_edges: std::collections::HashSet<(String, &'static str, String)>,
}

impl Builder {
    fn push_node(&mut self, node: Node) {
        if self.seen_nodes.insert(node.id.clone()) {
            self.nodes.push(node);
        }
    }

    fn push_edge(&mut self, src: &str, rel: EdgeRel, dst: &str) {
        self.push_edge_with_attrs(src, rel, dst, serde_json::json!({}));
    }

    fn push_edge_with_attrs(
        &mut self,
        src: &str,
        rel: EdgeRel,
        dst: &str,
        attrs: serde_json::Value,
    ) {
        let key = (src.to_string(), rel.as_str(), dst.to_string());
        if self.seen_edges.insert(key) {
            self.edges.push(Edge {
                src: src.to_string(),
                rel,
                dst: dst.to_string(),
                attrs,
            });
        }
    }

    fn finish(self) -> GraphDelta {
        GraphDelta {
            nodes: self.nodes,
            edges: self.edges,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tumult_core::types::{Activity, ActivityResult, ActivityStatus, ExperimentStatus, Journal};

    fn base_journal(id: &str, status: ExperimentStatus) -> Journal {
        Journal {
            target_version: None,
            target: None,
            experiment_title: "Latency drill".into(),
            experiment_id: id.into(),
            status,
            started_at_ns: 1_774_980_000_000_000_000,
            ended_at_ns: 1_774_980_300_000_000_000,
            duration_ms: 300_000,
            steady_state_before: None,
            steady_state_after: None,
            method_results: vec![ActivityResult {
                name: "inject-latency".into(),
                activity_type: ActivityType::Action,
                status: ActivityStatus::Succeeded,
                started_at_ns: 1_774_980_135_000_000_000,
                duration_ms: 500,
                output: Some("proxy up".into()),
                error: None,
                trace_id: "t1".into(),
                span_id: "s1".into(),
            }],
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
        }
    }

    fn latency_experiment() -> Experiment {
        Experiment {
            title: "Latency drill".into(),
            method: vec![Activity {
                name: "inject-latency".into(),
                activity_type: ActivityType::Action,
                provider: Provider::Native {
                    plugin: "tumult-net".into(),
                    function: "inject_latency".into(),
                    arguments: HashMap::from([(
                        "upstream".into(),
                        serde_json::Value::String("demo-app:8080".into()),
                    )]),
                },
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn node_ids(delta: &GraphDelta) -> Vec<&str> {
        delta.nodes.iter().map(|n| n.id.as_str()).collect()
    }

    fn edge_tuples(delta: &GraphDelta) -> Vec<(String, &'static str, String)> {
        delta
            .edges
            .iter()
            .map(|e| (e.src.clone(), e.rel.as_str(), e.dst.clone()))
            .collect()
    }

    #[test]
    fn journal_with_experiment_produces_expected_kinds_and_edges() {
        let journal = base_journal("run-1", ExperimentStatus::Completed);
        let exp = latency_experiment();
        let delta = journal_to_graph(&journal, Some(&exp));

        let ids = node_ids(&delta);
        assert!(ids.contains(&"exp:Latency drill"));
        assert!(ids.contains(&"fault:tumult-net::inject_latency"));
        assert!(ids.contains(&"svc:demo-app"));
        assert!(ids.contains(&"run:run-1"));
        // Completed run → no deviation node.
        assert!(!ids.iter().any(|id| id.starts_with("dev:")));

        let edges = edge_tuples(&delta);
        assert!(edges.contains(&(
            "exp:Latency drill".into(),
            "injects",
            "fault:tumult-net::inject_latency".into()
        )));
        assert!(edges.contains(&("exp:Latency drill".into(), "targets", "svc:demo-app".into())));
        assert!(edges.contains(&("exp:Latency drill".into(), "yielded", "run:run-1".into())));
        assert!(edges.contains(&(
            "fault:tumult-net::inject_latency".into(),
            "observed_on",
            "svc:demo-app".into()
        )));
    }

    fn run_node(delta: &GraphDelta) -> &Node {
        delta
            .nodes
            .iter()
            .find(|node| node.kind == NodeKind::Journal)
            .expect("the run has a node")
    }

    #[test]
    fn the_run_node_names_the_target_the_definition_declares() {
        let journal = base_journal("run-1", ExperimentStatus::Completed);
        let exp = Experiment {
            target: Some(tumult_core::types::ExperimentTarget {
                system: "payments-api".into(),
                technology: Some("postgresql".into()),
                environment: Some("staging".into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..latency_experiment()
        };

        let delta = journal_to_graph(&journal, Some(&exp));

        let attrs = &run_node(&delta).attrs;
        assert_eq!(attrs["target_system"], "payments-api");
        assert_eq!(attrs["target_technology"], "postgresql");
        assert_eq!(attrs["target_environment"], "staging");
    }

    #[test]
    fn the_run_node_of_a_run_without_a_declared_target_names_none() {
        let journal = base_journal("run-1", ExperimentStatus::Completed);

        let with_definition = journal_to_graph(&journal, Some(&latency_experiment()));
        let journal_alone = journal_to_graph(&journal, None);

        for delta in [with_definition, journal_alone] {
            assert!(run_node(&delta).attrs.get("target_system").is_none());
        }
    }

    fn target_on(system: &str, environment: &str) -> tumult_core::types::ExperimentTarget {
        tumult_core::types::ExperimentTarget {
            system: system.into(),
            technology: Some("postgresql".into()),
            environment: Some(environment.into()),
            criticality: None,
            namespace: None,
            version: None,
        }
    }

    #[test]
    fn the_run_node_of_a_journal_alone_names_the_target_the_journal_records() {
        let journal = Journal {
            target: Some(target_on("checkout", "demo")),
            ..base_journal("run-1", ExperimentStatus::Completed)
        };

        let delta = journal_to_graph(&journal, None);

        let attrs = &run_node(&delta).attrs;
        assert_eq!(attrs["target_system"], "checkout");
        assert_eq!(attrs["target_technology"], "postgresql");
        assert_eq!(attrs["target_environment"], "demo");
    }

    #[test]
    fn the_target_the_journal_records_wins_over_the_definition() {
        let journal = Journal {
            target: Some(target_on("checkout", "prod")),
            ..base_journal("run-1", ExperimentStatus::Completed)
        };
        let exp = Experiment {
            target: Some(target_on("checkout-old", "staging")),
            ..latency_experiment()
        };

        let delta = journal_to_graph(&journal, Some(&exp));

        let attrs = &run_node(&delta).attrs;
        assert_eq!(attrs["target_system"], "checkout");
        assert_eq!(attrs["target_environment"], "prod");
    }

    #[test]
    fn deviated_run_adds_deviation_node_and_edge() {
        let journal = base_journal("run-2", ExperimentStatus::Deviated);
        let exp = latency_experiment();
        let delta = journal_to_graph(&journal, Some(&exp));

        assert!(node_ids(&delta).contains(&"dev:run-2"));
        assert!(edge_tuples(&delta).contains(&(
            "run:run-2".into(),
            "exhibited",
            "dev:run-2".into()
        )));
    }

    fn process_experiment() -> Experiment {
        Experiment {
            title: "Latency drill".into(),
            method: vec![Activity {
                name: "kill-connections".into(),
                activity_type: ActivityType::Action,
                provider: Provider::Process {
                    path: "sh".into(),
                    arguments: vec![
                        "-c".into(),
                        "docker exec demo-postgres psql -U demo -c 'SELECT 1'".into(),
                    ],
                    env: HashMap::new(),
                    timeout_s: Some(15.0),
                },
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn process_provider_experiment_extracts_service_and_targets_edge() {
        let journal = base_journal("run-proc", ExperimentStatus::Completed);
        let delta = journal_to_graph(&journal, Some(&process_experiment()));

        let ids = node_ids(&delta);
        // Fault keyed by activity name (process providers have no plugin::fn).
        assert!(ids.contains(&"fault:kill-connections"));
        // Service extracted from `docker exec demo-postgres`.
        assert!(ids.contains(&"svc:demo-postgres"));

        let edges = edge_tuples(&delta);
        assert!(edges.contains(&(
            "exp:Latency drill".into(),
            "targets",
            "svc:demo-postgres".into()
        )));
        assert!(edges.contains(&(
            "fault:kill-connections".into(),
            "observed_on",
            "svc:demo-postgres".into()
        )));
    }

    #[test]
    fn a_step_of_the_container_tool_links_the_run_to_the_container() {
        let mut exp = process_experiment();
        exp.method[0].provider = Provider::Script {
            plugin: "tumult-containers".into(),
            function: "pause-container".into(),
            arguments: HashMap::from([("container_id".into(), "demo-postgres".into())]),
            timeout_s: None,
        };
        let journal = base_journal("run-container", ExperimentStatus::Halted);
        let edges = edge_tuples(&journal_to_graph(&journal, Some(&exp)));

        assert!(edges.contains(&(
            "exp:Latency drill".into(),
            "targets",
            "svc:demo-postgres".into()
        )));
        assert!(edges.contains(&(
            "fault:tumult-containers::pause-container".into(),
            "observed_on",
            "svc:demo-postgres".into()
        )));
    }

    fn regulatory_experiment() -> Experiment {
        use tumult_core::types::{RegulatoryMapping, RegulatoryRequirement};
        let mut exp = latency_experiment();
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
        exp
    }

    #[test]
    fn regulatory_mapping_adds_compliance_edges_with_strength() {
        let journal = base_journal("run-reg", ExperimentStatus::Completed);
        let delta = journal_to_graph(&journal, Some(&regulatory_experiment()));

        let article = "compliance:DORA/Art.25";
        // Declared-intent edge is always present.
        assert!(delta
            .edges
            .iter()
            .any(|e| e.rel == EdgeRel::MapsToCompliance
                && e.src == "exp:Latency drill"
                && e.dst == article));
        // Evidence edge present because the run completed, carrying strength.
        let evidences = delta
            .edges
            .iter()
            .find(|e| e.rel == EdgeRel::Evidences && e.dst == article)
            .expect("completed run must produce an evidences edge");
        assert_eq!(evidences.attrs["strength"], "direct");
    }

    #[test]
    fn regulatory_mapping_evidences_only_on_completion() {
        let journal = base_journal("run-dev", ExperimentStatus::Deviated);
        let delta = journal_to_graph(&journal, Some(&regulatory_experiment()));
        // A deviated run declares the mapping but produces no evidence.
        assert!(delta
            .edges
            .iter()
            .any(|e| e.rel == EdgeRel::MapsToCompliance));
        assert!(!delta.edges.iter().any(|e| e.rel == EdgeRel::Evidences));
    }

    #[test]
    fn unresolved_regulatory_requirement_is_skipped() {
        use tumult_core::types::{RegulatoryMapping, RegulatoryRequirement};
        let mut exp = latency_experiment();
        exp.regulatory = Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 999".into(),
                description: "not a real control".into(),
                evidence: "n/a".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        });
        let journal = base_journal("run-x", ExperimentStatus::Completed);
        let delta = journal_to_graph(&journal, Some(&exp));
        assert!(!delta
            .edges
            .iter()
            .any(|e| matches!(e.rel, EdgeRel::Evidences | EdgeRel::MapsToCompliance)));
    }

    /// The article nodes the run of `exp` maps to, from its regulatory block.
    fn mapped_articles(exp: &Experiment) -> Vec<String> {
        let journal = base_journal("run-reg", ExperimentStatus::Completed);
        let mut articles: Vec<String> = journal_to_graph(&journal, Some(exp))
            .edges
            .iter()
            .filter(|e| e.rel == EdgeRel::MapsToCompliance)
            .map(|e| e.dst.clone())
            .collect();
        articles.sort();
        articles
    }

    #[test]
    fn a_run_block_in_the_registry_form_maps_to_the_star_map_article() {
        use tumult_core::types::{RegulatoryMapping, RegulatoryRequirement};
        let requirement = |id: &str| RegulatoryRequirement {
            id: id.into(),
            description: "d".into(),
            evidence: "e".into(),
        };
        let mut exp = latency_experiment();
        exp.regulatory = Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![
                requirement("dora.art25.1"),
                requirement("dora.art24.6"),
                requirement("DORA Art. 12(1)"),
            ],
            tester: None,
            scenarios: Vec::new(),
        });
        assert_eq!(
            mapped_articles(&exp),
            [
                "compliance:DORA/Art.12",
                "compliance:DORA/Art.24(6)",
                "compliance:DORA/Art.25"
            ]
        );
    }

    #[test]
    fn a_run_block_of_another_framework_maps_as_before() {
        use tumult_core::types::{RegulatoryMapping, RegulatoryRequirement};
        let mut exp = latency_experiment();
        exp.regulatory = Some(RegulatoryMapping {
            frameworks: vec!["DORA".into(), "NIS2".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 21(2)(c)".into(),
                description: "d".into(),
                evidence: "e".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        });
        assert_eq!(mapped_articles(&exp), ["compliance:NIS2/Art.21(2)(c)"]);
    }

    #[test]
    fn journal_only_falls_back_to_activity_name_faults() {
        let journal = base_journal("run-3", ExperimentStatus::Completed);
        let delta = journal_to_graph(&journal, None);

        let ids = node_ids(&delta);
        assert!(ids.contains(&"fault:inject-latency"));
        // No experiment → no service/target information.
        assert!(!ids.iter().any(|id| id.starts_with("svc:")));
        assert!(edge_tuples(&delta).contains(&(
            "exp:Latency drill".into(),
            "injects",
            "fault:inject-latency".into()
        )));
    }

    #[test]
    fn mapping_is_idempotent_and_deduplicated() {
        let journal = base_journal("run-4", ExperimentStatus::Completed);
        let exp = latency_experiment();
        let a = journal_to_graph(&journal, Some(&exp));
        let b = journal_to_graph(&journal, Some(&exp));
        assert_eq!(a, b);

        // No duplicate node ids, no duplicate edges.
        let mut ids = node_ids(&a);
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "node ids must be unique");

        let mut edges = edge_tuples(&a);
        let ecount = edges.len();
        edges.sort();
        edges.dedup();
        assert_eq!(edges.len(), ecount, "edges must be unique");
    }
}
