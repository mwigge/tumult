//! The environment a program of a step gets: a small one of its own, never
//! the environment of the service that starts it.
#![cfg(unix)]

mod policy;

use std::collections::{BTreeSet, HashMap};

use tumult_core::controls::{ControlIdentity, LifecycleEvent};
use tumult_core::runner::ActivityExecutor;
use tumult_core::tool_policy::Seat;
use tumult_core::types::{Activity, ActivityType, Provider};
use tumult_test_utils::EnvGuard;

/// The variables of the service that no step may see.
const OF_THE_SERVICE: [(&str, &str); 3] = [
    ("STEP_3C_OF_THE_SERVICE", "value-of-the-service"),
    ("LD_PRELOAD", "/nonexistent/step-3c-preload.so"),
    ("TUMULT_DAEMON_TOKEN", "token-of-the-service"),
];

/// The names a step gets from Tumult itself.
const BASE: [&str; 5] = ["HOME", "LANG", "LC_ALL", "PATH", "TMPDIR"];

/// The environment of the test process with the variables of the service.
fn service_environment() -> EnvGuard {
    let mut env = EnvGuard::lock();
    for (name, value) in OF_THE_SERVICE {
        env.set(name, value);
    }
    env
}

/// The names in the output of `env`, one `NAME=value` a line.
fn names_in(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, _)| name.to_string())
        .collect()
}

/// `BASE` and `more`, as a set.
fn expected(more: &[&str]) -> BTreeSet<String> {
    BASE.iter().chain(more).map(ToString::to_string).collect()
}

/// A `process` step that prints its environment, with `env` as its own.
fn printing_step(env: &[(&str, &str)]) -> Activity {
    Activity {
        name: "print-env".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Process {
            path: "/usr/bin/env".into(),
            arguments: Vec::new(),
            env: env
                .iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                .collect(),
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    }
}

#[test]
fn a_process_step_gets_only_the_small_environment_and_its_own_values() {
    let _env = service_environment();
    let step = printing_step(&[("STEP_3C_DECLARED", "declared")]);
    let executor = tumult_exec::ProviderExecutor::new(
        policy::allowing(&[&step]),
        HashMap::from([("TUMULT_CONFIG_ZONE".into(), "zone-a".into())]),
    );

    let outcome = executor.execute(&step);

    assert!(outcome.success, "{:?}", outcome.error);
    let output = outcome.output.unwrap_or_default();
    assert_eq!(
        names_in(&output),
        expected(&["STEP_3C_DECLARED", "TUMULT_CONFIG_ZONE"])
    );
    assert!(!output.contains("value-of-the-service"));
}

#[test]
fn a_control_gets_only_the_small_environment_and_its_event() {
    let _env = service_environment();
    let step = printing_step(&[]);
    let executor = tumult_exec::ProviderExecutor::new(policy::allowing(&[&step]), HashMap::new());
    let identity = ControlIdentity::of(&LifecycleEvent::BeforeExperiment);

    let outcome = executor.execute_control(&step, &identity);

    assert!(outcome.success, "{:?}", outcome.error);
    let output = outcome.output.unwrap_or_default();
    assert_eq!(names_in(&output), expected(&["TUMULT_CONTROL_EVENT"]));
}

#[test]
fn a_script_plugin_gets_only_the_small_environment_and_its_arguments() {
    let _env = service_environment();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("print-env-plugin");
    std::fs::create_dir_all(folder.join("actions")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: print-env-plugin\nversion: 0.1.0\ndescription: prints its environment\n\
         actions[1]:\n  - name: print\n    script: actions/print.sh\n    description: print\n    \
         arguments[1]:\n      - name: zone\n        type: text\nprobes[0]:\n",
    )
    .unwrap();
    std::fs::write(folder.join("actions/print.sh"), "/usr/bin/env\n").unwrap();
    let executor = policy::executor_with_plugins(&[&folder], &[]);
    let step = Activity {
        name: "print-env".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: "print-env-plugin".into(),
            function: "print".into(),
            arguments: HashMap::from([("zone".into(), serde_json::json!("zone-a"))]),
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    };

    let outcome = executor.execute(&step);

    assert!(outcome.success, "{:?}", outcome.error);
    let output = outcome.output.unwrap_or_default();
    // sh itself sets PWD, SHLVL and `_`.
    let names: BTreeSet<String> = names_in(&output)
        .into_iter()
        .filter(|name| !["PWD", "SHLVL", "_", "OLDPWD"].contains(&name.as_str()))
        .collect();
    // The folder of the run of the script is its own: TUMULT_RUN_DIR.
    assert_eq!(names, expected(&["TUMULT_RUN_DIR", "TUMULT_ZONE"]));
    assert!(!output.contains("value-of-the-service"));
}

#[test]
fn a_step_may_not_set_a_variable_of_the_loader() {
    for name in [
        "LD_PRELOAD",
        "LD_AUDIT",
        "DYLD_INSERT_LIBRARIES",
        "BASH_ENV",
        "PATH",
    ] {
        let step = printing_step(&[(name, "/nonexistent/x")]);
        for seat in [Seat::Service, Seat::Cli] {
            let Ok(policy) = std::sync::Arc::try_unwrap(policy::allowing(&[&step])) else {
                panic!("the policy has one holder");
            };
            let policy = policy.on_seat(seat);
            let executor =
                tumult_exec::ProviderExecutor::new(std::sync::Arc::new(policy), HashMap::new());

            let outcome = executor.execute(&step);

            assert!(!outcome.success, "{name} on {seat:?}: the step ran");
            let error = outcome.error.unwrap_or_default();
            assert!(
                error.contains("sets an environment variable that a step may not set"),
                "{name} on {seat:?}: {error}"
            );
        }
    }
}

#[test]
fn a_variable_the_operator_lists_under_step_env_reaches_the_step_by_name() {
    let mut env = service_environment();
    env.set("STEP_3C_LISTED", "listed");
    let dir = tempfile::tempdir().unwrap();
    let step = printing_step(&[]);
    let mut file = tumult_core::tool_policy::PolicyFile {
        allow_steps: tumult_core::tool_policy::AllowedStep::exactly(&step.provider)
            .into_iter()
            .collect(),
        // A name a step may never get is refused in the file itself, so
        // the list holds only names a step may get.
        step_env: vec!["STEP_3C_LISTED".into()],
        ..Default::default()
    };
    file.step_env.push("STEP_3C_NOT_SET".into());
    let path = dir.path().join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let policy =
        std::sync::Arc::new(tumult_core::tool_policy::ToolPolicy::load_first(&[path]).unwrap());
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());
    let plan = tumult_core::types::Experiment {
        title: "listed".into(),
        method: vec![step.clone()],
        ..Default::default()
    };

    let record = executor.clear_plan(&plan).unwrap().unwrap();
    let outcome = executor.execute(&step);

    assert_eq!(record.step_env, ["STEP_3C_LISTED"]);
    assert!(outcome.success, "{:?}", outcome.error);
    let output = outcome.output.unwrap_or_default();
    assert_eq!(names_in(&output), expected(&["STEP_3C_LISTED"]));
}

#[test]
fn a_rollback_gets_only_the_small_environment() {
    let _env = service_environment();
    let method = Activity {
        name: "noop".into(),
        provider: Provider::Process {
            path: "/bin/true".into(),
            arguments: Vec::new(),
            env: HashMap::new(),
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    };
    let rollback = Activity {
        name: "print-env-back".into(),
        ..printing_step(&[])
    };
    let plan = tumult_core::types::Experiment {
        title: "rollback".into(),
        method: vec![method.clone()],
        rollbacks: vec![rollback.clone()],
        ..Default::default()
    };
    let allowing = policy::allowing(&[&method, &rollback]);
    let executor: std::sync::Arc<dyn ActivityExecutor> = std::sync::Arc::new(
        tumult_exec::ProviderExecutor::new(allowing.clone(), HashMap::new()),
    );
    let config = tumult_core::runner::RunConfig {
        rollback_strategy: tumult_core::execution::RollbackStrategy::Always,
        ..tumult_core::runner::RunConfig::new(allowing)
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();

    let journal = runtime
        .block_on(async {
            tokio::task::spawn_blocking(move || {
                tumult_core::runner::run_experiment(
                    &plan,
                    &executor,
                    &std::sync::Arc::new(tumult_core::controls::ControlRegistry::new()),
                    &config,
                )
            })
            .await
        })
        .unwrap()
        .unwrap();

    let output = journal.rollback_results[0]
        .output
        .clone()
        .unwrap_or_default();
    assert_eq!(names_in(&output), expected(&[]));
}

/// On a service a script step gets exactly these names: the small
/// environment of Tumult, each setting of the operator the process has,
/// each name of `step_env`, each argument as `TUMULT_<NAME>`, the folder of
/// its run, the trace context of its step, and as its `PATH` the private
/// folder of its programs alone.
#[test]
fn on_a_service_a_script_step_gets_exactly_the_names_of_each_part() {
    use opentelemetry::trace::{TraceContextExt, Tracer, TracerProvider};

    let mut env = service_environment();
    env.set("TUMULT_K6_OUT", "experimental-prometheus-rw")
        .set("STEP_3C_LISTED", "listed");
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("print-env-plugin");
    std::fs::create_dir_all(folder.join("actions")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: print-env-plugin\nversion: 0.1.0\ndescription: prints its environment\n\
         actions[1]:\n  - name: print\n    script: actions/print.sh\n    description: print\n    \
         arguments[1]:\n      - name: zone\n        type: text\nprobes[0]:\n",
    )
    .unwrap();
    std::fs::write(folder.join("actions/print.sh"), "/usr/bin/env\n").unwrap();
    let file = tumult_core::tool_policy::PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        step_env: vec!["STEP_3C_LISTED".into()],
        ..Default::default()
    };
    let executor = tumult_exec::ProviderExecutor::new(policy::of_file(&file), HashMap::new());
    let step = Activity {
        name: "print-env".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: "print-env-plugin".into(),
            function: "print".into(),
            arguments: HashMap::from([("zone".into(), serde_json::json!("zone-a"))]),
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    };
    let tracer = opentelemetry_sdk::trace::SdkTracerProvider::builder().build();
    let span = tracer.tracer("step-environment").start("step");
    let _attached = opentelemetry::Context::current_with_span(span).attach();

    let outcome = executor.execute(&step);

    assert!(outcome.success, "{:?}", outcome.error);
    let output = outcome.output.unwrap_or_default();
    let names: BTreeSet<String> = names_in(&output)
        .into_iter()
        .filter(|name| !["PWD", "SHLVL", "_", "OLDPWD"].contains(&name.as_str()))
        .collect();
    assert_eq!(
        names,
        expected(&[
            "STEP_3C_LISTED",
            "TRACEPARENT",
            "TRACESTATE",
            "TUMULT_K6_OUT",
            "TUMULT_RUN_DIR",
            "TUMULT_ZONE",
        ])
    );
    let path = output
        .lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .expect("a PATH");
    assert!(!path.contains(':'), "PATH={path}");
    assert!(
        std::path::Path::new(path).starts_with(std::env::temp_dir())
            && path.contains("tumult-run-plugins-"),
        "PATH={path}"
    );
    assert!(!output.contains("value-of-the-service"));
}
