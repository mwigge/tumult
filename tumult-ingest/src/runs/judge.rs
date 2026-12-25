//! What the daemon would say to a plan, before a run of it is asked for.
//! It makes the checks a run gets when it starts, with the same code, and
//! only reads: no run row, no private copy of a plugin, no step.

use std::collections::HashMap;

use tumult_core::types::Experiment;

use super::binding::Tools;
use super::queue::prepare_run;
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

    /// The reasons of `refusals`, one a line.
    #[must_use]
    pub fn all_in_words(refusals: &[Self]) -> String {
        let reasons: Vec<&str> = refusals.iter().map(|r| r.reason.as_str()).collect();
        reasons.join("\n")
    }
}

/// The error of a preparation for a caller: a refusal of the values of the
/// host is made of fixed words and names, any other may quote a value.
pub(super) fn safe_error(error: String) -> String {
    if error.starts_with("sources:") {
        return error;
    }
    "the plan of this run can not be resolved any more".into()
}

/// The rule of a definition that fails the checks of `tumult validate`.
pub const RULE_DEFINITION: &str = "definition";

impl RunQueue {
    /// Every refusal a run of `definition_toon` with the values `vars` would
    /// get when it starts, and the tools it uses: none for a plan that is
    /// refused. `filled` is the plan with its values, and `written` the one
    /// the texts name steps as. `env` is the environment of the run, or
    /// `None` when none is named yet.
    #[must_use]
    pub fn judge_plan(
        &self,
        definition_toon: &str,
        vars: &HashMap<String, String>,
        written: &Experiment,
        filled: &Experiment,
        env: Option<&str>,
    ) -> (Vec<Refusal>, Tools) {
        let mut refusals: Vec<Refusal> = check_stored(&self.shared, definition_toon, vars)
            .err()
            .map(|reason| Refusal::new(RULE_DEFINITION, reason))
            .into_iter()
            .collect();
        let executor = self.shared.executor_in(env);
        for refusal in executor.refusals_of(filled) {
            for (rule, reason) in refusal.lines_in(written) {
                // A policy that was not taken fails the first check too.
                if refusals.iter().all(|known| known.reason != reason) {
                    refusals.push(Refusal::new(rule, reason));
                }
            }
        }
        if !refusals.is_empty() {
            return (self.for_this_server(refusals), Tools::new());
        }
        // Tools that can not be known are refused above.
        let tools = executor.tools_of(filled).unwrap_or_default();
        (refusals, tools)
    }

    /// `refusals` with the tool policy file of this server in the commands
    /// of the admin. A policy that can not be read has no command.
    fn for_this_server(&self, refusals: Vec<Refusal>) -> Vec<Refusal> {
        let Ok(policy) = (self.shared.sources)() else {
            return refusals;
        };
        let (rules, reasons): (Vec<String>, Vec<String>) = refusals
            .into_iter()
            .map(|refusal| (refusal.rule, refusal.reason))
            .unzip();
        rules
            .into_iter()
            .zip(tumult_core::tool_policy::for_the_service(reasons, &policy))
            .map(|(rule, reason)| Refusal { rule, reason })
            .collect()
    }

    /// Each step of the plan `filled` that a run in `env` starts under an
    /// entry of the operator, one line each, with the step named as
    /// `written` names it: none for a plan that is refused.
    #[must_use]
    pub fn operator_steps(
        &self,
        written: &Experiment,
        filled: &Experiment,
        env: &str,
    ) -> Vec<String> {
        let steps = self.shared.executor_in(Some(env)).admin_steps_of(filled);
        steps
            .iter()
            .map(|step| step.public_line_in(written))
            .collect()
    }

    /// Judge the stored definition `definition_toon` as a run of it with the
    /// values `vars` would be when it starts: filled in, its steps judged
    /// and its programs looked for. A campaign asks it for each of its
    /// experiments before the first one starts.
    ///
    /// # Errors
    /// Returns every reason, in words that hold no value of the host.
    pub(crate) fn judge_stored(
        &self,
        definition_toon: &str,
        vars: &HashMap<String, String>,
        env: Option<&str>,
    ) -> Result<(), String> {
        check_stored(&self.shared, definition_toon, vars)?;
        let (written, filled) = self.written_and_filled(definition_toon, vars)?;
        let (refusals, _) = self.judge_plan(definition_toon, vars, &written, &filled, env);
        if refusals.is_empty() {
            return Ok(());
        }
        Err(Refusal::all_in_words(&refusals))
    }

    /// The definition as written, and filled in with `vars` and the values
    /// of the host. The error holds no value.
    fn written_and_filled(
        &self,
        definition_toon: &str,
        vars: &HashMap<String, String>,
    ) -> Result<(Experiment, Experiment), String> {
        let written = tumult_core::engine::parse_experiment(definition_toon)
            .map_err(|_| "the definition can not be read".to_string())?;
        let (filled, _) =
            prepare_run(definition_toon, vars, &self.shared.sources).map_err(safe_error)?;
        Ok((written, filled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_of_a_preparation_is_kept_only_when_it_holds_no_value() {
        let refused = "sources: the variable REGION is not listed".to_string();
        assert_eq!(safe_error(refused.clone()), refused);

        let told = safe_error("template: the port is s3cret-value".into());

        assert_eq!(told, "the plan of this run can not be resolved any more");
    }
}
