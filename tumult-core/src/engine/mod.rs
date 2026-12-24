//! Experiment engine — orchestrates the five-phase execution lifecycle.

mod check;
mod config;
pub(crate) mod duplicate_keys;
mod error;
mod parse_words;
mod sources;
mod template;
mod tolerance;
mod validation;

pub use check::{check_definition, check_gameday};
pub use config::{
    build_config_env, build_secret_env, flatten_secrets, resolve_config, resolve_secrets,
};
pub use error::{EngineError, FilledDetail};
pub use sources::{
    host_read_of, read_sources, RefusedSource, Sources, SourcesError, SourcesRefusal, ValueName,
};
pub use template::{
    apply_template_vars, apply_vars, fill_in, is_a_plain_name, is_a_var_name, is_filled,
    parse_experiment, parse_for_recovery, validate_filled, validate_placeholders,
};
pub(crate) use tolerance::reading;
pub use tolerance::{conclude, determine_status, evaluate_tolerance, Conclusion, RunFacts};
pub use validation::{validate_experiment, validate_gameday_requirements, validate_regulatory};
