//! Topology tools: declared-topology import, the compliance-aware service
//! map, the compliance lineage matrix, and injection recommendations over
//! the persistent analytics store.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Read as _;

use tumult_graph::lineage::{compute_lineage, ControlServiceStatus};
use tumult_graph::render::build_view;
use tumult_graph::topology::{
    no_such_source, BadSource, DeclaredTopology, TopologySource, MAX_TOPOLOGY_BYTES,
};
use tumult_graph::{topology_delta, topology_from_bytes};

use crate::error::ToolError;
use crate::tools::StructuredReport;

/// Store access and input gathering shared by the topology tools.
pub(crate) mod inputs;

use inputs::{
    canonical_framework, gather_inputs, open_store, open_store_ro, recommendation_report_for,
    recommendations_for,
};

/// `topology_import`: parse a declared topology TOML (inline or from a file)
/// and put it in place of what `source` declared, `file` when none is named.
/// What the other sources declared stays.
///
/// This is the one topology tool that opens the store **read-write**: the
/// import persists the rows of the source, and the `svc:` nodes and
/// `depends_on` edges of every source under the sentinel topology run id.
/// The write is brief (clear + insert of a small delta), idempotent
/// (re-import converges to the same rows, with the time of the last
/// import), and Admin-gated at the dispatch layer.
///
/// The structured object is `{source, services, dependencies, service_ids}`.
///
/// # Errors
///
/// Returns a [`ToolError`] if neither or both of `toml_content`/`path` are
/// given, `source` is no name of a source, the file cannot be read, the TOML
/// is invalid, or the store does not exist or cannot be written.
pub fn topology_import(
    store_path: &str,
    toml_content: Option<&str>,
    path: Option<&str>,
    source: Option<&str>,
) -> Result<StructuredReport, ToolError> {
    let source = source.map_or_else(|| Ok(TopologySource::default()), named_source)?;
    let content = match (toml_content, path) {
        (Some(content), None) => content.as_bytes().to_vec(),
        (None, Some(path)) => read_topology_file(path)
            .map_err(|e| ToolError::NotFound(format!("cannot read topology file {path}: {e}")))?,
        _ => {
            return Err(ToolError::InvalidInput(
                "provide exactly one of toml_content (inline TOML) or path (a topology TOML file)"
                    .into(),
            ))
        }
    };
    let doc = topology_from_bytes(&content).map_err(|e| ToolError::InvalidInput(e.to_string()))?;
    let delta = topology_delta(&doc);

    let store = open_store(store_path)?;
    store
        .import_topology(&source, &doc)
        .map_err(|e| ToolError::Store(e.to_string()))?;

    let mut service_ids: Vec<String> = delta.nodes.iter().map(|n| n.id.clone()).collect();
    service_ids.sort();
    let (services, dependencies) = (delta.nodes.len(), delta.edges.len());

    let mut structured = serde_json::Map::new();
    structured.insert("source".into(), serde_json::json!(source.as_str()));
    structured.insert("services".into(), serde_json::json!(services));
    structured.insert("dependencies".into(), serde_json::json!(dependencies));
    structured.insert("service_ids".into(), serde_json::json!(service_ids));

    Ok(StructuredReport {
        text: format!(
            "imported {services} services, {dependencies} dependencies from source {source}\n"
        ),
        structured,
    })
}

/// The source `name`, or the refusal of a text that is no name of one.
fn named_source(name: &str) -> Result<TopologySource, ToolError> {
    name.parse()
        .map_err(|e: BadSource| ToolError::InvalidInput(e.to_string()))
}

/// `tumult topology remove`: take away what `source` declared. A service
/// that another source declares stays. The structured object is
/// `{source, services, dependencies}`: what is gone.
///
/// # Errors
///
/// Returns a [`ToolError`] if `source` is no name of a source or declares
/// nothing, or if the store does not exist or cannot be written.
pub fn topology_remove(store_path: &str, source: &str) -> Result<StructuredReport, ToolError> {
    let source = named_source(source)?;
    if !std::path::Path::new(store_path).exists() {
        return Err(ToolError::NotFound(format!(
            "store not found: {store_path}"
        )));
    }
    let store = open_store(store_path)?;
    let failed = |e: tumult_lake::AnalyticsError| ToolError::Store(e.to_string());
    let Some(removed) = store.remove_topology(&source).map_err(failed)? else {
        let left = store.topology_declarations().map_err(failed)?.sources();
        return Err(ToolError::NotFound(no_such_source(&source, &left)));
    };
    let (services, dependencies) = (removed.services, removed.dependencies);
    let mut structured = serde_json::Map::new();
    structured.insert("source".into(), serde_json::json!(source.as_str()));
    structured.insert("services".into(), serde_json::json!(services));
    structured.insert("dependencies".into(), serde_json::json!(dependencies));
    Ok(StructuredReport {
        text: format!(
            "removed source {source}: {services} services, {dependencies} dependencies\n"
        ),
        structured,
    })
}

/// `tumult topology list`: who declared what, read without the writer lock.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist or cannot be read.
pub fn topology_sources(store_path: &str) -> Result<DeclaredTopology, ToolError> {
    let declared = open_store_ro(store_path)?
        .topology_declarations()
        .map_err(|e| ToolError::Store(e.to_string()))?;
    Ok(declared.report())
}

/// The bytes of the topology file at `path`, and of a file that is too
/// large one byte more than the largest, which the parser refuses.
fn read_topology_file(path: &str) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_TOPOLOGY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `topology_map`: the compliance-aware service map — declared services with
/// worst-of lineage state, `depends_on` edges, break causes, and (optionally)
/// ranked injection recommendations — rendered as text, Mermaid, or JSON.
///
/// The structured object is `{format, map}`; `map` is always the full view
/// JSON regardless of the text rendering chosen.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist or cannot be read, or
/// an unknown `framework`/`format` is given.
pub fn topology_map(
    store_path: &str,
    framework: Option<&str>,
    control: Option<&str>,
    format: Option<&str>,
    with_recommendations: Option<bool>,
    limit: Option<u32>,
) -> Result<StructuredReport, ToolError> {
    let format = format.unwrap_or("text");
    if !matches!(format, "text" | "mermaid" | "json") {
        return Err(ToolError::InvalidInput(format!(
            "unknown format '{format}'; valid values: text, mermaid, json"
        )));
    }
    let framework = canonical_framework(framework)?;

    let store = open_store_ro(store_path)?;
    let inputs = gather_inputs(&store)?;
    let lineage = compute_lineage(&inputs.lineage_input(), framework, control);
    let recs = if with_recommendations.unwrap_or(true) {
        recommendations_for(&store, &inputs, &lineage, limit.unwrap_or(3) as usize)?
    } else {
        Vec::new()
    };
    let declarations = store
        .topology_declarations()
        .map_err(|e| ToolError::Store(e.to_string()))?;
    let view = build_view(
        &inputs.services_with_attrs,
        &inputs.depends_on,
        &lineage,
        &recs,
        &declarations,
    );

    let text = match format {
        "mermaid" => view.to_mermaid(),
        "json" => format!(
            "topology map: {} service(s), {} dependency edge(s), {} recommendation(s); full view in structured content",
            view.services.len(),
            view.depends_on.len(),
            view.recommendations.len()
        ),
        _ => view.to_text(),
    };

    let mut structured = serde_json::Map::new();
    structured.insert("format".into(), serde_json::json!(format));
    structured.insert("map".into(), view.to_json());

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "scope with framework or control"),
        structured,
    })
}

/// `compliance_lineage`: the (article × service) lineage matrix, optionally
/// scoped by framework, control, and service.
///
/// The structured object is `{cells, counts}` with one entry per cell and
/// `counts` keyed by status (`evidenced` / `broken` / `untested`).
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist or cannot be read, or
/// an unknown `framework` is given.
pub fn compliance_lineage(
    store_path: &str,
    framework: Option<&str>,
    control: Option<&str>,
    service: Option<&str>,
) -> Result<StructuredReport, ToolError> {
    let framework = canonical_framework(framework)?;
    let store = open_store_ro(store_path)?;
    let inputs = gather_inputs(&store)?;
    let mut cells = compute_lineage(&inputs.lineage_input(), framework, control);
    if let Some(service) = service {
        let full_id = format!("svc:{service}");
        cells.retain(|cell| cell.service_id == full_id || cell.service_id == service);
    }

    let mut counts = HashMap::from([("evidenced", 0u64), ("broken", 0), ("untested", 0)]);
    let mut text = format!("lineage: {} cell(s)\n", cells.len());
    for cell in &cells {
        let (word, count_key) = match cell.status {
            ControlServiceStatus::Evidenced => ("EVIDENCED", "evidenced"),
            ControlServiceStatus::Broken => ("BROKEN", "broken"),
            ControlServiceStatus::Untested => ("UNTESTED", "untested"),
        };
        *counts.entry(count_key).or_default() += 1;
        let _ = write!(text, "  {word} {} on {}", cell.article_id, cell.service_id);
        if let Some(strength) = &cell.evidence_strength {
            let _ = write!(text, " (strength {strength})");
        }
        if let Some(cause) = &cell.cause {
            let fault = cause.fault_id.as_deref().unwrap_or("unattributed");
            let _ = write!(text, " — {fault}");
            if let Some(guard) = &cause.guard_name {
                let _ = write!(text, " (guard: {guard})");
            }
        }
        text.push('\n');
    }
    let _ = writeln!(
        text,
        "counts: {} evidenced, {} broken, {} untested",
        counts["evidenced"], counts["broken"], counts["untested"]
    );

    let mut structured = serde_json::Map::new();
    structured.insert(
        "cells".into(),
        serde_json::to_value(&cells).unwrap_or(serde_json::Value::Null),
    );
    structured.insert(
        "counts".into(),
        serde_json::json!({
            "evidenced": counts["evidenced"],
            "broken": counts["broken"],
            "untested": counts["untested"],
        }),
    );

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "scope with framework, control, or service"),
        structured,
    })
}

/// `recommend_injection`: ranked, explained injection recommendations from
/// the lineage matrix, declared topology, and plugin catalog.
///
/// The structured object is `{recommendations, no_fit, hint?}`: the
/// recommendations in ranked order, the services that no fault of the
/// catalog fits, and the hint of a catalog with no script plugin.
///
/// # Errors
///
/// Returns a [`ToolError`] if the store does not exist or cannot be read, or
/// an unknown `framework` is given.
pub fn recommend_injection(
    store_path: &str,
    framework: Option<&str>,
    limit: Option<u32>,
) -> Result<StructuredReport, ToolError> {
    let framework = canonical_framework(framework)?;
    let store = open_store_ro(store_path)?;
    let inputs = gather_inputs(&store)?;
    let lineage = compute_lineage(&inputs.lineage_input(), framework, None);
    let catalog = crate::tools::graph::fault_catalog();
    let limit = limit.unwrap_or(3) as usize;
    let report = recommendation_report_for(&store, &inputs, &lineage, &catalog, limit)?;
    let recs = &report.recommendations;

    let mut text = format!("{} recommendation(s)\n", recs.len());
    for (index, rec) in recs.iter().enumerate() {
        let _ = writeln!(
            text,
            "{}. {}::{} on {} for {} (score {:.2})",
            index + 1,
            rec.plugin,
            rec.action,
            rec.service_id,
            rec.article_id,
            rec.score
        );
        for reason in &rec.reasons {
            let _ = writeln!(text, "   - {reason}");
        }
    }
    if !report.no_fit.is_empty() {
        let count = report.no_fit.len();
        let s = if count == 1 { "" } else { "s" };
        let _ = writeln!(text, "no fault in the catalog fits {count} service{s}:");
        for service in &report.no_fit {
            let _ = writeln!(text, "   - {}: {}", service.service_id, service.reason);
        }
    }

    let mut structured = serde_json::Map::new();
    structured.insert(
        "recommendations".into(),
        serde_json::to_value(recs).unwrap_or(serde_json::Value::Null),
    );
    structured.insert(
        "no_fit".into(),
        serde_json::to_value(&report.no_fit).unwrap_or(serde_json::Value::Null),
    );
    crate::tools::graph::add_catalog_hint(&catalog, &mut text, &mut structured);

    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "reduce limit or scope with framework"),
        structured,
    })
}

#[cfg(test)]
mod tests;
