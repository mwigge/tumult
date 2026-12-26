//! Which shipped test starts with no approval once an admin allowed it, and
//! what stops the others: the rule of `tumult_ingest::alone` with what the
//! manifests say, on the files as they ship.

use std::path::Path;

use tumult_core::types::Experiment;
use tumult_ingest::alone::Known;
use tumult_ingest::approvals::Tier;
use tumult_ingest::execution_policy::{once_bound, RunToJudge, Waits};
use tumult_intelligence::agent_policy::effects_of;

fn shipped(path: &str) -> Experiment {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let text = std::fs::read_to_string(root.join(path)).unwrap();
    tumult_core::engine::parse_experiment(&text).unwrap()
}

/// What a run of `plan` waits for on a test server once an admin allowed it.
fn once_allowed(plan: &Experiment) -> Waits {
    let known = Known {
        steps: Some(effects_of(plan, None)),
        tools: None,
    };
    let env = plan.target.as_ref().and_then(|t| t.environment.clone());
    let env = env.unwrap_or_else(|| "dev".into());
    let run = RunToJudge {
        plan,
        injected: &std::collections::HashMap::new(),
        env: &env,
        target: None,
    };
    once_bound(Path::new("/no/lake"), run, false, Some("lab"), &known)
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
