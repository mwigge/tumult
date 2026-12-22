//! The tools of a plan with their digests, and the refusals a plan would
//! get: what an approval binds and what a dry run says. Both only read.
#![cfg(unix)]

mod policy;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use tumult_core::runner::ActivityExecutor;
use tumult_core::tool_policy::{PlanRefusal, PolicyFile, Reader, ToolPolicy};
use tumult_core::types::{Activity, Experiment, LoadConfig, LoadTool, Provider};
use tumult_exec::ProviderExecutor;

fn script(plugin: &str, function: &str, arguments: serde_json::Value) -> Activity {
    step(Provider::Script {
        plugin: plugin.into(),
        function: function.into(),
        arguments: map(arguments),
        timeout_s: None,
    })
}

fn native(plugin: &str, function: &str, arguments: serde_json::Value) -> Activity {
    step(Provider::Native {
        plugin: plugin.into(),
        function: function.into(),
        arguments: map(arguments),
    })
}

fn step(provider: Provider) -> Activity {
    Activity {
        name: "one-step".into(),
        provider,
        ..Activity::default()
    }
}

fn map(arguments: serde_json::Value) -> HashMap<String, serde_json::Value> {
    serde_json::from_value(arguments).expect("a map of arguments")
}

fn plan(method: Vec<Activity>) -> Experiment {
    Experiment {
        title: "a plan".into(),
        method,
        ..Experiment::default()
    }
}

fn load(tool: &LoadTool, script: &Path) -> LoadConfig {
    let load = json!({"tool": tool, "script": script, "vus": 1, "duration_s": 1.0});
    serde_json::from_value(load).expect("a load")
}

fn executor(policy: Arc<ToolPolicy>) -> ProviderExecutor {
    ProviderExecutor::new(policy, HashMap::new())
}

fn no_file() -> ProviderExecutor {
    executor(Arc::new(ToolPolicy::without_file()))
}

fn mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// The digest of the bundled plugin `name`.
fn bundled(name: &str) -> String {
    let plugins = tumult_plugin::discovery::bundled();
    plugins.find(name).expect("a bundled plugin").digest.clone()
}

/// The policy of a service that lists the folder of k6 scripts `folder`.
fn listing_scripts(dir: &Path, folder: &Path) -> Arc<ToolPolicy> {
    let path = dir.join("tools.toon");
    let file = PolicyFile {
        load_scripts: vec![folder.to_path_buf()],
        ..PolicyFile::default()
    };
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).unwrap())
}

#[test]
fn a_plan_names_each_tool_of_its_steps_and_rollbacks_once() {
    let mut experiment = plan(vec![
        script("tumult-process", "process-exists", json!({"pid": "1"})),
        script("tumult-process", "process-exists", json!({"pid": "2"})),
        script("no-such-plugin", "say", json!({})),
        step(Provider::Process {
            path: "true".into(),
            arguments: vec![],
            env: HashMap::new(),
            timeout_s: None,
        }),
    ]);
    experiment.rollbacks = vec![native("tumult-hold", "noop", json!({"text": "x"}))];

    let tools = no_file().tools_of(&experiment).unwrap();

    let built_in = format!("built in, version {}", env!("CARGO_PKG_VERSION"));
    let named: Vec<(&str, &str)> = tools
        .iter()
        .map(|(name, digest)| (name.as_str(), digest.as_str()))
        .collect();
    assert_eq!(
        named,
        [
            ("tumult-hold", built_in.as_str()),
            ("tumult-process", bundled("tumult-process").as_str()),
        ]
    );
}

#[test]
fn a_tool_that_runs_on_another_host_is_a_tool_of_the_plan() {
    let remote = json!({"host": "db-1", "plugin": "tumult-process", "function": "process-exists"});
    let run_tool = plan(vec![native("tumult-ssh", "run_tool", remote.clone())]);
    let other = plan(vec![native("tumult-ssh", "execute", remote)]);

    let tools = no_file().tools_of(&run_tool).unwrap();

    assert_eq!(tools["tumult-process"], bundled("tumult-process"));
    assert!(tools.contains_key("tumult-ssh"));
    let other = no_file().tools_of(&other).unwrap();
    assert!(!other.contains_key("tumult-process"), "{other:?}");
}

#[test]
fn a_changed_k6_script_of_the_admin_changes_the_tools_and_a_bundled_one_names_its_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("load");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("orders.js");
    let write = |text: &str| {
        let _gone = std::fs::remove_file(&file);
        std::fs::write(&file, text).unwrap();
        // The service may not write its own load scripts.
        mode(&file, 0o444);
    };
    write("one");
    mode(&folder, 0o555);
    let policy = listing_scripts(dir.path(), &folder);
    let with_load = |script: &Path| Experiment {
        load: Some(load(&LoadTool::K6, script)),
        ..plan(vec![])
    };
    let tools = |script: &Path| {
        executor(policy.clone())
            .tools_of(&with_load(script))
            .unwrap()
    };

    let first = tools(&file);
    mode(&folder, 0o755);
    write("two");
    mode(&folder, 0o555);
    let second = tools(&file);
    let bundled_script = tools(Path::new("examples/http-api.js"));
    let step = json!({"k6_script": file, "vus": "1"});
    let by_step = executor(policy.clone())
        .tools_of(&plan(vec![script("tumult-loadtest", "k6-start", step)]))
        .unwrap();
    mode(&folder, 0o755);

    assert_eq!(first.len(), 1, "{first:?}");
    assert_ne!(
        first["k6 script of the load"],
        second["k6 script of the load"]
    );
    assert_eq!(
        by_step["k6 script of method step 1"],
        second["k6 script of the load"]
    );
    assert_eq!(by_step["tumult-loadtest"], bundled("tumult-loadtest"));
    assert_eq!(bundled_script.len(), 1, "{bundled_script:?}");
    assert_eq!(
        bundled_script["tumult-loadtest"],
        bundled("tumult-loadtest")
    );
    let oha = Experiment {
        load: Some(load(&LoadTool::Oha, Path::new("http://127.0.0.1:1/"))),
        ..plan(vec![])
    };
    assert!(no_file().tools_of(&oha).unwrap().is_empty());
}

#[test]
fn the_refusals_of_a_plan_are_found_with_no_private_copy_and_none_is_left_out() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join("temp");
    std::fs::create_dir(&temp).unwrap();
    let k6 = dir.path().join("k6");
    std::fs::write(&k6, "").unwrap();
    env.set("TMPDIR", &temp).set("TUMULT_K6_BINARY", &k6);
    let mut experiment = plan(vec![
        script("tumult-process", "process-exists", json!({"pid": "1"})),
        script("no-such-plugin", "say", json!({})),
    ]);
    let ok = plan(vec![experiment.method[0].clone()]);

    assert_eq!(no_file().refusals_of(&ok), []);
    experiment.load = Some(load(&LoadTool::K6, Path::new("not/there.js")));
    let refusals = no_file().refusals_of(&experiment);

    assert_eq!(refusals.len(), 2, "{refusals:?}");
    let PlanRefusal::Steps(steps) = &refusals[0] else {
        panic!("no refused step: {refusals:?}");
    };
    assert_eq!(steps.len(), 1, "{refusals:?}");
    assert_eq!(
        refusals[1],
        PlanRefusal::NotTaken(tumult_core::tool_policy::LOAD_SCRIPT_RULE.into())
    );
    experiment.load = Some(load(&LoadTool::K6, Path::new("examples/http-api.js")));
    assert_eq!(no_file().refusals_of(&experiment).len(), 1);
    // The program of the load is gone: a name on no path, or no file.
    let ok = Experiment {
        load: experiment.load.clone(),
        ..ok
    };
    assert_eq!(no_file().refusals_of(&ok), []);
    for gone in ["no-such-program", "/no/such/k6"] {
        env.set("TUMULT_K6_BINARY", gone);
        let refusals = no_file().refusals_of(&ok);
        let words = "the load needs the program k6, and Tumult did not find it";
        assert_eq!(refusals, [PlanRefusal::NotTaken(words.into())], "{gone}");
    }
    let made: Vec<_> = std::fs::read_dir(&temp).unwrap().collect();
    assert!(made.is_empty(), "a file was written: {made:?}");
}

#[test]
fn an_executor_whose_policy_was_not_taken_knows_no_tool_and_refuses_the_plan() {
    let executor = tumult_exec::executor_under(&Err("no policy".into()), HashMap::new());
    let refusal = PlanRefusal::NotTaken("no policy".into());

    let refusals = executor.refusals_of(&plan(vec![]));
    assert_eq!(refusals, std::slice::from_ref(&refusal));
    assert_eq!(executor.tools_of(&plan(vec![])), Err(refusal));
}

/// A plugin of the admin in `dir` whose action needs `program`, and the
/// policy that lists it with `step_path` as the folders of the programs.
fn needing(dir: &Path, program: &str, step_path: &[&Path]) -> Arc<ToolPolicy> {
    let folder = dir.join("acme");
    std::fs::create_dir_all(folder.join("actions")).unwrap();
    let manifest = format!(
        "name: acme\nversion: 0.1.0\ndescription: A plugin\nactions[1]:\n  - name: say\n    \
         script: actions/say.sh\n    description: Say it\n    programs[1]: {program}\nprobes[0]:\n"
    );
    std::fs::write(folder.join("plugin.toon"), manifest).unwrap();
    std::fs::write(folder.join("actions/say.sh"), "echo here\n").unwrap();
    let file = PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        step_path: step_path.iter().map(|p| p.display().to_string()).collect(),
        ..PolicyFile::default()
    };
    let path = dir.join("tools.toon");
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).unwrap())
}

#[test]
fn a_plan_is_clear_to_start_only_where_its_programs_are() {
    use tumult_exec::check::{check_under, clear_to_start, missing_programs, CheckError};
    let dir = tempfile::tempdir().unwrap();
    let programs = dir.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let step = plan(vec![script("acme", "say", json!({}))]);
    let no_vars: HashMap<String, String> = HashMap::new();
    let policy = needing(dir.path(), "a-program", &[&programs]);

    let missing = missing_programs(&step, &policy).expect("the program is missing");
    assert!(missing.contains("acme/say needs the program a-program"));
    let refused = clear_to_start(&step, &policy).unwrap_err();
    assert_eq!(refused.to_string(), missing);
    assert!(matches!(refused, CheckError::Refused { .. }));

    // The step is there all the same, and an unknown one is not.
    check_under(&step, &no_vars, &policy, |_| ()).unwrap();
    let unknown = plan(vec![script("acme", "shout", json!({}))]);
    assert!(check_under(&unknown, &no_vars, &policy, |_| ()).is_err());

    tumult_test_utils::write_executable(programs.join("a-program"), "exit 0\n");
    assert_eq!(missing_programs(&step, &policy), None);
    let under = clear_to_start(&step, &policy).unwrap();
    assert_eq!(
        under,
        ["activity 'one-step' runs under an allow_plugins entry of the tool policy"]
    );
    // Without a step_path the system folders are the place to look.
    let system = needing(dir.path(), "sh", &[]);
    assert_eq!(missing_programs(&step, &system), None);
}

#[test]
fn each_plugin_folder_left_out_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let policy = needing(dir.path(), "sh", &[]);
    std::fs::write(dir.path().join("acme/actions/say.sh"), "echo changed\n").unwrap();
    let mut told = Vec::new();
    let no_vars: HashMap<String, String> = HashMap::new();
    let holds = plan(vec![native("tumult-hold", "noop", json!({"text": "x"}))]);

    tumult_exec::check::check_under(&holds, &no_vars, &policy, |w| told.push(w.to_string()))
        .unwrap();

    let of_acme = told.iter().filter(|warning| warning.contains("acme"));
    assert_eq!(of_acme.count(), 1, "{told:?}");
}

#[test]
fn the_shared_load_of_a_gameday_needs_its_program() {
    use tumult_exec::check::missing_program_of_the_day;
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_OHA_BINARY", "no-such-program");
    let policy = ToolPolicy::without_file();
    let day = |load: serde_json::Value| -> tumult_core::types::GameDay {
        let day = json!({"title": "a day", "experiments": [{"path": "one.toon"}], "load": load});
        serde_json::from_value(day).unwrap()
    };
    let oha = json!({"tool": "oha", "script": "http://127.0.0.1:1/", "vus": 1, "duration_s": 1.0});

    assert_eq!(
        missing_program_of_the_day(&day(oha), &policy).as_deref(),
        Some("the load needs the program oha, and Tumult did not find it")
    );
    assert_eq!(missing_program_of_the_day(&day(json!(null)), &policy), None);
}
