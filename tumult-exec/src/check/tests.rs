use std::collections::HashMap;
use std::path::PathBuf;

use tumult_core::types::{
    Activity, ActivityType, Control, Experiment, Guard, Hypothesis, Provider, Tolerance,
};
use tumult_plugin::discovery::{admin_plugin, bundled, DiscoveryReport};

use super::{check_experiment, refuse_steps_that_cannot_run, CheckError};

/// The manifest of the script plugin `lab-target`. The script of `vanish`
/// is not in the plugin folder, and the script of `escape` is outside it.
const MANIFEST: &str = "name: lab-target
version: 0.1.0
description: a plugin of the lab
author: lab

actions[3]:
  - name: take-down
    script: actions/take-down.sh
    description: change the target
    arguments[1]:
      - name: worker_pid
        type: integer
  - name: vanish
    script: actions/vanish.sh
    description: a script that is not there
  - name: escape
    script: ../escape.sh
    description: a script outside the plugin folder

probes[1]:
  - name: read
    script: probes/read.sh
    description: read the target
";

/// The plugin `lab-target` in a folder of its own, as an admin allows it.
struct Lab {
    _dir: tempfile::TempDir,
    plugins: DiscoveryReport,
}

fn lab() -> Lab {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("plugins");
    let folder = root.join("lab-target");
    for (name, content) in [
        ("plugin.toon", MANIFEST),
        ("actions/take-down.sh", "true\n"),
        ("probes/read.sh", "true\n"),
        ("../escape.sh", "true\n"),
    ] {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    let digest = tumult_plugin::tree::folder_digest(&folder).unwrap();
    let plugin = admin_plugin(&folder, &digest).unwrap();
    Lab {
        _dir: dir,
        plugins: DiscoveryReport {
            plugins: vec![plugin],
            ..DiscoveryReport::default()
        },
    }
}

fn native(plugin: &str, function: &str) -> Provider {
    Provider::Native {
        plugin: plugin.into(),
        function: function.into(),
        arguments: HashMap::new(),
    }
}

fn script(function: &str, arguments: &[(&str, &str)]) -> Provider {
    Provider::Script {
        plugin: "lab-target".into(),
        function: function.into(),
        arguments: arguments
            .iter()
            .map(|(name, value)| ((*name).to_string(), serde_json::json!(value)))
            .collect(),
        timeout_s: None,
    }
}

fn process() -> Provider {
    Provider::Process {
        path: "true".into(),
        arguments: vec![],
        env: HashMap::new(),
        timeout_s: None,
    }
}

fn step(name: &str, provider: Provider) -> Activity {
    Activity {
        name: name.into(),
        activity_type: ActivityType::Action,
        provider,
        ..Default::default()
    }
}

fn probe(name: &str, provider: Provider) -> Activity {
    Activity {
        activity_type: ActivityType::Probe,
        tolerance: Some(Tolerance::Exact {
            value: serde_json::json!("ok"),
        }),
        ..step(name, provider)
    }
}

/// An experiment whose only method step, `fault`, runs through `provider`.
fn with_step(provider: Provider) -> Experiment {
    Experiment {
        title: "checked".into(),
        method: vec![step("fault", provider)],
        ..Default::default()
    }
}

/// The refusal of `experiment` with the plugins of `lab`.
fn refusal(lab: &Lab, experiment: &Experiment) -> String {
    let no_vars: HashMap<String, String> = HashMap::new();
    check_experiment(experiment, &no_vars, &lab.plugins)
        .unwrap_err()
        .to_string()
}

/// The error of a file whose step `fault` cannot run, for `reason`.
fn cannot_run(reason: &str) -> String {
    format!("Tumult starts nothing, because 1 step has a mistake:\n  step 'fault' {reason}")
}

fn a_native_plugin() -> (String, String) {
    let registry = crate::native_registry();
    let plugin = registry.plugin_names()[0].to_string();
    let function = registry.get(&plugin).unwrap().functions()[0].to_string();
    (plugin, function)
}

#[test]
fn a_file_whose_steps_can_all_run_passes() {
    let lab = lab();
    let (plugin, function) = a_native_plugin();
    let mut experiment = with_step(script("take-down", &[("worker_pid", "1")]));
    experiment
        .method
        .push(step("native", native(&plugin, &function)));
    experiment.method.push(step("process", process()));
    experiment.method.push(probe("read", script("read", &[])));

    let no_vars: HashMap<String, String> = HashMap::new();
    let checked = check_experiment(&experiment, &no_vars, &lab.plugins);

    assert!(checked.is_ok(), "{checked:?}");
}

#[test]
fn a_file_that_fails_a_check_of_the_file_gets_the_error_of_that_check() {
    let lab = lab();
    let mut experiment = with_step(native("tumult-nope", "execute"));
    experiment.title = "${MISSING}".into();

    let no_vars: HashMap<String, String> = HashMap::new();
    let error = check_experiment(&experiment, &no_vars, &lab.plugins).unwrap_err();

    assert!(matches!(error, CheckError::Definition(_)), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("nothing gives a value to ${MISSING}. "),
        "{error}"
    );
}

#[test]
fn a_native_plugin_that_is_not_built_in_is_refused() {
    let error = refusal(&lab(), &with_step(native("tumult-nope", "execute")));

    let expected = cannot_run(
        "names the plugin 'tumult-nope', and Tumult has no native plugin of that name. ",
    );
    assert!(error.starts_with(&expected), "{error}");
    assert!(error.contains(&a_native_plugin().0), "{error}");
}

#[test]
fn a_plugin_named_with_the_wrong_type_is_refused_with_the_type_to_write() {
    let (plugin, function) = a_native_plugin();
    let as_script = Provider::Script {
        plugin: plugin.clone(),
        function,
        arguments: HashMap::new(),
        timeout_s: None,
    };
    for (provider, plugin, is) in [
        (as_script, plugin.as_str(), "native"),
        (native("lab-target", "read"), "lab-target", "script"),
    ] {
        assert_eq!(
            refusal(&lab(), &with_step(provider)),
            cannot_run(&format!(
                "names the plugin {plugin} with the wrong type. It is a {is} plugin: write type: \
                 {is}"
            ))
        );
    }
}

#[test]
fn a_bundled_tool_over_ssh_is_checked_against_its_declarations_before_the_run() {
    let tool = |arguments: serde_json::Value| Provider::Native {
        plugin: "tumult-ssh".into(),
        function: "run_tool".into(),
        arguments: HashMap::from([
            ("host".to_string(), serde_json::json!("db-1")),
            ("user".to_string(), serde_json::json!("ops")),
            ("plugin".to_string(), serde_json::json!("tumult-process")),
            ("function".to_string(), serde_json::json!("process-exists")),
            ("arguments".to_string(), arguments),
        ]),
    };

    let error = refusal(
        &lab(),
        &with_step(tool(serde_json::json!({"nmae": "nginx"}))),
    );

    assert!(
        error.starts_with(&cannot_run(
            "uses tumult-ssh::run_tool: argument `arguments`: argument `nmae`"
        )),
        "{error}"
    );
    let no_vars: HashMap<String, String> = HashMap::new();
    assert!(refuse_steps_that_cannot_run(
        &with_step(tool(serde_json::json!({"pid": "${PID}"}))),
        &no_vars,
        &DiscoveryReport::default()
    )
    .is_ok());
    // A command over SSH is no bundled tool: the policy judges it.
    let command = Provider::Native {
        plugin: "tumult-ssh".into(),
        function: "execute".into(),
        arguments: HashMap::from([
            ("host".to_string(), serde_json::json!("db-1")),
            ("command".to_string(), serde_json::json!("uptime")),
        ]),
    };
    assert!(refuse_steps_that_cannot_run(
        &with_step(command),
        &no_vars,
        &DiscoveryReport::default()
    )
    .is_ok());
}

#[test]
fn a_function_a_native_plugin_does_not_have_is_refused() {
    let (plugin, function) = a_native_plugin();

    let error = refusal(&lab(), &with_step(native(&plugin, "no_such_function")));

    let expected = cannot_run(&format!(
        "names the function 'no_such_function', and {plugin} has no function of that name. Its \
         functions: {function}"
    ));
    assert!(error.starts_with(&expected), "{error}");
}

#[test]
fn a_script_plugin_that_is_not_there_is_refused_with_the_plugins_there_are() {
    let step = Provider::Script {
        plugin: "no-such-plugin".into(),
        function: "take-down".into(),
        arguments: HashMap::new(),
        timeout_s: None,
    };

    let error = refusal(&lab(), &with_step(step));

    assert_eq!(
        error,
        cannot_run(
            "names the plugin 'no-such-plugin', and Tumult has no script plugin of that name. The \
             script plugins: lab-target. Is it a plugin of your own? An admin allows its folder \
             with: tumult tools allow-plugin <folder>"
        )
    );
}

#[test]
fn an_action_a_script_plugin_does_not_have_is_refused_with_its_actions_and_probes() {
    let error = refusal(&lab(), &with_step(script("melt", &[])));

    assert_eq!(
        error,
        cannot_run(
            "names the function 'melt', and lab-target has no function of that name. Its functions: \
             take-down, vanish, escape, read"
        )
    );
}

#[test]
fn a_script_that_is_not_in_its_plugin_folder_is_refused() {
    let lab = lab();

    let error = refusal(&lab, &with_step(script("vanish", &[])));

    assert_eq!(
        error,
        cannot_run("uses lab-target::vanish: script not found: actions/vanish.sh")
    );
}

#[test]
fn a_script_outside_its_plugin_folder_is_refused() {
    let lab = lab();

    let error = refusal(&lab, &with_step(script("escape", &[])));

    assert_eq!(
        error,
        cannot_run("uses lab-target::escape: script is outside its plugin folder: ../escape.sh")
    );
}

#[test]
fn an_argument_name_that_is_not_a_variable_name_is_refused() {
    let error = refusal(
        &lab(),
        &with_step(script("take-down", &[("bad-name", "x")])),
    );

    assert_eq!(
        error,
        cannot_run(
            "uses lab-target::take-down: invalid argument name 'bad-name': it is exported as a \
             TUMULT_* env var, so it must match [A-Za-z_][A-Za-z0-9_]* after uppercasing"
        )
    );
}

/// The two names of a refusal for names that become one variable, in
/// either order.
fn names_both(error: &str, first: &str, second: &str) -> bool {
    let one_way = format!("'{first}' and '{second}'");
    let other_way = format!("'{second}' and '{first}'");
    error.contains(&one_way) || error.contains(&other_way)
}

/// An experiment with the block `head`, and the one step `fault` that
/// calls `take-down` of `lab-target` with the argument `argument`.
fn take_down_with(head: &str, argument: &str) -> Experiment {
    let toon = format!(
        "title: checked\n{head}method[1]:\n  - name: fault\n    activity_type: action\n    \
         provider:\n      type: script\n      plugin: lab-target\n      function: take-down\n      \
         arguments:\n        {argument}: x\n"
    );
    tumult_core::engine::parse_experiment(&toon).unwrap()
}

#[test]
fn an_argument_that_takes_the_name_of_a_configuration_value_is_refused() {
    let configuration = "configuration:\n  region:\n    type: inline\n    value: south\n";
    let experiment = take_down_with(configuration, "CONFIG_REGION");

    let error = refusal(&lab(), &experiment);

    assert!(
        error.starts_with(&cannot_run(
            "uses lab-target::take-down: conflicting argument names "
        )),
        "{error}"
    );
    assert!(
        names_both(&error, "config_region", "CONFIG_REGION"),
        "{error}"
    );
}

#[test]
fn an_argument_that_takes_the_name_of_a_secret_is_refused() {
    let secrets = "secrets:\n  db:\n    password:\n      type: env\n      key: LAB_DB_PASSWORD\n";
    let experiment = take_down_with(secrets, "SECRET_DB_PASSWORD");

    let error = refusal(&lab(), &experiment);

    assert!(
        names_both(&error, "secret_db_password", "SECRET_DB_PASSWORD"),
        "{error}"
    );
}

#[test]
fn every_step_that_cannot_run_is_named_with_where_it_is() {
    let mut experiment = with_step(process());
    experiment
        .rollbacks
        .push(step("undo", native("tumult-nope", "undo")));
    experiment.steady_state_hypothesis = Some(Hypothesis {
        title: "steady".into(),
        probes: vec![probe("look", native("tumult-nope", "look"))],
    });
    experiment.guards = vec![Guard {
        name: "watch".into(),
        probe: probe("errors", native("tumult-nope", "count")),
        min_breaches: 1,
        back_within_s: None,
    }];
    experiment.controls = vec![Control {
        name: "audit".into(),
        provider: native("tumult-nope", "record"),
    }];

    let error = refusal(&lab(), &experiment);

    let owners: Vec<&str> = error
        .lines()
        .skip(1)
        .map(|line| line.split(" names the plugin ").next().unwrap_or_default())
        .collect();
    assert!(
        error.starts_with("Tumult starts nothing, because 4 steps have a mistake:\n  "),
        "{error}"
    );
    assert_eq!(
        owners,
        [
            "  step 'undo'",
            "  step 'look'",
            "  guard 'watch'",
            "  control 'audit'"
        ]
    );
}

#[test]
fn a_file_of_process_steps_only_needs_no_plugin() {
    let experiment = with_step(process());

    let no_vars: HashMap<String, String> = HashMap::new();
    assert!(
        refuse_steps_that_cannot_run(&experiment, &no_vars, &DiscoveryReport::default()).is_ok()
    );
}

// ── The rules of the arguments ────────────────────────────────

/// The refusal of the step `fault` that calls `plugin::function` of the
/// plugins this repository ships, with `arguments` in TOON and `head`
/// before the method. The folder for files is in a temporary home.
fn refusal_of_a_shipped_plugin(
    head: &str,
    step: (&str, &str, &str),
    arguments: &str,
) -> Option<String> {
    refusal_with_vars(head, step, arguments, &[])
}

/// [`refusal_of_a_shipped_plugin`] with the template values `vars`.
fn refusal_with_vars(
    head: &str,
    (kind, plugin, function): (&str, &str, &str),
    arguments: &str,
    vars: &[(&str, &str)],
) -> Option<String> {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.set("HOME", home.path()).remove("TUMULT_FILES_DIR");
    let toon = format!(
        "title: checked\n{head}method[1]:\n  - name: fault\n    activity_type: action\n    \
         provider:\n      type: {kind}\n      plugin: {plugin}\n      function: {function}\n      \
         arguments:\n        {arguments}\n"
    );
    let experiment = tumult_core::engine::parse_experiment(&toon).unwrap();
    let vars: HashMap<String, String> = vars
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect();
    let scripts = bundled();
    let checked = check_experiment(&experiment, &vars, &scripts);
    assert!(!home.path().join(".tumult").exists(), "a check only reads");
    checked.err().map(|error| error.to_string())
}

const K6_START: (&str, &str, &str) = ("script", "tumult-loadtest", "k6-start");

#[test]
fn a_setting_of_the_operator_is_refused_before_the_first_step() {
    let pumba = ("script", "tumult-pumba", "netem-delay");
    let script = refusal_of_a_shipped_plugin("", pumba, "pumba_image: registry.example/a");
    let latency = ("native", "tumult-kubernetes", "pod_network_latency");
    let native = refusal_of_a_shipped_plugin("", latency, "image: registry.example/a");

    let reason = "only the operator names what this plugin starts. Remove it from the \
                  experiment, and set";
    assert_eq!(
        script.unwrap(),
        cannot_run(&format!(
            "uses tumult-pumba::netem-delay: argument `pumba_image`: {reason} \
             TUMULT_PUMBA_IMAGE in the environment of Tumult"
        ))
    );
    assert_eq!(
        native.unwrap(),
        cannot_run(&format!(
            "uses tumult-kubernetes::pod_network_latency: argument `image`: {reason} \
             TUMULT_K8S_NETEM_IMAGE or TUMULT_K8S_STRESS_IMAGE in the environment of Tumult"
        ))
    );
}

#[test]
fn a_file_outside_the_folder_for_files_is_refused_before_the_first_step() {
    let metrics = ("script", "tumult-loadtest", "k6-metrics");
    let outside = refusal_of_a_shipped_plugin("", metrics, "k6_results: /var/run/other.json");
    let inside = refusal_of_a_shipped_plugin("", metrics, "k6_results: load.json");

    let error = outside.unwrap();
    assert!(
        error.starts_with(&cannot_run(
            "uses tumult-loadtest::k6-metrics: argument `k6_results`: "
        )),
        "{error}"
    );
    assert!(error.contains("TUMULT_FILES_DIR"), "{error}");
    assert_eq!(inside, None);
}

const PROCESS_EXISTS: (&str, &str, &str) = ("script", "tumult-process", "process-exists");

#[test]
fn an_argument_the_plugin_does_not_declare_is_refused_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin("", PROCESS_EXISTS, "nmae: sshd");

    assert_eq!(
        refused.unwrap(),
        cannot_run(
            "uses tumult-process::process-exists: argument `nmae`: tumult-process::\
             process-exists has no such argument. It takes: name, pattern, pid"
        )
    );
}

#[test]
fn a_value_of_the_wrong_kind_is_refused_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin("", PROCESS_EXISTS, "pid: \"1; true\"");

    assert_eq!(
        refused.unwrap(),
        cannot_run(
            "uses tumult-process::process-exists: argument `pid`: it must be a whole number"
        )
    );
}

#[test]
fn a_process_name_that_reads_as_an_option_is_refused_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin("", PROCESS_EXISTS, "name: \"-u0\"");

    let error = refused.unwrap();
    assert!(
        error.starts_with(&cannot_run(
            "uses tumult-process::process-exists: argument `name`: it must match"
        )),
        "{error}"
    );
}

#[test]
fn a_value_that_only_tumult_gives_is_refused_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin("", PROCESS_EXISTS, "run_dir: /etc");

    assert_eq!(
        refused.unwrap(),
        cannot_run(
            "uses tumult-process::process-exists: argument `run_dir`: only Tumult gives it, \
             to each step of a run"
        )
    );
}

/// A configuration value or a secret reaches a script under a name of its
/// own. It can fill an argument, and then the argument has the same rule.
#[test]
fn a_configuration_value_does_not_bring_back_a_setting_of_the_operator() {
    let head = "configuration:\n  k6_binary:\n    type: inline\n    value: /usr/bin/true\n";

    let own_name = refusal_of_a_shipped_plugin(head, K6_START, "k6_script: load.js");
    let filled = refusal_of_a_shipped_plugin(head, K6_START, "k6_binary: \"${config.k6_binary}\"");

    assert_eq!(own_name, None);
    let error = filled.unwrap();
    assert!(error.contains("argument `k6_binary`"), "{error}");
}

// ── The arguments of tumult-http and tumult-hold ──────────────

const HOLD: (&str, &str, &str) = ("native", "tumult-hold", "hold");
const HTTP_CHECK: (&str, &str, &str) = ("native", "tumult-http", "check");
const HTTP_WAIT: (&str, &str, &str) = ("native", "tumult-http", "wait_until");

#[test]
fn a_hold_longer_than_its_limit_is_refused_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin("", HOLD, "seconds: 7200");

    assert_eq!(
        refused.unwrap(),
        cannot_run(
            "uses tumult-hold::hold: argument `seconds`: expected a number more than 0 and \
             at most 3600"
        )
    );
}

#[test]
fn an_argument_the_tool_does_not_take_is_named_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin(
        "",
        HTTP_CHECK,
        "url: \"http://shop:5000/\"\n        timeout: 3",
    );

    let error = refused.unwrap();
    assert!(
        error.starts_with(&cannot_run(
            "uses tumult-http::check: argument `timeout`: check has no such argument. "
        )),
        "{error}"
    );
    assert!(error.contains("timeout_s"), "the names it takes: {error}");
}

#[test]
fn a_required_argument_that_is_missing_is_named_before_the_first_step() {
    let refused = refusal_of_a_shipped_plugin("", HTTP_CHECK, "timeout_s: 3");

    assert_eq!(
        refused.unwrap(),
        cannot_run(
            "uses tumult-http::check: argument `url`: it is missing. Add it under arguments"
        )
    );
}

#[test]
fn a_value_of_the_wrong_type_or_outside_its_limits_is_refused_before_the_first_step() {
    let url = "url: \"http://shop:5000/\"\n        ";
    let wrong_type = refusal_of_a_shipped_plugin("", HTTP_CHECK, &format!("{url}timeout_s: soon"));
    let too_long = refusal_of_a_shipped_plugin("", HTTP_WAIT, &format!("{url}deadline_s: 901"));
    let bad_status =
        refusal_of_a_shipped_plugin("", HTTP_CHECK, &format!("{url}expect_status: \"7xx\""));
    let fine = refusal_of_a_shipped_plugin("", HTTP_WAIT, &format!("{url}deadline_s: 900"));

    for (error, argument) in [
        (wrong_type, "timeout_s"),
        (too_long, "deadline_s"),
        (bad_status, "expect_status"),
    ] {
        let error = error.unwrap();
        let named = format!("argument `{argument}`");
        assert!(error.contains(&named), "{argument}: {error}");
    }
    assert_eq!(fine, None);
}

#[test]
fn a_placeholder_is_judged_after_the_fill() {
    let short = refusal_with_vars("", HOLD, "seconds: \"${hold_s}\"", &[("hold_s", "30")]);
    let long = refusal_with_vars("", HOLD, "seconds: \"${hold_s}\"", &[("hold_s", "7200")]);
    let head = "configuration:\n  health:\n    type: inline\n    value: \"http://shop:5000/\"\n  \
                hold:\n    type: inline\n    value: \"30\"\n";
    let config_url = refusal_of_a_shipped_plugin(head, HTTP_CHECK, "url: \"${config.health}\"");
    let config_hold = refusal_of_a_shipped_plugin(head, HOLD, "seconds: \"${config.hold}\"");

    assert_eq!(short, None);
    assert!(
        long.as_deref()
            .is_some_and(|error| error.contains("argument `seconds`")),
        "{long:?}"
    );
    assert_eq!(
        config_url, None,
        "a value only the run fills is judged then"
    );
    assert_eq!(
        config_hold, None,
        "a number only the run fills is judged then"
    );
}

// ── The tool policy on the whole plan ─────────────────────────

/// A `process` step named `name` that runs `touch` on `file`.
fn touch(name: &str, file: &str) -> Activity {
    Activity {
        name: name.into(),
        activity_type: ActivityType::Action,
        provider: Provider::Process {
            path: "touch".into(),
            arguments: vec![file.into()],
            env: HashMap::new(),
            timeout_s: Some(5.0),
        },
        ..Activity::default()
    }
}

/// A plan with a free step in the method, the rollbacks, the steady
/// state, a guard and a control, and a load.
fn free_everywhere(secret: &str) -> Experiment {
    Experiment {
        title: "free steps".into(),
        method: vec![touch("fault", secret)],
        rollbacks: vec![touch("undo", secret)],
        steady_state_hypothesis: Some(Hypothesis {
            title: "up".into(),
            probes: vec![touch("steady", secret)],
        }),
        guards: vec![Guard {
            name: "watch".into(),
            probe: touch("guard-probe", secret),
            min_breaches: 1,
            back_within_s: None,
        }],
        controls: vec![Control {
            name: "note".into(),
            provider: touch("note", secret).provider,
        }],
        load: Some(tumult_core::types::LoadConfig {
            tool: tumult_core::types::LoadTool::Jmeter,
            script: PathBuf::from("load.jmx"),
            vus: None,
            duration_s: None,
            thresholds: HashMap::new(),
            profile: None,
            max_rps: None,
        }),
        ..Experiment::default()
    }
}

#[test]
fn every_refused_step_of_a_plan_is_named_at_once_without_its_values() {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();

    let refused = super::clear_plan(&free_everywhere("s3cret-value"), &policy).unwrap_err();

    let CheckError::Refused { full, .. } = &refused else {
        panic!("not a refusal: {refused}");
    };
    let owners: Vec<&str> = full
        .lines()
        .skip(1)
        .filter(|line| line.starts_with("  "))
        .map(|line| {
            // The name of the step, or the load, before what it does.
            let line = line.trim_start();
            let end = line.rfind("' ").filter(|_| !line.starts_with("the load"));
            let end = end.map_or("the load".len(), |_| line.find("' ").unwrap() + 1);
            &line[..end]
        })
        .collect();
    assert_eq!(
        owners,
        [
            "step 'fault'",
            "step 'undo'",
            "step 'steady'",
            "guard 'watch'",
            "control 'note'",
            "the load",
        ]
    );
    let text = refused.to_string();
    assert!(!text.contains("s3cret-value"), "{text}");
    assert!(
        text.starts_with("Tumult starts nothing, because 6 steps may not run:"),
        "{text}"
    );
    assert!(!text.contains("s3cret"), "{text}");
}

#[test]
fn a_plan_whose_rollback_is_refused_is_refused() {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    let plan = Experiment {
        title: "a rollback of its own".into(),
        rollbacks: vec![touch("undo", "/tmp/x")],
        ..Experiment::default()
    };

    let refused = super::clear_plan(&plan, &policy).unwrap_err().to_string();

    assert_eq!(
        refused,
        format!(
            "Tumult starts nothing, because 1 step may not run:\n  {}",
            tumult_core::tool_policy::Rule::ProcessNotListed
                .words()
                .of("step 'undo'")
                .replace("<step name>", "undo")
        )
    );
}

#[test]
fn a_refused_remote_command_speaks_of_another_machine_and_not_of_a_program() {
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    let plan = Experiment {
        title: "a remote command".into(),
        method: vec![Activity {
            name: "remote".into(),
            activity_type: ActivityType::Action,
            provider: Provider::Native {
                plugin: "tumult-ssh".into(),
                function: "execute".into(),
                arguments: HashMap::from([
                    ("host".to_string(), serde_json::json!("db-1")),
                    ("command".to_string(), serde_json::json!("uptime")),
                ]),
            },
            ..Activity::default()
        }],
        ..Experiment::default()
    };

    let refused = super::clear_plan(&plan, &policy).unwrap_err().to_string();

    assert_eq!(
        refused,
        format!(
            "Tumult starts nothing, because 1 step may not run:\n  {}",
            tumult_core::tool_policy::Rule::RemoteNotListed
                .words()
                .of("step 'remote'")
                .replace("<step name>", "remote")
        )
    );
}

#[test]
fn a_plan_names_each_step_that_runs_under_an_entry_of_the_admin() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let step = touch("fault", "/tmp/x");
    let file = tumult_core::tool_policy::PolicyFile {
        allow_steps: vec![tumult_core::tool_policy::AllowedStep {
            added_by: Some("anna".into()),
            ..tumult_core::tool_policy::AllowedStep::exactly(&step.provider).unwrap()
        }],
        ..Default::default()
    };
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    let policy = tumult_core::tool_policy::ToolPolicy::load_first(&[path]).unwrap();
    let plan = Experiment {
        title: "one admin step".into(),
        method: vec![step],
        ..Experiment::default()
    };

    let admin = super::clear_plan(&plan, &policy).unwrap();

    assert_eq!(
        admin,
        ["step 'fault' runs under an allow_steps entry of the tool policy, added by anna"]
    );
}

#[test]
fn a_step_that_sets_a_variable_only_tumult_sets_is_refused_also_with_its_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let mut fault = touch("fault", "/tmp/x");
    let mut note = touch("note", "/tmp/y");
    for (step, name) in [
        (&mut fault, "TUMULT_CONTROL_EVENT"),
        (&mut note, "TUMULT_CONTROL_ACTIVITY"),
    ] {
        let Provider::Process { env, .. } = &mut step.provider else {
            unreachable!("touch is a process step");
        };
        env.insert(name.to_string(), "after_experiment".to_string());
    }
    // The entry of each step leaves the variable out, so it would clear
    // the step whatever the variable holds.
    let file = tumult_core::tool_policy::PolicyFile {
        allow_steps: [&fault, &note]
            .iter()
            .map(|step| tumult_core::tool_policy::AllowedStep::exactly(&step.provider).unwrap())
            .collect(),
        ..Default::default()
    };
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    let policy = tumult_core::tool_policy::ToolPolicy::load_first(&[path]).unwrap();
    let plan = Experiment {
        title: "a step that says it is a control".into(),
        method: vec![fault],
        controls: vec![Control {
            name: "note".into(),
            provider: note.provider,
        }],
        ..Experiment::default()
    };

    let refused = super::clear_plan(&plan, &policy).unwrap_err().to_string();

    let rule = tumult_core::tool_policy::Rule::ControlVariableSet.words();
    assert_eq!(
        refused,
        format!(
            "Tumult starts nothing, because 2 steps may not run:\n  {}\n  {}",
            rule.of("step 'fault'"),
            rule.of("control 'note'")
        )
    );
}

/// The words a remote caller gets for the written experiment `toon` with
/// the template values `vars` and the configuration `config`, as the MCP
/// server and the daemon make them: the fill, the checks of the filled
/// plan, then the tool policy, named as written.
fn caller_text(
    toon: &str,
    vars: &HashMap<String, String>,
    config: &HashMap<String, String>,
) -> String {
    let written = tumult_core::engine::parse_experiment(toon).unwrap();
    let none = HashMap::new();
    let filled = match tumult_core::engine::apply_template_vars(&written, vars, config, &none) {
        Ok(filled) => filled,
        Err(error) => return error.to_string(),
    };
    if let Err(error) = tumult_core::engine::validate_filled(&filled) {
        return error.to_string();
    }
    let policy = tumult_core::tool_policy::ToolPolicy::without_file();
    match super::clear_plan(&filled, &policy) {
        Err(CheckError::Refused { refusal, .. }) => refusal.named_in(&written),
        other => panic!("not refused: {other:?}"),
    }
}

/// A text of `len` characters from `seed`, of letters and digits a TOON
/// string keeps as they are.
fn text_of(seed: &mut u64, len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ0123456789-_";
    (0..len)
        .map(|_| {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            char::from(CHARS[usize::try_from(*seed >> 33).unwrap() % CHARS.len()])
        })
        .collect()
}

/// For many server values and caller values, the words for a refused
/// plan do not change when only the value of the server changes, and hold
/// no part of it.
#[test]
fn what_a_caller_gets_does_not_change_with_a_server_value() {
    let shapes = [
        // The server value in the name of a refused step, after a caller value.
        "title: t\nmethod[1]:\n  - name: \"${n}${config.tok}\"\n    activity_type: action\n    provider:\n      type: process\n      path: \"true\"\n",
        // The server value in a field the checks refuse once filled.
        "title: t\nversion: \"${n}${config.tok}\"\nmethod[1]:\n  - name: a\n    activity_type: action\n    provider:\n      type: process\n      path: \"true\"\n",
        // The server value unused by the refused step, a caller value in its name.
        "title: \"${config.tok}\"\nmethod[1]:\n  - name: \"x${n}y\"\n    activity_type: action\n    provider:\n      type: process\n      path: \"true\"\n",
    ];
    let mut seed = 7_u64;
    let mut cases = 0;
    for shape in shapes {
        for round in 0..12 {
            let len = 1 + round % 12;
            let caller = text_of(&mut seed, 1 + round % 5);
            let guess = text_of(&mut seed, 3 + round % 7);
            let vars = HashMap::from([("n".to_string(), caller)]);
            let said: Vec<(String, String)> = (0..2)
                .map(|_| {
                    let server = text_of(&mut seed, len);
                    let config = HashMap::from([
                        ("tok".to_string(), server.clone()),
                        ("guess".to_string(), guess.clone()),
                    ]);
                    (server.clone(), caller_text(shape, &vars, &config))
                })
                .collect();

            assert_eq!(said[0].1, said[1].1, "{shape} {round}");
            for (server, text) in &said {
                let written = format!("{shape}{guess}{}", vars["n"]);
                if server.chars().count() >= 2 {
                    assert_eq!(
                        tumult_test_utils::parts_beyond(server, text, &written),
                        Vec::<String>::new(),
                        "{server}: {text}"
                    );
                }
            }
            cases += 1;
        }
    }
    assert_eq!(cases, 36);
}
