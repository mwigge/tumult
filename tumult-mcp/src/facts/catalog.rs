//! The faults a run may use and what the tool policy says of them, from
//! the live catalog of this server: the one `tumult_fault_catalog` gives.
//!
//! The policy file is not read for an answer. What a caller learns of it is
//! what the catalog says: which functions there are, and which of them an
//! admin must allow first. No path and no entry of the file is told.

use serde_json::{json, Value};

use super::answer::{Answer, Empty};
use super::clean::clean;
use super::places::Place;
use super::{field, fields, rows, text, Refused};

/// The rules of the tool policy, for a model to read.
const RULES: [&str; 5] = [
    "A step runs a native function, or an action of a bundled plugin or of one an admin allowed.",
    "A step of kind process, an SSH command and an image of your own are refused, unless an \
     admin allowed that exact step.",
    "A function in needs_an_entry runs only after an admin named its target, program or path.",
    "The policy is judged before the first step, and again at each step, rollbacks included.",
    "Only an admin changes the policy, in a file on the server. No tool does.",
];

/// The live catalog.
fn catalog() -> Result<Value, Refused> {
    tokio::task::block_in_place(crate::tools::fault_catalog)
        .map(|report| clean(Value::Object(report.structured)))
        .map_err(|error| Refused::Source(error.to_string()))
}

/// Every function of `catalog`.
fn functions(catalog: &Value) -> impl Iterator<Item = &Value> {
    rows(catalog, "domains")
        .iter()
        .flat_map(|domain| rows(domain, "actions"))
}

/// The names of the plugins of `catalog`, in order, each once.
fn plugins(catalog: &Value) -> std::collections::BTreeSet<&str> {
    functions(catalog)
        .filter_map(|function| text(function, "plugin"))
        .collect()
}

/// The faults by domain, in short, with a link to each plugin.
///
/// # Errors
///
/// Returns [`Refused`] when the catalog is not read.
pub(crate) fn fault_catalog() -> Result<Answer, Refused> {
    let catalog = catalog()?;
    let domains: Vec<Value> = rows(&catalog, "domains")
        .iter()
        .map(|domain| {
            let named = |kind: &str| -> Vec<String> {
                rows(domain, "actions")
                    .iter()
                    .filter(|function| text(function, "kind") == Some(kind))
                    .map(full_name)
                    .collect()
            };
            json!({
                "domain": field(domain, "domain"),
                "faults": named("action"),
                "probes": named("probe"),
            })
        })
        .collect();
    let links: Vec<Place> = plugins(&catalog)
        .into_iter()
        .map(|plugin| Place::Faults(plugin.to_string()))
        .collect();
    let facts = json!({ "count": field(&catalog, "action_count"), "domains": domains });
    Ok(Answer::new(facts).with_links(links))
}

/// The function `function` as a step names it.
fn full_name(function: &Value) -> String {
    format!(
        "{}::{}",
        text(function, "plugin").unwrap_or_default(),
        text(function, "name").unwrap_or_default()
    )
}

/// The faults and probes of `plugin`, with the arguments of each.
///
/// # Errors
///
/// Returns [`Refused`] when the catalog has no such plugin or is not read.
pub(crate) fn faults_of(plugin: &str) -> Result<Answer, Refused> {
    let catalog = catalog()?;
    let own: Vec<&Value> = functions(&catalog)
        .filter(|function| text(function, "plugin") == Some(plugin))
        .collect();
    if own.is_empty() {
        return Err(Refused::Request(
            "no plugin with this name in the fault catalog".to_string(),
        ));
    }
    Ok(Answer::new(json!({ "plugin": plugin, "functions": own }))
        .with_links([Place::FaultCatalog, Place::ToolPolicy]))
}

/// What a step may run, as far as a caller may know.
///
/// # Errors
///
/// Returns [`Refused`] when the catalog is not read.
pub(crate) fn tool_policy() -> Result<Answer, Refused> {
    let catalog = catalog()?;
    let needs_an_entry: Vec<Value> = functions(&catalog)
        .filter(|function| function.get("on_a_service").is_some())
        .map(|function| {
            json!({ "function": full_name(function), "why": field(function, "on_a_service") })
        })
        .collect();
    let plugins: Vec<Value> = rows(&catalog, "plugins")
        .iter()
        .map(|plugin| fields(plugin, &["name", "origin"]))
        .collect();
    Ok(Answer::new(json!({
        "rules": RULES,
        "plugins": plugins,
        "needs_an_entry": needs_an_entry,
        "not_told": "The policy file, its path and what its entries name. Ask an admin.",
    }))
    .with_links([Place::FaultCatalog])
    .with_empty("plugins", || {
        Empty::None("no script plugin may run".to_string())
    })
    .with_empty("needs_an_entry", || {
        Empty::None("every function may run without an entry".to_string())
    }))
}
