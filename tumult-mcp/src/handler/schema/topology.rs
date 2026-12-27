//! Topology tool schemas: declared-topology import, the compliance map view,
//! the lineage matrix, and injection recommendations.

use super::default_store_path;

tool!(
    TopologyImportTool,
    name = "tumult_topology_import",
    description = "Replace the services and dependencies one source declares with a TOML document, inline or a file. A service only it declares, left out, is gone: ask a person first. Admin only.",
    destructive_hint = true,
    read_only_hint = false,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_topology_import` tool.
///
/// Exactly one of `toml_content`/`path` must be given; re-import replaces
/// what the same source declared before.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopologyImportTool {
    /// The document. Give this or `path`.
    pub toml_content: Option<String>,
    /// The file. Give this or `toml_content`.
    pub path: Option<String>,
    /// Who declares it, such as `team-shop` (default `file`). What other
    /// sources declare stays.
    pub source: Option<String>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    TopologyMapTool,
    name = "tumult_topology_map",
    description = "The declared services with the state of their evidence and their dependencies, as text, Mermaid or JSON. For one service with its telemetry, read tumult://starmap/{node}.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_topology_map` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopologyMapTool {
    /// `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or
    /// `basel-iii`.
    pub framework: Option<String>,
    /// One control, such as `Art.25`.
    pub control: Option<String>,
    /// `text` (default), `mermaid` or `json`.
    pub format: Option<String>,
    /// With recommendations (default true).
    pub recommend: Option<bool>,
    /// How many recommendations (default 3).
    pub limit: Option<u32>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    ComplianceLineageTool,
    name = "tumult_compliance_lineage",
    description = "For each article and service: evidenced, broken or untested, and what broke it. For the runs behind a DORA article, use tumult_evidence.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_compliance_lineage` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComplianceLineageTool {
    /// `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or
    /// `basel-iii`.
    pub framework: Option<String>,
    /// One control, such as `Art.25`.
    pub control: Option<String>,
    /// A service, such as `db`.
    pub service: Option<String>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}

tool!(
    RecommendInjectionTool,
    name = "tumult_recommend_injection",
    description = "Rank the next faults to inject on the declared services, with a reason for each factor. For risks of any kind, use tumult_risks.",
    read_only_hint = true,
    idempotent_hint = true,
    open_world_hint = false
);

/// Arguments for the `tumult_recommend_injection` tool.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecommendInjectionTool {
    /// `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or
    /// `basel-iii`.
    pub framework: Option<String>,
    /// Default 3.
    pub limit: Option<u32>,
    #[serde(default = "default_store_path")]
    pub store_path: String,
}
