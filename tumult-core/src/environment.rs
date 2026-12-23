//! What kind of environment a name stands for. The risk tiers of a run and
//! the `install_in` list of the tool policy read it with the same rule.

/// Environment classes, matched case-insensitively on the env name: an
/// exact class word, or a class word followed by a separator (`-`, `_`,
/// `.`), so `prod`, `prod-eu`, `production_2` are production and `devprod`
/// is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvClass {
    Production,
    Staging,
    Other,
}

const PRODUCTION_WORDS: [&str; 3] = ["prod", "production", "live"];
const STAGING_WORDS: [&str; 6] = ["staging", "stage", "stg", "preprod", "pre-prod", "uat"];

fn matches_class_word(env: &str, word: &str) -> bool {
    env == word
        || env.strip_prefix(word).is_some_and(|rest| {
            rest.starts_with('-') || rest.starts_with('_') || rest.starts_with('.')
        })
}

/// Classify a target-environment name. Deterministic; documented in ADR-013.
#[must_use]
pub fn env_class(env: &str) -> EnvClass {
    let env = env.trim().to_lowercase();
    if PRODUCTION_WORDS.iter().any(|w| matches_class_word(&env, w)) {
        return EnvClass::Production;
    }
    if STAGING_WORDS.iter().any(|w| matches_class_word(&env, w)) {
        return EnvClass::Staging;
    }
    EnvClass::Other
}

/// The variable in which the operator says which environment a Tumult runs
/// in.
pub const ENVIRONMENT_VARIABLE: &str = "TUMULT_ENVIRONMENT";

/// The environment the operator gave this process, when it gave one.
#[must_use]
pub fn of_this_process() -> Option<String> {
    let name = std::env::var(ENVIRONMENT_VARIABLE).ok()?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_classification_is_exact_or_separator_prefixed() {
        assert_eq!(env_class("prod"), EnvClass::Production);
        assert_eq!(env_class("PROD-eu"), EnvClass::Production);
        assert_eq!(env_class("production_2"), EnvClass::Production);
        assert_eq!(env_class("live.eu-west"), EnvClass::Production);
        assert_eq!(env_class("staging"), EnvClass::Staging);
        assert_eq!(env_class("STAGE-1"), EnvClass::Staging);
        assert_eq!(env_class("pre-prod"), EnvClass::Staging);
        assert_eq!(env_class("uat.eu"), EnvClass::Staging);
        assert_eq!(env_class("dev"), EnvClass::Other);
        assert_eq!(env_class("devprod"), EnvClass::Other); // no separator
        assert_eq!(env_class("prodly"), EnvClass::Other);
        assert_eq!(env_class(" prod "), EnvClass::Production); // trimmed
        assert_eq!(env_class(""), EnvClass::Other);
    }

    #[test]
    fn the_environment_of_the_process_is_the_name_the_operator_gave_it() {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove(ENVIRONMENT_VARIABLE);
        assert_eq!(of_this_process(), None);
        env.set(ENVIRONMENT_VARIABLE, "  ");
        assert_eq!(of_this_process(), None);
        env.set(ENVIRONMENT_VARIABLE, " lab ");
        assert_eq!(of_this_process().as_deref(), Some("lab"));
    }
}
