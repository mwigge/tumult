//! `ChaosGraph` tool schemas.

use super::default_store_path;

tool!(
    ChaosGraphQueryTool,
    name = "tumult_chaosgraph_query",
    description = "List the graph nodes of one kind, as id and label. Use it to find a node_id for tumult_chaosgraph_neighbors.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_chaosgraph_query` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChaosGraphQueryTool {
    /// `experiment`, `fault`, `service`, `journal`, `deviation`,
    /// `compliance_article`, `coverage_gap` or `fault_domain`.
    pub kind: String,
    /// A part of the label, in any case.
    pub filter: Option<String>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ChaosGraphNeighborsTool,
    name = "tumult_chaosgraph_neighbors",
    description = "The nodes and edges around one graph node. Use it to follow what a fault, a run or a service touches.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_chaosgraph_neighbors` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChaosGraphNeighborsTool {
    /// Such as `exp:<title>` or `fault:<plugin>::<name>`.
    pub node_id: String,
    /// `targets`, `injects`, `yielded`, `observed_on`, `exhibited`,
    /// `evidences`, `maps_to_compliance`, `gap_in`, `depends_on` or
    /// `caused_by`.
    pub rel: Option<String>,
    /// How many steps (default 1).
    #[serde(default = "default_graph_depth")]
    pub depth: u32,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}
fn default_graph_depth() -> u32 {
    1
}

tool!(
    ChaosGraphCoverageGapsTool,
    name = "tumult_chaosgraph_coverage_gaps",
    description = "List the faults that no stored run injected, and with a framework its articles without evidence. For how well a DORA article is covered, use tumult_evidence.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_chaosgraph_coverage_gaps` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChaosGraphCoverageGapsTool {
    /// `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or
    /// `basel-iii`.
    pub framework: Option<String>,
    /// A part of a plugin name.
    pub domain: Option<String>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ChaosGraphCypherTool,
    name = "tumult_chaosgraph_cypher",
    description = "A read-only openCypher query over the graph. Labels: experiment, fault, service, journal, deviation, compliance_article, coverage_gap, fault_domain. Use it when tumult_chaosgraph_neighbors is not enough.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_chaosgraph_cypher` tool.
///
/// Read-only: mutating clauses are rejected and rows are capped.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChaosGraphCypherTool {
    /// MATCH and RETURN, no change of the graph.
    pub query: String,
    /// Default 500.
    pub row_cap: Option<u32>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}
