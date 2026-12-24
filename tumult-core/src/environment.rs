//! What kind of environment a name stands for. The risk tiers of a run and
//! the `install_in` list of the tool policy read it with `env_class`. Who
//! may approve a run asks `says_production`, which is stricter: a doubt
//! asks for another person.
//!
//! The operator lists the names that Tumult can not know to be production
//! in `PRODUCTION_VARIABLE`. Both rules read that list.

/// What a name says of an environment: see `env_class`.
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
/// A word inside a part is none: `devprod` and `nonprod` are other. A name
/// in the list of the operator ([`production_names`]) is production, and so
/// is every name when that list can not be read. Documented in ADR-013.
#[must_use]
pub fn env_class(env: &str) -> EnvClass {
    if is_listed(env, &production_names()) {
        return EnvClass::Production;
    }
    class_by_words(env)
}

/// The class of `env` by the words Tumult knows.
fn class_by_words(env: &str) -> EnvClass {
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

/// Whether the name `env` may stand for production, for the one who wants to
/// approve a run they asked for: [`env_class`] says so, or a part of the name
/// holds a production word, as in `devprod`, `prodeu` and `delivery`. A part
/// after `non` or `pre` does not count, nor does a part such as `nonprod` or
/// `preprod`. No name at all counts as production. A name without such a
/// word, `customer-a`, does not, unless the operator lists it.
#[must_use]
pub fn says_production(env: &str) -> bool {
    if env.trim().is_empty() || env_class(env) == EnvClass::Production {
        return true;
    }
    let env = env.to_lowercase();
    let mut before = "";
    for part in env
        .split(['-', '_', '.', ' '])
        .filter(|part| !part.is_empty())
    {
        let negated = matches!(before, "non" | "pre") || is_negated(part);
        if !negated && PRODUCTION_WORDS.iter().any(|word| part.contains(word)) {
            return true;
        }
        before = part;
    }
    false
}

/// Whether `part` is `non` or `pre` and a production word, as `nonprod2`.
fn is_negated(part: &str) -> bool {
    let word = part.trim_end_matches(|c: char| c.is_ascii_digit());
    word.strip_prefix("non")
        .or_else(|| word.strip_prefix("pre"))
        .is_some_and(|rest| PRODUCTION_WORDS.contains(&rest))
}

/// The words that say that an environment is a place for tests.
const TEST_WORDS: [&str; 23] = [
    "dev",
    "develop",
    "development",
    "test",
    "tests",
    "testing",
    "demo",
    "demos",
    "lab",
    "labs",
    "staging",
    "stage",
    "stg",
    "uat",
    "qa",
    "local",
    "localhost",
    "sandbox",
    "sbx",
    "ci",
    "integration",
    "training",
    "playground",
];

/// Whether the name `env` does not say if it is production: it has neither
/// a production word nor a word for a test place, and the operator does not
/// list it. A production word after `non` or `pre` says that it is a test
/// place, as in `non-prod`. Such a name counts as not production, so an operator is told.
#[must_use]
pub fn is_not_clear(env: &str) -> bool {
    let env_words = env.to_lowercase();
    let mut before = "";
    for part in env_words.split(['-', '_', '.', ' ']) {
        let word = part.trim_end_matches(|c: char| c.is_ascii_digit());
        // `non` and `pre` say nothing on their own, as in `non-eu`.
        let negated = matches!(before, "non" | "pre") && PRODUCTION_WORDS.contains(&word);
        if negated || is_negated(part) || TEST_WORDS.contains(&word) {
            return false;
        }
        before = part;
    }
    !says_production(env)
}

/// What an operator is told of a name that [`is_not_clear`].
#[must_use]
pub fn not_clear_in_words(env: &str) -> String {
    format!(
        "The name {env:?} does not say whether it is production, so Tumult takes it for a test \
         place: people may approve the runs they asked for there. Is it production? Add it to \
         {PRODUCTION_VARIABLE} in the settings of tumultd, and start tumultd again."
    )
}

/// The variable in which the operator lists, with commas between them, the
/// names of environments that count as production.
pub const PRODUCTION_VARIABLE: &str = "TUMULT_PRODUCTION_ENVIRONMENTS";

/// The names in [`PRODUCTION_VARIABLE`]; none when it is not set.
///
/// # Errors
/// Returns what is wrong with the setting. Until it is mended every name
/// counts as production, and the daemon does not start.
pub fn production_names() -> Result<Vec<String>, String> {
    std::env::var_os(PRODUCTION_VARIABLE).map_or_else(|| Ok(Vec::new()), |list| names_in(&list))
}

fn names_in(list: &std::ffi::OsStr) -> Result<Vec<String>, String> {
    let list = list.to_str().ok_or_else(|| not_a_list("it"))?;
    if list.trim().is_empty() {
        return Ok(Vec::new());
    }
    list.split(',')
        .map(|name| {
            let name = name.trim();
            let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ');
            if name.is_empty() || !name.chars().all(plain) {
                return Err(not_a_list(&format!("{name:?}")));
            }
            Ok(name.to_string())
        })
        .collect()
}

fn not_a_list(what: &str) -> String {
    format!(
        "{PRODUCTION_VARIABLE} can not be read: {what} is not the name of an environment. Write \
         the names with commas between them, such as customer-a,customer-b"
    )
}

/// Whether `env` is one of `names`, in any case. Every name is, when the
/// list can not be read.
fn is_listed(env: &str, names: &Result<Vec<String>, String>) -> bool {
    let env = env.trim().to_lowercase();
    names.as_ref().map_or(true, |names| {
        names.iter().any(|name| name.to_lowercase() == env)
    })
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
    fn a_name_that_may_be_production_asks_for_another_person() {
        for name in [
            "",
            "  ",
            "prod",
            "EU-Prod1",
            "devprod",
            "prodeu",
            "PRODUCT",
            "delivery",
            "liveshop",
            "staging-prod",
            "pre-prod-live",
            "non-prod-prod",
            "nonprodx",
        ] {
            assert!(says_production(name), "{name:?}");
        }
        for name in [
            "dev",
            "demo",
            "lab",
            "test",
            "staging",
            "customer-a",
            "nonprod",
            "preprod",
            "non-prod",
            "pre_production2",
            "eu.nonprod3",
            "pre-prod-eu",
            "non",
        ] {
            assert!(!says_production(name), "{name:?}");
        }
    }

    #[test]
    fn a_name_is_clear_when_it_says_test_or_production() {
        for name in [
            "eu-west-1",
            "customer-a",
            "blue",
            "latest",
            "contest",
            "non-eu",
            "non",
            "eu-pre",
            "pre-west-1",
        ] {
            assert!(is_not_clear(name), "{name}");
            assert!(not_clear_in_words(name).contains(name), "{name}");
        }
        for name in [
            "dev",
            "Test2",
            "demo",
            "eu-lab",
            "staging",
            "qa.eu",
            "localhost",
            "sandbox",
            "non-prod",
            "pre-live",
            "non_prod2",
            "eu.pre.prod",
            "nonprod",
            "preprod",
            "nonlive",
            "prod",
            "eu-prod",
            "devprod",
            "",
        ] {
            assert!(!is_not_clear(name), "{name:?}");
        }
    }

    #[test]
    fn a_name_the_operator_lists_is_production_for_every_rule() {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set(PRODUCTION_VARIABLE, " listed-a, Listed EU ");
        assert_eq!(
            production_names(),
            Ok(vec!["listed-a".to_string(), "Listed EU".to_string()])
        );
        for name in ["listed-a", " Listed-A ", "listed eu"] {
            assert_eq!(env_class(name), EnvClass::Production, "{name}");
            assert!(says_production(name), "{name}");
        }
        for name in ["listed-b", "listed-a2", "dev"] {
            assert_eq!(env_class(name), EnvClass::Other, "{name}");
            assert!(!says_production(name), "{name}");
        }
        env.set(PRODUCTION_VARIABLE, " ");
        assert_eq!(production_names(), Ok(Vec::new()));
        env.remove(PRODUCTION_VARIABLE);
        assert_eq!(env_class("listed-a"), EnvClass::Other);
    }

    #[test]
    fn a_list_that_can_not_be_read_makes_every_name_production() {
        for list in [
            "customer-a;customer-b",
            "a,,b",
            "[\"a\"]",
            "customer-*",
            "a,",
        ] {
            let names = names_in(list.as_ref());
            assert!(is_listed("dev", &names), "{list}");
            assert!(names.unwrap_err().contains(PRODUCTION_VARIABLE), "{list}");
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
