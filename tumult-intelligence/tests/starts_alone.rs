//! Which shipped test starts with no approval once an admin allowed it, and
//! what stops the others: the rule of `tumult_ingest::alone` with what the
//! manifests say, on the files as they ship.

use std::path::Path;

use tumult_core::types::Experiment;
use tumult_ingest::alone::Known;
use tumult_ingest::approvals::Tier;
use tumult_ingest::execution_policy::{judge_execution, once_bound, RunToJudge, Waits};
use tumult_intelligence::agent_policy::effects_of;

fn shipped(path: &str) -> Experiment {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let text = std::fs::read_to_string(root.join(path)).unwrap();
    tumult_core::engine::parse_experiment(&text).unwrap()
}

/// What a run of `plan` waits for on a test server once an admin allowed it.
fn once_allowed(plan: &Experiment) -> Waits {
    let env = plan.target.as_ref().and_then(|t| t.environment.clone());
    let env = env.unwrap_or_else(|| "dev".into());
    once_allowed_in(plan, &env, Some("lab"), false)
}

/// The same in `env`, on a daemon in `daemon`.
fn once_allowed_in(plan: &Experiment, env: &str, daemon: Option<&str>, by_an_agent: bool) -> Waits {
    let known = Known {
        steps: Some(effects_of(plan, None)),
        tools: None,
    };
    let run = RunToJudge {
        plan,
        injected: &std::collections::HashMap::new(),
        env,
        target: None,
    };
    once_bound(Path::new("/no/lake"), run, by_an_agent, daemon, &known)
}

/// The plan with `method`, `rollbacks` and `more`, each as TOON-shaped JSON.
fn plan(
    method: &serde_json::Value,
    rollbacks: &serde_json::Value,
    more: &serde_json::Value,
) -> Experiment {
    let mut plan = serde_json::json!({"title": "t", "method": method, "rollbacks": rollbacks});
    for (name, value) in more.as_object().unwrap() {
        plan[name] = value.clone();
    }
    serde_json::from_value(plan).unwrap()
}

/// The step `plugin::function`, which says that it is `kind`.
fn step(kind: &str, id: &str) -> serde_json::Value {
    let (plugin, function) = id.split_once("::").unwrap();
    serde_json::json!({
        "name": id, "activity_type": kind,
        "provider": {"type": "native", "plugin": plugin, "function": function},
    })
}

fn program(kind: &str, argument: &str) -> serde_json::Value {
    serde_json::json!({
        "name": "sh", "activity_type": kind,
        "provider": {"type": "process", "path": "sh", "arguments": ["-c", argument]},
    })
}

const KILL: &str = "tumult-containers::pause-container";
const UNDO: &str = "tumult-containers::unpause-container";
const ENDS: &str = "tumult-stress::cpu-stress";
const NOOP: &str = "tumult-hold::noop";
const LOOK: &str = "tumult-http::check";

fn none() -> serde_json::Value {
    serde_json::json!({})
}

/// The first tests that a new user meets.
#[test]
fn the_starter_and_the_steps_of_the_demo_gameday_start_alone_once_allowed() {
    let gameday = "demo/kronika/experiments";
    for (path, alone) in [
        (
            "tumult-authoring/src/templates/starter.toon".to_string(),
            true,
        ),
        (format!("{gameday}/api-worker-freeze.toon"), true),
        (format!("{gameday}/queue-dependency-loss.toon"), true),
        (format!("{gameday}/service-partition.toon"), true),
        // Two kinds of fault: tier T3, as before.
        (format!("{gameday}/worker-process-kill.toon"), false),
        (
            "scripts/docs-shots/experiments/mq-consumer-pause.toon".into(),
            true,
        ),
        ("demo/experiments/demo-ssh.toon".into(), false),
    ] {
        let waits = once_allowed(&shipped(&path));
        assert_eq!(!waits.needs_approval, alone, "{path}: {waits:?}");
        // A test that waits always says what stops it.
        assert_eq!(waits.stops.is_empty(), alone, "{path}: {waits:?}");
    }
}

#[test]
fn what_a_plan_lacks_to_start_alone_is_told_with_what_to_change() {
    let one = |id| serde_json::json!([step("action", id)]);
    let guard =
        |probe: serde_json::Value| serde_json::json!({"guards": [{"name": "g", "probe": probe}]});
    let looks = |probe: serde_json::Value| serde_json::json!({"steady_state_hypothesis": {"title": "h", "probes": [probe]}});
    let control = |id: &str| serde_json::json!({"controls": [{"name": "c", "provider": step("action", id)["provider"]}]});
    let tool = |name: &str| {
        let mut step = step("action", "tumult-ssh::run_tool");
        step["provider"]["arguments"] =
            serde_json::json!({"plugin": "tumult-stress", "function": name});
        step
    };
    let two = |a, b| serde_json::json!([a, b]);
    let program_control = serde_json::json!({
        "controls": [{"name": "c", "provider": program("action", "x")["provider"]}],
    });
    for (method, rollbacks, more, stops) in [
        (one(KILL), one(UNDO), none(), None),
        (one(ENDS), one(NOOP), none(), None),
        (
            one(KILL),
            one(NOOP),
            none(),
            Some("the fault of the method step 1 stays"),
        ),
        (
            one(KILL),
            serde_json::json!([step("probe", LOOK)]),
            none(),
            Some("stays"),
        ),
        (
            one(ENDS),
            serde_json::json!([]),
            none(),
            Some("it has no rollbacks"),
        ),
        // A fault where the undo belongs, with a fault to undo and without.
        (
            one(KILL),
            two(step("action", UNDO), step("action", ENDS)),
            none(),
            Some("the rollback 2 acts"),
        ),
        (
            serde_json::json!([step("probe", LOOK)]),
            serde_json::json!([program("action", "rm")]),
            none(),
            Some("the rollback 1 acts"),
        ),
        (
            one(KILL),
            one(UNDO),
            control("tumult-rehearsal::write-file"),
            None,
        ),
        (
            one(KILL),
            one(UNDO),
            control(KILL),
            Some("the control 1 is no probe"),
        ),
        (
            one(KILL),
            one(UNDO),
            program_control,
            Some("the control 1 is no probe"),
        ),
        (one(KILL), one(UNDO), guard(step("probe", LOOK)), None),
        (
            one(KILL),
            one(UNDO),
            guard(step("action", KILL)),
            Some("the guard 1"),
        ),
        (
            one(KILL),
            one(UNDO),
            guard(program("probe", "true")),
            Some("the guard 1"),
        ),
        // No manifest has it, so nobody can tell.
        (
            one(KILL),
            one(UNDO),
            guard(step("probe", "acme::look")),
            Some("the guard 1"),
        ),
        (one(KILL), one(UNDO), looks(step("probe", LOOK)), None),
        (
            one(KILL),
            one(UNDO),
            looks(step("action", KILL)),
            Some("the steady-state probe 1"),
        ),
        // One program, one function: two kinds by what they are told to do.
        (
            two(program("action", "a"), program("action", "b")),
            one(UNDO),
            none(),
            Some("more than one kind of fault, in method step 1, method step 2"),
        ),
        (
            two(program("action", "a"), program("action", "a")),
            one(UNDO),
            none(),
            None,
        ),
        (
            two(tool("cpu-stress"), tool("io-stress")),
            one(UNDO),
            none(),
            Some("more than one kind"),
        ),
        (
            two(tool("cpu-stress"), tool("cpu-stress")),
            one(UNDO),
            none(),
            None,
        ),
    ] {
        let plan = plan(&method, &rollbacks, &more);
        let waits = once_allowed(&plan);
        let said = waits.stops.join("; ");
        assert_eq!(waits.needs_approval, stops.is_some(), "{plan:?}: {said}");
        assert!(
            said.contains(stops.unwrap_or_default()),
            "{stops:?}: {said}"
        );
    }
}

/// The label of the file is no proof, and it can not be allowed as it is.
#[test]
fn a_fault_that_is_called_a_probe_waits_and_is_told_to_change() {
    for id in [KILL, "tumult-pumba::netem-loss", "tumult-ssh::execute"] {
        let plan = plan(
            &serde_json::json!([step("probe", id)]),
            &serde_json::json!([]),
            &none(),
        );
        let waits = once_allowed(&plan);
        assert!(
            waits.needs_approval && waits.tier == Tier::T1,
            "{id}: {waits:?}"
        );
        assert!(
            waits.stops[0].contains("the method step 1 says that it is a probe"),
            "{waits:?}"
        );
    }
    let plan = plan(
        &serde_json::json!([step("probe", LOOK)]),
        &serde_json::json!([]),
        &none(),
    );
    assert_eq!(once_allowed(&plan).tier, Tier::T0);
}

/// A load ends by itself, and a fault next to it has to end too.
#[test]
fn a_load_starts_alone_and_next_to_a_fault_only_when_the_fault_ends() {
    let load = || serde_json::json!({"load": {"tool": "k6", "script": "a.js"}});
    let none = || serde_json::json!([]);
    let one = |id| serde_json::json!([step("action", id)]);
    for (method, rollbacks, alone) in [
        (none(), none(), true),
        (one(KILL), one(UNDO), true),
        (one(KILL), one(NOOP), false),
        (one(KILL), none(), false),
    ] {
        let waits = once_allowed(&plan(&method, &rollbacks, &load()));
        assert_eq!(!waits.needs_approval, alone, "{waits:?}");
    }
}

/// The shipped tests that undo their fault in the method, and the ones that
/// only wait. An undo of the method does not run when the run stops early, so
/// the rollbacks have it too. A test without it there waits.
#[test]
fn a_shipped_test_with_its_undo_in_the_method_starts_alone_when_a_rollback_undoes_it_too() {
    let starts = [
        "demo/experiments/demo-container.toon",
        "demo/experiments/demo-net.toon",
        "demo/kronika/experiments/disk-pressure.toon",
        "examples/aws-fis-experiment.toon",
        "examples/azure-chaos.toon",
        "examples/container-pause-recovery.toon",
        "examples/dns-redirect-chaos.toon",
        "examples/net-chaos.toon",
        "examples/network-latency.toon",
        "tumult-authoring/src/templates/container-pause.toon",
        "tumult-authoring/src/templates/net-latency.toon",
        // These only wait.
        "scripts/docs-shots/experiments/dr-config-replica-kill.toon",
        "scripts/docs-shots/experiments/mq-backlog-drain.toon",
        "scripts/docs-shots/experiments/mq-broker-restart.toon",
        "scripts/proof/rip-phase2/dr-breach.toon",
        "scripts/proof/rip-phase2/dr-objectives.toon",
        "scripts/proof/rip-phase4/checkout-blackout.toon",
        "scripts/proof/rip-phase4/checkout-hung.toon",
        "scripts/proof/rip-phase4/checkout-soak-blackout.toon",
        "scripts/proof/rip-phase4/checkout-unreachable.toon",
        "tumult-authoring/src/templates/agentic-smoke.toon",
    ];
    for path in starts {
        let waits = once_allowed(&shipped(path));
        assert!(!waits.needs_approval, "{path}: {waits:?}");
        // The page shows no tier that asks for an admin next to it.
        assert!(waits.tier < Tier::T3, "{path}: {waits:?}");
    }
    let kinds = "more than one kind of action";
    for (path, why) in [
        (
            "demo/kronika/experiments/worker-process-kill.toon",
            "the method step 3 undoes the fault of the method step 1, and no rollback does the \
             same",
        ),
        // The step before the fault prepares it, and undoes nothing.
        ("examples/process-kill.toon", kinds),
        ("examples/pg-under-load.toon", kinds),
        ("examples/redis-chaos.toon", kinds),
        (
            "resilience-lab/reslab/experiments/gameday-fallback.toon",
            kinds,
        ),
        (
            "scripts/docs-shots/experiments/dr-config-restore.toon",
            "it has no rollbacks",
        ),
        ("tumult-authoring/src/templates/redis-flush.toon", "stays"),
    ] {
        let waits = once_allowed(&shipped(path));
        assert!(waits.needs_approval, "{path}: {waits:?}");
        let said = waits.stops.join("; ");
        assert!(said.contains(why), "{path}: {said}");
    }
}

/// The step `id` with `arguments`.
fn with(id: &str, arguments: serde_json::Value) -> serde_json::Value {
    let mut step = step("action", id);
    step["provider"]["arguments"] = arguments;
    step
}

fn on(id: &str, container: &str) -> serde_json::Value {
    with(id, serde_json::json!({"container_id": container}))
}

#[test]
fn an_undo_in_the_method_counts_only_after_its_own_fault_and_with_a_rollback() {
    let behind = |mut step: serde_json::Value| {
        step["background"] = true.into();
        step
    };
    let kinds = Some("more than one kind of action, in method step 1, method step 2");
    let stays = |at| Some(format!("the fault of the method step {at} is not undone"));
    let kinds = || kinds.map(ToString::to_string);
    for (method, rollbacks, stops) in [
        (
            vec![on(KILL, "a"), on(UNDO, "a")],
            vec![on(UNDO, "a")],
            None,
        ),
        // It comes first, it is for another container, or one of the two runs
        // in the background, so nobody knows which one comes first.
        (
            vec![on(UNDO, "a"), on(KILL, "a")],
            vec![on(UNDO, "a")],
            kinds(),
        ),
        (
            vec![on(KILL, "a"), on(UNDO, "b")],
            vec![on(UNDO, "a")],
            kinds(),
        ),
        (
            vec![behind(on(KILL, "a")), on(UNDO, "a")],
            vec![on(UNDO, "a")],
            kinds(),
        ),
        (
            vec![on(KILL, "a"), behind(on(UNDO, "a"))],
            vec![on(UNDO, "a")],
            kinds(),
        ),
        // The rollbacks undo another one, or nothing.
        (
            vec![on(KILL, "a"), on(UNDO, "a")],
            vec![on(UNDO, "b")],
            Some(
                "the method step 2 undoes the fault of the method step 1, and no rollback does \
                 the same"
                    .into(),
            ),
        ),
        (
            vec![on(KILL, "a"), on(UNDO, "a")],
            vec![step("action", NOOP)],
            Some("no rollback undoes it".into()),
        ),
        // Two faults, and the method undoes one of them.
        (
            vec![on(KILL, "a"), on(KILL, "b"), on(UNDO, "a")],
            vec![on(UNDO, "a")],
            stays(2),
        ),
        (
            vec![on(KILL, "a"), on(UNDO, "a"), on(KILL, "a")],
            vec![on(UNDO, "a")],
            stays(3),
        ),
        (
            vec![on(KILL, "a"), on(KILL, "b"), on(UNDO, "b"), on(UNDO, "a")],
            vec![on(UNDO, "a"), on(UNDO, "b")],
            None,
        ),
        // A step that says that it is a probe undoes nothing.
        (
            vec![on(KILL, "a"), on(UNDO, "a")],
            vec![{
                let mut probe = on(UNDO, "a");
                probe["activity_type"] = "probe".into();
                probe
            }],
            Some("no rollback undoes it".into()),
        ),
        // Also next to a rollback that undoes something else.
        (
            vec![on(KILL, "a"), on(UNDO, "a")],
            vec![on(UNDO, "b"), {
                let mut probe = on(UNDO, "a");
                probe["activity_type"] = "probe".into();
                probe
            }],
            Some("no rollback does the same".into()),
        ),
        // The undo of another plugin is another kind, as before.
        (
            vec![on(KILL, "a"), step("action", "tumult-network::reset-tc")],
            vec![on(UNDO, "a")],
            kinds(),
        ),
    ] {
        let plan = plan(&method.into(), &rollbacks.into(), &none());
        let waits = once_allowed(&plan);
        let said = waits.stops.join("; ");
        assert_eq!(waits.needs_approval, stops.is_some(), "{plan:?}: {said}");
        let why = stops.unwrap_or_default();
        assert!(said.contains(&why), "{why}: {said}");
    }
}

#[test]
fn a_step_that_only_waits_is_no_fault_and_asks_for_no_rollback() {
    let hold = || step("action", "tumult-hold::hold");
    let noop = || step("action", NOOP);
    for (method, rollbacks, alone) in [
        (vec![hold()], vec![], true),
        (vec![hold(), noop()], vec![], true),
        // Next to a fault it changes nothing: the fault needs what it needs.
        (vec![on(KILL, "a"), hold()], vec![on(UNDO, "a")], true),
        (vec![on(KILL, "a"), hold()], vec![hold()], false),
        (vec![step("action", ENDS), hold()], vec![], false),
        (
            vec![hold(), on(KILL, "a"), step("action", ENDS)],
            vec![on(UNDO, "a")],
            false,
        ),
    ] {
        let plan = plan(&method.into(), &rollbacks.into(), &none());
        let waits = once_allowed(&plan);
        assert_eq!(!waits.needs_approval, alone, "{plan:?}: {waits:?}");
        assert_eq!(waits.stops.is_empty(), alone, "{plan:?}: {waits:?}");
    }
}

/// What stays strict: production, a server that nobody named, an agent, and a
/// run that nobody allowed. Each one waits, and with the tier it had.
#[test]
fn elsewhere_such_a_test_waits_as_before() {
    let undone = plan(
        &serde_json::json!([on(KILL, "a"), on(UNDO, "a")]),
        &serde_json::json!([on(UNDO, "a")]),
        &none(),
    );
    let waits_only = plan(
        &serde_json::json!([step("action", "tumult-hold::hold")]),
        &serde_json::json!([]),
        &none(),
    );
    for plan in [undone, waits_only] {
        for (env, daemon, by_an_agent) in [
            ("production", Some("lab"), false),
            ("dev", Some("production"), false),
            ("dev", None, false),
            ("dev", Some("lab"), true),
        ] {
            let waits = once_allowed_in(&plan, env, daemon, by_an_agent);
            assert!(waits.needs_approval, "{env} {daemon:?}: {waits:?}");
            assert_eq!(waits.tier, Tier::T3, "{env} {daemon:?}: {waits:?}");
        }
        let run = RunToJudge {
            plan: &plan,
            injected: &std::collections::HashMap::new(),
            env: "dev",
            target: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let unbound = judge_execution(&lake, run, false, Some("lab"), Known::default).unwrap();
        assert_eq!(unbound.tier, Tier::T3);
        assert_eq!(unbound.starts_alone(false), None);
    }
}
