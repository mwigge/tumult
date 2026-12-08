//! Concentration: the critical or important functions of the register
//! that reach each external peer through the calls on the map.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::graph::Graph;
use super::model::{DoraSummary, StarKind, StarRel};

/// Most calls from a service that implements a function to a peer it
/// reaches: a front service, two layers behind it and the store. Calls
/// are counted per service over every route, so a longer chain says
/// more about the shape of the graph than about what a function needs.
pub(super) const MAX_CALLS: u8 = 4;

/// Most function ids one peer lists; its count holds them all.
pub(super) const LISTED: usize = 10;

/// Whether a register tier makes a function critical or important.
pub(super) fn critical_or_important(tier: &str) -> bool {
    matches!(tier, "critical" | "important")
}

/// Give each external peer that one of `functions` reaches a `dora`
/// block that counts them. A function reaches a peer when a chain of at
/// most [`MAX_CALLS`] observed calls leads there from a service that
/// implements it. Run on the map the caller may see, so a hidden service
/// or call reaches nothing; every other node keeps no block.
pub(super) fn apply(graph: &mut Graph, functions: &BTreeSet<String>) {
    for (peer, reached_by) in reach(graph, functions) {
        let Some(node) = graph.nodes.get_mut(&peer) else {
            continue;
        };
        node.dora = Some(DoraSummary {
            critical_functions: reached_by.len(),
            functions: reached_by.into_iter().take(LISTED).collect(),
        });
    }
}

/// Peer id to the ids of the functions that reach it.
pub(super) fn reach(
    graph: &Graph,
    functions: &BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let calls = calls_from(graph);
    let implementers = implementers(graph);
    let mut reached: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for function in functions {
        let Some(starts) = implementers.get(function.as_str()) else {
            continue;
        };
        for peer in peers_reached(graph, &calls, starts) {
            reached.entry(peer).or_default().insert(function.clone());
        }
    }
    reached
}

/// Node id to the nodes it calls.
fn calls_from(graph: &Graph) -> BTreeMap<&str, Vec<&str>> {
    let mut calls: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (from, rel, to) in graph.edges.keys() {
        if *rel == StarRel::Calls {
            calls.entry(from.as_str()).or_default().push(to.as_str());
        }
    }
    calls
}

/// Entity id to the nodes on the map that implement it. Of those, only
/// services make calls, so only they lead to a peer.
fn implementers(graph: &Graph) -> BTreeMap<&str, Vec<&str>> {
    let mut found: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (from, rel, to) in graph.edges.keys() {
        if *rel == StarRel::Implements {
            found.entry(to.as_str()).or_default().push(from.as_str());
        }
    }
    found
}

/// The external peers that at most [`MAX_CALLS`] calls lead to from
/// `starts`. Each node is walked once, so a cycle of calls ends.
fn peers_reached<'g>(
    graph: &Graph,
    calls: &BTreeMap<&'g str, Vec<&'g str>>,
    starts: &[&'g str],
) -> BTreeSet<String> {
    let mut seen: BTreeSet<&str> = starts.iter().copied().collect();
    let mut queue: VecDeque<(&str, u8)> = starts.iter().map(|id| (*id, 0)).collect();
    while let Some((id, hops)) = queue.pop_front() {
        if hops == MAX_CALLS {
            continue;
        }
        for next in calls.get(id).into_iter().flatten() {
            if seen.insert(next) {
                queue.push_back((next, hops + 1));
            }
        }
    }
    seen.into_iter()
        .filter(|id| is_peer(graph, id))
        .map(str::to_string)
        .collect()
}

fn is_peer(graph: &Graph, id: &str) -> bool {
    graph.nodes.get(id).is_some_and(|n| n.kind == StarKind::Ext)
}
