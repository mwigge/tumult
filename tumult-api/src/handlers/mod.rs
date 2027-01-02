//! HTTP handlers for the read-only query API, one module per domain.

pub(crate) mod alerts;
pub(crate) mod changes;
pub mod conformance;
pub(crate) mod connectors;
pub mod dora;
pub mod dr;
pub mod entities;
pub(crate) mod evidence;
pub mod experiments;
pub mod gate;
pub mod incidents;
pub mod layers;
pub mod logs;
pub(crate) mod looks;
pub mod metrics;
pub(crate) mod org;
pub mod overview;
pub mod perf;
pub mod recommend;
pub(crate) mod reconcile;
pub mod reports;
pub(crate) mod retest;
pub mod risks;
pub(crate) mod roi;
pub(crate) mod slo;
pub(crate) mod slo_runs;
pub(crate) mod slos;
pub mod starmap;
pub(crate) mod starmap_cache;
pub(crate) mod starmap_dependants;
pub mod topology;
pub mod traces;

/// The statements of the handlers, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    [
        conformance::sql_corpus(),
        dr::sql_corpus(),
        entities::sql_corpus(),
        evidence::sql_corpus(),
        experiments::sql_corpus(),
        layers::sql_corpus(),
        logs::sql_corpus(),
        looks::sql_corpus(),
        metrics::sql_corpus(),
        overview::sql_corpus(),
        perf::sql_corpus(),
        recommend::sql_corpus(),
        risks::sql_corpus(),
        slo_runs::sql_corpus(),
        starmap::sql_corpus(),
        topology::sql_corpus(),
        traces::sql_corpus(),
    ]
    .concat()
}
