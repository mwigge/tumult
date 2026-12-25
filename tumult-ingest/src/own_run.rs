//! Whether the person who asked for a run may approve it: only outside
//! production.
//!
//! This is the one place that decides it. Any of these is enough to make a
//! run one in production ([`says_production`]):
//!
//! - the environment the run was asked for in;
//! - `target.environment` of its plan, with its values filled in. Each
//!   experiment of a `GameDay` is a run with a plan of its own;
//! - the environment of a binding of that plan;
//! - the environment the operator gave the daemon.
//!
//! The operator adds names to all of them with
//! [`tumult_core::environment::PRODUCTION_VARIABLE`]. The first two are what
//! the requester wrote, or left out, so on their own they prove nothing: the
//! operator has to say that the place is not production, with a binding of
//! the plan in the bindings file or with the environment of the daemon. A
//! binding that an admin made over the API is no such word: that admin may
//! be the one who asks. What is missing or can not be read counts as
//! production.

use std::collections::HashMap;
use std::path::Path;

use tumult_core::environment::{is_not_clear, says_production};
use tumult_core::types::Experiment;

use crate::execution_policy::{bindings_of, bound_environments};

/// Where a run goes, for the one who asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// In production, and what says so in one sentence. It holds no value
    /// that the daemon filled in and no environment of another binding.
    Production(String),
    /// Nothing says production, and no word of the operator says that it is
    /// not.
    Unsaid,
    /// The operator says that it is not production.
    NotProduction,
}

/// What the daemon knows of a run, from its store.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub env: &'a str,
    pub target: Option<&'a str>,
    /// The plan with its values, or `None` when it can not be read.
    pub plan: Option<(&'a Experiment, &'a HashMap<String, String>)>,
    /// Where the operator says that the daemon runs.
    pub daemon: Option<&'a str>,
}

/// Where the run `asked` goes. `db_path` is the lake, next to which the
/// bindings are.
#[must_use]
pub fn place_of(db_path: &Path, asked: &Asked<'_>) -> Place {
    let production = |why: &str| Place::Production(why.to_string());
    let Asked { env, daemon, .. } = *asked;
    if env.trim().is_empty() {
        return production("It names no environment, so it counts as production.");
    }
    if says_production(env) {
        return Place::Production(format!("Its environment is {env:?}."));
    }
    if let Some(name) = daemon.filter(|name| says_production(name)) {
        return Place::Production(format!("The daemon runs in {name:?}."));
    }
    let Some((experiment, injected)) = asked.plan else {
        return production("Its plan can not be read, so it counts as production.");
    };
    let aimed_at = experiment.target.as_ref();
    let aimed_at = aimed_at.and_then(|target| target.environment.as_deref());
    if aimed_at.is_some_and(says_production) {
        return production("Its plan names a production environment under target.");
    }
    let bindings = match bindings_of(db_path, experiment, injected) {
        Ok(bindings) => bindings,
        Err(error) => {
            tracing::warn!("error.message" = %error, "cannot tell where a run goes");
            return production("Its bindings can not be read, so it counts as production.");
        }
    };
    if bindings.iter().any(|one| says_production(&one.env)) {
        return production("An admin bound its plan to a production environment.");
    }
    let bound = bindings.iter().any(|one| {
        one.is_of_the_operator() && one.env == env && one.target.as_deref() == asked.target
    });
    if bound || daemon.is_some() {
        return Place::NotProduction;
    }
    Place::Unsaid
}

/// The names the operator gave, of the daemon and in the bindings next to
/// the lake `db_path`, that do not say whether they are production: the rule
/// takes them for test places, so an admin is told.
#[must_use]
pub fn names_not_clear(db_path: &Path, daemon: Option<&str>) -> Vec<String> {
    let mut names = bound_environments(db_path).unwrap_or_else(|error| {
        tracing::warn!("error.message" = %error, "cannot tell which environments are bound");
        std::collections::BTreeSet::new()
    });
    names.extend(daemon.map(str::to_string));
    names
        .into_iter()
        .filter(|name| is_not_clear(name))
        .collect()
}

impl Place {
    /// How the admin of a test server says that it is one.
    pub const HOW_TO_SAY_IT: &'static str =
        "On a test server, the admin adds TUMULT_ENVIRONMENT=dev to the settings of tumultd and \
         starts it again. Then a person may approve their own runs.";

    /// The one setting that lets an allowed test start with no approval.
    pub const HOW_TO_START_ALONE: &'static str =
        "Tumult does not know what kind of server this is, so it treats it as production: a \
         person approves each run that could start at once elsewhere. Is it a test server? The \
         admin adds TUMULT_ENVIRONMENT=dev to the settings of tumultd and starts it again. Then a \
         run of an allowed test starts without an approval, when a rollback undoes its fault.";

    /// Whom the one who asked turns to.
    const ASK: &'static str = "Ask a person who may approve it to open the page of this run.";

    /// Why no one is known to be another person than the one who asked, for
    /// a run that was asked for while sign-in was off, and what to do;
    /// `None` when it needs no other person.
    #[must_use]
    pub fn needs_a_known_requester(&self) -> Option<String> {
        let why = match self {
            Self::Production(why) => format!("It is for production. {why}"),
            Self::Unsaid => "Tumult does not know what kind of server this is.".to_string(),
            Self::NotProduction => return None,
        };
        Some(format!(
            "This run was asked for while sign-in was off, so Tumult does not know who asked for \
             it. {why} So another person than that one has to approve it, and no one can prove to \
             be. Ask for the run again while you are signed in. Then another person can approve it."
        ))
    }

    /// Why the person who asked for the run may not approve it, and what to
    /// do, in plain words; `None` when they may.
    #[must_use]
    pub fn needs_another_person(&self) -> Option<String> {
        match self {
            Self::Production(why) => Some(format!(
                "You asked for this run, and it is for production, so another person has to \
                 approve it. {why} {}",
                Self::ASK
            )),
            Self::Unsaid => Some(format!(
                "You asked for this run, and Tumult does not know what kind of server this is, \
                 so another person has to approve it. {} {}",
                Self::ASK,
                Self::HOW_TO_SAY_IT
            )),
            Self::NotProduction => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_core::types::{Activity, ExperimentTarget};

    fn plan(environment: Option<&str>) -> Experiment {
        let action = Activity::default();
        Experiment {
            method: vec![action.clone()],
            rollbacks: vec![action],
            target: environment.map(|name| ExperimentTarget {
                system: "orders".into(),
                technology: None,
                environment: Some(name.into()),
                criticality: None,
                namespace: None,
                version: None,
            }),
            ..Experiment::default()
        }
    }

    /// Where a run of `plan` in `dev` goes, bound to each (environment,
    /// target) of `bound`, on a daemon in `daemon`.
    fn place(plan: &Experiment, bound: &[(&str, Option<&str>)], daemon: Option<&str>) -> Place {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lake.duckdb");
        let injected = HashMap::new();
        let hash = crate::execution_policy::execution_hash(plan, &injected).unwrap();
        let bindings: Vec<_> = bound
            .iter()
            .map(|(env, target)| serde_json::json!({"sha256": hash, "env": env, "target": target}))
            .collect();
        std::fs::write(
            db_path.with_extension("execution-bindings.json"),
            serde_json::to_vec(&bindings).unwrap(),
        )
        .unwrap();
        let asked = Asked {
            env: "dev",
            target: None,
            plan: Some((plan, &injected)),
            daemon,
        };
        place_of(&db_path, &asked)
    }

    /// Where a run of `plan` in `dev` goes on a daemon in `daemon`, once an
    /// admin bound it to `env` over the API.
    fn place_after_a_click(plan: &Experiment, env: &str, daemon: Option<&str>) -> Place {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lake.duckdb");
        let injected = HashMap::new();
        let click = crate::bindings::Binding {
            sha256: crate::execution_policy::execution_hash(plan, &injected).unwrap(),
            env: env.into(),
            target: None,
            id: Some("b-1".into()),
            bound_by: Some("root".into()),
            bound_at_ns: Some(1),
            ..Default::default()
        };
        crate::bindings::add(&db_path, click).unwrap();
        // Nor is its name one that the operator gave.
        assert!(names_not_clear(&db_path, None).is_empty());
        let asked = Asked {
            env: "dev",
            target: None,
            plan: Some((plan, &injected)),
            daemon,
        };
        place_of(&db_path, &asked)
    }

    #[test]
    fn a_binding_that_an_admin_clicked_is_no_word_of_the_operator() {
        let dev = plan(Some("dev"));
        assert_eq!(place_after_a_click(&dev, "dev", None), Place::Unsaid);
        assert_eq!(place_after_a_click(&dev, "customer-a", None), Place::Unsaid);
        let lab = place_after_a_click(&dev, "dev", Some("lab"));
        assert_eq!(lab, Place::NotProduction);
        // It can still say production.
        let prod = place_after_a_click(&dev, "prod", Some("lab"));
        assert!(why(&prod).starts_with("An admin bound"), "{prod:?}");
    }

    fn why(place: &Place) -> &str {
        let Place::Production(why) = place else {
            panic!("not production: {place:?}");
        };
        why
    }

    #[test]
    fn a_word_of_the_operator_is_needed_and_the_binding_or_the_daemon_gives_it() {
        let dev = plan(Some("dev"));
        assert_eq!(place(&dev, &[], None), Place::Unsaid);
        assert_eq!(place(&dev, &[("dev", None)], None), Place::NotProduction);
        assert_eq!(place(&dev, &[], Some("lab")), Place::NotProduction);
        assert_eq!(place(&plan(None), &[], Some("lab")), Place::NotProduction);
        // A binding for another target or environment is not one of this run.
        assert_eq!(place(&dev, &[("dev", Some("db"))], None), Place::Unsaid);
        assert_eq!(place(&dev, &[("test", None)], None), Place::Unsaid);
    }

    #[test]
    fn each_source_that_says_production_is_enough() {
        let dev = plan(Some("dev"));
        let both = [("dev", None), ("prodeu", None)];
        for (found, words) in [
            (place(&plan(Some("eu-prod")), &[], Some("lab")), "Its plan"),
            (place(&dev, &both, Some("lab")), "An admin bound"),
            (place(&dev, &[("dev", None)], Some("devprod")), "The daemon"),
        ] {
            assert!(why(&found).starts_with(words), "{found:?}");
            let told = found.needs_another_person().unwrap();
            assert!(!told.contains("TUMULT_ENVIRONMENT"), "{told}");
        }
        for (env, has_plan, words) in [
            ("prod", true, "Its environment is"),
            ("", true, "It names no environment"),
            ("dev", false, "Its plan can not be read"),
        ] {
            let injected = HashMap::new();
            let asked = Asked {
                env,
                target: None,
                plan: has_plan.then_some((&dev, &injected)),
                daemon: Some("lab"),
            };
            let found = place_of(Path::new("/no/lake"), &asked);
            assert!(why(&found).starts_with(words), "{env}: {found:?}");
        }
    }

    #[test]
    fn bindings_that_can_not_be_read_count_as_production() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lake.duckdb");
        std::fs::write(db_path.with_extension("execution-bindings.json"), "{").unwrap();
        let (dev, injected) = (plan(None), HashMap::new());
        let asked = Asked {
            env: "dev",
            target: None,
            plan: Some((&dev, &injected)),
            daemon: Some("lab"),
        };
        assert!(why(&place_of(&db_path, &asked)).contains("can not be read"));
    }

    #[test]
    fn who_may_not_approve_their_own_run_is_told_why_and_whom_to_ask() {
        let ask = "Ask a person who may approve it to open the page of this run.";
        let production = Place::Production("The daemon runs in \"live\".".into());
        let told = production.needs_another_person().unwrap();
        assert!(
            told.ends_with(&format!("The daemon runs in \"live\". {ask}")),
            "{told}"
        );
        assert!(!told.contains("TUMULT_ENVIRONMENT"), "{told}");
        let unsaid = Place::Unsaid.needs_another_person().unwrap();
        assert!(unsaid.contains(ask), "{unsaid}");
    }

    #[test]
    fn an_admin_is_told_of_each_name_that_is_not_clear_once() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let bound: Vec<_> = ["customer-a", "dev", "customer-a", "eu-prod"]
            .iter()
            .map(|env| serde_json::json!({"sha256": "0".repeat(64), "env": env, "target": null}))
            .collect();
        std::fs::write(
            lake.with_extension("execution-bindings.json"),
            serde_json::to_vec(&bound).unwrap(),
        )
        .unwrap();

        assert_eq!(
            names_not_clear(&lake, Some("eu-west-1")),
            ["customer-a", "eu-west-1"]
        );
        assert_eq!(names_not_clear(&lake, Some("demo")), ["customer-a"]);
    }

    #[test]
    fn a_run_nobody_known_asked_for_is_asked_for_again() {
        for place in [Place::Unsaid, Place::Production("Its plan says so.".into())] {
            let told = place.needs_a_known_requester().unwrap();
            assert!(told.contains("while sign-in was off"), "{told}");
            assert!(told.contains("Ask for the run again"), "{told}");
        }
        assert_eq!(Place::NotProduction.needs_a_known_requester(), None);
    }

    #[test]
    fn only_a_server_that_nothing_is_said_of_is_told_how_to_say_it() {
        let told = Place::Unsaid.needs_another_person().unwrap();
        assert!(told.contains("TUMULT_ENVIRONMENT=dev"), "{told}");
        assert_eq!(Place::NotProduction.needs_another_person(), None);
    }
}
