//! `ComplianceArticle` nodes derived from the `tumult-core` citation registry.
//!
//! The registry ([`tumult_core::compliance::CITATIONS`]) is the single source
//! of truth for the regulatory controls a chaos experiment can supply evidence
//! toward. Each citation becomes one deterministic, static
//! [`NodeKind::ComplianceArticle`] node (`compliance:<FRAMEWORK>/<control>`).
//! These nodes are populated at store-open / schema-migration time, not per
//! journal, because they do not depend on any run.

use tumult_core::compliance::{
    article_key, citation_of, requirement, run_requirement_id, Citation, ComplianceFramework,
    Requirement, ARTICLES, CITATIONS, REQUIREMENTS,
};
use tumult_core::types::RegulatoryMapping;

use crate::model::{Node, NodeKind};

/// The stable node id for a compliance article, e.g. `compliance:DORA/Art.25`.
/// Whitespace in the control id is removed so `Art. 25` → `Art.25`.
#[must_use]
pub fn compliance_article_id(framework: ComplianceFramework, control_id: &str) -> String {
    let control: String = control_id.split_whitespace().collect();
    format!("compliance:{}/{control}", framework.as_report_str())
}

/// Every compliance article node: one per registry citation, then one
/// per article of the DORA requirement table the citations do not name
/// (each DORA article, and each RTS 2024/1774 article the table has a row
/// of). Deterministic and independent of any run — safe to upsert on
/// every store open.
#[must_use]
pub fn compliance_article_nodes() -> Vec<Node> {
    let mut nodes: Vec<Node> = CITATIONS.iter().map(article_node).collect();
    for (control, title) in table_articles() {
        let id = compliance_article_id(ComplianceFramework::Dora, &control);
        if nodes.iter().all(|node| node.id != id) {
            nodes.push(table_article_node(id, &control, title));
        }
    }
    nodes
}

/// The articles of the requirement table as `(control, title)`: `Art. 5`
/// for a DORA article, the cite of the row for an RTS 2024/1774 article.
fn table_articles() -> Vec<(String, &'static str)> {
    let dora = ARTICLES
        .iter()
        .filter(|(key, _)| key.chars().all(|c| c.is_ascii_digit()))
        .map(|(key, title)| (format!("Art. {key}"), *title));
    let rts = REQUIREMENTS
        .iter()
        .filter(|row| article_key(row.id) == Some(RTS_ARTICLE))
        .map(|row| (row.cite.to_string(), row.title));
    dora.chain(rts).collect()
}

/// The article key of the rows of the RTS 2024/1774.
const RTS_ARTICLE: &str = "rts1774";

/// The node of an article of the requirement table that no citation
/// names. It carries the rows of the article; the strength of the
/// evidence is a matter of each row.
fn table_article_node(id: String, control: &str, title: &str) -> Node {
    let rows: Vec<&str> = REQUIREMENTS
        .iter()
        .filter(|row| table_control(row.id).as_deref() == Some(control))
        .map(|row| row.id)
        .collect();
    let source_url = REQUIREMENTS
        .iter()
        .find(|row| rows.contains(&row.id))
        .map(Requirement::source_url);
    Node {
        id,
        kind: NodeKind::ComplianceArticle,
        label: format!("{} {control}", ComplianceFramework::Dora.as_report_str()),
        attrs: serde_json::json!({
            "framework": ComplianceFramework::Dora.as_report_str(),
            "control_id": control,
            "title": title,
            "rows": rows,
            "source_url": source_url,
        }),
    }
}

/// The control of the table article a registry id falls under: `Art. 5`
/// for `dora.art5.2`, the cite of the row for an RTS row.
fn table_control(id: &str) -> Option<String> {
    let key = article_key(id)?;
    if key != RTS_ARTICLE {
        return Some(format!("Art. {key}"));
    }
    requirement(id).map(|row| row.cite.to_string())
}

/// The Star Map article node a registry id (or an old form of it) falls
/// under: the node of its citation ([`citation_of`]) when the catalogue
/// has one, else the node of its article of the requirement table.
/// `None` when the id names nothing the table holds.
#[must_use]
pub fn requirement_article_id(id: &str) -> Option<String> {
    if let Some(citation) = citation_of(id) {
        return Some(compliance_article_id(
            citation.framework,
            citation.control_id,
        ));
    }
    let control = table_control(id)?;
    Some(compliance_article_id(ComplianceFramework::Dora, &control))
}

/// Build the [`Node`] for a single citation.
fn article_node(citation: &Citation) -> Node {
    Node {
        id: compliance_article_id(citation.framework, citation.control_id),
        kind: NodeKind::ComplianceArticle,
        label: format!(
            "{} {}",
            citation.framework.as_report_str(),
            citation.control_id
        ),
        attrs: serde_json::json!({
            "framework": citation.framework.as_report_str(),
            "control_id": citation.control_id,
            "title": citation.title,
            "evidence_type": citation.evidence_type.as_str(),
            "strength": citation.strength.as_str(),
            "source_url": citation.source_url,
            "last_verified": citation.last_verified,
        }),
    }
}

/// Resolve a declared `(framework, requirement_id)` pair to its registry
/// citation, if one exists. The framework accepts either the CLI name
/// (`dora`, `pci-dss`) or the report identifier (`DORA`, `PCI-DSS`),
/// case-insensitively. The control id is matched on its alphanumeric
/// skeleton (case, whitespace, dots and dashes ignored; parentheses kept so
/// `Art. 21(2)(b)` and `(c)` stay distinct), and a redundant leading
/// framework prefix is tolerated — `Art. 25`, `art25` and `DORA-Art25` all
/// resolve. Users write these ids by hand in experiment and gameday files;
/// a silently dropped compliance mapping is a worse failure than a lenient
/// match over an id space this small and distinctive. Returns `None` when
/// nothing matches — callers must not guess.
#[must_use]
pub fn resolve_citation(framework: &str, requirement_id: &str) -> Option<&'static Citation> {
    let fw = parse_framework(framework)?;
    let mut want = normalize_control(requirement_id);
    // Strip a redundant framework prefix ("DORA-Art25" declared under DORA).
    for label in [fw.name(), fw.as_report_str()] {
        let prefix = normalize_control(label);
        if let Some(rest) = want.strip_prefix(&prefix) {
            if !rest.is_empty() {
                want = rest.to_string();
            }
            break;
        }
    }
    CITATIONS
        .iter()
        .find(|c| c.framework == fw && normalize_control(c.control_id) == want)
}

/// The citations a run's regulatory block names, each once, in the order
/// of the block. A DORA requirement is read by its registry id
/// ([`run_requirement_id`]) and falls under the article of it
/// ([`citation_of`]), as a manual record does on the Star Map; a
/// requirement of another listed framework is resolved by
/// [`resolve_citation`]. A requirement that names nothing is left out.
#[must_use]
pub fn regulatory_citations(mapping: &RegulatoryMapping) -> Vec<&'static Citation> {
    let mut found: Vec<&'static Citation> = Vec::new();
    for requirement in &mapping.requirements {
        let dora = run_requirement_id(&mapping.frameworks, &requirement.id)
            .and_then(|id| citation_of(&id));
        let others = mapping
            .frameworks
            .iter()
            .filter(|f| parse_framework(f) != Some(ComplianceFramework::Dora))
            .filter_map(|f| resolve_citation(f, &requirement.id));
        for citation in dora.into_iter().chain(others) {
            if !found.iter().any(|c| std::ptr::eq(*c, citation)) {
                found.push(citation);
            }
        }
    }
    found
}

/// Parse a framework label in either its CLI-name or report-identifier form.
fn parse_framework(label: &str) -> Option<ComplianceFramework> {
    let trimmed = label.trim();
    ComplianceFramework::ALL.into_iter().find(|f| {
        f.name().eq_ignore_ascii_case(trimmed) || f.as_report_str().eq_ignore_ascii_case(trimmed)
    })
}

/// Normalise a control identifier to its comparison skeleton: lowercase,
/// keeping only alphanumerics and parentheses. `Art. 25`, `art25` and
/// `Art-25` collapse to `art25`; `Art. 21(2)(b)` keeps its parens and stays
/// distinct from `(c)`.
fn normalize_control(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '(' || *c == ')')
        .collect::<String>()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn article_id_strips_whitespace_from_control() {
        assert_eq!(
            compliance_article_id(ComplianceFramework::Dora, "Art. 25"),
            "compliance:DORA/Art.25"
        );
        assert_eq!(
            compliance_article_id(ComplianceFramework::PciDss, "Req. 12.10.2"),
            "compliance:PCI-DSS/Req.12.10.2"
        );
    }

    #[test]
    fn every_citation_yields_a_node_with_required_attrs() {
        let nodes = compliance_article_nodes();
        let (cited, table) = nodes.split_at(CITATIONS.len());
        for (node, citation) in cited.iter().zip(CITATIONS) {
            assert_eq!(
                node.id,
                compliance_article_id(citation.framework, citation.control_id)
            );
        }
        for node in &nodes {
            assert_eq!(node.kind, NodeKind::ComplianceArticle);
            assert!(node.id.starts_with("compliance:"));
            let table_node = table.iter().any(|t| t.id == node.id);
            let keys: &[&str] = if table_node {
                &["framework", "control_id", "rows", "source_url"]
            } else {
                &["framework", "control_id", "strength", "source_url"]
            };
            for key in keys {
                assert!(
                    node.attrs.get(*key).is_some_and(|v| !v.is_null()),
                    "node {} missing attr {key}",
                    node.id
                );
            }
        }
        for node in table {
            let rows = node.attrs["rows"].as_array().unwrap();
            assert!(!rows.is_empty(), "{}", node.id);
        }
    }

    /// G3: one node per article of the requirement table: each DORA
    /// article, and each RTS 2024/1774 article it has a row of.
    #[test]
    fn every_article_of_the_requirement_table_has_a_node() {
        let ids: Vec<String> = compliance_article_nodes()
            .into_iter()
            .map(|n| n.id)
            .collect();
        let unique: std::collections::BTreeSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "{ids:?}");
        for (key, _) in tumult_core::compliance::ARTICLES {
            let article = format!("compliance:DORA/Art.{key}");
            if *key == "rts1774" {
                continue;
            }
            assert!(ids.contains(&article), "{article}");
        }
        for row in tumult_core::compliance::REQUIREMENTS {
            if row.article != "rts1774" {
                continue;
            }
            let article = compliance_article_id(ComplianceFramework::Dora, row.cite);
            assert!(ids.contains(&article), "{article}");
        }
    }

    /// A node of the table lists the rows of its article and no other.
    #[test]
    fn a_table_article_node_lists_the_rows_of_its_article() {
        let rows = |id: &str| {
            let nodes = compliance_article_nodes();
            let node = nodes.into_iter().find(|n| n.id == id).unwrap();
            node.attrs["rows"].clone()
        };
        assert_eq!(
            rows("compliance:DORA/Art.5"),
            serde_json::json!(["dora.art5.2"])
        );
        assert_eq!(
            rows("compliance:DORA/RTS2024/1774Art.40"),
            serde_json::json!(["rts1774.art40"])
        );
    }

    #[test]
    fn a_row_id_falls_under_the_node_of_its_paragraph_or_article() {
        for (id, node) in [
            ("dora.art24.6", "compliance:DORA/Art.24(6)"),
            ("dora.art25.1", "compliance:DORA/Art.25"),
            ("dora.art5.2", "compliance:DORA/Art.5"),
            ("dora.art11.6a", "compliance:DORA/Art.11"),
            ("dora.art28", "compliance:DORA/Art.28"),
            ("rts1774.art25", "compliance:DORA/RTS2024/1774Art.25"),
        ] {
            assert_eq!(requirement_article_id(id).as_deref(), Some(node), "{id}");
        }
        assert_eq!(requirement_article_id("dora.art99"), None);
    }

    #[test]
    fn resolve_matches_by_name_or_report_id_and_normalised_control() {
        // Report id + spaced control.
        let c = resolve_citation("DORA", "Art. 25").expect("DORA Art. 25 resolves");
        // Hand-written variants users actually produce must resolve too.
        for variant in ["art25", "Art.25", "DORA-Art25", "dora-art-25", "Art 25"] {
            assert_eq!(
                resolve_citation("DORA", variant).map(|c| c.control_id),
                Some("Art. 25"),
                "variant '{variant}' must resolve"
            );
        }
        // Parenthesised NIS2 sub-controls stay distinct.
        assert_ne!(
            resolve_citation("NIS2", "Art. 21(2)(b)").map(|c| c.control_id),
            resolve_citation("NIS2", "NIS2-Art21(2)(c)").map(|c| c.control_id),
        );
        assert!(resolve_citation("NIS2", "NIS2-Art21(2)(c)").is_some());
        // A bare framework prefix with no control does not match anything.
        assert!(resolve_citation("DORA", "DORA").is_none());
        assert_eq!(c.control_id, "Art. 25");
        // CLI name + de-spaced control, different case.
        let c = resolve_citation("dora", "art.25").expect("normalised match");
        assert_eq!(c.control_id, "Art. 25");
        // Unknown framework or control → None (no guessing).
        assert!(resolve_citation("hipaa", "Art. 25").is_none());
        assert!(resolve_citation("dora", "Art. 999").is_none());
    }
}
