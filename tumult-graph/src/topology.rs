//! Declared service topology: parse a TOML document into [`GraphDelta`]
//! rows, mirroring the coverage-gap pattern — a sentinel `run_id` keeps
//! re-imports idempotent, and this module never touches a database.
//!
//! Topology is *declared*, never guessed: services and their `depends_on`
//! edges come from a reviewed file (default `~/.tumult/topology.toml`), so
//! the map's shape is as trustworthy as the repo that commits it. Service
//! names are normalized exactly like run-derived hosts so `svc:` ids from
//! experiment runs collide (join) with declared ones. [`suggest_topology`]
//! drafts such a file from the calls between services for a person to
//! review; it declares nothing.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::model::{Edge, EdgeRel, GraphDelta, Node, NodeKind};
use crate::service::normalize_service;

mod suggest;

pub use suggest::{declared_topology, suggest_topology};

/// Sentinel `run_id` under which declared-topology edges are stored, so the
/// whole topology sub-graph can be cleared and re-imported on demand.
pub const TOPOLOGY_RUN_ID: &str = "__topology__";

/// A parsed topology document. A key it does not know is an error, so a
/// misspelt key cannot drop a service, an edge or a tier without a word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyDoc {
    #[serde(default, rename = "service")]
    pub services: Vec<TopologyService>,
}

/// One declared service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyService {
    /// Service name; normalized to the same form run-derived services use.
    pub name: String,
    /// Names of services this one depends on (must be declared in the doc).
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub owner: Option<String>,
    /// Free-form tier tag (e.g. `edge`, `service`, `data`).
    #[serde(default)]
    pub tier: Option<String>,
}

#[derive(Debug)]
pub enum TopologyError {
    /// The TOML failed to parse.
    Parse(String),
    /// A `depends_on` entry names a service not declared in the document.
    UnknownDependency { service: String, dependency: String },
    /// Two `[[service]]` blocks normalize to the same name.
    Duplicate(String),
    /// The document declares no services at all.
    Empty,
}

impl std::fmt::Display for TopologyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(err) => write!(f, "topology TOML parse error: {err}"),
            Self::UnknownDependency {
                service,
                dependency,
            } => write!(
                f,
                "service '{service}' depends on '{dependency}', which is not declared"
            ),
            Self::Duplicate(name) => write!(f, "service '{name}' is declared twice"),
            Self::Empty => write!(f, "topology document declares no [[service]] blocks"),
        }
    }
}

impl std::error::Error for TopologyError {}

/// Parse and validate a topology TOML document.
///
/// Cycles in `depends_on` are allowed — real systems have them; consumers
/// must traverse with a visited set.
///
/// # Errors
///
/// Returns [`TopologyError`] when the document is invalid TOML, holds a key
/// it does not know, contains no services, repeats a normalized service
/// name, or references an undeclared dependency.
pub fn parse_topology(toml_text: &str) -> Result<TopologyDoc, TopologyError> {
    let mut doc: TopologyDoc = toml::from_str(toml_text)
        .map_err(|err| TopologyError::Parse(parse_message(toml_text, &err)))?;
    if doc.services.is_empty() {
        return Err(TopologyError::Empty);
    }

    for service in &mut doc.services {
        service.name = normalize_service(&service.name);
        for dep in &mut service.depends_on {
            *dep = normalize_service(dep);
        }
    }

    let mut names: HashSet<&str> = HashSet::new();
    for service in &doc.services {
        if !names.insert(service.name.as_str()) {
            return Err(TopologyError::Duplicate(service.name.clone()));
        }
    }
    for service in &doc.services {
        for dep in &service.depends_on {
            if !names.contains(dep.as_str()) {
                return Err(TopologyError::UnknownDependency {
                    service: service.name.clone(),
                    dependency: dep.clone(),
                });
            }
        }
    }
    Ok(doc)
}

/// A TOML error of `text` on one line: the line it points at, then what is
/// wrong. For an unknown key that names the key and the keys allowed.
fn parse_message(text: &str, err: &toml::de::Error) -> String {
    let message = err.message().trim().replace('\n', " ");
    let Some(span) = err.span() else {
        return message;
    };
    let before = text.get(..span.start).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    format!("line {line}: {message}")
}

/// Turn a validated document into graph rows: one `svc:` node per service
/// (attrs mark it `declared` and carry owner/tier) plus `depends_on` edges.
/// Deterministic and deduplicated.
#[must_use]
pub fn topology_delta(doc: &TopologyDoc) -> GraphDelta {
    let mut delta = GraphDelta::default();
    let mut seen_edges = HashSet::new();

    for service in &doc.services {
        let mut attrs = serde_json::json!({ "declared": true });
        if let Some(owner) = &service.owner {
            attrs["owner"] = serde_json::json!(owner);
        }
        if let Some(tier) = &service.tier {
            attrs["tier"] = serde_json::json!(tier);
        }
        delta.nodes.push(Node {
            id: format!("svc:{}", service.name),
            kind: NodeKind::Service,
            label: service.name.clone(),
            attrs,
        });
        for dep in &service.depends_on {
            let src = format!("svc:{}", service.name);
            let dst = format!("svc:{dep}");
            if seen_edges.insert((src.clone(), dst.clone())) {
                delta.edges.push(Edge {
                    src,
                    rel: EdgeRel::DependsOn,
                    dst,
                    attrs: serde_json::json!({}),
                });
            }
        }
    }
    delta
}

/// The attrs that [`topology_delta`] gives a service node.
const DECLARED_ATTRS: [&str; 3] = ["declared", "owner", "tier"];

/// The service nodes of `stored` that an earlier import declared and
/// `next`, the delta of the next import, leaves out. Each comes back
/// without the attrs an import gave it. The caller deletes such a node
/// when no edge links it any more, and else writes it back as returned.
#[must_use]
pub fn left_out_services(stored: Vec<Node>, next: &GraphDelta) -> Vec<Node> {
    let kept: HashSet<&str> = next.nodes.iter().map(|node| node.id.as_str()).collect();
    stored
        .into_iter()
        .filter(|node| node.attrs["declared"] == true && !kept.contains(node.id.as_str()))
        .map(|mut node| {
            if let Some(attrs) = node.attrs.as_object_mut() {
                for key in DECLARED_ATTRS {
                    attrs.remove(key);
                }
            }
            node
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: &str = r#"
        [[service]]
        name = "gateway:8080"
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

    #[test]
    fn parses_and_normalizes() {
        let doc = parse_topology(DEMO).unwrap();
        assert_eq!(doc.services.len(), 3);
        // ":8080" is stripped exactly like run-derived hosts; case is preserved.
        assert_eq!(doc.services[0].name, "gateway");
        assert_eq!(doc.services[0].depends_on, vec!["api"]);
    }

    #[test]
    fn delta_shape() {
        let doc = parse_topology(DEMO).unwrap();
        let delta = topology_delta(&doc);
        assert_eq!(delta.nodes.len(), 3);
        assert_eq!(delta.edges.len(), 2);
        assert!(delta.nodes.iter().all(|n| n.kind == NodeKind::Service));
        assert!(delta.nodes.iter().all(|n| n.attrs["declared"] == true));
        let edge = &delta.edges[0];
        assert_eq!(edge.src, "svc:gateway");
        assert_eq!(edge.rel, EdgeRel::DependsOn);
        assert_eq!(edge.dst, "svc:api");
        assert_eq!(delta.nodes[1].attrs["owner"], "team-core");
    }

    #[test]
    fn unknown_dependency_rejected() {
        let bad = "[[service]]\nname = \"a\"\ndepends_on = [\"ghost\"]\n";
        assert!(matches!(
            parse_topology(bad),
            Err(TopologyError::UnknownDependency { .. })
        ));
    }

    #[test]
    fn duplicates_and_empty_rejected() {
        let dup = "[[service]]\nname = \"a\"\n[[service]]\nname = \"a:9090\"\n";
        assert!(matches!(
            parse_topology(dup),
            Err(TopologyError::Duplicate(_))
        ));
        assert!(matches!(parse_topology(""), Err(TopologyError::Empty)));
    }

    #[test]
    fn cycles_are_allowed() {
        let cyclic = "[[service]]\nname=\"a\"\ndepends_on=[\"b\"]\n[[service]]\nname=\"b\"\ndepends_on=[\"a\"]\n";
        assert!(parse_topology(cyclic).is_ok());
    }

    #[test]
    fn invalid_toml_is_a_parse_error() {
        let not_toml = "[[service]\nname = ";
        assert!(matches!(
            parse_topology(not_toml),
            Err(TopologyError::Parse(_))
        ));
    }

    #[test]
    fn an_unknown_key_of_a_service_is_an_error_with_the_key_its_line_and_the_keys_allowed() {
        let typo = "[[service]]\nname = \"checkout\"\ndepend_on = [\"ledger\"]\n\n\
                    [[service]]\nname = \"ledger\"\n";

        let err = parse_topology(typo).unwrap_err();

        assert_eq!(
            err.to_string(),
            "topology TOML parse error: line 3: unknown field `depend_on`, \
             expected one of `name`, `depends_on`, `owner`, `tier`"
        );
    }

    #[test]
    fn an_unknown_table_is_an_error_with_the_table_its_line_and_the_table_allowed() {
        let typo = "[[service]]\nname = \"checkout\"\n\n[[services]]\nname = \"lost\"\n";

        let err = parse_topology(typo).unwrap_err();

        assert_eq!(
            err.to_string(),
            "topology TOML parse error: line 4: unknown field `services`, expected `service`"
        );
    }

    #[test]
    fn an_error_on_the_first_line_says_line_1() {
        let err = parse_topology("teir = \"data\"\n").unwrap_err();

        assert!(
            err.to_string()
                .starts_with("topology TOML parse error: line 1: unknown field `teir`"),
            "{err}"
        );
    }

    #[test]
    fn error_display_names_the_problem() {
        let parse = parse_topology("[[service]\nname = ").unwrap_err();
        assert!(parse.to_string().starts_with("topology TOML parse error:"));

        let unknown =
            parse_topology("[[service]]\nname = \"a\"\ndepends_on = [\"ghost\"]\n").unwrap_err();
        assert_eq!(
            unknown.to_string(),
            "service 'a' depends on 'ghost', which is not declared"
        );

        let duplicate =
            parse_topology("[[service]]\nname = \"a\"\n[[service]]\nname = \"a:9090\"\n")
                .unwrap_err();
        assert_eq!(duplicate.to_string(), "service 'a' is declared twice");

        let empty = parse_topology("").unwrap_err();
        assert_eq!(
            empty.to_string(),
            "topology document declares no [[service]] blocks"
        );
    }

    /// A stored `service` node named `name`, with `attrs`.
    fn stored(name: &str, attrs: serde_json::Value) -> Node {
        Node {
            id: format!("svc:{name}"),
            kind: NodeKind::Service,
            label: name.into(),
            attrs,
        }
    }

    #[test]
    fn a_declared_service_the_next_import_leaves_out_loses_what_the_import_gave_it() {
        let stored_nodes = vec![
            stored("a", serde_json::json!({"declared": true})),
            stored(
                "c",
                serde_json::json!({"declared": true, "owner": "team-data", "tier": "data", "note": "kept"}),
            ),
            stored("seen-in-a-run", serde_json::json!({})),
            stored("not-declared", serde_json::json!({"declared": false})),
        ];
        let next = topology_delta(&parse_topology("[[service]]\nname = \"a\"\n").unwrap());

        let left_out = left_out_services(stored_nodes, &next);

        assert_eq!(
            left_out,
            vec![stored("c", serde_json::json!({"note": "kept"}))]
        );
    }

    #[test]
    fn topology_doc_json_round_trips() {
        let doc = parse_topology(DEMO).unwrap();
        let json = serde_json::to_string(&doc).unwrap();
        let back: TopologyDoc = serde_json::from_str(&json).unwrap();
        assert_eq!(doc, back);
    }

    #[test]
    fn topology_service_json_round_trips() {
        let service = TopologyService {
            name: "api".into(),
            depends_on: vec!["db".into()],
            owner: Some("team-core".into()),
            tier: Some("service".into()),
        };
        let json = serde_json::to_string(&service).unwrap();
        let back: TopologyService = serde_json::from_str(&json).unwrap();
        assert_eq!(service, back);

        let minimal = TopologyService {
            name: "db".into(),
            depends_on: Vec::new(),
            owner: None,
            tier: None,
        };
        let json = serde_json::to_string(&minimal).unwrap();
        let back: TopologyService = serde_json::from_str(&json).unwrap();
        assert_eq!(minimal, back);
    }
}
