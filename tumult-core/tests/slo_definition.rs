//! The SLO definition: the file a team writes once, the rules it must keep,
//! and its `OpenSLO` form.
//!
//! The submodules are wired in with `#[path]`, as each file under `tests/`
//! is its own crate root.

#[path = "slo_definition/common.rs"]
mod common;

#[path = "slo_definition/yaml_tests.rs"]
mod yaml_tests;

#[path = "slo_definition/openslo_tests.rs"]
mod openslo_tests;

#[path = "slo_definition/property_tests.rs"]
mod property_tests;

#[path = "slo_definition/policy_tests.rs"]
mod policy_tests;
