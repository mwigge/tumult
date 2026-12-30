//! CLI command implementations.
//!
//! Each command handler takes parsed CLI arguments and orchestrates the
//! appropriate tumult-core operations.

mod agentic;
mod analyze;
mod autopilot;
mod change;
mod chaosgraph;
mod compliance;
mod connector;
mod daemon_client;
mod dora;
mod events;
mod files;
mod gameday;
mod gate;
mod incident;
mod init;
mod install;
mod load;
mod manual;
mod mcp;
mod new;
mod org;
mod perf;
mod plugin_gaps;
mod query_guard;
mod recommend;
mod report;
mod roi;
mod rollback;
mod run;
mod slo;
mod store;
mod summary;
mod target_version;
mod tools;
mod topology;
mod trend;
mod types;
mod usage;
mod validate;
mod why;

pub use usage::{usage_error, UsageError, EXIT_USAGE};

pub use change::{cmd_change_list, cmd_change_record, ChangeQuery, NewChange};
pub use gameday::{cmd_gameday_analyze, cmd_gameday_create, cmd_gameday_run, NotPassed};
pub use gate::{cmd_gate, FailOn, Format as GateFormat, GateArgs, Retest};
pub use incident::{
    cmd_incident_import, cmd_incident_link, cmd_incident_list, cmd_incident_show,
    cmd_incident_unlink, IncidentImport,
};
pub use manual::{
    cmd_manual_attach_file, cmd_manual_attach_link, cmd_manual_create, cmd_manual_list,
    cmd_manual_plans_cancel, cmd_manual_plans_create, cmd_manual_plans_list, cmd_manual_plans_show,
    cmd_manual_show, cmd_manual_sign_off, cmd_manual_submit, cmd_manual_verify, list_filter,
    Daemon, ManualFilter,
};
pub use perf::{cmd_perf, exit_code_of, PerfArgs, PerfFailOn};
pub use recommend::{cmd_agents, cmd_recommend, AgentArgs};
pub use report::cmd_report;
pub use rollback::cmd_rollback_retry;
pub use run::{cmd_run, cmd_run_with_baseline_mode, LeftBehind, NotCompleted, NotStored};
pub use slo::{cmd_slo_check, cmd_slo_export, cmd_slo_import, cmd_slo_suggest, SloCheckFailed};
pub use store::{
    cmd_import, cmd_store_backup, cmd_store_export, cmd_store_import_legacy, cmd_store_migrate,
    cmd_store_path, cmd_store_purge, cmd_store_restore, cmd_store_stats,
};
pub use tools::{
    cmd_tools_allow_cloud, cmd_tools_allow_function, cmd_tools_allow_host,
    cmd_tools_allow_load_folder, cmd_tools_allow_name, cmd_tools_allow_plugin,
    cmd_tools_allow_secret_folder, cmd_tools_allow_step, cmd_tools_allow_target,
    cmd_tools_check_host, AllowLoadFolderOptions, AllowPluginOptions, AllowStepOptions, NameList,
};
pub use tumult_exec::ProviderExecutor;

// Re-export the extracted command surface so the crate's public API and every
// existing call site (including sibling submodules that reference `super::…`)
// resolve exactly as before.
pub use agentic::{
    cmd_agentic_list_scenario_packs, cmd_agentic_proxy, cmd_agentic_replay, cmd_agentic_run_live,
    cmd_agentic_run_scenario, cmd_agentic_smoke, cmd_agentic_trajectory,
};
pub use analyze::cmd_analyze;
pub use autopilot::{
    cmd_autopilot_export, cmd_autopilot_notify_change, cmd_autopilot_once, cmd_autopilot_respond,
    cmd_autopilot_status,
};
pub use chaosgraph::{
    cmd_chaosgraph_coverage_gaps, cmd_chaosgraph_neighbors, cmd_chaosgraph_query,
};
pub use compliance::cmd_compliance;
pub use connector::{cmd_connector_check, cmd_connector_list};
pub use dora::{
    cmd_dora_export_catalog, cmd_dora_export_oscal, cmd_dora_export_results, ResultsQuery,
};
pub use init::cmd_init;
pub use install::{cmd_tools_install, InstallOptions};
pub use mcp::{cmd_mcp_serve, ServeOptions as McpServeOptions, Transport as McpTransportKind};
pub use new::{cmd_new, cmd_templates};
pub use org::cmd_org_check;
pub use roi::{cmd_roi_export, cmd_roi_import, cmd_roi_reconcile, cmd_roi_remove};
pub use topology::{
    cmd_topology_discover_k8s, cmd_topology_import, cmd_topology_lineage, cmd_topology_list,
    cmd_topology_map, cmd_topology_recommend, cmd_topology_remove, cmd_topology_suggest,
    SuggestRange,
};
pub use trend::{cmd_export, cmd_trend};
pub use types::{
    build_load_override, parse_duration_str, parse_var_args, ComplianceFramework, ExportFormat,
    LoadOverride, LoadToolArg, ReportFormat,
};
pub use validate::{cmd_discover, cmd_validate, list_the_plugins_a_run_may_use, name_the_file};

// Crate-internal helpers referenced by sibling submodules via `super::…`.
pub(crate) use init::print_dry_run;
pub(crate) use validate::{
    check_experiment, clear_to_start, read_experiment, tool_policy, validate_path_no_symlink,
    warn_of_an_old_form,
};

#[cfg(test)]
pub(crate) use tumult_exec::native_registry;
#[cfg(test)]
pub(crate) use validate::render_discover;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use init::init_at;
#[cfg(test)]
pub(crate) use load::*;
#[cfg(test)]
pub(crate) use report::{
    generate_html_report, generate_junit_report, generated_at, step_row, ReportFrame,
};
// Names the test modules pull in via `use super::super::*`, previously provided
// by this module's private `use` aliases before the split.
#[cfg(test)]
pub(crate) use std::path::Path;
#[cfg(test)]
pub(crate) use tumult_core::types::{Experiment, Provider};
