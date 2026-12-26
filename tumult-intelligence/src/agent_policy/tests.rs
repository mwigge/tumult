use std::collections::HashMap;

use serde_json::json;
use tumult_core::types::{ExperimentTarget, Guard};

use super::*;

fn script(plugin: &str, function: &str) -> Provider {
    Provider::Script {
        plugin: plugin.into(),
        function: function.into(),
        arguments: HashMap::new(),
        timeout_s: None,
    }
}

fn native(plugin: &str, function: &str) -> Provider {
    Provider::Native {
        plugin: plugin.into(),
        function: function.into(),
        arguments: [("text".to_string(), json!("nothing"))].into(),
    }
}

fn step(name: &str, activity_type: ActivityType, provider: Provider) -> Activity {
    Activity {
        name: name.into(),
        activity_type,
        provider,
        ..Activity::default()
    }
}

fn action(name: &str, provider: Provider) -> Activity {
    step(name, ActivityType::Action, provider)
}

/// An experiment whose method is `method` and that has nothing else.
fn bare(method: Vec<Activity>) -> Experiment {
    Experiment {
        title: "a test".into(),
        method,
        ..Experiment::default()
    }
}

fn a_guard() -> Guard {
    Guard {
        name: "healthy".into(),
        probe: step(
            "look",
            ActivityType::Probe,
            script("tumult-containers", "container-status"),
        ),
        min_breaches: 2,
        back_within_s: None,
    }
}

/// `bare` with all an agent has to say of a fault.
fn whole(method: Vec<Activity>) -> Experiment {
    Experiment {
        guards: vec![a_guard()],
        rollbacks: vec![action(
            "start",
            script("tumult-containers", "start-container"),
        )],
        target: Some(ExperimentTarget {
            system: "shop".into(),
            technology: None,
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        blast_radius: Some("One container".into()),
        ..bare(method)
    }
}

fn rules(experiment: &Experiment) -> Vec<&'static str> {
    lacks(experiment, Asked::default())
        .into_iter()
        .map(|lack| lack.rule)
        .collect()
}

fn stop() -> Vec<Activity> {
    vec![action(
        "stop",
        script("tumult-containers", "stop-container"),
    )]
}

#[test]
fn a_fault_with_nothing_else_lacks_all_four_in_order() {
    let found = lacks(&bare(stop()), Asked::default());

    let rules: Vec<_> = found.iter().map(|lack| lack.rule).collect();
    assert_eq!(
        rules,
        [
            "agent.guard",
            "agent.rollback",
            "agent.environment",
            "agent.blast_radius"
        ]
    );
    let says = |at: usize, words: &str| {
        assert!(found[at].reason.contains(words), "{}", found[at].reason);
    };
    says(0, "Add one under guards");
    says(1, "step 'stop' does not end by itself");
    says(2, "Add environment under target");
    says(3, "under blast_radius");
    // Each says what is wrong, then what to do, in sentences of their own.
    for lack in &found {
        let (_, next) = lack.reason.split_once(". ").expect("a next step");
        assert!(next.starts_with("Add "), "{}", lack.reason);
    }
}

#[test]
fn a_fault_with_all_four_lacks_nothing_and_each_one_is_asked_for_alone() {
    let whole = whole(stop());
    assert_eq!(rules(&whole), Vec::<&str>::new());

    let mut one = whole.clone();
    one.guards.clear();
    assert_eq!(rules(&one), [RULE_GUARD]);
    let mut one = whole.clone();
    one.rollbacks.clear();
    assert_eq!(rules(&one), [RULE_ROLLBACK]);
    for blank in [None, Some(" ".to_string())] {
        let mut one = whole.clone();
        one.target.as_mut().unwrap().environment = blank.clone();
        assert_eq!(rules(&one), [RULE_ENVIRONMENT]);
        let mut one = whole.clone();
        one.blast_radius = blank;
        assert_eq!(rules(&one), [RULE_BLAST_RADIUS]);
    }
    let mut one = whole;
    one.target = None;
    assert_eq!(rules(&one), [RULE_ENVIRONMENT]);
}

#[test]
fn a_rollback_that_only_waits_undoes_nothing() {
    let mut waits = whole(stop());
    waits.rollbacks = vec![action("rest", native("tumult-hold", "noop"))];
    assert_eq!(rules(&waits), [RULE_ROLLBACK]);
}

#[test]
fn a_fault_that_ends_by_itself_needs_no_rollback() {
    for (plugin, function) in [
        ("tumult-stress", "cpu-stress"),
        // From the fit table of the generator.
        ("tumult-db-redis", "block-clients"),
    ] {
        let mut ends = whole(vec![action("load", script(plugin, function))]);
        ends.rollbacks.clear();
        assert_eq!(rules(&ends), Vec::<&str>::new(), "{plugin}::{function}");
        ends.guards.clear();
        assert_eq!(rules(&ends), [RULE_GUARD], "{plugin}::{function}");
    }
}

#[test]
fn a_plan_with_no_fault_lacks_nothing() {
    let quiet = [
        action("wait", native("tumult-hold", "hold")),
        action("undo", script("tumult-containers", "start-container")),
        action("write", script("tumult-rehearsal", "write-file")),
        action("test", script("tumult-timewarp", "token-ttl")),
        // A probe that its step calls an action.
        action("look", script("tumult-db-redis", "redis-ping")),
    ];
    assert_eq!(lacks(&bare(quiet.to_vec()), Asked::default()), []);
}

/// Nothing knows what a program does, nor a plugin that no folder has: there
/// the step says it. A request and a command on another machine always act.
#[test]
fn what_no_manifest_knows_is_a_fault_when_its_step_acts() {
    let process = Provider::Process {
        path: "touch".into(),
        arguments: vec![],
        env: HashMap::new(),
        timeout_s: None,
    };
    for (provider, always) in [
        (script("acme", "break"), false),
        (process, false),
        (native("tumult-http", "send"), true),
        (native("tumult-ssh", "execute"), true),
        (native("tumult-ssh", "run_tool"), true),
    ] {
        let acts = bare(vec![action("act", provider.clone())]);
        let reads = bare(vec![step("read", ActivityType::Probe, provider)]);
        assert!(rules(&acts).contains(&RULE_ROLLBACK), "{acts:?}");
        assert_eq!(rules(&reads).contains(&RULE_ROLLBACK), always, "{reads:?}");
    }
}

/// The manifest of a plugin of the operator says which functions act.
#[test]
fn a_plugin_of_the_operator_acts_as_its_manifest_says() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("own");
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: own\nversion: 0.1.0\ndescription: d\nactions[1]:\n  - name: break-it\n    \
         script: scripts/a.sh\n    description: d\nprobes[1]:\n  - name: look\n    script: \
         scripts/a.sh\n    description: d\n",
    )
    .unwrap();
    std::fs::write(folder.join("scripts/a.sh"), "echo x\n").unwrap();
    let none: [&Provider; 0] = [];
    let policy = tumult_test_utils::tool_policy_allowing_plugins(home.path(), &[&folder], none);
    let known = Asked {
        policy: Some(&policy),
        ..Asked::default()
    };
    let hidden = bare(vec![step(
        "x",
        ActivityType::Probe,
        script("own", "break-it"),
    )]);
    let looks = bare(vec![action("x", script("own", "look"))]);
    let mut undone = whole(stop());
    undone.rollbacks = vec![action("undo", script("own", "break-it"))];
    let mut looked = undone.clone();
    looked.rollbacks = vec![action("undo", script("own", "look"))];

    assert_eq!(lacks(&hidden, known).len(), 4);
    assert_eq!(lacks(&looks, known), []);
    assert_eq!(lacks(&undone, known), []);
    assert_eq!(lacks(&looked, known)[0].rule, RULE_ROLLBACK);
    assert_eq!(warning_lines(&hidden, Some(&policy)).len(), 5);
    // Without the policy the type of the step is all there is.
    assert_eq!(lacks(&hidden, Asked::default()), []);
}

/// The same fault in each place of a plan.
#[test]
fn a_fault_is_a_fault_in_every_place_of_a_plan() {
    use tumult_core::types::{Control, Hypothesis};
    let kill = || action("kill", script("tumult-containers", "kill-container"));
    let rest = || action("rest", native("tumult-hold", "noop"));
    let mut background = kill();
    background.background = true;
    let with = |change: &dyn Fn(&mut Experiment)| {
        let mut plan = bare(vec![rest()]);
        change(&mut plan);
        plan
    };
    let plans = [
        with(&|plan| plan.method.push(kill())),
        with(&|plan| plan.method.push(background.clone())),
        with(&|plan| plan.rollbacks.push(kill())),
        with(&|plan| {
            plan.steady_state_hypothesis = Some(Hypothesis {
                title: "up".into(),
                probes: vec![kill()],
            });
        }),
        with(&|plan| {
            plan.controls.push(Control {
                name: "kill".into(),
                provider: kill().provider,
            });
        }),
    ];
    for plan in &plans {
        assert_eq!(rules(plan).len(), 4, "{plan:?}");
    }
    let guarded = with(&|plan| {
        plan.guards.push(Guard {
            probe: kill(),
            ..a_guard()
        });
    });
    assert_eq!(rules(&guarded).len(), 3, "it has a guard, of a kind");
    let mut ends = bare(vec![rest()]);
    ends.rollbacks = vec![action("load", script("tumult-stress", "cpu-stress"))];
    assert!(rules(&ends).contains(&RULE_GUARD), "{ends:?}");
}

/// A load is no fault. A control that a manifest knows to look, or that
/// waits, is none either.
#[test]
fn a_load_and_a_control_that_looks_are_no_fault() {
    use tumult_core::types::Control;
    let mut plan = bare(vec![]);
    plan.load = serde_json::from_value(
        json!({"tool": "k6", "script": "a.js", "vus": 1, "duration_s": 1.0}),
    )
    .unwrap();
    for provider in [
        native("tumult-hold", "noop"),
        script("tumult-containers", "container-status"),
    ] {
        let name = "log".into();
        plan.controls.push(Control { name, provider });
    }
    assert_eq!(lacks(&plan, Asked::default()), []);
}

/// Of a fault that stays: what undoes it, and what only looks like it.
#[test]
fn an_undo_is_an_action_that_is_no_fault() {
    let with = |rollback: Activity| {
        let mut plan = whole(stop());
        plan.rollbacks = vec![rollback];
        rules(&plan)
    };
    let process = |path: &str| Provider::Process {
        path: path.into(),
        arguments: vec![],
        env: HashMap::new(),
        timeout_s: None,
    };
    let mut go_on = script("tumult-containers", "kill-container");
    if let Provider::Script { arguments, .. } = &mut go_on {
        arguments.insert("signal".into(), json!("SIGCONT"));
    }
    for undo in [
        script("tumult-containers", "start-container"),
        native("tumult-http", "send"),
        native("tumult-ssh", "execute"),
        native("tumult-kubernetes", "scale_deployment"),
        script("tumult-db-postgres", "restore"),
        script("acme", "mend"),
        process("undo"),
        go_on,
    ] {
        assert_eq!(
            with(action("undo", undo.clone())),
            Vec::<&str>::new(),
            "{undo:?}"
        );
    }
    for none in [
        action("look", script("tumult-containers", "container-status")),
        step("look", ActivityType::Probe, process("undo")),
        action("wait", native("tumult-hold", "hold")),
        action("again", script("tumult-containers", "kill-container")),
        action("load", script("tumult-stress", "cpu-stress")),
    ] {
        assert_eq!(with(none.clone()), [RULE_ROLLBACK], "{none:?}");
    }
}

#[test]
fn a_guard_that_can_not_stop_a_run_is_no_guard() {
    let with = |guards: Vec<Guard>| {
        let mut plan = whole(stop());
        plan.guards = guards;
        rules(&plan)
    };
    let patient = |min_breaches| Guard {
        min_breaches,
        ..a_guard()
    };
    let mut waits = a_guard();
    waits.probe.provider = native("tumult-hold", "noop");

    assert_eq!(with(vec![waits.clone()]), [RULE_GUARD]);
    assert_eq!(with(vec![patient(MAX_GUARD_BREACHES + 1)]), [RULE_GUARD]);
    assert_eq!(with(vec![patient(MAX_GUARD_BREACHES)]), Vec::<&str>::new());
    assert_eq!(with(vec![waits, a_guard()]), Vec::<&str>::new());
}

#[test]
fn a_fault_runs_in_the_environment_of_its_plan() {
    let plan = whole(stop());
    let run_in = |environment| Asked {
        environment: Some(environment),
        ..Asked::default()
    };

    assert_eq!(lacks(&plan, run_in("staging")), []);
    assert_eq!(lacks(&plan, run_in(" Staging")), []);
    let elsewhere = lacks(&plan, run_in("prod"));
    assert_eq!(elsewhere.len(), 1);
    assert_eq!(elsewhere[0].rule, RULE_ENVIRONMENT);
    let reason = &elsewhere[0].reason;
    assert!(
        reason.contains("'prod'") && !reason.contains("staging"),
        "{reason}"
    );
    assert_eq!(lacks(&bare(vec![]), run_in("prod")), [], "no fault");
}

#[test]
fn two_faults_that_stay_are_both_named() {
    let mut two = stop();
    two.push(action("kill", script("tumult-process", "kill-process")));
    let mut two = whole(two);
    two.rollbacks.clear();

    let reason = lacks(&two, Asked::default()).remove(0).reason;

    assert!(
        reason.contains(
            "the faults of step 'stop' and step 'kill' do not end by themselves, and nothing \
             undoes them. Add an action that undoes each of them under rollbacks"
        ),
        "{reason}"
    );
}

#[test]
fn a_person_reads_a_head_line_and_one_line_for_each_lack() {
    let mut one = whole(stop());
    one.guards.clear();
    one.blast_radius = None;

    let lines = warning_lines(&one, None);

    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(
        lines[0].starts_with("Only for AI agents: a person can run this. "),
        "{lines:?}"
    );
    assert!(
        lines[1].starts_with("  the plan has a fault and no guard"),
        "{lines:?}"
    );
    assert!(lines[2].contains("blast_radius"), "{lines:?}");
    assert_eq!(warning_lines(&whole(stop()), None), Vec::<String>::new());
}

/// A name that no plugin has would give a fault a pass, or none.
#[test]
fn each_function_the_lists_name_is_an_action_of_a_bundled_plugin() {
    let named = NO_FAULT
        .iter()
        .chain(&OWN_CLOCK)
        .chain(&ENDS_BY_ITSELF)
        .chain(&UNDO_IN_A_ROLLBACK);
    let unknown: Vec<_> = named.filter(|id| !known().actions.contains(**id)).collect();
    assert_eq!(unknown, Vec::<&&str>::new());
}

/// The undo of a fault is no fault, and the fault itself stays.
#[test]
fn the_undo_of_each_fault_of_the_fit_table_is_no_fault() {
    let table = FitTable::bundled().unwrap();
    let kinds = Kinds::of(None);
    let effect = |step: &Activity| kinds.effect_of(Place::Method(0), &step.provider, true);
    for entry in &table.entries {
        let Some(Ending::Rollback { undo, .. }) = &entry.ending else {
            continue;
        };
        let undoes = action("undo", script(&entry.plugin, undo));
        let fault = action("fault", script(&entry.plugin, &entry.function));
        assert_eq!(effect(&undoes), Effect::NoFault, "{undo}");
        assert_eq!(effect(&fault), Effect::Stays, "{}", entry.id());
    }
}

/// A guard that waits for a planned outage stops the run no later than those of
/// the drafts that Tumult suggests.
#[test]
fn a_guard_that_waits_too_long_for_a_planned_outage_is_no_guard() {
    let with = |seconds| {
        let mut plan = whole(stop());
        plan.guards[0].back_within_s = Some(seconds);
        rules(&plan)
    };
    assert_eq!(with(MAX_PLANNED_OUTAGE_S), Vec::<&str>::new());
    assert_eq!(with(MAX_PLANNED_OUTAGE_S + 0.1), [RULE_GUARD]);
}
