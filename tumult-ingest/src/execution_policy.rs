//! Operator-owned bindings from resolved execution inputs to an environment.
//! A request's label never lowers the risk of an unbound fault.
use crate::alone::{Ending, Known};
use crate::approvals::{classify, introspect, Introspection, Tier, TierInput};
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

/// A run that is judged: its plan with its values, and where it goes.
#[derive(Debug, Clone, Copy)]
pub struct RunToJudge<'a> {
    pub plan: &'a Experiment,
    pub injected: &'a std::collections::HashMap<String, String>,
    pub env: &'a str,
    pub target: Option<&'a str>,
}

/// The risk of a run, and what lets it start with no approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    /// The tier of its approval. [`Judged::waits`] has the one of a run that
    /// starts alone.
    pub tier: Tier,
    /// Whether a line of the bindings holds for the plan as it is now.
    pub is_allowed: bool,
    /// Why a run of it does not start alone, each with what to change, when
    /// the plan or its tools are the reason. They name no value.
    pub stops: Vec<String>,
    /// How the fault of a run that starts alone ends.
    pub ends: Option<Ending>,
    allowed: Option<Allowed>,
}

/// What a run waits for: [`Judged`] for the one who asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waits {
    pub tier: Tier,
    pub needs_approval: bool,
    pub stops: Vec<String>,
    pub ends: Option<Ending>,
}

/// The binding that lets a run start with no approval of its own, and the
/// tier of that run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Allowed(Binding, Tier);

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

    /// What the run waits for when `by_an_agent` says who asks for it.
    #[must_use]
    pub fn waits(&self, by_an_agent: bool) -> Waits {
        let alone = self.starts_alone(by_an_agent).is_some();
        let alone = self.allowed.as_ref().filter(|_| alone);
        Waits {
            tier: alone.map_or(self.tier, |Allowed(_, tier)| *tier),
            needs_approval: alone.is_none(),
            stops: self.stops.clone(),
            ends: self.ends,
        }
    }
}

impl Allowed {
    fn in_words(&self) -> String {
        let Self(binding, _) = self;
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

/// Judge a run by the server-owned bindings file next to `db_path`. A file
/// that can not be read is an error. `daemon` is where the operator says that
/// the daemon runs, and `known` what the executor of the run knows of it: only
/// a bound plan needs it.
///
/// - Scoped principals require an exact binding.
/// - Every unbound plan is T3: a caller can label arbitrary process code as a
///   probe. So is a plan that only an admin bound over the API, unless the
///   operator says that the place is not production: that admin may be the
///   one who asks. So is one whose tools changed since it was bound.
/// - A bound run starts with no approval when its plan only measures, or when
///   the daemon has a name, the place is not production and nothing stops it
///   ([`crate::alone`]).
///
/// # Errors
/// Returns why the run may not start, and what to do.
pub fn judge_execution(
    db_path: &std::path::Path,
    run: RunToJudge<'_>,
    require_binding: bool,
    daemon: Option<&str>,
    known: impl FnOnce() -> Known,
) -> Result<Judged, String> {
    let bindings = load(db_path)?;
    let place = || own_place(db_path, run, daemon);
    judge_bound(run, require_binding, &bindings, place, daemon, known)
}

/// What a run would wait for once an admin bound its plan over the API.
#[must_use]
pub fn once_bound(
    db_path: &std::path::Path,
    run: RunToJudge<'_>,
    by_an_agent: bool,
    daemon: Option<&str>,
    known: &Known,
) -> Waits {
    let place = own_place(db_path, run, daemon);
    let shape = shape_of(run, false, &place, daemon, known);
    let alone = shape
        .alone
        .filter(|_| !by_an_agent || shape.tier == Tier::T0);
    Waits {
        tier: alone.unwrap_or(shape.tier),
        needs_approval: alone.is_none(),
        stops: shape.stops,
        ends: shape.ends,
    }
}

/// Where a run goes, on a daemon in `daemon`.
fn own_place(db_path: &std::path::Path, run: RunToJudge<'_>, daemon: Option<&str>) -> Place {
    let asked = Asked {
        env: run.env,
        target: run.target,
        plan: Some((run.plan, run.injected)),
        daemon,
    };
    place_of(db_path, &asked)
}

/// What a bound plan gets: the tier of its approval, the tier it starts with
/// when it needs none, and what of the plan stops it.
struct Shape {
    tier: Tier,
    alone: Option<Tier>,
    stops: Vec<String>,
    ends: Option<Ending>,
}

/// The [`Shape`] of a run that goes to `place`, bound by a line of the
/// operator when `by_the_operator`, else by an admin over the API.
fn shape_of(
    run: RunToJudge<'_>,
    by_the_operator: bool,
    place: &Place,
    daemon: Option<&str>,
    known: &Known,
) -> Shape {
    let mut stops = known.not_as_it_says(run.plan, run.env);
    let measures = run.plan.only_measures() && stops.is_empty();
    let introspection = Introspection {
        only_measures: measures,
        ..introspect(run.plan)
    };
    let not_production = *place == Place::NotProduction;
    let tier_with = |introspection| {
        if !by_the_operator && !not_production {
            return Tier::T3;
        }
        classify(&TierInput {
            env: run.env.into(),
            catalog_matched: false,
            introspection,
        })
    };
    let tier = tier_with(introspection.clone());
    if measures {
        return Shape {
            tier,
            alone: (tier == Tier::T0).then_some(tier),
            stops,
            ends: None,
        };
    }
    let ends = known
        .how_it_ends(run.plan)
        .map_err(|found| stops.extend(found))
        .ok();
    // An approval counts each action of the method. A start with none leaves
    // out a step that waits, and the undo of an earlier fault.
    let counted = introspect(&known.without_waits_and_undos(run.plan));
    let tier_alone = tier_with(Introspection {
        fault_count: counted.fault_count,
        fault_kinds: counted.fault_kinds,
        ..introspection
    });
    // A server that nobody named counts as production here, also with a line
    // of the operator.
    let alone = tier_alone < Tier::T3 && daemon.is_some() && not_production && stops.is_empty();
    Shape {
        tier,
        alone: alone.then_some(tier_alone),
        stops,
        ends,
    }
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
    run: RunToJudge<'_>,
    require_binding: bool,
    bindings: &[Binding],
    place: impl FnOnce() -> Place,
    daemon: Option<&str>,
    known: impl FnOnce() -> Known,
) -> Result<Judged, String> {
    if run.env.trim().is_empty() {
        return Err(
            "The run names no environment, so Tumult does not know where it goes. Give the \
             name of the environment, such as dev."
                .into(),
        );
    }
    let hash = execution_hash(run.plan, run.injected)?;
    let mut of_the_run: Vec<&Binding> = bindings
        .iter()
        .filter(|one| one.is_for(&hash, run.env, run.target))
        .collect();
    if of_the_run.is_empty() && require_binding {
        return Err(not_bound(run.env, run.target));
    }
    // A line of the operator says more than a click, so it comes first.
    of_the_run.sort_by_key(|one| !one.is_of_the_operator());
    let Some(binding) = of_the_run.first() else {
        return Ok(waits_for_an_admin(Vec::new()));
    };
    let known = known();
    if let Some(bound) = &binding.tools {
        let changed = crate::runs::changed_tools(bound, known.tools.as_ref());
        if !changed.is_empty() {
            return Ok(waits_for_an_admin(changed));
        }
    }
    let shape = shape_of(run, binding.is_of_the_operator(), &place(), daemon, &known);
    Ok(Judged {
        tier: shape.tier,
        is_allowed: true,
        stops: shape.stops,
        ends: shape.ends,
        allowed: shape.alone.map(|tier| Allowed((*binding).clone(), tier)),
    })
}

/// A run that no line lets start: nobody bound its plan, or what it was bound
/// with is not there any more, for `stops`.
fn waits_for_an_admin(stops: Vec<String>) -> Judged {
    Judged {
        tier: Tier::T3,
        is_allowed: false,
        stops,
        ends: None,
        allowed: None,
    }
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
    use tumult_core::tool_policy::Place as At;
    use tumult_core::types::{ActivityType, ExperimentTarget};

    use crate::alone::{Effect, Part, StepEffect};

    fn fault() -> Experiment {
        let action = tumult_core::types::Activity::default();
        Experiment {
            method: vec![action.clone()],
            rollbacks: vec![action],
            ..Experiment::default()
        }
    }

    /// A plan of one probe.
    fn look() -> Experiment {
        let mut plan = fault();
        plan.method[0].activity_type = ActivityType::Probe;
        plan.rollbacks.clear();
        plan
    }

    /// A line of the operator that binds `plan` to `env`.
    fn line(plan: &Experiment, env: &str) -> Binding {
        Binding {
            sha256: execution_hash(plan, &Default::default()).unwrap(),
            env: env.into(),
            ..Binding::default()
        }
    }

    fn clicked(plan: &Experiment, env: &str) -> Binding {
        Binding {
            id: Some("b-1".into()),
            bound_by: Some("root".into()),
            bound_at_ns: Some(1),
            ..line(plan, env)
        }
    }

    /// A lake with a real bindings file next to it.
    fn lake(bindings: &[Binding]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let file = lake.with_extension("execution-bindings.json");
        std::fs::write(file, serde_json::to_vec(bindings).unwrap()).unwrap();
        (dir, lake)
    }

    /// How a run of `plan` in `dev` is judged on a daemon in `daemon`, by the
    /// real file and the real place.
    fn judged(
        plan: &Experiment,
        bindings: &[Binding],
        daemon: Option<&str>,
        known: &Known,
    ) -> Judged {
        let (_dir, lake) = lake(bindings);
        let run = RunToJudge {
            plan,
            injected: &Default::default(),
            env: "dev",
            target: None,
        };
        judge_execution(&lake, run, false, daemon, || known.clone()).unwrap()
    }

    /// What each step of `plan` does, as it says itself.
    fn known(plan: &Experiment) -> Known {
        Known {
            steps: Some(crate::test_effects::by_the_label()(plan)),
            tools: None,
        }
    }

    /// The tier, and whether the run starts with no approval.
    fn seen(plan: &Experiment, binding: Binding, daemon: Option<&str>) -> (Tier, bool) {
        let judged = judged(plan, &[binding], daemon, &known(plan));
        (judged.tier, judged.starts_alone(false).is_some())
    }

    #[test]
    fn a_run_that_nobody_bound_waits_for_an_admin_whatever_it_says_it_is() {
        for plan in [fault(), look()] {
            let judged = judged(&plan, &[], Some("lab"), &Known::default());
            assert_eq!(judged, waits_for_an_admin(Vec::new()));
        }
    }

    /// A server that nobody named counts as production for a start with no
    /// approval, also when the operator wrote the line. The line still lowers
    /// the tier, as it did.
    #[test]
    fn a_fault_starts_alone_only_on_a_daemon_that_has_a_name_that_is_not_production() {
        for (daemon, click, by_the_operator) in [
            (None, (Tier::T3, false), (Tier::T1, false)),
            (Some("live"), (Tier::T3, false), (Tier::T1, false)),
            (Some("lab"), (Tier::T1, true), (Tier::T1, true)),
        ] {
            let plan = fault();
            assert_eq!(
                seen(&plan, clicked(&plan, "dev"), daemon),
                click,
                "{daemon:?}"
            );
            let line = line(&plan, "dev");
            assert_eq!(seen(&plan, line, daemon), by_the_operator, "{daemon:?}");
        }
    }

    #[test]
    fn a_plan_that_only_measures_starts_alone_by_a_click_only_in_a_test_place() {
        for (daemon, click) in [
            (None, (Tier::T3, false)),
            (Some("live"), (Tier::T3, false)),
            (Some("lab"), (Tier::T0, true)),
        ] {
            let plan = look();
            assert_eq!(
                seen(&plan, clicked(&plan, "dev"), daemon),
                click,
                "{daemon:?}"
            );
            // The word of the operator holds everywhere, as before.
            let line = line(&plan, "dev");
            assert_eq!(seen(&plan, line, daemon), (Tier::T0, true), "{daemon:?}");
        }
    }

    /// The word of the operator counts, also when an admin clicked first.
    #[test]
    fn a_line_of_the_operator_counts_before_a_click() {
        let plan = look();
        let both = [clicked(&plan, "dev"), line(&plan, "dev")];
        let judged = judged(&plan, &both, None, &known(&plan));
        let why = judged.starts_alone(false).unwrap();
        assert!(why.starts_with("the operator of the server"), "{why}");
    }

    /// A manifest says that the step acts. The label of the file is no proof,
    /// for a click, for a line of the operator and for an agent.
    #[test]
    fn a_fault_that_is_called_a_probe_never_counts_as_one_that_only_measures() {
        let known = Known {
            steps: Some(vec![StepEffect {
                place: At::Method(0),
                effect: Effect::Stays,
                in_the_method: Effect::Stays,
                undoes: false,
                is_known: true,
                part: Part::Counts,
            }]),
            tools: None,
        };
        let plan = look();
        for binding in [clicked(&plan, "dev"), line(&plan, "dev")] {
            let judged = judged(&plan, &[binding], Some("lab"), &known);
            assert_eq!(judged.tier, Tier::T1);
            assert_eq!(judged.starts_alone(false), None);
            assert_eq!(judged.starts_alone(true), None);
            let why = judged.stops.join("; ");
            assert!(
                why.contains("the method step 1 says that it is a probe"),
                "{why}"
            );
        }
        assert!(!known.only_measures(&plan));
        // Nor does one that nobody can tell of, as on a server that was told
        // nothing.
        assert!(!Known::default().only_measures(&plan));
        let click = [clicked(&plan, "dev")];
        let blind = judged(&plan, &click, Some("lab"), &Known::default());
        assert_eq!((blind.tier, blind.starts_alone(false)), (Tier::T1, None));
    }

    /// The plan with `change`, bound by an admin on a test server: whether it
    /// starts with no approval, and why not.
    fn changed(change: impl FnOnce(&mut Experiment)) -> (bool, String) {
        let mut plan = fault();
        change(&mut plan);
        let click = [clicked(&plan, "dev")];
        let judged = judged(&plan, &click, Some("lab"), &known(&plan));
        let alone = judged.starts_alone(false).is_some();
        (alone, judged.stops.join("; "))
    }

    #[test]
    fn a_plan_for_another_environment_than_the_run_waits() {
        let named = |env: &str| ExperimentTarget {
            system: "orders".into(),
            technology: None,
            environment: Some(env.into()),
            criticality: None,
            namespace: None,
            version: None,
        };
        for (env, alone) in [("dev", true), (" DEV ", true), ("staging", false)] {
            let (found, why) = changed(|plan| plan.target = Some(named(env)));
            assert_eq!(found, alone, "{env}: {why}");
            assert_eq!(why.contains("another environment"), !alone, "{env}: {why}");
        }
        // Also one that only measures, and one that the operator bound.
        let mut plan = look();
        plan.target = Some(named("staging"));
        for binding in [clicked(&plan, "dev"), line(&plan, "dev")] {
            assert_eq!(seen(&plan, binding, Some("lab")), (Tier::T1, false));
        }
    }

    #[test]
    fn a_tool_that_changed_since_the_click_makes_the_run_wait_with_the_reason() {
        let tools = |digest: &str| -> Option<crate::runs::Tools> {
            Some([("acme".to_string(), digest.to_string())].into())
        };
        let known = |digest| Known {
            tools: tools(digest),
            ..known(&fault())
        };
        let no_tools = Known {
            tools: None,
            ..known("1")
        };
        let click = Binding {
            tools: tools("1"),
            ..clicked(&fault(), "dev")
        };
        let click = [click];
        let same = judged(&fault(), &click, Some("lab"), &known("1"));
        assert!(same.is_allowed && same.starts_alone(false).is_some());
        for (now, words) in [
            (known("2"), "the tool acme changed"),
            (no_tools, "can not be read"),
        ] {
            let judged = judged(&fault(), &click, Some("lab"), &now);
            assert_eq!((judged.tier, judged.is_allowed), (Tier::T3, false));
            assert_eq!(judged.starts_alone(false), None);
            assert!(judged.stops[0].contains(words), "{:?}", judged.stops);
        }
        // A line of the operator, or of an older file, has none to compare.
        let line = [line(&fault(), "dev")];
        assert!(judged(&fault(), &line, Some("lab"), &known("2")).is_allowed);
    }

    #[test]
    fn an_agent_waits_for_a_person_when_the_plan_has_a_fault() {
        for (plan, alone) in [(fault(), false), (look(), true)] {
            let click = [clicked(&plan, "dev")];
            let judged = judged(&plan, &click, Some("lab"), &known(&plan));
            assert_eq!(judged.starts_alone(true).is_some(), alone);
            assert_eq!(judged.waits(true).needs_approval, !alone);
            assert!(!judged.waits(false).needs_approval);
        }
    }

    /// A start with no approval leaves the undo of the method and a wait out
    /// of its tier. An approval counts them, so an agent, production and a
    /// server that nobody named get the tier they had.
    #[test]
    fn an_undo_in_the_method_lowers_the_tier_only_of_a_run_that_starts_alone() {
        let mut undone = fault();
        let mut undo = undone.method[0].clone();
        undo.provider = tumult_core::types::Provider::Process {
            path: "undo".into(),
            arguments: Vec::new(),
            env: std::collections::HashMap::new(),
            timeout_s: None,
        };
        undone.method.push(undo);
        let mut waits = fault();
        waits.rollbacks.clear();
        let part = Part::Undoes {
            fault: 0,
            in_rollbacks: true,
        };
        for (plan, at, part) in [(undone, 1, part), (waits, 0, Part::Waits)] {
            let mut known = known(&plan);
            for step in known.steps.iter_mut().flatten() {
                if step.place == At::Method(at) {
                    (step.part, step.effect) = (part, Effect::NoFault);
                }
            }
            for (daemon, by_an_agent, expected) in [
                (Some("lab"), false, (Tier::T1, false)),
                (Some("lab"), true, (Tier::T3, true)),
                (Some("live"), false, (Tier::T3, true)),
                (None, false, (Tier::T3, true)),
            ] {
                let seen = |waits: Waits| (waits.tier, waits.needs_approval);
                for binding in [clicked(&plan, "dev"), line(&plan, "dev")] {
                    let judged = judged(&plan, &[binding], daemon, &known);
                    assert_eq!(judged.tier, Tier::T3, "{part:?} {daemon:?}");
                    assert_eq!(seen(judged.waits(by_an_agent)), expected, "{daemon:?}");
                }
                let (_dir, lake) = lake(&[]);
                let run = RunToJudge {
                    plan: &plan,
                    injected: &Default::default(),
                    env: "dev",
                    target: None,
                };
                let then = once_bound(&lake, run, by_an_agent, daemon, &known);
                assert_eq!(seen(then), expected, "{part:?} {daemon:?}");
            }
        }
    }

    #[test]
    fn what_a_click_would_change_is_told_before_it() {
        let (_dir, lake) = lake(&[]);
        let mut stays = fault();
        stays.rollbacks[0].activity_type = ActivityType::Probe;
        let then = |plan: &Experiment, agent, daemon| {
            let run = RunToJudge {
                plan,
                injected: &Default::default(),
                env: "dev",
                target: None,
            };
            let waits = once_bound(&lake, run, agent, daemon, &known(plan));
            (waits.tier, waits.needs_approval, waits.stops.len())
        };
        // The tier, whether a person still approves each run, and why.
        for (plan, agent, expected) in [
            (&look(), false, (Tier::T0, false, 0)),
            (&look(), true, (Tier::T0, false, 0)),
            (&fault(), false, (Tier::T1, false, 0)),
            (&fault(), true, (Tier::T1, true, 0)),
            (&stays, false, (Tier::T1, true, 1)),
        ] {
            assert_eq!(then(plan, agent, Some("lab")), expected);
            for daemon in [None, Some("live")] {
                let (tier, waits, _) = then(plan, agent, daemon);
                assert_eq!((tier, waits), (Tier::T3, true), "{daemon:?}");
            }
        }
    }

    #[test]
    fn a_binding_is_for_its_environment_and_its_target_and_a_scoped_user_needs_one() {
        let bound = Binding {
            target: Some("db-a".into()),
            ..line(&fault(), "staging")
        };
        let (_dir, lake) = lake(&[bound]);
        let ask = |plan: &Experiment, env, target, scoped| {
            let injected = Default::default();
            let run = RunToJudge {
                plan,
                injected: &injected,
                env,
                target,
            };
            judge_execution(&lake, run, scoped, None, || known(plan)).map(|judged| judged.tier)
        };
        assert_eq!(ask(&fault(), "staging", Some("db-a"), true), Ok(Tier::T2));
        assert!(is_bound(
            &lake,
            &fault(),
            &Default::default(),
            "staging",
            Some("db-a")
        )
        .unwrap());
        let mut other = fault();
        other.title = "changed".into();
        for (plan, env, target) in [
            (&fault(), "dev", Some("db-a")),
            (&fault(), "staging", Some("db-b")),
            (&fault(), "staging", None),
            (&other, "staging", Some("db-a")),
        ] {
            // Elsewhere it is unbound, and a scoped user is told whom to ask.
            assert_eq!(ask(plan, env, target, false), Ok(Tier::T3));
            assert!(!is_bound(&lake, plan, &Default::default(), env, target).unwrap());
            let said = ask(plan, env, target, true).unwrap_err();
            assert!(
                said.starts_with("An admin has to allow this test in"),
                "{said}"
            );
            assert!(said.contains("Ask an admin"), "{said}");
            // It does not tell where: the reader may not see that environment.
            assert_eq!(said.contains("staging"), env == "staging", "{said}");
        }
        assert!(ask(&fault(), " ", None, false).is_err());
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

    #[test]
    fn a_run_that_starts_alone_says_who_allowed_it_where_and_when() {
        let mut click = clicked(&fault(), "dev");
        click.bound_at_ns = Some(1_798_156_800_000_000_000);
        let mut said = |change: fn(&mut Binding)| {
            change(&mut click);
            Allowed(click.clone(), Tier::T1).in_words()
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
}
