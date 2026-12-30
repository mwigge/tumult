//! Dispatch bodies for topology tools: `topology_import`, `topology_map`,
//! `compliance_lineage`, and `recommend_injection`.

use rmcp::model::CallToolRequestParams;

use crate::handler::schema::{
    ComplianceLineageTool, RecommendInjectionTool, TopologyImportTool, TopologyMapTool,
};
use crate::handler::{Role, TumultHandler};
use crate::tools;

use super::{parse_args, Dispatched, ToolOutput};

/// Dispatch `tumult_topology_import`: parse a declared topology TOML (inline
/// or from a file, exactly one) and put it in place of what its source
/// declared. The one topology tool that opens the store read-write. A
/// topology file must be in the workspace.
pub(super) fn topology_import(
    handler: &TumultHandler,
    params: &CallToolRequestParams,
) -> Dispatched {
    let args: TopologyImportTool = parse_args(params)?;
    let store_path = handler.confined_store_path(&args.store_path)?;
    let path = args
        .path
        .as_deref()
        .map(|p| handler.resolve_path(p))
        .transpose()?;
    Ok(tokio::task::block_in_place(|| {
        tools::topology_import(
            &store_path,
            args.toml_content.as_deref(),
            path.as_deref(),
            args.source.as_deref(),
        )
    })
    .map(ToolOutput::from))
}

/// Dispatch `tumult_topology_map`: render the compliance-aware service map as
/// text, Mermaid, or JSON. Reads the store read-only.
pub(super) fn topology_map(
    handler: &TumultHandler,
    params: &CallToolRequestParams,
    role: Option<Role>,
) -> Dispatched {
    let args: TopologyMapTool = parse_args(params)?;
    let store_path = handler.store_path_for(role, &args.store_path)?;
    Ok(tokio::task::block_in_place(|| {
        tools::topology_map(
            &store_path,
            args.framework.as_deref(),
            args.control.as_deref(),
            args.format.as_deref(),
            args.recommend,
            args.limit,
        )
    })
    .map(ToolOutput::from))
}

/// Dispatch `tumult_compliance_lineage`: the (regulatory article, service)
/// lineage matrix with latest evidence verdicts. Reads the store read-only.
pub(super) fn compliance_lineage(
    handler: &TumultHandler,
    params: &CallToolRequestParams,
    role: Option<Role>,
) -> Dispatched {
    let args: ComplianceLineageTool = parse_args(params)?;
    let store_path = handler.store_path_for(role, &args.store_path)?;
    Ok(tokio::task::block_in_place(|| {
        tools::compliance_lineage(
            &store_path,
            args.framework.as_deref(),
            args.control.as_deref(),
            args.service.as_deref(),
        )
    })
    .map(ToolOutput::from))
}

/// Dispatch `tumult_recommend_injection`: rank the next most valuable fault
/// injections from lineage, topology, and the plugin catalog. Read-only.
pub(super) fn recommend_injection(
    handler: &TumultHandler,
    params: &CallToolRequestParams,
    role: Option<Role>,
) -> Dispatched {
    let args: RecommendInjectionTool = parse_args(params)?;
    let store_path = handler.store_path_for(role, &args.store_path)?;
    Ok(tokio::task::block_in_place(|| {
        tools::recommend_injection(&store_path, args.framework.as_deref(), args.limit)
    })
    .map(ToolOutput::from))
}
