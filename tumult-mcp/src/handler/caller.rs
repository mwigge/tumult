//! Who calls a tool, and what each tool asks of the caller.
//!
//! Over HTTP the caller is the user that a token for MCP names: the daemon
//! that made the token says who it is, with the role and the environments of
//! that user and no more. An agent that holds the token acts as that user.
//! The old shared tokens of the auth config file still work over HTTP for
//! this one release, for the tools that only read. Over stdio the caller is
//! the person at the terminal, as before.

use super::Role;

/// The longest client name kept for the audit and the run record, in
/// characters. The name is what the client says of itself.
const MAX_CLIENT_NAME_CHARS: usize = 64;

/// A user of the daemon, as a token for MCP names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct User {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) role: Role,
    /// The environments the user may act in; empty means every one.
    pub(crate) environments: Vec<String>,
}

/// Who calls a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Caller {
    /// No token is set: a loopback server or stdio, with full access.
    Open,
    /// Over stdio, a token of the auth config file: its role.
    Terminal(Role),
    /// Over HTTP, an old shared token of the auth config file: the tools
    /// that only read, for this one release.
    Shared(Role),
    /// Over HTTP, a token for MCP: the user it names.
    User(User),
}

/// How far a tool reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// The tool reads or writes no data of an environment: the catalog, a
    /// definition, a check that runs in this process.
    NoEnvironment,
    /// The tool reads or writes the data of every environment, or runs in
    /// an environment the server can not check before it starts.
    EveryEnvironment,
}

/// What a tool asks of its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ToolRule {
    /// The least role that may call it.
    pub(crate) least: Role,
    pub(crate) reach: Reach,
}

const fn rule(least: Role, reach: Reach) -> ToolRule {
    ToolRule { least, reach }
}

/// What each tool asks of its caller. The one table of tool to least role,
/// read by the dispatcher for every call. The roles are those the HTTP API
/// asks for the same act: an approval needs an approver, the import of a
/// topology an admin. A user with environments acts only in them; the
/// server can not keep a tool that reaches every environment to some of
/// them, so such a user is refused it, as the API refuses its global
/// routes. Fail closed: a tool this table does not name needs an operator
/// and reaches every environment.
pub(crate) fn rule_for_tool(name: &str) -> ToolRule {
    use Reach::{EveryEnvironment as Every, NoEnvironment as NoEnv};
    use Role::{Admin, Approver, Operator, Viewer};
    match name {
        "tumult_discover"
        | "tumult_fault_catalog"
        | "tumult_scaffold_experiment"
        | "tumult_agents"
        | "tumult_agentic_list_scenarios"
        | "tumult_agentic_smoke"
        | "tumult_agentic_run_experiment"
        | "tumult_validate"
        | "tumult_list_experiments"
        | "tumult_whoami" => rule(Viewer, NoEnv),
        "tumult_analyze"
        | "tumult_read_journal"
        | "tumult_list_journals"
        | "tumult_query_traces"
        | "tumult_store_stats"
        | "tumult_analyze_store"
        | "tumult_compliance"
        | "tumult_trend"
        | "tumult_gameday_analyze"
        | "tumult_gameday_list"
        | "tumult_coverage"
        | "tumult_chaosgraph_query"
        | "tumult_chaosgraph_neighbors"
        | "tumult_chaosgraph_coverage_gaps"
        | "tumult_chaosgraph_cypher"
        | "tumult_topology_map"
        | "tumult_compliance_lineage"
        | "tumult_recommend_injection"
        | "tumult_autopilot_status"
        | "tumult_manual_list"
        | "tumult_manual_get"
        | "tumult_manual_plans_list" => rule(Viewer, Every),
        "tumult_create_experiment" => rule(Operator, NoEnv),
        // As POST /api/runs/{id}/approve and /reject: an approval.
        "tumult_autopilot_respond" => rule(Approver, Every),
        // As POST /api/topology: the import replaces the declared topology.
        "tumult_topology_import" => rule(Admin, Every),
        // tumult_run_experiment, tumult_report, tumult_gameday_run,
        // tumult_gameday_create, tumult_recommend, tumult_autopilot_run,
        // tumult_autopilot_export, tumult_autopilot_notify,
        // tumult_manual_create_draft, and any unknown tool.
        _ => rule(Operator, Every),
    }
}

impl Caller {
    /// The role the caller has, or `None` for full access.
    pub(crate) fn role(&self) -> Option<Role> {
        match self {
            Self::Open => None,
            Self::Terminal(role) | Self::Shared(role) => Some(*role),
            Self::User(user) => Some(user.role),
        }
    }

    /// The user the call acts as, when a token for MCP names one.
    pub(crate) fn user(&self) -> Option<&User> {
        match self {
            Self::User(user) => Some(user),
            _ => None,
        }
    }

    /// Why the caller may not call `tool`, or `None` when it may.
    pub(crate) fn refusal(&self, tool: &str) -> Option<String> {
        let rule = rule_for_tool(tool);
        let short = |role: Role| {
            format!(
                "Unauthorized: tool {tool} requires the '{}' role; token has '{}'",
                rule.least.as_str(),
                role.as_str()
            )
        };
        match self {
            Self::Open => None,
            Self::Terminal(role) => (*role < rule.least).then(|| short(*role)),
            // The shared token only reads: a tool a viewer may call.
            Self::Shared(_) if rule.least > Role::Viewer => Some(format!(
                "Unauthorized: tool {tool} is refused to the shared token of the server, which \
                 only reads in this release. Ask an admin of the daemon for a token for MCP of \
                 your own user (POST /api/tokens with \"kind\": \"mcp\"), and send it as the \
                 bearer token"
            )),
            Self::Shared(_) => None,
            Self::User(user) if user.role < rule.least => Some(short(user.role)),
            Self::User(user)
                if rule.reach == Reach::EveryEnvironment && !user.environments.is_empty() =>
            {
                Some(format!(
                    "Unauthorized: tool {tool} reaches every environment, and {} may act only \
                     in {}",
                    user.name,
                    user.environments.join(", ")
                ))
            }
            Self::User(_) => None,
        }
    }
}

/// The name a client gives itself, as text that is safe to keep: no
/// control character, at most [`MAX_CLIENT_NAME_CHARS`] characters, and
/// `unknown` when it gives none.
pub(crate) fn client_name(said: Option<&str>) -> String {
    let kept: String = said
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CLIENT_NAME_CHARS)
        .collect();
    let kept = kept.trim();
    if kept.is_empty() {
        return "unknown".to_string();
    }
    kept.to_string()
}
