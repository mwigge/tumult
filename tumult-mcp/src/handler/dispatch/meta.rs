//! Dispatch bodies for meta/discovery tools: `discover`, `fault_catalog`,
//! and `whoami`.

use std::fmt::Write as _;

use rmcp::model::CallToolRequestParams;

use crate::handler::schema::{DiscoverTool, FaultCatalogTool, WhoamiTool};
use crate::handler::Caller;
use crate::tools;

use super::{parse_args, Dispatched, ToolOutput};

/// Dispatch `tumult_discover`: list all installed plugins, actions, and
/// probes.
pub(super) fn discover(params: &CallToolRequestParams) -> Dispatched {
    let _args: DiscoverTool = parse_args(params)?;
    Ok(tokio::task::block_in_place(|| {
        Ok(ToolOutput::from(tools::discover_plugins()))
    }))
}

/// Dispatch `tumult_fault_catalog`: return the live fault catalog derived
/// from the installed plugins.
pub(super) fn fault_catalog(params: &CallToolRequestParams) -> Dispatched {
    let _args: FaultCatalogTool = parse_args(params)?;
    Ok(tokio::task::block_in_place(|| {
        tools::fault_catalog().map(ToolOutput::from)
    }))
}

/// Dispatch `tumult_whoami`: report the role the auth layer resolved for this
/// request; open-mode (no token) callers are reported as unauthenticated
/// operators so a UI still renders every control for loopback dev. A caller
/// that a token for MCP names learns its user and environments too.
pub(super) fn whoami(params: &CallToolRequestParams, caller: &Caller) -> Dispatched {
    let _args: WhoamiTool = parse_args(params)?;
    // In open mode there is no token: the caller has full access, reported
    // as an unauthenticated operator so a UI still renders every control
    // for loopback dev.
    let (role_name, authenticated) = caller
        .role()
        .map_or(("operator", false), |role| (role.as_str(), true));
    let mut report = tools::whoami(role_name, authenticated);
    if let Some(user) = caller.user() {
        let environments = if user.environments.is_empty() {
            "every one".to_string()
        } else {
            user.environments.join(", ")
        };
        let _ = write!(
            report.text,
            "\nuser: {}\nenvironments: {environments}\nthrough an agent: yes",
            user.name
        );
        report
            .structured
            .insert("user".into(), user.name.clone().into());
        report
            .structured
            .insert("environments".into(), user.environments.clone().into());
        report
            .structured
            .insert("through_agent".into(), true.into());
    }
    Ok(Ok(ToolOutput::from(report)))
}
