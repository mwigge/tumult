//! A script step takes only the arguments its manifest declares, and finds
//! only the programs its function declares: each one from the path of the
//! steps of the run (the `step_path` of the operator, else the system
//! path), linked in a private folder of the run. A declared program that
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
    temp: tempfile::TempDir,
}

/// `policy`, as the CLI reads it.
fn on_the_cli(
    policy: std::sync::Arc<tumult_core::tool_policy::ToolPolicy>,
) -> std::sync::Arc<tumult_core::tool_policy::ToolPolicy> {
    std::sync::Arc::new(
        std::sync::Arc::unwrap_or_clone(policy).on_seat(tumult_core::tool_policy::Seat::Cli),
    )
}

fn bench(programs: &[&str]) -> Bench {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let temp = tempfile::tempdir().unwrap();
    let system = temp.path().join("system");
    std::fs::create_dir_all(&system).unwrap();
    for tool in ["cat", "uname"] {
        // macOS has `cat` in /bin only. A link to nothing is made too, so the
        // program is looked for first.
        let real = ["/usr/bin", "/bin"]
            .iter()
            .map(|folder| Path::new(folder).join(tool))
            .find(|path| path.is_file())
            .unwrap();
        std::os::unix::fs::symlink(real, system.join(tool)).unwrap();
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
        temp,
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

    // Some machines let others write a system folder.
    let refused = refused.to_string();
    assert_eq!(
        refused.strip_suffix(SKIPPED).unwrap_or(&refused),
        "the function tool-user/look needs the program no-such-program-of-the-test, and Tumult \
         did not find it in the system folders of the steps. The plugin is one of an admin \
         folder, so Tumult installs nothing for it: ask the admin to install it. A program in \
         another folder needs that folder under step_path in the tool policy"
    );
}

/// On the CLI the refusal names the system folders where Tumult looked.
#[test]
fn on_the_cli_a_missing_program_names_the_system_folders_where_tumult_looked() {
    let bench = bench(&["cat", "no-such-program-of-the-test"]);
    let folder = bench.temp.path().join("tool-user");
    let policy = on_the_cli(policy::allowing_with_plugins(&[&folder], []));
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());

    let refused = executor
        .clear_plan(&plan(look(&[])))
        .expect_err("a missing program refuses the run");

    let system = bench.temp.path().join("system");
    assert_eq!(
        refused.to_string(),
        format!(
            "the function tool-user/look needs the program no-such-program-of-the-test, and \
             Tumult did not find it in the system folders of the steps. The plugin is one of an \
             admin folder, so Tumult installs nothing for it: ask the admin to install it. A \
             program in another folder needs that folder under step_path in the tool policy. \
             Tumult looked in: {}",
            system.display()
        )
    );
}

/// On a service the caller learns the function and the program, and no
/// folder of the host: the log of the service names the folders.
#[test]
fn on_a_service_a_missing_program_names_no_folder_of_the_host() {
    let bench = bench(&["cat", "not-in-the-listed-folders"]);
    let listed = bench.temp.path().join("listed");
    std::fs::create_dir_all(&listed).unwrap();
    std::fs::set_permissions(&listed, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let folder = bench.temp.path().join("tool-user");
    let policy = policy::of_file(&tumult_core::tool_policy::PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        step_path: vec![listed.display().to_string()],
        ..tumult_core::tool_policy::PolicyFile::default()
    });
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());
    let step = look(&[]);

    let mut said = Vec::new();
    let logs = tumult_otel::logging::testing::capture_json(tracing::Level::WARN, || {
        said.push(
            executor
                .clear_plan(&plan(step.clone()))
                .expect_err("a missing program refuses the run")
                .to_string(),
        );
        said.push(executor.execute(&step).error.unwrap_or_default());
    });

    let text = "the function tool-user/look needs the programs cat, not-in-the-listed-folders, \
                and Tumult did not find them in the step_path folders of the tool policy. The \
                plugin is one of an admin folder, so Tumult installs nothing for it: ask the \
                admin to install them. A program in another folder needs that folder under \
                step_path in the tool policy";
    assert_eq!(said, [text, text]);
    let temp = bench.temp.path().display().to_string();
    assert!(said.iter().all(|said| !said.contains(&temp)), "{said:?}");
    let logged = logs.named("plugin.programs.missing");
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert_eq!(logged[0]["folders"], listed.display().to_string());
    assert_eq!(logged[0]["programs"], "cat, not-in-the-listed-folders");
}

/// The end of the refusal on a service that skipped a folder.
const SKIPPED: &str = ". Tumult skipped at least one of those folders, because others than its \
                       owner may write it: the log of the server names it";

/// On a service the refusal says that a folder was skipped, and why. Its name
/// is for the admin: it is in the log.
#[test]
fn on_a_service_a_missing_program_tells_that_a_folder_was_skipped() {
    let bench = bench(&["cat"]);
    let folder = bench.temp.path().join("tool-user");
    let listed = |modes: &[(&str, u32)]| {
        let paths = modes.iter().map(|(name, mode)| {
            let path = bench.temp.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(*mode);
            std::fs::set_permissions(&path, mode).unwrap();
            path.display().to_string()
        });
        policy::of_file(&tumult_core::tool_policy::PolicyFile {
            allow_plugins: vec![policy::plugin_entry(&folder)],
            step_path: paths.collect(),
            ..tumult_core::tool_policy::PolicyFile::default()
        })
    };
    let refused = |policy| {
        let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());
        let refused = executor.clear_plan(&plan(look(&[]))).unwrap_err();
        refused.to_string()
    };

    let said = refused(listed(&[("own", 0o755), ("open", 0o777)]));

    assert!(said.ends_with(SKIPPED), "{said}");
    let temp = bench.temp.path().display().to_string();
    assert!(!said.contains(&temp), "{said}");
    let said = refused(listed(&[("own", 0o755)]));
    assert!(!said.contains("skipped"), "{said}");
}

/// With a `step_path`, the refusal names the folders the operator lists,
/// where Tumult looked, and the one it left out, and not the system folders.
#[test]
fn a_missing_program_names_the_step_path_folders_where_tumult_looked() {
    let bench = bench(&["cat", "not-in-the-listed-folders"]);
    let listed = bench.temp.path().join("listed");
    let more = bench.temp.path().join("more");
    let open = bench.temp.path().join("open");
    for (folder, mode) in [(&listed, 0o755), (&more, 0o755), (&open, 0o777)] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(mode))
            .unwrap();
    }
    let folder = bench.temp.path().join("tool-user");
    let policy = on_the_cli(policy::of_file(&tumult_core::tool_policy::PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        step_path: [&listed, &open, &more]
            .map(|folder| folder.display().to_string())
            .into(),
        ..tumult_core::tool_policy::PolicyFile::default()
    }));
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());
    let step = look(&[]);

    let refused = executor
        .clear_plan(&plan(step.clone()))
        .expect_err("a missing program refuses the run");
    let outcome = executor.execute(&step);

    let said = format!(
        "the function tool-user/look needs the programs cat, not-in-the-listed-folders, and \
         Tumult did not find them in the step_path folders of the tool policy. The plugin is one \
         of an admin folder, so Tumult installs nothing for it: ask the admin to install them. A \
         program in another folder needs that folder under step_path in the tool policy. Tumult \
         looked in: {}, {}. It did not look in {}, because someone else than root or you may \
         write there",
        listed.display(),
        more.display(),
        open.display()
    );
    assert_eq!(refused.to_string(), said);
    assert!(!outcome.success);
    assert_eq!(outcome.error.as_deref(), Some(said.as_str()));
}

#[test]
fn an_argument_the_manifest_does_not_declare_is_refused_when_the_step_starts() {
    let bench = bench(&["cat"]);
    let executor = &bench.executor;

    let outcome = executor.execute(&look(&[("word", "hello"), ("other", "x")]));

    assert!(!outcome.success);
    assert_eq!(
        outcome.error.as_deref(),
        Some("argument `other`: tool-user::look has no such argument. It takes: word")
    );
    assert_eq!(outcome.output, None, "the script ran");
}

/// The operator lists the folder `listed` under `step_path`: the program of
/// a script step comes from there, and the system path is not looked at.
#[test]
fn a_script_step_finds_its_programs_on_the_path_the_operator_lists() {
    let bench = bench(&["listed-only"]);
    let listed = bench.temp.path().join("listed");
    std::fs::create_dir_all(&listed).unwrap();
    std::fs::set_permissions(&listed, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    tumult_test_utils::fake_bin(&listed, "listed-only", "echo listed-program");
    let folder = bench.temp.path().join("tool-user");
    std::fs::write(folder.join("actions/look.sh"), "listed-only\n").unwrap();
    let policy = policy::of_file(&tumult_core::tool_policy::PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        step_path: vec![listed.display().to_string()],
        ..tumult_core::tool_policy::PolicyFile::default()
    });
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());
    let step = look(&[]);

    executor
        .clear_plan(&plan(step.clone()))
        .expect("the program is on the listed path");
    let outcome = executor.execute(&step);

    assert!(outcome.success, "{:?}", outcome.error);
    assert_eq!(outcome.output.as_deref(), Some("listed-program"));
}

/// A `step_path` whose every folder others may write leaves Tumult no
/// folder to look in, and the refusal says so.
#[test]
fn a_missing_program_with_no_folder_to_look_in_says_so() {
    let bench = bench(&["cat"]);
    let open = bench.temp.path().join("open");
    std::fs::create_dir_all(&open).unwrap();
    std::fs::set_permissions(&open, std::os::unix::fs::PermissionsExt::from_mode(0o777)).unwrap();
    let folder = bench.temp.path().join("tool-user");
    let policy = policy::of_file(&tumult_core::tool_policy::PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        step_path: vec![open.display().to_string()],
        ..tumult_core::tool_policy::PolicyFile::default()
    });
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());

    let refused = executor
        .clear_plan(&plan(look(&[])))
        .expect_err("a missing program refuses the run");

    assert_eq!(
        refused.to_string(),
        "the function tool-user/look needs the program cat, and Tumult had no folder to look \
         in: each of the step_path folders of the tool policy is missing, or others than its \
         owner may write it. Ask the admin to fix the folders"
    );
}

/// The entry of a program keeps its mark in a `TUMULT_ENTRY_*` variable,
/// and the program it starts keeps it too.
#[test]
fn the_program_an_entry_starts_keeps_the_mark_of_the_entry() {
    let bench = bench(&["env"]);
    let system = bench.temp.path().join("system");
    std::os::unix::fs::symlink(Path::new("/usr/bin/env"), system.join("env"))
        .or_else(|_| std::os::unix::fs::symlink(Path::new("/bin/env"), system.join("env")))
        .unwrap();
    let folder = bench.temp.path().join("tool-user");
    std::fs::write(folder.join("actions/look.sh"), "env\n").unwrap();
    let policy = policy::allowing_with_plugins(&[&folder], []);
    let executor = tumult_exec::ProviderExecutor::new(policy, HashMap::new());

    let outcome = executor.execute(&look(&[]));

    let output = outcome.output.unwrap_or_default();
    assert!(outcome.success, "{:?}", outcome.error);
    assert!(
        output
            .lines()
            .any(|line| line.starts_with("TUMULT_ENTRY_656e76=")),
        "{output}"
    );
}
