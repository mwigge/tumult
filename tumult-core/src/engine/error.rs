//! Error type produced by the experiment engine.

use thiserror::Error;

/// Errors produced while validating or preparing an experiment for execution.
#[derive(Error, Debug)]
pub enum EngineError {
    /// The experiment's method section contains no steps.
    #[error("the experiment has no steps. Add at least one step under method")]
    EmptyMethod,
    /// A configuration key references an environment variable that is not set.
    #[error(
        "the experiment reads the environment variable {env_key} for the configuration value \
         '{key}', and it is not set. Set it first: export {env_key}=<value>"
    )]
    ConfigResolutionFailed { key: String, env_key: String },
    /// A secret references an environment variable that is not set.
    #[error(
        "the experiment reads the environment variable {env_key} for the secret '{group}.{key}', \
         and it is not set. Set it first, in the shell you run Tumult in"
    )]
    SecretResolutionFailed {
        group: String,
        key: String,
        env_key: String,
    },
    /// A secret references a file that does not exist.
    #[error("the experiment reads the file '{path}' for the secret '{group}.{key}', and there is no such \
         file. Make the file, or correct its path")]
    SecretFileNotFound {
        group: String,
        key: String,
        path: String,
    },
    /// The experiment file could not be parsed.
    #[error("{0}")]
    ParseError(String),
    /// A tolerance regex pattern failed to compile.
    #[error(
        "the tolerance of '{activity}' is not a regular expression that can be read: \
         {pattern}. Correct its pattern"
    )]
    InvalidRegex { activity: String, pattern: String },
    /// A step that acts says where it looks from.
    #[error(
        "the step '{activity}' has a layer, and it is an action. A layer says where a check looks \
         from, and an action does not look. Take the line `layer:` away, or write \
         `activity_type: probe` when the step only reads"
    )]
    LayerOnAnAction { activity: String },
    /// A range tolerance has a lower bound greater than its upper bound.
    #[error(
        "the tolerance of '{activity}' starts at {from} and ends at {to}. Its from must not be \
         larger than its to"
    )]
    InvalidToleranceBounds {
        activity: String,
        from: f64,
        to: f64,
    },
    /// A steady-state hypothesis declares no probes.
    #[error(
        "the steady-state hypothesis '{title}' checks nothing. Add at least one probe under its \
         probes, or remove the hypothesis"
    )]
    EmptyHypothesisProbes { title: String },
    /// The experiment declares a schema version this engine does not support.
    #[error("the experiment has the version '{version}', and this Tumult reads only v1. Write: version: v1")]
    UnsupportedVersion { version: String },
    /// A guard probe has no tolerance; the tolerance defines the safe
    /// condition whose breach halts the experiment.
    #[error(
        "guard '{guard}' has no tolerance; a guard's tolerance defines the safe \
         condition (breach ⇒ halt)"
    )]
    GuardMissingTolerance { guard: String },
    /// A guard's `min_breaches` is 0; it must be at least 1.
    #[error("guard '{guard}' has min_breaches = 0; it must be at least 1")]
    GuardInvalidMinBreaches { guard: String },
    /// A guard's `back_within_s` is no time, or nothing takes the target down.
    #[error(
        "guard '{guard}' has a back_within_s that cannot hold: {reason}. It is the longest \
         outage that the first step of the method plans, in seconds. Leave it out when no \
         outage is planned"
    )]
    GuardInvalidBackWithin { guard: String, reason: &'static str },
    /// `max_concurrent_faults` was set to 0, which would block every
    /// background activity forever.
    #[error(
        "max_concurrent_faults must be at least 1 when set (0 would block every \
         background activity forever)"
    )]
    InvalidMaxConcurrentFaults,
    /// Two objectives share an id.
    #[error("nfr objective id '{id}' is declared more than once")]
    NfrDuplicateId { id: String },
    /// An objective is malformed (empty id/metric, non-finite threshold,
    /// non-positive window).
    #[error("nfr objective '{id}' is invalid: {reason}")]
    NfrInvalid { id: String, reason: String },
    /// `rto_target_s` / `rpo_target_s` must be finite and positive.
    #[error("{field} must be a finite, positive number of seconds")]
    InvalidRecoveryTarget { field: String },
    /// A `dr` experiment declares no recovery time objective.
    #[error(
        "a test of kind dr needs its target: the longest time the system may be down. Add a line \
         rto_target_s, in seconds, beside kind, such as rto_target_s: 30"
    )]
    DrRequiresRto,
    /// The declared `target.version` is outside the bounds (see `reason`).
    #[error("target.version is invalid: {reason}")]
    TargetVersionInvalid { reason: String },
    /// The `recovery` block asks for a window the post phase cannot watch
    /// (see `reason`).
    #[error("recovery is invalid: {reason}")]
    RecoveryInvalid { reason: String },
    /// The load profile cannot be turned into a plan (see `reason`).
    #[error("load profile is invalid: {reason}")]
    LoadProfileInvalid { reason: String },
    /// The filled experiment is not valid. The words are fixed: the
    /// reason can hold a value that was filled in, so it is kept for the
    /// user of the CLI and the log of a service, see
    /// [`EngineError::with_values`].
    #[error("the experiment, its values filled in, is not valid; the log of the service says why")]
    FilledIn { detail: FilledDetail },
    /// The experiment template references variables that were never defined.
    #[error("experiment template references undefined variables: {names}")]
    UndefinedVars { names: String },
    /// A `${...}` placeholder of the file has nothing that fills it: no
    /// `--var` and no declared configuration or secrets entry.
    #[error(
        "nothing gives a value to {names}. Give a ${{name}} its value with --var name=value. A \
         ${{config.name}} or a ${{secrets.group.key}} needs an entry under configuration or \
         secrets in the file"
    )]
    PlaceholderUndefined { names: String },
    /// A script provider reference is invalid (see `reason`).
    #[error("'{activity}' names its script tool in a way that cannot be read: {reason}")]
    InvalidScriptProvider { activity: String, reason: String },
    /// A number of seconds the runner waits on (a timeout, a pause, the
    /// duration of a flat load) is negative, not a number, infinite, or
    /// longer than a duration can hold. `owner` names the step.
    #[error(
        "the {field} of {owner} is {value}, and it must be a number of seconds from 0 up to 2^64"
    )]
    InvalidSeconds {
        owner: String,
        field: String,
        value: f64,
    },
    /// The timeout of a script step is longer than
    /// [`crate::types::MAX_SCRIPT_TIMEOUT_S`].
    #[error("the timeout_s of {owner} is {value}, and a script step runs at most {max} seconds")]
    ScriptTimeoutTooLong { owner: String, max: f64, value: f64 },
    /// A requirement of the regulatory block names a DORA requirement the
    /// registry does not know.
    #[error("regulatory requirement: {0}")]
    UnknownRequirement(crate::compliance::UnknownRequirement),
    /// A scenario of the regulatory block is not a plan scenario of
    /// RTS 2024/1774.
    #[error("regulatory scenario: {0}")]
    UnknownScenario(crate::compliance::UnknownScenario),
    /// A `compliance_maps` id of a game day experiment names a DORA
    /// requirement the registry does not know.
    #[error("experiment {path}: compliance_maps: {source}")]
    UnknownComplianceMap {
        path: String,
        source: crate::compliance::UnknownRequirement,
    },
    /// The regulatory block is malformed (see `reason`).
    #[error("regulatory.{reason}")]
    RegulatoryInvalid { reason: String },
}

/// Why a filled experiment is not valid. Its text can hold a value that
/// was filled in, so `Debug` does not show it.
pub struct FilledDetail(pub Box<EngineError>);

impl std::fmt::Debug for FilledDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FilledDetail(..)")
    }
}

impl EngineError {
    /// The error of a filled experiment wrapped, so its text says only
    /// that the filled experiment is not valid.
    #[must_use]
    pub fn filled_in(error: Self) -> Self {
        Self::FilledIn {
            detail: FilledDetail(Box::new(error)),
        }
    }

    /// The full text, with any value that was filled in: for the user of
    /// the CLI, who owns its values, and the log of a service. Never for a
    /// remote caller.
    #[must_use]
    pub fn with_values(&self) -> String {
        match self {
            Self::FilledIn { detail } => format!(
                "the experiment, its values filled in, is not valid: {}",
                detail.0.with_values()
            ),
            other => other.to_string(),
        }
    }
}

#[cfg(test)]
mod filled_tests {
    use super::*;

    #[test]
    fn the_debug_of_a_filled_error_shows_no_value() {
        let error = EngineError::filled_in(EngineError::UndefinedVars {
            names: "Q7J9".into(),
        });
        let debug = format!("{error:?}");
        assert!(!debug.contains("Q7J9"), "{debug}");
        assert!(debug.contains("FilledDetail(..)"), "{debug}");
    }
}
