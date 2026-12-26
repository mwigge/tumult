//! One node of the Star Map: `GET /api/starmap` with its focus on the node.

use serde_json::{json, Value};
use tumult_graph::starmap::MAX_BUDGET;

use super::answer::{Answer, Empty};
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// The node `id` with its details, its edges, and the nodes around it.
///
/// # Errors
///
/// Returns [`Refused`] when the caller sees no such node, when it has too
/// many neighbours for the largest map, or when the source gives no answer.
pub(crate) async fn star_node(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    // The largest map: a smaller one folds a node with many neighbours away.
    let budget = MAX_BUDGET.to_string();
    let query = [
        ("focus", Some(id)),
        ("depth", Some("1")),
        ("budget", Some(budget.as_str())),
    ];
    let map = facts.get(&["starmap"], &query).await?;
    let node = rows(&map, "nodes")
        .iter()
        .find(|node| text(node, "id") == Some(id))
        .ok_or_else(|| Refused::Request(not_there(&map)))?;
    let others: Vec<&Value> = rows(&map, "nodes")
        .iter()
        .filter(|other| text(other, "id") != Some(id))
        .collect();
    let edges: Vec<&Value> = rows(&map, "edges")
        .iter()
        .filter(|edge| [text(edge, "from"), text(edge, "to")].contains(&Some(id)))
        .collect();
    let near: Vec<Value> = others
        .iter()
        .map(|other| fields(other, &["id", "kind", "label", "env"]))
        .collect();
    let links: Vec<Place> = others
        .iter()
        .filter_map(|other| text(other, "id"))
        .map(|id| Place::StarNode(id.to_string()))
        .collect();
    let left_out = [folded(&map), read_in_part(&map)];
    let whole = left_out.iter().all(Option::is_none);
    let alone = move || {
        if whole {
            return Empty::None(
                "the map of the last 7 days shows none that you may see".to_string(),
            );
        }
        Empty::NotKnown("the map left nodes out, see cut".to_string())
    };
    let answer = Answer::new(json!({
        "as_of_ns": field(&map, "as_of_ns"),
        "range": field(&map, "range"),
        "node": node,
        "near": near,
        "edges": edges,
    }))
    .with_links(links)
    .with_empty("near", alone)
    .with_empty("edges", alone);
    Ok(left_out.into_iter().fold(answer, Answer::with_cut))
}

/// Why the node in the focus of `map` is not on it.
fn not_there(map: &Value) -> String {
    if map["focus_found"] == true {
        return format!(
            "the node is there and has too many neighbours for a map of {MAX_BUDGET} nodes. \
             Open it on the Star Map in Krönika"
        );
    }
    "no node with this id that you may see on the Star Map of the last 7 days".to_string()
}

/// What is said when `map` folded nodes into clusters.
fn folded(map: &Value) -> Option<String> {
    let count = map["counts"]["clustered"].as_u64().unwrap_or_default();
    (count > 0).then(|| format!("near: {count} nodes were folded away, and may be neighbours"))
}

/// What is said when a table behind `map` was longer than its row limit.
fn read_in_part(map: &Value) -> Option<String> {
    (map["truncated"] == true).then(|| {
        "node: a table of the lake was read up to its row limit, so evidence or edges may be \
         missing"
            .to_string()
    })
}
