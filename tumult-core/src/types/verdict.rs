//! What the way a run ended says about the system it tested, read from the
//! journal of the run, and the pass rate of many runs.
//!
//! The lake reads stored runs by the same rule (`tumult_lake::run_verdict`).
//! A test of `tumult-cli` holds the two to one answer for the same runs.

use super::ExperimentStatus;

/// What the way a run ended says about the system it tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunVerdict {
    /// The run completed: the hypothesis held.
    Pass,
    /// The run deviated, failed or was halted.
    Fail,
    /// The run was aborted before its method or interrupted: it proves
    /// nothing either way, so it is neither a pass nor a failure and is
    /// left out of counts and rates.
    NoEvidence,
}

impl ExperimentStatus {
    /// The verdict of a run that ended with this status.
    #[must_use]
    pub const fn verdict(&self) -> RunVerdict {
        match self {
            Self::Completed => RunVerdict::Pass,
            Self::Deviated | Self::Failed | Self::Halted => RunVerdict::Fail,
            Self::Aborted | Self::Interrupted => RunVerdict::NoEvidence,
        }
    }
}

/// How many runs passed, failed or prove nothing, by their verdict.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunTally {
    /// The runs that passed.
    pub passed: usize,
    /// The runs that failed.
    pub failed: usize,
    /// The runs that prove nothing: aborted or interrupted.
    pub no_evidence: usize,
}

impl RunTally {
    /// Counts one more run, with the verdict `verdict`.
    pub fn add(&mut self, verdict: RunVerdict) {
        match verdict {
            RunVerdict::Pass => self.passed += 1,
            RunVerdict::Fail => self.failed += 1,
            RunVerdict::NoEvidence => self.no_evidence += 1,
        }
    }

    /// The share of the runs that passed among the runs that passed or
    /// failed. A run that proves nothing is in neither part. `None` when no
    /// run passed or failed: there is no rate, not a rate of 0.
    #[must_use]
    pub fn pass_rate(&self) -> Option<f64> {
        let judged = self.passed + self.failed;
        if judged == 0 {
            return None;
        }
        #[allow(clippy::cast_precision_loss)]
        Some(self.passed as f64 / judged as f64)
    }
}

impl FromIterator<RunVerdict> for RunTally {
    fn from_iter<I: IntoIterator<Item = RunVerdict>>(verdicts: I) -> Self {
        let mut tally = Self::default();
        for verdict in verdicts {
            tally.add(verdict);
        }
        tally
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_completed_run_passes_and_a_deviated_failed_or_halted_run_fails() {
        assert_eq!(ExperimentStatus::Completed.verdict(), RunVerdict::Pass);
        assert_eq!(ExperimentStatus::Deviated.verdict(), RunVerdict::Fail);
        assert_eq!(ExperimentStatus::Failed.verdict(), RunVerdict::Fail);
        assert_eq!(ExperimentStatus::Halted.verdict(), RunVerdict::Fail);
    }

    #[test]
    fn an_aborted_or_interrupted_run_proves_nothing() {
        assert_eq!(ExperimentStatus::Aborted.verdict(), RunVerdict::NoEvidence);
        assert_eq!(
            ExperimentStatus::Interrupted.verdict(),
            RunVerdict::NoEvidence
        );
    }

    #[test]
    fn the_pass_rate_is_the_runs_that_passed_among_the_runs_that_passed_or_failed() {
        let tally: RunTally = [
            RunVerdict::Pass,
            RunVerdict::Fail,
            RunVerdict::Fail,
            RunVerdict::Pass,
            RunVerdict::Pass,
            RunVerdict::NoEvidence,
        ]
        .into_iter()
        .collect();

        assert_eq!(
            tally,
            RunTally {
                passed: 3,
                failed: 2,
                no_evidence: 1,
            }
        );
        assert_eq!(tally.pass_rate(), Some(0.6));
    }

    #[test]
    fn runs_that_prove_nothing_give_no_pass_rate() {
        let nothing_judged: RunTally = [RunVerdict::NoEvidence, RunVerdict::NoEvidence]
            .into_iter()
            .collect();

        assert_eq!(nothing_judged.no_evidence, 2);
        assert_eq!(nothing_judged.pass_rate(), None);
        assert_eq!(RunTally::default().pass_rate(), None);
    }

    #[test]
    fn a_tally_of_failures_only_has_a_pass_rate_of_0() {
        let failed: RunTally = [RunVerdict::Fail].into_iter().collect();

        assert_eq!(failed.pass_rate(), Some(0.0));
    }
}
