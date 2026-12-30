//! How people sign in to this daemon: by the strict rules, or by those of a
//! demo.

use anyhow::Result;
use tumult_auth::SignInRules;

/// The setting that asks for the sign-in of a demo.
const SETTING: &str = "KRONIKA_DEMO_SIGN_IN";

/// The one environment where that sign-in works.
pub(crate) const DEMO: &str = "demo";

/// The rules of this process, from [`SETTING`] and `TUMULT_ENVIRONMENT`.
///
/// # Errors
/// The setting is on in an environment that is not the demo, or is neither
/// `1` nor `0`: a server that is no demo must not let people in with a known
/// password.
pub(crate) fn rules_of_this_process() -> Result<SignInRules> {
    let setting = std::env::var_os(SETTING).unwrap_or_default();
    rules(
        setting.to_string_lossy().trim(),
        tumult_core::environment::of_this_process().as_deref(),
    )
}

fn rules(setting: &str, environment: Option<&str>) -> Result<SignInRules> {
    match setting {
        "" | "0" => return Ok(SignInRules::Strict),
        "1" => {}
        other => anyhow::bail!(
            "{SETTING} is {other:?}, and it can be 1 (a demo) or 0. Correct it in the settings \
             of tumultd, and start tumultd again"
        ),
    }
    if environment == Some(DEMO) {
        return Ok(SignInRules::Demo);
    }
    let place = environment.map_or_else(
        || "TUMULT_ENVIRONMENT is not set".to_string(),
        |name| format!("TUMULT_ENVIRONMENT is {name:?}"),
    );
    anyhow::bail!(
        "{SETTING}=1 lets people sign in with a short, known password, so it works in the demo \
         only, and here {place}. Is this a demo on your own machine? Then set \
         TUMULT_ENVIRONMENT={DEMO}. If not, take {SETTING} out of the settings of tumultd"
    );
}

/// Warn at the start of a demo what its sign-in means.
pub(crate) fn warn_of_the_demo(rules: SignInRules) {
    if rules != SignInRules::Demo {
        return;
    }
    tracing::warn!(
        name: "auth.demo_sign_in",
        { config.key = SETTING },
        "this server is a demo: people sign in with a short, known password and are not asked to \
         change it, so everyone who can open its address can be admin. Keep it on your own \
         machine, and keep no real data in it"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_of_a_demo_needs_the_setting_and_the_environment_together() {
        for (setting, environment, expected) in [
            ("1", Some("demo"), Some(SignInRules::Demo)),
            ("", Some("demo"), Some(SignInRules::Strict)),
            ("0", Some("demo"), Some(SignInRules::Strict)),
            ("0", Some("production"), Some(SignInRules::Strict)),
            ("", None, Some(SignInRules::Strict)),
            ("1", None, None),
            ("1", Some("Demo"), None),
            ("1", Some("demo-2"), None),
            ("1", Some("production"), None),
            ("true", Some("demo"), None),
            ("yes", None, None),
        ] {
            let got = rules(setting, environment).ok();
            assert_eq!(got, expected, "{setting:?} {environment:?}");
        }
    }

    #[test]
    fn only_a_demo_warns_at_its_start() {
        use tumult_otel::logging::testing::capture_json;
        let quiet = capture_json(tracing::Level::INFO, || {
            warn_of_the_demo(SignInRules::Strict);
        });
        assert!(quiet.events.is_empty(), "{}", quiet.raw);

        let warned = capture_json(tracing::Level::INFO, || warn_of_the_demo(SignInRules::Demo));

        let events = warned.named("auth.demo_sign_in");
        assert_eq!(events.len(), 1, "{}", warned.raw);
        assert_eq!(events[0]["level"], "WARN");
        assert_eq!(events[0]["config.key"], SETTING);
    }

    #[test]
    fn a_refusal_names_the_setting_the_environment_and_the_way_out() {
        let why = |setting, environment| rules(setting, environment).unwrap_err().to_string();

        let elsewhere = why("1", Some("production"));
        assert!(
            elsewhere.contains("here TUMULT_ENVIRONMENT is \"production\""),
            "{elsewhere}"
        );
        assert!(
            elsewhere.contains("take KRONIKA_DEMO_SIGN_IN out"),
            "{elsewhere}"
        );
        assert!(why("1", None).contains("here TUMULT_ENVIRONMENT is not set"));
        assert!(why("on", Some("demo")).contains("it can be 1 (a demo) or 0"));
    }
}
