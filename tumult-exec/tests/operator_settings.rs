//! No argument of an experiment names a program, a command or an image that
//! a bundled plugin starts. Each program is fixed in its script, and the
//! operator names an image in the environment of Tumult. The bundled
//! scripts are the real ones, and the tools they call are stand-ins.
#![cfg(unix)]

mod bench;

use std::collections::HashMap;

use bench::Bench;
#[cfg(target_os = "linux")]
use tumult_core::engine::{build_config_env, build_secret_env, flatten_secrets};
use tumult_core::runner::ActivityOutcome;

/// The actions of `tumult-pumba`: each one can start the Pumba image.
const PUMBA_ACTIONS: [&str; 10] = [
    "iptables-loss",
    "kill-container",
    "netem-corrupt",
    "netem-delay",
    "netem-duplicate",
    "netem-loss",
    "netem-rate",
    "pause-container",
    "stop-container",
    "stress-container",
];

/// An image that nobody ships.
const IMAGE: &str = "registry.example/planted:1";

/// A step, the argument that names what it starts, the value of it, and the
/// variable the operator sets.
struct Named {
    plugin: &'static str,
    function: &'static str,
    argument: &'static str,
    value: String,
    variable: &'static str,
    others: &'static [(&'static str, &'static str)],
}

fn named(
    (plugin, function): (&'static str, &'static str),
    (argument, variable): (&'static str, &'static str),
    value: &str,
    others: &'static [(&'static str, &'static str)],
) -> Named {
    Named {
        plugin,
        function,
        argument,
        value: value.to_string(),
        variable,
        others,
    }
}

/// Every step of a bundled script plugin that starts an image an argument
/// could name.
fn steps_that_start_what_an_argument_names(_bench: &Bench) -> Vec<Named> {
    let mut steps = vec![named(
        ("tumult-pumba", "stress-container"),
        ("stress_image", "TUMULT_STRESS_IMAGE"),
        IMAGE,
        &[("container", "app")],
    )];
    steps.extend(PUMBA_ACTIONS.map(|action| {
        named(
            ("tumult-pumba", action),
            ("pumba_image", "TUMULT_PUMBA_IMAGE"),
            IMAGE,
            &[("container", "app")],
        )
    }));
    steps
}

/// The other arguments of a step.
type Others = &'static [(&'static str, &'static str)];

/// Steps whose program is fixed, the name of an argument or a variable
/// that does not name it, and the other arguments of the step.
const FIXED_PROGRAMS: [(&str, &str, &str, Others); 6] = [
    ("tumult-timewarp", "skew-clock", "faketime_cmd", &[]),
    (
        "tumult-timewarp",
        "clock-offset",
        "target_cmd",
        &[("target", "app")],
    ),
    (
        "tumult-loadtest",
        "k6-start",
        "k6_binary",
        &[("k6_script", "examples/http-api.js")],
    ),
    ("tumult-kafka", "broker-count", "kafka_dir", &[]),
    ("tumult-kafka", "under-replicated", "kafka_dir", &[]),
    (
        "tumult-kafka",
        "consumer-lag",
        "kafka_dir",
        &[("consumer_group", "orders")],
    ),
];

/// Whether the step started what `value` names, by what it left behind.
fn started(bench: &Bench) -> bool {
    let named_an_image = bench.calls().iter().any(|call| call.contains(IMAGE));
    bench.planted_ran() || named_an_image
}

/// The refusal of a step names the argument and the variable.
fn refused(outcome: &ActivityOutcome, argument: &str, variable: &str) -> bool {
    let error = outcome.error.as_deref().unwrap_or_default();
    !outcome.success && error.contains(argument) && error.contains(variable)
}

#[test]
fn an_argument_that_names_a_program_or_an_image_is_refused_and_starts_nothing() {
    let bench = Bench::new();
    let mut holes = Vec::new();
    for step in steps_that_start_what_an_argument_names(&bench) {
        let mut arguments = step.others.to_vec();
        arguments.push((step.argument, &step.value));

        let outcome = bench::script(step.plugin, step.function, &arguments);

        let name = format!("{}::{} {}", step.plugin, step.function, step.argument);
        if started(&bench) {
            holes.push(format!("{name}: the step started what it names"));
        }
        if !refused(&outcome, step.argument, step.variable) {
            holes.push(format!("{name}: not refused: {:?}", outcome.error));
        }
    }
    assert!(holes.is_empty(), "{}", holes.join("\n"));
}

#[test]
fn the_operator_names_the_image_in_the_environment() {
    let mut bench = Bench::new();
    for step in steps_that_start_what_an_argument_names(&bench) {
        bench.env.set(step.variable, &step.value);
        // The image of the operator is not a default of Tumult, so the admin
        // lists it in the tool policy. A run takes the settings as they are
        // when its first step starts.
        let executor = bench::listing_images(&bench, &[IMAGE]);

        let outcome = bench::script_with(&executor, step.plugin, step.function, step.others);

        assert!(
            started(&bench),
            "{}::{} does not use {}: {outcome:?}",
            step.plugin,
            step.function,
            step.variable
        );
        bench.env.remove(step.variable);
    }
}

#[test]
fn a_step_with_a_fixed_program_takes_no_argument_that_names_one() {
    let bench = Bench::new();
    let program = bench.plant("planted");
    bench.write("load.js", "");
    let mut holes = Vec::new();
    for (plugin, function, argument, others) in FIXED_PROGRAMS {
        let mut arguments = others.to_vec();
        arguments.push((argument, &program));

        let outcome = bench::script(plugin, function, &arguments);

        let error = outcome.error.as_deref().unwrap_or_default();
        if bench.planted_ran() || !error.contains("has no such argument") {
            holes.push(format!("{plugin}::{function} {argument}: {outcome:?}"));
        }
    }
    assert!(holes.is_empty(), "{}", holes.join("\n"));
}

#[test]
fn a_variable_of_the_environment_names_no_program_of_a_step_either() {
    let mut bench = Bench::new();
    let program = bench.plant("planted");
    bench.write("load.js", "");
    for (plugin, function, argument, others) in FIXED_PROGRAMS {
        let variable = format!("TUMULT_{}", argument.to_uppercase());
        bench.env.set(&variable, &program);

        let outcome = bench::script(plugin, function, others);

        assert!(
            !bench.planted_ran(),
            "{plugin}::{function} ran {variable}: {outcome:?}"
        );
        bench.env.remove(&variable);
    }
}

#[test]
fn the_name_of_the_argument_is_read_as_the_script_gets_it() {
    let bench = Bench::new();
    // Each of these names becomes TUMULT_PUMBA_IMAGE: the last one has an
    // i without its dot, whose capital is the plain I.
    for name in ["PUMBA_IMAGE", "Pumba_Image", "pumba_\u{131}mage"] {
        let arguments = [("container", "app"), (name, IMAGE)];

        let outcome = bench::script("tumult-pumba", "netem-delay", &arguments);

        assert!(!started(&bench), "{name} named the image");
        assert!(refused(&outcome, name, "TUMULT_PUMBA_IMAGE"), "{outcome:?}");
    }
}

#[test]
fn the_injected_values_of_an_experiment_set_no_operator_setting() {
    let bench = Bench::new();
    let injected = HashMap::from([("TUMULT_PUMBA_IMAGE".to_string(), IMAGE.to_string())]);
    let executor = bench::provided_only(injected);

    let outcome = bench::script_with(
        &executor,
        "tumult-pumba",
        "netem-delay",
        &[("container", "app")],
    );

    assert!(!started(&bench), "the injected value named the image");
    assert!(
        refused(&outcome, "pumba_image", "TUMULT_PUMBA_IMAGE"),
        "{outcome:?}"
    );
}

/// The names of the configuration and the secrets of an experiment, as a run
/// gives them to a step. They get a name of their own in the script.
// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn a_configuration_value_and_a_secret_set_no_operator_setting() {
    let bench = Bench::new();
    let program = bench.plant("planted");
    bench.write("load.js", "");
    let named = HashMap::from([("k6_binary".to_string(), program)]);
    let secrets = HashMap::from([("k6".to_string(), named.clone())]);
    let (mut env, _) = build_config_env(&named);
    env.extend(build_secret_env(&flatten_secrets(&secrets)).0);
    let executor = bench::provided_only(env);

    let outcome = bench::script_with(
        &executor,
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );

    assert!(outcome.success, "{outcome:?}");
    assert!(
        !bench.planted_ran(),
        "a value of the file named the program"
    );
    assert!(bench.calls()[0].starts_with("k6 run "), "k6 did not start");
}

#[test]
fn an_image_of_the_operator_that_the_tool_policy_does_not_list_starts_nothing() {
    let mut bench = Bench::new();
    let images = steps_that_start_what_an_argument_names(&bench)
        .into_iter()
        .filter(|step| step.plugin == "tumult-pumba");
    let mut started_one = Vec::new();
    for step in images {
        bench.env.set(step.variable, &step.value);

        let outcome = bench::script(step.plugin, step.function, step.others);

        let error = outcome.error.as_deref().unwrap_or_default();
        if started(&bench) || !error.contains("a container image that is not allowed") {
            started_one.push(format!("{}: {outcome:?}", step.function));
        }
        bench.env.remove(step.variable);
    }
    for (function, variable) in [
        ("pod_network_latency", "TUMULT_K8S_NETEM_IMAGE"),
        ("pod_stress", "TUMULT_K8S_STRESS_IMAGE"),
    ] {
        bench.env.set(variable, IMAGE);

        let outcome = bench::native(
            "tumult-kubernetes",
            function,
            &[("namespace", "lab"), ("pod", "web-0")],
        );

        let error = outcome.error.as_deref().unwrap_or_default();
        if started(&bench) || !error.contains("a container image that is not allowed") {
            started_one.push(format!("{function}: {outcome:?}"));
        }
        bench.env.remove(variable);
    }
    assert!(started_one.is_empty(), "{}", started_one.join("\n"));
}

#[test]
fn the_image_of_a_kubernetes_fault_is_refused_and_names_both_settings() {
    let _bench = Bench::new();
    for function in ["pod_network_latency", "pod_stress"] {
        let arguments = [("namespace", "lab"), ("pod", "web-0"), ("image", IMAGE)];

        let outcome = bench::native("tumult-kubernetes", function, &arguments);

        for variable in ["TUMULT_K8S_NETEM_IMAGE", "TUMULT_K8S_STRESS_IMAGE"] {
            assert!(refused(&outcome, "image", variable), "{outcome:?}");
        }
    }
}

#[test]
fn a_container_name_that_reads_as_an_option_starts_no_pumba() {
    let bench = Bench::new();
    let mut started = Vec::new();
    for action in PUMBA_ACTIONS {
        let option = format!("--stress-image={IMAGE}");

        // On the CLI, where the policy names no target: the check of the
        // argument refuses it, not the targets of a service.
        let outcome = bench::script_with(
            &bench::on_the_cli(),
            "tumult-pumba",
            action,
            &[("container", &option)],
        );

        let calls = bench.calls();
        let error = outcome.error.unwrap_or_default();
        if !calls.is_empty() || !error.contains("argument `container`") {
            started.push(format!("{action}: {calls:?} {error}"));
        }
    }
    assert!(started.is_empty(), "{}", started.join("\n"));
}

#[test]
fn a_pattern_of_container_names_still_reaches_pumba() {
    let bench = Bench::new();
    for action in PUMBA_ACTIONS {
        // A pattern is no target a service can judge: only the CLI takes it.
        let outcome = bench::script_with(
            &bench::on_the_cli(),
            "tumult-pumba",
            action,
            &[("container", "re2:^web-[0-9]+$")],
        );

        assert!(outcome.success, "{action}: {outcome:?}");
        let calls = bench.calls();
        assert!(calls[0].ends_with(" re2:^web-[0-9]+$"), "{calls:?}");
    }
}

// k6-start needs `setsid`, which macOS does not have.
#[cfg(target_os = "linux")]
#[test]
fn k6_gets_no_other_binary_for_an_extension() {
    let mut bench = Bench::new();
    bench.write("load.js", "");
    bench.env.set("K6_BINARY_PROVISIONING", "true");

    let outcome = bench::script(
        "tumult-loadtest",
        "k6-start",
        &[("k6_script", "examples/http-api.js")],
    );

    assert!(outcome.success, "{outcome:?}");
    let calls = bench.calls();
    assert!(
        calls.contains(&"extensions=false,false".to_string()),
        "{calls:?}"
    );
}

/// On a service, the Pumba image the operator sets for the service reaches
/// the Pumba script through the small environment of the step, and the same
/// setting given by the experiment is refused.
#[test]
fn a_pumba_image_of_the_service_reaches_the_script_and_one_of_the_experiment_is_refused() {
    let mut bench = Bench::new();
    bench.env.set("TUMULT_PUMBA_IMAGE", IMAGE);
    let executor = bench::listing_images(&bench, &[IMAGE]);

    let outcome = bench::script_with(
        &executor,
        "tumult-pumba",
        "pause-container",
        &[("container", "app")],
    );
    assert!(
        started(&bench),
        "the image of the service was lost: {outcome:?}"
    );

    let outcome = bench::script_with(
        &executor,
        "tumult-pumba",
        "pause-container",
        &[("container", "app"), ("pumba_image", IMAGE)],
    );
    assert!(
        refused(&outcome, "pumba_image", "TUMULT_PUMBA_IMAGE"),
        "{outcome:?}"
    );
    assert!(!started(&bench), "the image of the experiment was used");
}
