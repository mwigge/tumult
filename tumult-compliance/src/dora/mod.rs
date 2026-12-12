//! DORA coverage and maturity scores.
//!
//! Two scores are computed from the same inputs:
//!
//! - **Coverage** ([`coverage`]): per article, how much of what the
//!   requirement registry asks for is backed by fresh evidence, always
//!   reported with the share of rows that cannot be observed.
//! - **Maturity** ([`maturity`], [`rollup`]): an internal 1–5 level from
//!   five pillars, gated per level, computed per node and rolled up the
//!   organisation with the weakest critical child capping its parent.
//!
//! [`status`] turns coverage into the evidence status of each requirement
//! (designed, existing, operating). [`change`] says when a change of a
//! service asks for a re-test of its function, and [`gate`] lists the
//! re-tests still open for the risk list and the CI gate. [`incident`]
//! reads the imported incidents for the incident rows and the loop
//! closure. Every tunable number lives in [`params::HouseParams`]: those
//! are house choices, not regulation.

pub mod catalogue;
pub mod change;
pub mod coverage;
pub mod export;
pub mod gate;
pub mod incident;
pub mod loader;
pub mod maturity;
pub mod model;
#[cfg(test)]
mod no_evidence;
pub mod oscal_catalog;
pub mod oscal_results;
pub mod params;
pub mod register;
pub mod report;
pub mod roi;
pub mod rollup;
pub mod slo;
pub mod status;
pub mod test_types;
#[cfg(test)]
mod worked;
pub mod year;

pub use params::HouseParams;
