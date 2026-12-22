//! One node of the Star Map: `GET /api/starmap` with its focus on the node.

use serde_json::{json, Value};

use super::answer::Answer;
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// The node `id` with its details, its edges, and the nodes around it.
///
/// # Errors
///
/// Returns [`Refused`] when the caller sees no such node, or the source
/// gives no answer.
pub(crate) async fn star_node(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    let query = [("focus", Some(id)), ("depth", Some("1"))];
    let map = facts.get(&["starmap"], &query).await?;
    let node = rows(&map, "nodes")
        .iter()
        .find(|node| text(node, "id") == Some(id))
        .ok_or_else(|| {
            Refused::Request("no node with this id on the Star Map of the last 7 days".to_string())
        })?;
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
    Ok(Answer::new(json!({
        "as_of_ns": field(&map, "as_of_ns"),
        "range": field(&map, "range"),
        "node": node,
        "near": near,
        "edges": edges,
    }))
    .with_links(links))
}
