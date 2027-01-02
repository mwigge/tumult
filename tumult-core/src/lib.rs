//! Tumult Core — Experiment engine of the resilience intelligence platform.
//!
//! This crate provides the experiment runner, data model types,
//! hypothesis evaluation, and journal output for the Tumult platform.
//!
//! # Overview
//!
//! `tumult-core` is the central crate in the Tumult workspace. It owns the
//! five-phase experiment lifecycle:
//!
//! 1. **Estimate** (Phase 0) — record the operator's predicted outcome.
//! 2. **Baseline** (Phase 1) — with a `baseline:` block, measure what is
//!    normal before the fault. The tolerances stay as written.
//! 3. **Method / During** (Phase 2) — execute chaos actions while sampling probes.
//! 4. **Post** (Phase 3) — measure recovery after actions complete.
//! 5. **Analysis** (Phase 4): compare estimate vs. actual, and record whether
//!    the run completed.
//!
//! # Key modules
//!
//! | Module | Purpose |
//! |-------------|------------------------------------------------------|
//! | [`types`] | Core data model (`Experiment`, `Journal`, `Activity`) |
//! | [`engine`] | Validation, config/secret resolution, tolerance eval |
//! | [`runner`] | Five-phase orchestration via `run_experiment` |
//! | [`controls`]| Lifecycle hooks for logging, tracing, safeguards |
//! | [`execution`]| Result helpers and rollback strategy |
//! | [`journal`] | TOON-encoded journal writer and reader |
//!
//! # Getting started
//!
//! See [how a run works](https://tumult.rs/guides/execution-flow.html) for the
//! steps of a run, what the journal records and where the data goes.

/// Regulatory compliance domain logic shared by the CLI and MCP server.
pub mod compliance;
/// Controls — lifecycle hooks for cross-cutting concerns (logging, tracing, safeguards).
pub mod controls;
/// Experiment engine — validation, config/secret resolution, tolerance evaluation.
pub mod engine;
/// What kind of environment a name stands for.
pub mod environment;
/// Method and rollback execution logic.
pub mod execution;
/// Journal writer — serializes experiment results to TOON format.
pub mod journal;
pub mod looks;
/// The known name that a mistyped one is probably meant to be.
pub mod near;
/// Journal report renderers (JSON, `JUnit` XML) shared by the CLI and MCP server.
pub mod report;
/// Experiment runner — orchestrates the five-phase execution lifecycle.
pub mod runner;
/// Service level objectives: the SLO file, its rules and its `OpenSLO` form.
pub mod slo;
pub mod spawn;
/// Where the lake of Tumult is when no setting names it.
pub mod store;
/// Bridge for driving async futures from synchronous code.
pub mod sync_bridge;
pub mod tool_policy;
pub mod toon;
/// Core data model types for Tumult experiments.
pub mod types;
