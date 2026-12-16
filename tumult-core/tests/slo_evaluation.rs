//! How an SLO stands: attainment, error budget left and burn rates from
//! counts of good and valid events, and where a run and a histogram get
//! those counts. What a run did to an SLO, and how its outage reads
//! against the RTS 2024/1772 preset.
//!
//! The submodules are wired in with `#[path]`, as each file under `tests/`
//! is its own crate root.

#[path = "slo_evaluation/common.rs"]
mod common;

#[path = "slo_evaluation/table_tests.rs"]
mod table_tests;

#[path = "slo_evaluation/window_tests.rs"]
mod window_tests;

#[path = "slo_evaluation/event_tests.rs"]
mod event_tests;

#[path = "slo_evaluation/property_tests.rs"]
mod property_tests;

#[path = "slo_evaluation/rts_tests.rs"]
mod rts_tests;

#[path = "slo_evaluation/impact_tests.rs"]
mod impact_tests;

#[path = "slo_evaluation/advice_tests.rs"]
mod advice_tests;
