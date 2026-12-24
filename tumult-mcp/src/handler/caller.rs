//! Who calls a tool, and what each tool asks of the caller.
//!
//! Over HTTP the caller is the user that a token for MCP names: the daemon
//! that made the token says who it is, with the role and the environments of
//! that user and no more. An agent that holds the token acts as that user.
//! The old shared tokens of the auth config file still work over HTTP for
//! this one release, for the tools that only read. Over stdio the caller is
//! the person at the terminal, as before.

use super::Role;
use crate::facts::places::Place;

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
    /// The daemon answers, asked with the token of the caller, and keeps
    /// the answer to the environments of that user.
    OwnEnvironments,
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

/// What a tool or a request asks of its caller: the one table, read by the
/// dispatcher for every tool call and every request it answers. A name in
/// neither table has no rule, and is refused to every caller.
pub(crate) fn rule_for(name: &str) -> Option<ToolRule> {
    rule_for_tool(name).or_else(|| rule_for_request(name))
}

/// What each request method the server answers asks of its caller. The
/// lists show what there is to ask for, and no fact; the files of the
/// workspace are in `resources/list` only for a caller who may read them. A
/// resource to read is a journal or an experiment of the workspace, as
/// `tumult_read_journal` reads it, so `resources/read` has its rule, unless
/// it names a fact (see [`rule_for_fact`]). `tools/call` has the rule of the
/// tool it names.
pub(crate) fn rule_for_request(method: &str) -> Option<ToolRule> {
    match method {
        "server/discover"
        | "tools/list"
        | "prompts/list"
        | "prompts/get"
        | "resources/list"
        | "resources/templates/list" => Some(rule(Role::Viewer, Reach::NoEnvironment)),
        "resources/read" => rule_for_tool("tumult_read_journal"),
        _ => None,
    }
}

/// What the resource of each fact asks of its caller. Every fact is named:
/// a new one without a row does not compile.
pub(crate) const fn rule_for_fact(place: &Place) -> ToolRule {
    match place {
        Place::FaultCatalog | Place::Faults(_) | Place::ToolPolicy => {
            rule(Role::Viewer, Reach::NoEnvironment)
        }
        Place::DrDue
        | Place::GameDayBoard
        | Place::GameDayScoreboard(_)
        | Place::Risk(_)
        | Place::Run(_)
        | Place::Draft(_)
        | Place::StarNode(_) => rule(Role::Viewer, Reach::OwnEnvironments),
    }
}

/// What each tool asks of its caller. The roles are those the HTTP API
/// asks for the same act: an approval needs an approver, the import of a
/// topology an admin. A user with environments acts only in them; the
/// server can not keep a tool that reaches every environment to some of
/// them, so such a user is refused it, as the API refuses its global
/// routes. A tool this table does not name has no rule.
pub(crate) fn rule_for_tool(name: &str) -> Option<ToolRule> {
    use Reach::{EveryEnvironment as Every, NoEnvironment as NoEnv, OwnEnvironments as Own};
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
        | "tumult_whoami" => Some(rule(Viewer, NoEnv)),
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
        | "tumult_manual_plans_list" => Some(rule(Viewer, Every)),
        "tumult_risks"
        | "tumult_suggest_experiments"
        | "tumult_backlog"
        | "tumult_draft_text"
        | "tumult_due"
        | "tumult_run_findings"
        | "tumult_compare_runs"
        | "tumult_evidence"
        | "tumult_run_status" => Some(rule(Viewer, Own)),
        // As POST /api/runs, /api/runs/dry-run and /api/drafts.
        "tumult_dry_run" | "tumult_submit_run" | "tumult_draft_experiment" => {
            Some(rule(Operator, Own))
        }
        "tumult_create_experiment" => Some(rule(Operator, NoEnv)),
        "tumult_run_experiment"
        | "tumult_report"
        | "tumult_gameday_run"
        | "tumult_gameday_create"
        | "tumult_recommend"
        | "tumult_autopilot_run"
        | "tumult_autopilot_export"
        | "tumult_autopilot_notify"
        | "tumult_manual_create_draft" => Some(rule(Operator, Every)),
        // As POST /api/runs/{id}/approve and /reject: an approval.
        "tumult_autopilot_respond" => Some(rule(Approver, Every)),
        // As POST /api/topology: the import replaces the declared topology.
        "tumult_topology_import" => Some(rule(Admin, Every)),
        _ => None,
    }
}

/// A tool that runs the steps of an experiment in this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DirectRun {
    /// The argument that asks for the steps when it is `true`. `None` when
    /// every call runs them.
    pub(crate) when: Option<&'static str>,
    /// What to use over HTTP instead.
    pub(crate) instead: &'static str,
}

impl DirectRun {
    /// Whether a call with `arguments` asks for the steps.
    pub(crate) fn asked_by(&self, arguments: Option<&rmcp::model::JsonObject>) -> bool {
        let Some(when) = self.when else {
            return true;
        };
        let asked = arguments.and_then(|arguments| arguments.get(when));
        // Any other value than `false` is refused before it is read.
        asked.is_some_and(|value| *value != false && !value.is_null())
    }
}

/// How `tool` runs steps in this process, or `None` when it runs none. Over
/// HTTP such a call is refused (D2). A tool that runs steps needs its row
/// here; the table of the tests says of every tool which it is.
pub(crate) fn direct_run_of(tool: &str) -> Option<DirectRun> {
    let run = |when, instead| Some(DirectRun { when, instead });
    match tool {
        "tumult_run_experiment" => run(
            None,
            "Use tumult_dry_run, then tumult_submit_run: the daemon judges the run and a person \
             approves it where it needs that",
        ),
        "tumult_gameday_run" => run(
            None,
            "Ask for each experiment of the GameDay with tumult_submit_run, or let a person start \
             the GameDay on its page in Krönika",
        ),
        // Without execute it still runs the guard probes of the policy.
        "tumult_autopilot_run" => run(
            None,
            "Use tumult_risks for what to test next, then ask for the run with tumult_submit_run",
        ),
        "tumult_autopilot_respond" => run(
            Some("approve"),
            "Ask for the run with tumult_submit_run: a person approves it in Krönika where it needs \
             that",
        ),
        _ => None,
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

    /// Why the caller may not call `tool`, a tool or a request method, or
    /// `None` when it may. A name with no rule is refused to every caller.
    pub(crate) fn refusal(&self, tool: &str) -> Option<String> {
        let Some(rule) = rule_for(tool) else {
            // The words a client read for an unknown tool before the table.
            return Some(format!("Unknown tool: {tool}"));
        };
        self.refusal_by(rule, tool)
    }

    /// Why the caller may not do what `rule` is for, under the name `tool`.
    pub(crate) fn refusal_by(&self, rule: ToolRule, tool: &str) -> Option<String> {
        let short = |role: Role| {
            format!(
                "your role is {}, and {tool} needs the role {}. Ask an admin of Tumult to do it, or \
                 to change your role",
                role.as_str(),
                rule.least.as_str()
            )
        };
        match self {
            Self::Terminal(held) => (*held < rule.least).then(|| short(*held)),
            // The shared token only reads: a tool a viewer may call.
            Self::Shared(_) if rule.least > Role::Viewer => Some(format!(
                "{tool} is refused to the shared token of the server, which \
                 only reads in this release. Ask an admin of the daemon for a token for MCP of \
                 your own user (POST /api/tokens with \"kind\": \"mcp\"), and send it as the \
                 bearer token"
            )),
            Self::User(user) if user.role < rule.least => Some(short(user.role)),
            Self::User(user)
                if rule.reach == Reach::EveryEnvironment && !user.environments.is_empty() =>
            {
                Some(format!(
                    "{tool} reaches every environment, and {} may act only in {}. Ask an admin who \
                     may act in every environment",
                    user.name,
                    user.environments.join(", ")
                ))
            }
            Self::Open | Self::Shared(_) | Self::User(_) => None,
        }
    }
}

/// The name a client gives itself, as text that is safe to keep; see
/// [`tumult_auth::client_name`].
pub(crate) fn client_name(said: Option<&str>) -> String {
    tumult_auth::client_name(said)
}
