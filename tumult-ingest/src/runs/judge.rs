//! What the daemon would say to a plan, before a run of it is asked for.
//! It makes the checks a run gets when it starts, with the same code, and
//! only reads: no run row, no private copy of a plugin, no step.

use std::collections::HashMap;

use tumult_core::types::Experiment;

use super::binding::Tools;
use super::worker::check_stored;
use super::RunQueue;

/// One reason why the daemon would not run a plan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Refusal {
    /// The name of the rule, such as `tool.process_not_listed`.
    pub rule: String,
    /// The reason in words. It names the steps as the experiment is
    /// written and holds no value of the host.
    pub reason: String,
}

impl Refusal {
    /// The refusal of `rule`, for `reason`.
    #[must_use]
    pub fn new(rule: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            rule: rule.into(),
            reason: reason.into(),
        }
    }
}

/// The rule of a definition that fails the checks of `tumult validate`.
pub const RULE_DEFINITION: &str = "definition";

impl RunQueue {
    /// Every refusal a run of `definition_toon` with the values `vars` would
    /// get when it starts, and the tools it uses. `filled` is the plan with
    /// its values, and `written` the one the texts name steps as.
    #[must_use]
    pub fn judge_plan(
        &self,
        definition_toon: &str,
        vars: &HashMap<String, String>,
        written: &Experiment,
        filled: &Experiment,
    ) -> (Vec<Refusal>, Tools) {
        let mut refusals: Vec<Refusal> = check_stored(&self.shared, definition_toon, vars)
            .err()
            .map(|reason| Refusal::new(RULE_DEFINITION, reason))
            .into_iter()
            .collect();
        let executor = (self.shared.factory)(HashMap::new());
        for refusal in executor.refusals_of(filled) {
            for (rule, reason) in refusal.lines_in(written) {
                // A policy that was not taken fails the first check too.
                if refusals.iter().all(|known| known.reason != reason) {
                    refusals.push(Refusal::new(rule, reason));
                }
            }
        }
        // Tools that can not be known are refused above.
        let tools = executor.tools_of(filled).unwrap_or_default();
        (refusals, tools)
    }
}
