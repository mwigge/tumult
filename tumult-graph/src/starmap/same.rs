//! Possibly the same: nodes that may be one thing under two names,
//! listed for a person to review. A pair is a suggestion, never
//! evidence: this pass reads the graph and changes nothing on it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::graph::Graph;
use super::model::{PossiblySame, SamePair, SameReason, SameSignal, StarKind, StarRel};

/// Suffixes a name loses before it is compared, once it is in lower case
/// and its separators read as `-`. At most one is cut off.
pub(super) const NAME_SUFFIXES: [&str; 5] = ["-svc", "-service", "-api", "-app", "-server"];

/// Characters that separate the words of a name.
const SEPARATORS: [char; 4] = ['-', '_', '.', ' '];

/// Most pairs one map lists.
pub(super) const LISTED: usize = 100;

/// Fewest call neighbours two nodes share for the supporting reason.
const MIN_SHARED: usize = 2;

/// Two node ids, the smaller first.
type Key = (String, String);

/// The pairs among the nodes of `graph`, all of which the caller may
/// see. `k8s` maps a `(namespace, deployment)` to the services that
/// report it. Each pair holds its reasons in signal order: they are
/// found in that order.
pub(super) fn pairs(
    graph: &Graph,
    k8s: &BTreeMap<(String, String), BTreeSet<String>>,
) -> PossiblySame {
    let mut found: BTreeMap<Key, Vec<SameReason>> = BTreeMap::new();
    by_deployment(graph, k8s, &mut found);
    by_name(graph, &mut found);
    let neighbours = call_neighbours(graph);
    let mut pairs: Vec<SamePair> = found
        .into_iter()
        .map(|((a, b), mut reasons)| {
            reasons.extend(shared_neighbours(&neighbours, &a, &b));
            SamePair { a, b, reasons }
        })
        .collect();
    // A stable sort: pairs with as many reasons keep the order of their ids.
    pairs.sort_by_key(|pair| Reverse(pair.reasons.len()));
    let truncated = pairs.len() > LISTED;
    pairs.truncate(LISTED);
    PossiblySame { pairs, truncated }
}

/// A name as it is compared: lower case, each separator read as `-`, at
/// most one suffix of [`NAME_SUFFIXES`] cut off, then every separator
/// left out. `None` when nothing is left.
pub(super) fn normalise(name: &str) -> Option<String> {
    let dashed: String = name
        .to_lowercase()
        .chars()
        .map(|c| if SEPARATORS.contains(&c) { '-' } else { c })
        .collect();
    let stem = NAME_SUFFIXES
        .iter()
        .find_map(|suffix| dashed.strip_suffix(suffix))
        .unwrap_or(&dashed);
    let bare: String = stem.chars().filter(|c| *c != '-').collect();
    (!bare.is_empty()).then_some(bare)
}

/// Two services on the map that report the same Kubernetes namespace
/// and deployment.
fn by_deployment(
    graph: &Graph,
    k8s: &BTreeMap<(String, String), BTreeSet<String>>,
    found: &mut BTreeMap<Key, Vec<SameReason>>,
) {
    // Service id to the deployments it reports.
    let mut reports: BTreeMap<&str, BTreeSet<&(String, String)>> = BTreeMap::new();
    let mut keys: BTreeSet<Key> = BTreeSet::new();
    for (deployment, services) in k8s {
        let on_map: Vec<&str> = services
            .iter()
            .map(String::as_str)
            .filter(|id| graph.has(id))
            .collect();
        for service in &on_map {
            reports.entry(service).or_default().insert(deployment);
        }
        keys.extend(two_of(&on_map));
    }
    for (a, b) in keys {
        let (of_a, of_b) = (&reports[a.as_str()], &reports[b.as_str()]);
        let shared: Vec<_> = of_a.intersection(of_b).collect();
        let (namespace, deployment) = shared[0];
        let reason = SameReason {
            signal: SameSignal::K8sDeployment,
            value: Some(format!("{namespace}/{deployment}")),
            shared: Some(shared.len()),
            of: Some(of_a.union(of_b).count()),
        };
        found.entry((a, b)).or_default().push(reason);
    }
}

/// Services and external peers whose names are the same once normalised:
/// a `name` reason for two of one kind, `peer_name` for one of each.
fn by_name(graph: &Graph, found: &mut BTreeMap<Key, Vec<SameReason>>) {
    let mut groups: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let named = graph
        .nodes
        .values()
        .filter(|n| matches!(n.kind, StarKind::Service | StarKind::Ext));
    for node in named {
        if let Some(name) = normalise(&node.label) {
            groups.entry(name).or_default().push(&node.id);
        }
    }
    let kind = |id: &str| graph.nodes.get(id).map(|n| n.kind);
    for (name, ids) in groups {
        for (a, b) in two_of(&ids) {
            let signal = if kind(&a) == kind(&b) {
                SameSignal::Name
            } else {
                SameSignal::PeerName
            };
            let reason = SameReason {
                signal,
                value: Some(name.clone()),
                shared: None,
                of: None,
            };
            found.entry((a, b)).or_default().push(reason);
        }
    }
}

/// Every two of `ids`, which are sorted, as keys.
fn two_of(ids: &[&str]) -> Vec<Key> {
    let mut keys = Vec::new();
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            keys.push(((*a).to_string(), (*b).to_string()));
        }
    }
    keys
}

/// Node id to the nodes it calls or that call it.
fn call_neighbours(graph: &Graph) -> BTreeMap<&str, BTreeSet<&str>> {
    let mut found: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (from, rel, to) in graph.edges.keys() {
        if *rel != StarRel::Calls {
            continue;
        }
        found.entry(from).or_default().insert(to);
        found.entry(to).or_default().insert(from);
    }
    found
}

/// The supporting reason of `a` and `b`: they share at least
/// [`MIN_SHARED`] call neighbours, and at least four in five of the
/// call neighbours of either (a Jaccard index of 0.8). Neither counts as
/// a neighbour of the other.
fn shared_neighbours<'g>(
    neighbours: &BTreeMap<&'g str, BTreeSet<&'g str>>,
    a: &str,
    b: &str,
) -> Option<SameReason> {
    let of = |id: &str, other: &str| -> BTreeSet<&'g str> {
        let all = neighbours.get(id).into_iter().flatten();
        all.copied().filter(|n| *n != other).collect()
    };
    let (of_a, of_b) = (of(a, b), of(b, a));
    let shared = of_a.intersection(&of_b).count();
    let either = of_a.union(&of_b).count();
    if shared < MIN_SHARED || shared * 5 < either * 4 {
        return None;
    }
    Some(SameReason {
        signal: SameSignal::CallNeighbours,
        value: None,
        shared: Some(shared),
        of: Some(either),
    })
}
