//! Public analytics data types returned and accepted by [`AnalyticsStore`].
//!
//! [`AnalyticsStore`]: super::AnalyticsStore

// Re-exported from the lightweight `backend` module (where it now lives, so
// backends like `tumult-clickhouse` can use it without the DuckDB pipeline).
// Kept at this path for backwards compatibility.
pub use crate::backend::StoreStats;

/// How the runs of a store ended, counted by their verdict
/// ([`crate::run_verdict`]), and their pass rate
/// ([`crate::run_pass_rate_sql`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunTally {
    /// The runs that passed.
    pub passed: usize,
    /// The runs that failed.
    pub failed: usize,
    /// The runs that prove nothing: aborted or interrupted.
    pub no_evidence: usize,
    /// The share of the runs that passed among the runs that passed or
    /// failed. `None` when no run passed or failed.
    pub pass_rate: Option<f64>,
}

impl std::fmt::Display for RunTally {
    /// The pass rate in whole percent, rounded as the web rounds it, then
    /// the counts: `50% (1 passed, 1 failed, 2 with no evidence)`. `none`
    /// in place of the percent when no run passed or failed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.pass_rate {
            Some(rate) => write!(f, "{}%", (rate * 100.0).round())?,
            None => f.write_str("none")?,
        }
        write!(
            f,
            " ({} passed, {} failed, {} with no evidence)",
            self.passed, self.failed, self.no_evidence
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgenticRunAnalytics {
    pub run_id: String,
    pub experiment_id: String,
    pub target_type: String,
    pub scenario: String,
    pub resilience_score: f64,
    pub trace_id: Option<String>,
    pub replay_id: Option<String>,
    pub contracts: Vec<AgenticContractAnalytics>,
    pub faults: Vec<AgenticFaultAnalytics>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgenticContractAnalytics {
    pub contract_type: String,
    pub scenario: String,
    pub passed: bool,
    pub reason: Option<String>,
    pub severity: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgenticFaultAnalytics {
    pub fault_type: String,
    pub scenario: String,
    pub applied: bool,
}
