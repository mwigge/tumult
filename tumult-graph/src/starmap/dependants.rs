//! What depends on a target: the nodes of the map that have its name, and
//! the nodes that depend on each of them, nearest first.
//!
//! A target can be more than one node: the system that experiments test,
//! the service that telemetry or a topology file names, the external peer
//! that callers name. Nothing joins them. They only have the same name, by
//! the rule of [`super::same`], so each is answered on its own.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Serialize;

use super::build::{in_scope, Builder, Facts};
use super::graph::Graph;
use super::input::{StarInputs, MAX_DEPTH};
use super::model::{StarKind, StarNode, StarRel};
use super::{prune, same};

/// Most dependants one node lists; `total` counts them all.
pub const LISTED_DEPENDANTS: usize = 10;

/// Which part of the map a question sees.
#[derive(Debug, Clone, Copy)]
pub struct Sight<'a> {
    /// The environments it looks at; `None` for every one.
    pub envs: Option<&'a [String]>,
    /// Whether what names no environment is hidden, as the map hides it
    /// from a caller with environment scopes.
    pub only_with_env: bool,
}

/// The nodes of the map that have the name of one target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NamedTarget {
    /// The name that was asked for.
    pub target: String,
    /// Its nodes, the one with the most dependants first. Empty when the
    /// target is not on the map.
    pub nodes: Vec<TargetNode>,
}

/// One node with the name of a target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetNode {
    pub id: String,
    pub kind: StarKind,
    pub label: String,
    /// How many nodes depend on it, directly or through others.
    pub total: usize,
    /// How many of them depend on it directly.
    pub direct: usize,
    /// The `depth` at which a map with its focus on this node shows the
    /// others.
    pub depth: u8,
    /// The environment such a map can be opened in; `None` when the node
    /// or a dependant names no environment, so that a map of one
    /// environment leaves it out.
    pub map_env: Option<String>,
    /// The nearest [`LISTED_DEPENDANTS`] of them.
    pub dependants: Vec<Dependant>,
}

/// One node that depends on a target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Dependant {
    pub id: String,
    pub kind: StarKind,
    pub label: String,
    /// `1` when it depends on the target directly.
    pub hops: usize,
    /// The label of the node through which it depends on the target.
    pub through: Option<String>,
}

/// The view of a map that shows one target and what depends on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blast {
    /// How many nodes depend on the target, directly or through others.
    pub total: usize,
    /// How many of them depend on it directly.
    pub direct: usize,
    /// Each of them with its steps from the target, `1` when directly.
    pub steps: BTreeMap<String, usize>,
    /// The other nodes with the name of the target: possibly the same.
    pub same: Vec<String>,
    /// The services that are a part of the target, when it is a system,
    /// and that one of the others depends on.
    pub parts: Vec<String>,
    /// The `depth` and the environment of a map that shows everything
    /// around the target, as [`TargetNode`] has them.
    pub depth: u8,
    pub map_env: Option<String>,
}

/// What depends on each target of `names`, in the order of `names`.
#[must_use]
pub fn dependants(inputs: &StarInputs, sight: Sight<'_>, names: &[String]) -> Vec<NamedTarget> {
    let mut builder = Builder::new(inputs, sight.envs, false);
    builder.build();
    builder.assign_spine();
    let Builder {
        mut graph, facts, ..
    } = builder;
    if sight.only_with_env {
        prune::apply_scope(&mut graph, sight.envs);
    }
    let map = Map::new(&graph, &facts, sight.envs);
    names.iter().map(|name| map.target(name)).collect()
}

/// Keep of `graph` the node `focus`, what depends on it, and the other
/// nodes of its name, with only the edges along which they depend on it:
/// the walk of [`dependants`], so the two name the same nodes. An unknown
/// `focus` keeps nothing.
pub(super) fn apply_blast(
    graph: &mut Graph,
    facts: &Facts,
    envs: Option<&[String]>,
    focus: &str,
) -> Option<Blast> {
    let Some(blast) = Map::new(graph, facts, envs).blast(focus) else {
        graph.nodes.clear();
        graph.edges.clear();
        return None;
    };
    let mut keep: BTreeSet<String> = blast.steps.keys().cloned().collect();
    keep.extend(blast.same.iter().chain(&blast.parts).cloned());
    keep.insert(focus.to_string());
    graph.retain(&keep);
    graph
        .edges
        .retain(|(from, rel, _), _| carries(*rel) && blast.steps.contains_key(from));
    for node in graph.nodes.values_mut() {
        node.parent = blast.parts.contains(&node.id).then(|| focus.to_string());
    }
    Some(blast)
}

/// Whether what `rel` starts at depends on what it ends at.
fn carries(rel: StarRel) -> bool {
    matches!(rel, StarRel::DependsOn | StarRel::Calls | StarRel::RunsOn)
}

/// System id to the ids of the services that say they are a part of it.
type Members<'g> = BTreeMap<&'g str, BTreeSet<&'g str>>;

/// Node id to the nodes that depend on it directly.
fn reversed(graph: &Graph) -> BTreeMap<&str, BTreeSet<&str>> {
    let mut found: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (from, rel, to) in graph.edges.keys() {
        if carries(*rel) {
            found.entry(to).or_default().insert(from);
        }
    }
    found
}

/// Whether a fault can aim at a node of `kind` by its name.
fn can_be_a_target(kind: StarKind) -> bool {
    matches!(
        kind,
        StarKind::System | StarKind::Service | StarKind::Ext | StarKind::Workload | StarKind::Host
    )
}

/// Whether `label` is the name `target`, as the map compares two names. A
/// name without a letter is an address, whose separators tell it apart.
fn same_name(target: &str, label: &str) -> bool {
    if target == label {
        return true;
    }
    let named = target.chars().any(char::is_alphabetic);
    named && same::normalise(target).is_some_and(|name| same::normalise(label) == Some(name))
}

/// The graph with what the walk needs of it.
struct Map<'g> {
    graph: &'g Graph,
    dependants: BTreeMap<&'g str, BTreeSet<&'g str>>,
    members: Members<'g>,
    envs: Option<&'g [String]>,
}

impl<'g> Map<'g> {
    fn new(graph: &'g Graph, facts: &'g Facts, envs: Option<&'g [String]>) -> Self {
        let mut members: Members = BTreeMap::new();
        for (service, links) in &facts.svc_links {
            for system in &links.systems {
                members.entry(system).or_default().insert(service);
            }
        }
        Self {
            dependants: reversed(graph),
            graph,
            members,
            envs,
        }
    }

    /// The ids of the nodes that have the name `name`.
    fn named(&self, name: &str) -> BTreeSet<&'g str> {
        self.graph
            .nodes
            .values()
            .filter(|node| can_be_a_target(node.kind) && same_name(name, &node.label))
            .map(|node| node.id.as_str())
            .collect()
    }

    fn blast(&self, focus: &str) -> Option<Blast> {
        let start = self.graph.nodes.get(focus)?;
        let named = self.named(&start.label);
        let steps = self
            .walk(&start.id, &named)
            .into_iter()
            .map(|step| (step.node.id.clone(), step.hops))
            .collect();
        let node = self.node(start, &named);
        let parts = self.members.get(focus).into_iter().flatten();
        Some(Blast {
            total: node.total,
            direct: node.direct,
            parts: parts
                .filter(|part| self.is_depended_on(part, &steps))
                .map(|part| (*part).to_string())
                .collect(),
            steps,
            same: named
                .into_iter()
                .filter(|id| *id != focus)
                .map(str::to_string)
                .collect(),
            depth: node.depth,
            map_env: node.map_env,
        })
    }

    /// Whether one of the nodes `steps` depends directly on `id`.
    fn is_depended_on(&self, id: &str, steps: &BTreeMap<String, usize>) -> bool {
        let direct = self.dependants.get(id).into_iter().flatten();
        direct.into_iter().any(|one| steps.contains_key(*one))
    }

    fn target(&self, name: &str) -> NamedTarget {
        let named = self.named(name);
        let mut nodes: Vec<TargetNode> = named
            .iter()
            .filter_map(|id| self.graph.nodes.get(*id))
            .map(|node| self.node(node, &named))
            .collect();
        nodes.sort_by_key(|node| (Reverse(node.total), node.label != name));
        NamedTarget {
            target: name.to_string(),
            nodes,
        }
    }

    /// The node `start` with what depends on it. The other nodes of
    /// `named` have the name of the target too, so they are no dependants.
    fn node(&self, start: &'g StarNode, named: &BTreeSet<&str>) -> TargetNode {
        let found = self.walk(&start.id, named);
        let near = found.iter().map(|step| step.away.min(MAX_DEPTH)).max();
        let seen = std::iter::once(start).chain(found.iter().map(|step| step.node));
        TargetNode {
            id: start.id.clone(),
            kind: start.kind,
            label: start.label.clone(),
            total: found.len(),
            direct: found.iter().filter(|step| step.hops == 1).count(),
            depth: near.unwrap_or(1),
            map_env: self.one_env(seen),
            dependants: found
                .into_iter()
                .take(LISTED_DEPENDANTS)
                .map(Step::shown)
                .collect(),
        }
    }

    /// Everything that depends on `start`, nearest first and then by name.
    /// A system is depended on through the services that are a part of it.
    fn walk(&self, start: &'g str, named: &BTreeSet<&str>) -> Vec<Step<'g>> {
        let mut queue = VecDeque::from([(start, 0, 0)]);
        if let Some(parts) = self.members.get(start) {
            let distances = self.distances(start);
            queue.extend(parts.iter().map(|part| {
                // A part no map leads to: what depends on it is out of view.
                let away = distances.get(*part).copied().unwrap_or(MAX_DEPTH);
                (*part, 0, away)
            }));
        }
        let mut seen: BTreeSet<&str> = queue.iter().map(|(id, _, _)| *id).collect();
        seen.extend(named);
        let mut found = Vec::new();
        while let Some((id, hops, away)) = queue.pop_front() {
            let away = away.saturating_add(1);
            for next in self.dependants.get(id).into_iter().flatten() {
                let Some(node) = self.graph.nodes.get(*next) else {
                    continue;
                };
                if !seen.insert(next) {
                    continue;
                }
                let through = self.graph.nodes.get(id).filter(|_| hops > 0);
                found.push(Step {
                    node,
                    hops: hops + 1,
                    away,
                    through: through.map(|node| node.label.as_str()),
                });
                queue.push_back((next, hops + 1, away));
            }
        }
        found.sort_by_key(|step| (step.hops, &step.node.label, &step.node.id));
        found
    }

    /// The nodes that a map with its focus on `focus` shows at its largest
    /// depth, each with the depth that first shows it.
    fn distances(&self, focus: &'g str) -> BTreeMap<&'g str, u8> {
        let adjacency = self.graph.adjacency();
        let mut found = BTreeMap::from([(focus, 0)]);
        let mut queue = VecDeque::from([(focus, 0)]);
        while let Some((id, depth)) = queue.pop_front() {
            if depth == MAX_DEPTH {
                break;
            }
            for near in adjacency.get(id).into_iter().flatten() {
                if !found.contains_key(near) {
                    found.insert(near, depth + 1);
                    queue.push_back((near, depth + 1));
                }
            }
        }
        found
    }

    /// The one environment of the question, when each of `nodes` names it.
    fn one_env<'n>(&self, mut nodes: impl Iterator<Item = &'n StarNode>) -> Option<String> {
        let [env] = self.envs? else {
            return None;
        };
        nodes
            .all(|node| in_scope(self.envs, node.env.as_deref()))
            .then(|| env.clone())
    }
}

/// One step of the walk.
struct Step<'g> {
    node: &'g StarNode,
    hops: usize,
    /// The steps of the map from the target to it along the walk. The map
    /// may know a shorter way.
    away: u8,
    through: Option<&'g str>,
}

impl Step<'_> {
    fn shown(self) -> Dependant {
        Dependant {
            id: self.node.id.clone(),
            kind: self.node.kind,
            label: self.node.label.clone(),
            hops: self.hops,
            through: self.through.map(str::to_string),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        assemble, CallRow, DependsRow, HostRow, Liveness, PeerRow, RunRow, ServiceHostRow,
        ServiceRow, StarMap, StarQuery,
    };
    use super::*;

    const EVERY: Sight<'static> = Sight {
        envs: None,
        only_with_env: false,
    };

    fn service(name: &str, env: &str) -> ServiceRow {
        ServiceRow {
            service: name.to_string(),
            environment: Some(env.to_string()),
            ..ServiceRow::default()
        }
    }

    fn depends(pairs: &[(&str, &str)]) -> StarInputs {
        StarInputs {
            depends: pairs
                .iter()
                .map(|(from, to)| DependsRow {
                    from: (*from).to_string(),
                    to: (*to).to_string(),
                })
                .collect(),
            ..StarInputs::default()
        }
    }

    /// The nodes of the one target `name`.
    fn nodes(inputs: &StarInputs, sight: Sight<'_>, name: &str) -> Vec<TargetNode> {
        let mut found = dependants(inputs, sight, &[name.to_string()]);
        assert_eq!(found.len(), 1);
        found.remove(0).nodes
    }

    fn labels(node: &TargetNode) -> Vec<&str> {
        node.dependants.iter().map(|d| d.label.as_str()).collect()
    }

    #[test]
    fn a_chain_longer_than_the_map_shows_is_counted_whole() {
        let inputs = depends(&[
            ("s1", "db"),
            ("s2", "s1"),
            ("s3", "s2"),
            ("s4", "s3"),
            ("s5", "s4"),
        ]);
        let found = nodes(&inputs, EVERY, "db");
        assert_eq!(labels(&found[0]), ["s1", "s2", "s3", "s4", "s5"]);
        assert_eq!(found[0].total, 5);
        assert_eq!(found[0].direct, 1);
        assert_eq!(found[0].depth, MAX_DEPTH);
        assert_eq!(found[0].dependants[4].hops, 5);
        assert_eq!(found[0].dependants[4].through.as_deref(), Some("s4"));
    }

    #[test]
    fn a_circle_of_services_ends_and_never_lists_the_target() {
        let inputs = depends(&[("a", "db"), ("b", "a"), ("db", "b")]);
        let found = nodes(&inputs, EVERY, "db");
        assert_eq!(labels(&found[0]), ["a", "b"]);
    }

    #[test]
    fn the_nearest_are_listed_and_all_are_counted() {
        let names: Vec<String> = (10..22).map(|n| format!("s{n}")).collect();
        let mut pairs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "db")).collect();
        pairs.push(("a-far-one", "s10"));
        let found = nodes(&depends(&pairs), EVERY, "db");
        assert_eq!(found[0].total, 13);
        assert_eq!(found[0].direct, 12);
        assert_eq!(found[0].dependants.len(), LISTED_DEPENDANTS);
        assert_eq!(labels(&found[0])[0], "s10");
        assert_eq!(found[0].depth, 2, "the depth shows those not listed too");
    }

    /// `shop` is a system with the service `checkout`, which `front` calls.
    fn a_system_with_a_caller() -> StarInputs {
        let checkout = ServiceRow {
            system: Some("shop".to_string()),
            ..service("checkout", "demo")
        };
        StarInputs {
            services: vec![checkout, service("front", "demo")],
            calls: vec![CallRow {
                client: "front".to_string(),
                server: "checkout".to_string(),
                calls: 1,
                ..CallRow::default()
            }],
            ..StarInputs::default()
        }
    }

    #[test]
    fn a_system_is_depended_on_through_its_services() {
        let found = nodes(&a_system_with_a_caller(), EVERY, "shop");
        assert_eq!(found[0].id, "sys:demo/shop");
        assert_eq!(
            labels(&found[0]),
            ["front"],
            "its own service is no dependant"
        );
        assert_eq!(found[0].direct, 1);
        assert_eq!(found[0].dependants[0].through, None);
        assert_eq!(found[0].depth, 2, "the map shows it behind the service");
    }

    /// `checkout` as a part of the system `system`.
    fn part_of(system: &str, component: Option<&str>) -> ServiceRow {
        ServiceRow {
            system: Some(system.to_string()),
            component: component.map(str::to_string),
            ..service("checkout", "demo")
        }
    }

    #[test]
    fn a_component_between_a_system_and_its_service_makes_the_map_deeper() {
        let mut inputs = a_system_with_a_caller();
        inputs.services[0] = part_of("shop", Some("api"));
        let found = nodes(&inputs, EVERY, "shop");
        assert_eq!(found[0].depth, 3);
        assert!(
            nodes(&inputs, EVERY, "api").is_empty(),
            "no fault aims at one"
        );
    }

    /// The steps to the parts of a system count too: `far` is three calls
    /// from `checkout`, which is two steps from its system.
    #[test]
    fn the_way_to_a_part_of_a_system_counts_for_the_depth() {
        let mut inputs = a_system_with_a_caller();
        inputs.services[0] = part_of("shop", Some("api"));
        inputs.depends = depends(&[("near", "front"), ("far", "near")]).depends;
        let found = nodes(&inputs, EVERY, "shop");
        assert_eq!(labels(&found[0]), ["front", "near", "far"]);
        assert_eq!(found[0].depth, MAX_DEPTH);
    }

    /// The view of the blast radius of `focus`.
    fn view(inputs: &StarInputs, focus: &str) -> StarMap {
        let query = StarQuery {
            focus: Some(focus.to_string()),
            blast: true,
            ..StarQuery::default()
        };
        assemble(inputs, &query)
    }

    fn ids(map: &StarMap) -> Vec<&str> {
        map.nodes.iter().map(|node| node.id.as_str()).collect()
    }

    fn edges(map: &StarMap) -> Vec<&str> {
        map.edges.iter().map(|edge| edge.id.as_str()).collect()
    }

    #[test]
    fn the_view_of_a_system_shows_the_part_that_others_depend_on() {
        let mut inputs = a_system_with_a_caller();
        let idle = ServiceRow {
            service: "idle".to_string(),
            ..part_of("shop", None)
        };
        inputs.services.push(idle);
        let map = view(&inputs, "sys:demo/shop");
        assert_eq!(ids(&map), ["svc:checkout", "svc:front", "sys:demo/shop"]);
        let blast = map.blast.as_ref().expect("a blast radius");
        assert_eq!(blast.parts, ["svc:checkout"]);
        assert_eq!(blast.steps, BTreeMap::from([("svc:front".to_string(), 1)]));
        let parents: Vec<Option<&str>> = map.nodes.iter().map(|n| n.parent.as_deref()).collect();
        assert_eq!(parents, [Some("sys:demo/shop"), None, None]);
        assert_eq!(edges(&map), ["svc:front|calls|svc:checkout"]);
    }

    #[test]
    fn the_view_leaves_out_what_the_target_and_its_dependants_need_themselves() {
        let inputs = depends(&[
            ("a", "db"),
            ("b", "a"),
            ("b", "db"),
            ("db", "disk"),
            ("b", "x"),
        ]);
        let map = view(&inputs, "svc:db");
        assert_eq!(ids(&map), ["svc:a", "svc:b", "svc:db"]);
        assert_eq!(
            edges(&map),
            [
                "svc:a|depends_on|svc:db",
                "svc:b|depends_on|svc:a",
                "svc:b|depends_on|svc:db",
            ]
        );
    }

    #[test]
    fn an_experiment_that_broke_the_target_does_not_depend_on_it() {
        let mut inputs = a_system_with_a_caller();
        inputs.runs.push(RunRow {
            id: "r-1".to_string(),
            experiment: "kill".to_string(),
            system: Some("shop".to_string()),
            environment: Some("demo".to_string()),
            started_ns: 1,
            failed: true,
            manual: false,
        });
        assert!(edges(&assemble(&inputs, &StarQuery::default()))
            .contains(&"def:name/kill|broke|sys:demo/shop"));
        assert_eq!(labels(&nodes(&inputs, EVERY, "shop")[0]), ["front"]);
    }

    #[test]
    fn the_view_names_the_other_nodes_of_the_name() {
        let inputs = depends(&[("a", "Orders-DB"), ("b", "orders-db")]);
        let map = view(&inputs, "svc:orders-db");
        assert_eq!(ids(&map), ["svc:Orders-DB", "svc:b", "svc:orders-db"]);
        assert_eq!(map.blast.expect("a blast radius").same, ["svc:Orders-DB"]);
    }

    #[test]
    fn a_circle_draws_no_edge_from_the_target() {
        let map = view(&depends(&[("a", "db"), ("db", "a")]), "svc:db");
        assert_eq!(edges(&map), ["svc:a|depends_on|svc:db"]);
    }

    #[test]
    fn the_view_of_a_node_nothing_depends_on_is_that_node() {
        let map = view(&depends(&[("db", "disk")]), "svc:db");
        assert_eq!(ids(&map), ["svc:db"]);
        assert_eq!(map.blast.expect("a blast radius").total, 0);
        let unknown = view(&depends(&[("db", "disk")]), "svc:none");
        assert_eq!(unknown.focus_found, Some(false));
        assert_eq!((unknown.nodes.len(), unknown.blast), (0, None));
    }

    #[test]
    fn a_service_depends_on_the_host_it_runs_on() {
        let inputs = StarInputs {
            services: vec![service("checkout", "demo")],
            hosts: vec![HostRow {
                id: "h-1".to_string(),
                name: Some("node-1".to_string()),
                environment: Some("demo".to_string()),
                liveness: Liveness::Live,
                details: super::super::Details::default(),
            }],
            service_hosts: vec![ServiceHostRow {
                service: "checkout".to_string(),
                host_id: "h-1".to_string(),
            }],
            ..StarInputs::default()
        };
        let found = nodes(&inputs, EVERY, "node-1");
        assert_eq!(found[0].id, "host:h-1");
        assert_eq!(labels(&found[0]), ["checkout"]);
    }

    fn peer(client: &str, name: &str, env: &str) -> PeerRow {
        PeerRow {
            client: client.to_string(),
            peer: name.to_string(),
            environment: Some(env.to_string()),
            calls: 1,
            ..PeerRow::default()
        }
    }

    #[test]
    fn names_compare_as_the_map_compares_them_and_addresses_letter_by_letter() {
        let inputs = StarInputs {
            services: vec![service("app", "demo")],
            peers: vec![
                peer("app", "Orders_DB-svc", "demo"),
                peer("app", "10.0.0.5", "demo"),
            ],
            ..StarInputs::default()
        };
        assert_eq!(
            nodes(&inputs, EVERY, "orders-db")[0].id,
            "ext:Orders_DB-svc"
        );
        assert_eq!(nodes(&inputs, EVERY, "10.0.0.5").len(), 1);
        assert!(nodes(&inputs, EVERY, "100.0.5").is_empty());
        assert!(nodes(&inputs, EVERY, "orders").is_empty());
    }

    #[test]
    fn of_two_nodes_alike_the_one_with_the_name_as_written_is_first() {
        let inputs = depends(&[("Orders-DB", "x"), ("orders-db", "x")]);
        let found = nodes(&inputs, EVERY, "orders-db");
        let ids: Vec<&str> = found.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["svc:orders-db", "svc:Orders-DB"]);
    }

    #[test]
    fn a_map_of_one_environment_is_offered_only_when_it_shows_them_all() {
        let demo = ["demo".to_string()];
        let sight = Sight {
            envs: Some(&demo),
            only_with_env: false,
        };
        let mut inputs = a_system_with_a_caller();
        assert_eq!(
            nodes(&inputs, sight, "shop")[0].map_env.as_deref(),
            Some("demo")
        );
        assert_eq!(nodes(&inputs, EVERY, "shop")[0].map_env, None);
        inputs.depends = depends(&[("declared", "checkout")]).depends;
        let found = nodes(&inputs, sight, "shop");
        assert_eq!(labels(&found[0]), ["declared", "front"]);
        assert_eq!(found[0].map_env, None, "`declared` names no environment");
        let hidden = Sight {
            only_with_env: true,
            ..sight
        };
        assert_eq!(labels(&nodes(&inputs, hidden, "shop")[0]), ["front"]);
    }

    #[test]
    fn two_environments_offer_no_map_of_one() {
        let both = ["demo".to_string(), "prod".to_string()];
        let sight = Sight {
            envs: Some(&both),
            only_with_env: true,
        };
        assert_eq!(
            nodes(&a_system_with_a_caller(), sight, "shop")[0].map_env,
            None
        );
    }
}
