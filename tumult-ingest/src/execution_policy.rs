//! Operator-owned bindings from resolved execution inputs to an environment.
//! A request's label never lowers the risk of an unbound fault.
use crate::approvals::{classify, introspect, Tier, TierInput};
use crate::bindings::{load, Binding};
use crate::own_run::{place_of, Asked, Place};
use sha2::{Digest, Sha256};
use tumult_core::types::Experiment;

/// Fingerprint the resolved execution artifact, including resolved target vars.
/// JSON object keys are sorted recursively, independent of HashMap iteration.
/// This is a private credential verifier: never expose it to ordinary API
/// readers. Public previews use [`preview_token`]; trusted administrators may
/// obtain this digest only to configure operator-owned execution bindings.
pub fn execution_hash(
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
) -> Result<String, String> {
    fn canonical(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let sorted: std::collections::BTreeMap<_, _> =
                    map.into_iter().map(|(k, v)| (k, canonical(v))).collect();
                serde_json::Value::Object(sorted.into_iter().collect())
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.into_iter().map(canonical).collect())
            }
            other => other,
        }
    }
    let value = serde_json::json!({"experiment": experiment, "injected": injected});
    let bytes = serde_json::to_vec(&canonical(value))
        .map_err(|_| "cannot fingerprint execution".to_string())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

/// An opaque preview token of the plan `private_hash`, seen for `env` and
/// `target`: the token of one environment or target is no good for another.
/// A fresh process key invalidates previews on restart without publishing a
/// fast verifier of resolved credentials.
#[must_use]
pub fn preview_token(private_hash: &str, env: Option<&str>, target: Option<&str>) -> String {
    static KEY: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    let key = KEY.get_or_init(|| {
        let mut key = [0u8; 32];
        key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        key
    });
    let seen = serde_json::json!([private_hash, env, target]).to_string();
    token_for_key(&seen, key)
}

fn token_for_key(seen: &str, key: &[u8; 32]) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts a 32-byte key");
    mac.update(b"tumult-execution-preview-v1:");
    mac.update(seen.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Read the server-owned JSON binding file. Invalid configuration fails closed.
/// Scoped principals require an exact binding. Every unbound executable plan
/// requires T3: a caller can label arbitrary process code as a probe. So does
/// a plan that only an admin bound over the API, unless the operator says
/// that the place is not production: that admin may be the one who asks.
pub fn classify_execution(
    db_path: &std::path::Path,
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
    env: &str,
    target: Option<&str>,
    require_binding: bool,
    daemon: Option<&str>,
) -> Result<Tier, String> {
    judge_execution(
        db_path,
        experiment,
        injected,
        env,
        target,
        require_binding,
        daemon,
    )
    .map(|judged| judged.tier)
}

/// The risk of a run, and what lets it start with no approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub tier: Tier,
    allowed: Option<Allowed>,
}

/// The binding that lets a run start with no approval of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Allowed(Binding);

impl Judged {
    /// Why the run starts with no approval: who allowed its test, where and
    /// when, in words. `None` when a person has to approve it. A run that an
    /// agent asks for starts alone only when its plan does no more than
    /// measure.
    #[must_use]
    pub fn starts_alone(&self, by_an_agent: bool) -> Option<String> {
        if by_an_agent && self.tier != Tier::T0 {
            return None;
        }
        self.allowed.as_ref().map(Allowed::in_words)
    }
}

impl Allowed {
    fn in_words(&self) -> String {
        let Self(binding) = self;
        let target = binding.target.as_ref();
        let target = target.map(|target| format!(" on the target {target}"));
        let place = format!("{}{}", binding.env, target.unwrap_or_default());
        let open = tumult_core::types::RunPeople::OPEN_REQUESTER;
        let Some(by) = binding.bound_by.as_deref() else {
            return format!("the operator of the server allowed this test in {place}");
        };
        let by = if by == open {
            "a person (sign-in was off)"
        } else {
            by
        };
        let day = binding.bound_at_ns.map(|at| {
            let at = chrono::DateTime::from_timestamp_nanos(at);
            format!(", on {}", at.format("%Y-%m-%d"))
        });
        format!(
            "{by} allowed this test in {place}{}",
            day.unwrap_or_default()
        )
    }
}

/// [`classify_execution`], with what lets the run start with no approval: its
/// plan is bound, and it only measures, or it is one fault that can be undone
/// in a place that the operator says is not production.
///
/// # Errors
/// Returns why the run may not start, and what to do.
pub fn judge_execution(
    db_path: &std::path::Path,
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
    env: &str,
    target: Option<&str>,
    require_binding: bool,
    daemon: Option<&str>,
) -> Result<Judged, String> {
    let bindings = load(db_path)?;
    let place = || own_place(db_path, experiment, injected, env, target, daemon);
    judge_bound(
        experiment,
        injected,
        env,
        target,
        require_binding,
        &bindings,
        place,
    )
}

/// The tier a run would have once an admin bound its plan over the API, and
/// whether a person still approves it.
#[must_use]
pub fn once_bound(
    db_path: &std::path::Path,
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
    env: &str,
    target: Option<&str>,
    by_an_agent: bool,
    daemon: Option<&str>,
) -> (Tier, bool) {
    let place = own_place(db_path, experiment, injected, env, target, daemon);
    let tier = tier_at(experiment, env, &place);
    let alone = tier == Tier::T0 || (tier < Tier::T3 && !by_an_agent);
    (tier, !alone)
}

/// Where a run of the plan goes, on a daemon in `daemon`.
fn own_place(
    db_path: &std::path::Path,
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
    env: &str,
    target: Option<&str>,
    daemon: Option<&str>,
) -> Place {
    let asked = Asked {
        env,
        target,
        plan: Some((experiment, injected)),
        daemon,
    };
    place_of(db_path, &asked)
}

/// The tier of a plan that an admin bound over the API, for a run that goes
/// to `place`: the one of its shape only where the operator says that it is
/// not production.
fn tier_at(experiment: &Experiment, env: &str, place: &Place) -> Tier {
    if *place != Place::NotProduction {
        return Tier::T3;
    }
    tier_of_shape(experiment, env)
}

fn tier_of_shape(experiment: &Experiment, env: &str) -> Tier {
    classify(&TierInput {
        env: env.into(),
        catalog_matched: false,
        introspection: introspect(experiment),
    })
}

/// Whether an operator-owned binding authorizes this exact execution for
/// `env` and `target`. Approval refusals use it to name what is missing;
/// it grants nothing by itself. Invalid configuration is an error.
pub fn is_bound(
    db_path: &std::path::Path,
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
    env: &str,
    target: Option<&str>,
) -> Result<bool, String> {
    let hash = execution_hash(experiment, injected)?;
    let bindings = load(db_path)?;
    Ok(bindings.iter().any(|one| one.is_for(&hash, env, target)))
}

/// Each binding of this execution, whatever environment a run of it asks
/// for.
///
/// # Errors
/// Returns an error when the bindings can not be read.
pub(crate) fn bindings_of(
    db_path: &std::path::Path,
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
) -> Result<Vec<Binding>, String> {
    let hash = execution_hash(experiment, injected)?;
    let mut bindings = load(db_path)?;
    bindings.retain(|binding| binding.sha256 == hash);
    Ok(bindings)
}

/// The environments that the bindings of the operator name, each once.
///
/// # Errors
/// Returns an error when the bindings can not be read.
pub(crate) fn bound_environments(
    db_path: &std::path::Path,
) -> Result<std::collections::BTreeSet<String>, String> {
    let bindings = load(db_path)?.into_iter();
    Ok(bindings
        .filter(Binding::is_of_the_operator)
        .map(|binding| binding.env)
        .collect())
}

/// Why a user who may use only some environments may not start a run in
/// `env` on `target`, and what to do.
fn not_bound(env: &str, target: Option<&str>) -> String {
    let place = target.map_or_else(
        || format!("{env:?}"),
        |target| format!("{env:?} on the target {target:?}"),
    );
    format!(
        "An admin has to allow this test in {place} first, because you may use only some \
         environments. Ask an admin to open New run in Krönika for this test, to make a dry run \
         with the same values, and to allow it there."
    )
}

fn judge_bound(
    experiment: &Experiment,
    injected: &std::collections::HashMap<String, String>,
    env: &str,
    target: Option<&str>,
    require_binding: bool,
    bindings: &[Binding],
    place: impl FnOnce() -> Place,
) -> Result<Judged, String> {
    if env.trim().is_empty() {
        return Err(
            "The run names no environment, so Tumult does not know where it goes. Give the \
             name of the environment, such as dev."
                .into(),
        );
    }
    let hash = execution_hash(experiment, injected)?;
    let of_the_run: Vec<&Binding> = bindings
        .iter()
        .filter(|one| one.is_for(&hash, env, target))
        .collect();
    let bound = !of_the_run.is_empty();
    if !bound && require_binding {
        return Err(not_bound(env, target));
    }
    let mut of_the_run = of_the_run;
    // A line of the operator says more than a click, so it comes first.
    of_the_run.sort_by_key(|one| !one.is_of_the_operator());
    let Some(binding) = of_the_run.first() else {
        return Ok(Judged {
            tier: Tier::T3,
            allowed: None,
        });
    };
    let place = place();
    let tier = if binding.is_of_the_operator() {
        tier_of_shape(experiment, env)
    } else {
        tier_at(experiment, env, &place)
    };
    let alone = tier == Tier::T0 || (tier < Tier::T3 && place == Place::NotProduction);
    Ok(Judged {
        tier,
        allowed: alone.then(|| Allowed((*binding).clone())),
    })
}

/// Revalidate a recurring execution's original author, including disabled users,
/// demotions and scope changes made after schedule/campaign creation.
pub fn actor_requires_binding(
    db_path: &std::path::Path,
    actor: Option<&str>,
    env: &str,
) -> Result<bool, String> {
    let reader = tumult_lake::Store::at(db_path)
        .read_only()
        .map_err(|_| "cannot authorize execution owner".to_string())?;
    if !reader
        .real_users_exist()
        .map_err(|_| "cannot authorize execution owner".to_string())?
    {
        return Ok(false);
    }
    let actor = actor.ok_or_else(|| "execution has no authenticated owner".to_string())?;
    let user = reader
        .user_by_username(actor)
        .map_err(|_| "cannot authorize execution owner".to_string())?
        .ok_or_else(|| "execution owner no longer exists".to_string())?;
    if user.disabled
        || tumult_auth::Role::parse(&user.role)
            .is_none_or(|role| role < tumult_auth::Role::Operator)
    {
        return Err("execution owner is disabled or no longer an operator".into());
    }
    let scopes = reader
        .user_env_scopes(&user.id)
        .map_err(|_| "cannot authorize execution owner".to_string())?;
    if !scopes.is_empty() && !scopes.iter().any(|scope| scope == env) {
        return Err("execution environment is outside its owner's scopes".into());
    }
    Ok(!scopes.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn nowhere() -> Place {
        Place::Unsaid
    }

    fn tier_bound(
        experiment: &Experiment,
        injected: &std::collections::HashMap<String, String>,
        env: &str,
        target: Option<&str>,
        require_binding: bool,
        bindings: &[Binding],
        place: impl FnOnce() -> Place,
    ) -> Result<Tier, String> {
        judge_bound(
            experiment,
            injected,
            env,
            target,
            require_binding,
            bindings,
            place,
        )
        .map(|judged| judged.tier)
    }
    fn fault() -> Experiment {
        let action = tumult_core::types::Activity::default();
        Experiment {
            method: vec![action.clone()],
            rollbacks: vec![action],
            ..Experiment::default()
        }
    }
    #[test]
    fn preview_token_hides_private_digest_and_expires_with_process_key() {
        let hash = execution_hash(&fault(), &Default::default()).unwrap();
        let token = |env, target| preview_token(&hash, env, target);
        assert_ne!(token(None, None), hash);
        assert_eq!(
            token(Some("prod"), Some("db")),
            token(Some("prod"), Some("db"))
        );
        for other in [
            token(Some("staging"), Some("db")),
            token(Some("prod"), None),
            token(None, Some("db")),
            token(Some("db"), Some("prod")),
        ] {
            assert_ne!(token(Some("prod"), Some("db")), other);
        }
        assert_ne!(
            token_for_key(&hash, &[1; 32]),
            token_for_key(&hash, &[2; 32])
        );
        assert_ne!(
            token_for_key(&hash, &[1; 32]),
            token_for_key("changed", &[1; 32])
        );
    }
    #[test]
    fn execution_hash_is_64_lowercase_hex_chars() {
        let hash = execution_hash(&fault(), &Default::default()).unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
    }
    #[test]
    fn preview_token_matches_known_hmac_vector() {
        assert_eq!(
            token_for_key("abc", &[1; 32]),
            "322f7b23c97dcacfe1b902326fa9c91e61cb591c8e7a5bc93bc38730243cfb3a"
        );
    }
    #[test]
    fn caller_label_cannot_lower_unbound_fault_risk() {
        assert_eq!(
            tier_bound(
                &fault(),
                &Default::default(),
                "dev",
                None,
                false,
                &[],
                nowhere
            )
            .unwrap(),
            Tier::T3
        );
        assert!(tier_bound(
            &fault(),
            &Default::default(),
            "dev",
            None,
            true,
            &[],
            nowhere
        )
        .is_err());
    }
    #[test]
    fn calling_a_process_a_probe_does_not_bypass_review() {
        let mut plan = fault();
        plan.method[0].activity_type = tumult_core::types::ActivityType::Probe;
        assert_eq!(
            tier_bound(&plan, &Default::default(), "dev", None, false, &[], nowhere).unwrap(),
            Tier::T3
        );
    }

    #[test]
    fn fingerprint_binds_injected_values_and_is_order_independent() {
        let a = std::collections::HashMap::from([
            ("A".into(), "first".into()),
            ("B".into(), "second".into()),
        ]);
        let b = std::collections::HashMap::from([
            ("B".into(), "second".into()),
            ("A".into(), "first".into()),
        ]);
        assert_eq!(
            execution_hash(&fault(), &a).unwrap(),
            execution_hash(&fault(), &b).unwrap()
        );
        let changed = std::collections::HashMap::from([
            ("A".into(), "different-destination".into()),
            ("B".into(), "second".into()),
        ]);
        assert_ne!(
            execution_hash(&fault(), &a).unwrap(),
            execution_hash(&fault(), &changed).unwrap()
        );
    }

    fn clicked(plan: &Experiment, env: &str) -> Binding {
        Binding {
            sha256: execution_hash(plan, &Default::default()).unwrap(),
            env: env.into(),
            target: None,
            id: Some("b-1".into()),
            bound_by: Some("root".into()),
            bound_at_ns: Some(1),
            name: None,
            registry_id: None,
            version: None,
        }
    }

    /// The tier of a run of `plan` in `dev` with `bindings`, when it goes to
    /// `place`.
    fn tier(plan: &Experiment, bindings: &[Binding], place: Place) -> Tier {
        let none = Default::default();
        tier_bound(plan, &none, "dev", None, true, bindings, || place).unwrap()
    }

    #[test]
    fn a_click_lowers_the_tier_only_where_the_operator_says_it_is_not_production() {
        let mut probe = fault();
        probe.method[0].activity_type = tumult_core::types::ActivityType::Probe;
        probe.rollbacks.clear();
        for (plan, shape) in [(&probe, Tier::T0), (&fault(), Tier::T1)] {
            let click = [clicked(plan, "dev")];
            for place in [Place::Unsaid, Place::Production("It is.".into())] {
                assert_eq!(tier(plan, &click, place), Tier::T3);
            }
            assert_eq!(tier(plan, &click, Place::NotProduction), shape);
            // A line of the operator is their word, with or without a click.
            let mut line = clicked(plan, "dev");
            line.bound_by = None;
            for lines in [vec![line.clone()], vec![clicked(plan, "dev"), line]] {
                assert_eq!(tier(plan, &lines, Place::Unsaid), shape);
            }
        }
    }

    /// Why a run of `plan` in `dev` with `bindings` starts with no approval,
    /// when it goes to `place`.
    fn alone(plan: &Experiment, bindings: &[Binding], place: Place, agent: bool) -> Option<String> {
        let none = Default::default();
        judge_bound(plan, &none, "dev", None, false, bindings, || place)
            .unwrap()
            .starts_alone(agent)
    }

    #[test]
    fn an_allowed_fault_starts_alone_only_where_the_operator_says_it_is_not_production() {
        let click = clicked(&fault(), "dev");
        let mut line = click.clone();
        line.bound_by = None;
        let production = || Place::Production("It is.".into());
        for binding in [&click, &line] {
            let bindings = std::slice::from_ref(binding);
            for place in [Place::Unsaid, production()] {
                assert_eq!(alone(&fault(), bindings, place, false), None);
            }
            assert!(alone(&fault(), bindings, Place::NotProduction, false).is_some());
            // An agent waits for a person, also for an allowed test.
            assert_eq!(alone(&fault(), bindings, Place::NotProduction, true), None);
        }
        assert_eq!(alone(&fault(), &[], Place::NotProduction, false), None);
    }

    #[test]
    fn a_fault_that_is_not_undone_waits_for_an_admin_also_when_it_is_allowed() {
        let mut stays = fault();
        stays.rollbacks.clear();
        let click = [clicked(&stays, "dev")];
        assert_eq!(tier(&stays, &click, Place::NotProduction), Tier::T3);
        assert_eq!(alone(&stays, &click, Place::NotProduction, false), None);
    }

    #[test]
    fn a_plan_is_bound_where_a_line_says_so_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        crate::bindings::add(&lake, clicked(&fault(), "dev")).unwrap();
        let none = Default::default();
        for (env, target, expected) in [
            ("dev", None, true),
            ("dev", Some("db"), false),
            ("staging", None, false),
        ] {
            let found = is_bound(&lake, &fault(), &none, env, target);
            assert_eq!(found, Ok(expected), "{env} {target:?}");
        }
    }

    #[test]
    fn what_a_click_would_change_is_told_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let none = Default::default();
        let mut probe = fault();
        probe.method[0].activity_type = tumult_core::types::ActivityType::Probe;
        probe.rollbacks.clear();
        let mut stays = fault();
        stays.rollbacks.clear();
        let then = |plan: &Experiment, agent, daemon| {
            once_bound(&lake, plan, &none, "dev", None, agent, daemon)
        };
        // The tier, and whether a person still approves each run.
        for (plan, agent, expected) in [
            (&probe, false, (Tier::T0, false)),
            (&probe, true, (Tier::T0, false)),
            (&fault(), false, (Tier::T1, false)),
            (&fault(), true, (Tier::T1, true)),
            (&stays, false, (Tier::T3, true)),
        ] {
            assert_eq!(then(plan, agent, Some("lab")), expected, "{expected:?}");
            for daemon in [None, Some("live")] {
                assert_eq!(then(plan, agent, daemon), (Tier::T3, true), "{daemon:?}");
            }
        }
    }

    #[test]
    fn a_run_that_starts_alone_says_who_allowed_it_where_and_when() {
        let mut click = clicked(&fault(), "dev");
        click.bound_at_ns = Some(1_798_156_800_000_000_000);
        let mut said = |change: fn(&mut Binding)| {
            change(&mut click);
            Allowed(click.clone()).in_words()
        };
        assert_eq!(said(|_| ()), "root allowed this test in dev, on 2026-12-25");
        assert_eq!(
            said(|one| one.target = Some("db".into())),
            "root allowed this test in dev on the target db, on 2026-12-25"
        );
        let open = said(|one| one.bound_by = Some("synthetic".into()));
        assert!(
            open.starts_with("a person (sign-in was off) allowed"),
            "{open}"
        );
        let line = said(|one| {
            one.bound_by = None;
            one.bound_at_ns = None;
        });
        assert_eq!(
            line,
            "the operator of the server allowed this test in dev on the target db"
        );
    }

    #[test]
    fn a_plan_that_is_bound_elsewhere_is_unbound_here_and_a_scoped_user_is_told_whom_to_ask() {
        let click = [clicked(&fault(), "staging")];
        let none = Default::default();
        let ask = |scoped, target| {
            tier_bound(&fault(), &none, "dev", target, scoped, &click, || {
                Place::NotProduction
            })
        };
        assert_eq!(ask(false, None), Ok(Tier::T3));
        assert_eq!(ask(false, Some("db")), Ok(Tier::T3));
        let said = ask(true, Some("db")).unwrap_err();
        assert!(
            said.starts_with(
                "An admin has to allow this test in \"dev\" on the target \"db\" first"
            ),
            "{said}"
        );
        // It does not tell where: the reader may not see that environment.
        assert!(!said.contains("staging"), "{said}");
    }

    #[test]
    fn binding_pins_resolved_target_and_environment() {
        let original = fault();
        let bindings = vec![Binding {
            sha256: execution_hash(&original, &Default::default()).unwrap(),
            env: "staging".into(),
            target: Some("db-a".into()),
            id: None,
            bound_by: None,
            bound_at_ns: None,
            name: None,
            registry_id: None,
            version: None,
        }];
        assert_eq!(
            tier_bound(
                &original,
                &Default::default(),
                "staging",
                Some("db-a"),
                true,
                &bindings,
                nowhere
            )
            .unwrap(),
            Tier::T2
        );
        assert_eq!(
            tier_bound(
                &original,
                &Default::default(),
                "dev",
                Some("db-a"),
                false,
                &bindings,
                nowhere
            ),
            Ok(Tier::T3)
        );
        assert!(tier_bound(
            &original,
            &Default::default(),
            "staging",
            Some("db-b"),
            true,
            &bindings,
            nowhere
        )
        .is_err());
        let mut changed = original;
        changed.method[0].provider = tumult_core::types::Provider::Process {
            path: "remote-fault".into(),
            arguments: vec!["other-host".into()],
            env: Default::default(),
            timeout_s: None,
        };
        assert!(tier_bound(
            &changed,
            &Default::default(),
            "staging",
            Some("db-a"),
            true,
            &bindings,
            nowhere
        )
        .is_err());
    }
}
