// Imported from kronika. Pedantic lints are scoped to tumult-native
// crates; this file predates the pedantic gate (see crate lib.rs).
#![allow(clippy::pedantic)]

//! End-to-end tests for the query API: a seeded store served on an ephemeral
//! port, every endpoint exercised over HTTP.

#[cfg(unix)]
mod agent_policy;
mod alert_examples;
mod alert_suggestions;
mod alerts;
mod approval_binding;
mod approval_hints;
#[cfg(unix)]
mod approval_review;
mod approval_ways_out;
mod ask_llm;
mod auth_approvals;
mod authoring;
mod bindings;
mod blast_radius;
mod bound_values;
mod changes;
mod common;
mod compliance_score;
mod connectors;
mod demo_sign_in;
mod dora;
mod dora_export;
mod dora_test_types;
mod dr;
mod dr_lab_evidence;
mod dr_reports;
mod drafts;
#[cfg(unix)]
mod dry_run;
mod endpoints;
mod entities;
mod error_shape;
mod events;
mod events_list;
mod evidence;
mod evidence_status;
mod expected;
mod experiments_list;
mod faults;
mod forecast;
mod gamedays;
mod gate;
mod incident_causes;
mod incidents;
mod install_programs;
mod journal_only;
mod kept_lake;
mod lab_evidence;
mod lab_slo_traffic;
mod layers;
mod logs_list;
mod looks;
mod manual;
mod manual_dora;
mod manual_files;
mod manual_plans;
mod manual_signoffs;
mod mcp_tokens;
mod metrics_query;
mod odd_behaviour;
mod old_journals;
mod one_approver;
mod operator_steps;
mod org;
mod overview_answers;
mod own_run;
mod perf;
mod query;
#[cfg(unix)]
mod real_runs;
mod reconciliation;
mod recovery;
mod reports;
mod reports_page;
mod request_keys;
mod resilience_lab_evidence;
mod retest;
mod risks;
mod roi;
mod run_impact;
mod runnable;
mod runs;
mod runs_list;
mod schedules;
mod scoped_telemetry;
mod scopes;
mod secret_reads;
mod server_sources;
mod service_numbers;
mod short_ranges;
mod slo_freeze_approvals;
mod slo_runs;
mod slo_suggest;
mod slo_tests;
mod slos;
mod starmap;
mod starmap_entities;
mod starmap_layers;
mod testing_year;
mod tool_incident_causes;
mod tool_incidents;
mod topology_import;
mod topology_sources;
mod topology_suggest;
mod traces_list;
mod webhooks;
