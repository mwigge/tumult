//! What kind of environment a name stands for. The risk tiers of a run and
//! the `install_in` list of the tool policy read it with the same rule.

/// What a name says of an environment: see [`env_class`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvClass {
    Production,
    Staging,
    Other,
}

const PRODUCTION_WORDS: [&str; 4] = ["prod", "production", "prd", "live"];
const STAGING_WORDS: [&str; 5] = ["staging", "stage", "stg", "preprod", "uat"];

/// The class of the environment `env`, by the parts of its name: what is
/// between `-`, `_`, `.` and spaces, in any case, each with an optional
/// number at its end.
///
/// - A part that is a production word makes it production: `prod`,
///   `eu-prod`, `prod1`. After the part `pre` it is staging, `pre-prod`,
///   and after `non` it says nothing, `non-prod`.
/// - Else a part that is a staging word makes it staging: `eu-staging`.
/// - Production wins: `staging-prod` is production.
///
/// A word inside a part is none: `devprod` and `nonprod` are other.
/// Deterministic; documented in ADR-013.
#[must_use]
pub fn env_class(env: &str) -> EnvClass {
    let env = env.to_lowercase();
    let mut class = EnvClass::Other;
    let mut before = "";
    for part in env
        .split(['-', '_', '.', ' '])
        .filter(|part| !part.is_empty())
    {
        let word = part.trim_end_matches(|c: char| c.is_ascii_digit());
        match before {
            _ if STAGING_WORDS.contains(&word) => class = EnvClass::Staging,
            _ if !PRODUCTION_WORDS.contains(&word) => {}
            "pre" => class = EnvClass::Staging,
            "non" => {}
            _ => return EnvClass::Production,
        }
        before = part;
    }
    class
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

    /// The table of the page on approvals: each name and its class.
    #[test]
    fn a_name_is_classed_by_its_parts() {
        for (class, names) in [
            (
                EnvClass::Production,
                &[
                    "prod",
                    "PROD-eu",
                    "production_2",
                    "live.eu-west",
                    " prod ",
                    "eu-prod",
                    "prd",
                    "prod1",
                    "eu.live2",
                    "shop prod",
                    "staging-prod",
                    "prod-pre",
                    "pre-prod-live",
                    "non-prod-prod",
                    "eu--prod",
                    "PRD_7",
                ][..],
            ),
            (
                EnvClass::Staging,
                &[
                    "staging",
                    "STAGE-1",
                    "stg",
                    "uat.eu",
                    "pre-prod",
                    "eu-pre-prod1",
                    "preprod",
                    "pre prod",
                    "pre_production",
                    "eu-staging",
                    "staging2",
                    "non-prod-uat",
                ],
            ),
            (
                EnvClass::Other,
                &[
                    "dev",
                    "devprod",
                    "prodly",
                    "",
                    "nonprod",
                    "non-prod",
                    "non-live-1",
                    "product",
                    "pre",
                    "1",
                    "-",
                    "prod1a",
                    "delivery",
                ],
            ),
        ] {
            for name in names {
                assert_eq!(env_class(name), class, "{name:?}");
            }
        }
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
