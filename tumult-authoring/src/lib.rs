//! Authoring ergonomics for Tumult.
//!
//! This crate turns "pick a fault" into "a validated, ready-to-run experiment"
//! in three cooperating pieces, all reused by both the CLI (`tumult new`,
//! `tumult templates`) and the MCP tools (`tumult_fault_catalog`,
//! `tumult_scaffold_experiment`) so there is a single source of truth:
//!
//! - [`catalog`] — a fault catalog derived live from the shipped plugins via
//!   [`tumult_plugin::discovery`], grouped into fault [`Domain`]s.
//! - [`builder`] — the experiment builder: given an action, argument values, a
//!   target, and a steady-state probe, construct a validated
//!   [`Experiment`](tumult_core::types::Experiment) and serialize it to TOON.
//! - [`templates`] — ~10 curated, parameterized starter templates covering the
//!   main domains, and the [`STARTER`] that `tumult init` writes; every one
//!   validates.
//! - [`scaffold`] — the catalog-checked scaffold orchestration shared by the
//!   REST authoring endpoint and the MCP scaffold tool (probe-kind catalog
//!   entries are rejected in both).
//! - [`script_args`] — the arguments a plugin script reads, from its text.

pub mod builder;
pub mod catalog;
pub mod scaffold;
pub mod script_args;
pub mod templates;

pub use builder::{
    build_experiment, build_experiment_toon, build_experiment_unvalidated, encode_experiment,
    rollback_action, validate_built, AuthoringError, ProbeSpec, ScaffoldRequest,
};
pub use catalog::{
    build_catalog, catalog_from_plugins, domain_for, ActionKind, CatalogAction, CatalogArg,
    CatalogDomain, CatalogPlugin, Domain, FaultCatalog,
};
pub use scaffold::{
    catalog_summary, scaffold_from_catalog, ScaffoldError, ScaffoldInput, ScaffoldOutcome,
};
pub use templates::{
    all_templates, find_template, parse_overrides, starter, starter_for, Template, TemplateParam,
    STARTER,
};
