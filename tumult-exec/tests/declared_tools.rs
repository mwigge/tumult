//! A script step takes only the arguments its manifest declares, and finds
//! only the programs its function declares: each one from the system path
//! of Tumult, linked in a private folder of the run. A declared program that
//! is not there refuses the run before its first step.
#![cfg(unix)]

mod policy;

use std::collections::HashMap;
use std::path::Path;

use tumult_core::runner::ActivityExecutor;
use tumult_core::types::{Activity, ActivityType, Experiment, Provider};

/// The plugin `tool-user` in `folder`: its action `look` declares the
/// programs `programs`, takes the argument `word` and says which of `cat`
/// and `uname` it finds.
fn write_plugin(folder: &Path, programs: &[&str]) {
    let manifest = format!(
        "name: tool-user\nversion: 0.1.0\ndescription: A plugin of the admin\n\
         actions[1]:\n  - name: look\n    script: actions/look.sh\n    \
         description: Say which programs it finds\n    programs[{}]: {}\n    arguments[1]:\n      \
         - name: word\n        type: text\nprobes[0]:\n",
        programs.len(),
        programs.join(",")
    );
    let script = "echo \"word=${TUMULT_WORD:-}\"\n\
                  if cat </dev/null >/dev/null 2>&1; then echo found-cat; fi\n\
                  if uname >/dev/null 2>&1; then echo found-uname; fi\n";
    for (name, content) in [
        ("plugin.toon", manifest.as_str()),
        ("actions/look.sh", script),
    ] {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
}

fn look(arguments: &[(&str, &str)]) -> Activity {
    Activity {
        name: "look".into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: "tool-user".into(),
            function: "look".into(),
            arguments: arguments
                .iter()
                .map(|(name, value)| ((*name).to_string(), serde_json::json!(value)))
                .collect(),
            timeout_s: Some(10.0),
        },
        ..Activity::default()
    }
}

fn plan(step: Activity) -> Experiment {
    Experiment {
        title: "one script step".into(),
        method: vec![step],
        ..Experiment::default()
    }
}

/// A temp folder of the test, its own while the guard is held: the
/// system path of the test holds `cat` and `uname` of the machine, and the
/// plugin `tool-user` declares `programs`.
struct Bench {
    executor: tumult_exec::ProviderExecutor,
    _env: tumult_test_utils::EnvGuard,
    _temp: tempfile::TempDir,
}

fn bench(programs: &[&str]) -> Bench {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let temp = tempfile::tempdir().unwrap();
    let system = temp.path().join("system");
    std::fs::create_dir_all(&system).unwrap();
    for tool in ["cat", "uname"] {
        std::os::unix::fs::symlink(Path::new("/usr/bin").join(tool), system.join(tool))
            .or_else(|_| {
                std::os::unix::fs::symlink(Path::new("/bin").join(tool), system.join(tool))
            })
            .unwrap();
    }
    env.set("TMPDIR", temp.path())
        .set("TUMULT_TEST_SYSTEM_PATH", &system);
    let folder = temp.path().join("tool-user");
    write_plugin(&folder, programs);
    let policy = policy::allowing_with_plugins(&[&folder], []);
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());
    Bench {
        executor,
        _env: env,
        _temp: temp,
    }
}

#[test]
fn a_script_step_finds_the_programs_its_function_declares_and_no_other() {
    let bench = bench(&["cat"]);
    let executor = &bench.executor;
    let step = look(&[("word", "hello")]);

    executor
        .clear_plan(&plan(step.clone()))
        .expect("the plan is clear");
    let outcome = executor.execute(&step);

    let output = outcome.output.unwrap_or_default();
    assert!(outcome.success, "{:?}", outcome.error);
    assert!(output.contains("word=hello"), "{output}");
    assert!(output.contains("found-cat"), "{output}");
    assert!(!output.contains("found-uname"), "{output}");
}

#[test]
fn a_declared_program_that_is_not_there_refuses_the_run_before_its_first_step() {
    let bench = bench(&["cat", "no-such-program-of-the-test"]);
    let executor = &bench.executor;

    // Two steps of the plugin: it is named once, with each program once.
    let mut two_steps = plan(look(&[]));
    two_steps.method.push(look(&[]));
    let refused = executor
        .clear_plan(&two_steps)
        .expect_err("a missing program refuses the run");

    assert_eq!(
        refused.to_string(),
        "the plugin 'tool-user' needs these programs, which are not on the system path of \
         Tumult: no-such-program-of-the-test. Install them, or ask an admin to"
    );
}

#[test]
fn an_argument_the_manifest_does_not_declare_is_refused_when_the_step_starts() {
    let bench = bench(&["cat"]);
    let executor = &bench.executor;

    let outcome = executor.execute(&look(&[("word", "hello"), ("other", "x")]));

    assert!(!outcome.success);
    assert_eq!(
        outcome.error.as_deref(),
        Some("invalid argument `other`: tool-user::look takes no such argument. It takes: word")
    );
    assert_eq!(outcome.output, None, "the script ran");
}
