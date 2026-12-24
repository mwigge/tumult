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
    lacks(experiment)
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
    let found = lacks(&bare(stop()));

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
    says(0, "add one under guards");
    says(1, "step 'stop' does not end by itself");
    says(2, "add environment under target");
    says(3, "add blast_radius");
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
        step("read", ActivityType::Probe, native("tumult-http", "send")),
    ];
    assert_eq!(lacks(&bare(quiet.to_vec())), []);
}

#[test]
fn a_fault_that_its_step_calls_a_probe_is_a_fault_wherever_it_stands() {
    let hidden = step(
        "look",
        ActivityType::Probe,
        script("tumult-containers", "kill-container"),
    );
    let in_the_method = bare(vec![hidden.clone()]);
    let mut in_the_steady_state = bare(vec![]);
    in_the_steady_state.steady_state_hypothesis = Some(tumult_core::types::Hypothesis {
        title: "up".into(),
        probes: vec![hidden.clone()],
    });
    let mut in_a_guard = bare(vec![]);
    in_a_guard.guards = vec![Guard {
        probe: hidden,
        ..a_guard()
    }];

    assert_eq!(rules(&in_the_method).len(), 4);
    assert_eq!(rules(&in_the_steady_state).len(), 4);
    // It has a guard, of a kind.
    assert_eq!(rules(&in_a_guard).len(), 3);
}

/// A plugin of an admin, a program and a request say only by the type of
/// their step what they do.
#[test]
fn what_tumult_does_not_know_is_a_fault_that_stays_when_its_step_acts() {
    let process = Provider::Process {
        path: "touch".into(),
        arguments: vec![],
        env: HashMap::new(),
        timeout_s: None,
    };
    for provider in [
        script("acme", "break"),
        native("tumult-http", "send"),
        process,
    ] {
        let acts = bare(vec![action("act", provider.clone())]);
        let reads = bare(vec![step("read", ActivityType::Probe, provider)]);
        assert!(rules(&acts).contains(&RULE_ROLLBACK), "{acts:?}");
        assert_eq!(lacks(&reads), [], "{reads:?}");
    }
}

#[test]
fn two_faults_that_stay_are_both_named() {
    let mut two = stop();
    two.push(action("kill", script("tumult-process", "kill-process")));
    let mut two = whole(two);
    two.rollbacks.clear();

    let reason = lacks(&two).remove(0).reason;

    assert!(
        reason.contains("steps 'stop', 'kill' do not end by themselves"),
        "{reason}"
    );
}

#[test]
fn a_person_reads_a_head_line_and_one_line_for_each_lack() {
    let mut one = whole(stop());
    one.guards.clear();
    one.blast_radius = None;

    let lines = warning_lines(&one);

    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with("Agent policy: WARNING"), "{lines:?}");
    assert!(lines[1].starts_with("  a fault needs a guard"), "{lines:?}");
    assert!(lines[2].contains("blast_radius"), "{lines:?}");
    assert_eq!(warning_lines(&whole(stop())), Vec::<String>::new());
}

/// A name that no plugin has would give a fault a pass, or none.
#[test]
fn each_function_the_lists_name_is_an_action_of_a_bundled_plugin() {
    let named = NO_FAULT
        .iter()
        .chain(&OWN_CLOCK)
        .chain(&ENDS_BY_ITSELF)
        .chain(&AS_THE_STEP_SAYS);
    let unknown: Vec<_> = named.filter(|id| !known().actions.contains(**id)).collect();
    assert_eq!(unknown, Vec::<&&str>::new());
}

/// The undo of a fault is no fault, and the fault itself stays.
#[test]
fn the_undo_of_each_fault_of_the_fit_table_is_no_fault() {
    let table = FitTable::bundled().unwrap();
    for entry in &table.entries {
        let Some(Ending::Rollback { undo, .. }) = &entry.ending else {
            continue;
        };
        let undoes = action("undo", script(&entry.plugin, undo));
        let fault = action("fault", script(&entry.plugin, &entry.function));
        assert_eq!(effect_of(&undoes), Effect::NoFault, "{undo}");
        assert_eq!(effect_of(&fault), Effect::Stays, "{}", entry.id());
    }
}
