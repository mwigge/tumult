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

/// A folder of one test. It is not in `TMPDIR`: a test of this file points
/// that at a folder that has to stay empty.
fn a_folder() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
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
    ]);
    experiment.rollbacks = vec![native("tumult-hold", "noop", json!({"text": "x"}))];

    let tools = no_file().tools_of(&experiment).unwrap();

    let built_in = format!("built in, {}", tumult_exec::of_this_build());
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
    let dir = a_folder();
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
    // The argument of another plugin is no load script.
    let other = script(
        "tumult-process",
        "process-exists",
        json!({"k6_script": file}),
    );
    let of_other = executor(policy.clone()).tools_of(&plan(vec![other]));
    let step = json!({"k6_script": file, "vus": "1"});
    let by_step = executor(policy.clone())
        .tools_of(&plan(vec![script("tumult-loadtest", "k6-start", step)]))
        .unwrap();
    mode(&folder, 0o755);

    assert_eq!(first.len(), 1, "{first:?}");
    assert_ne!(
        first["k6 scripts of the load"],
        second["k6 scripts of the load"]
    );
    assert_eq!(
        by_step["k6 scripts of method step 1"],
        second["k6 scripts of the load"]
    );
    assert_eq!(by_step["tumult-loadtest"], bundled("tumult-loadtest"));
    assert_eq!(of_other.unwrap().len(), 1);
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
    let dir = a_folder();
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
        let [PlanRefusal::NotTaken(reason)] = refusals.as_slice() else {
            panic!("{gone}: {refusals:?}");
        };
        assert!(reason.starts_with(words), "{gone}: {reason}");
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
    let dir = a_folder();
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
        ["step 'one-step' runs under an allow_plugins entry of the tool policy"]
    );
    // Without a step_path the system folders are the place to look.
    let system = needing(dir.path(), "sh", &[]);
    assert_eq!(missing_programs(&step, &system), None);
}

#[test]
fn each_plugin_folder_left_out_is_told_once() {
    let dir = a_folder();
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

    let reason = missing_program_of_the_day(&day(oha), &policy).unwrap();
    assert!(
        reason.starts_with("the load needs the program oha"),
        "{reason}"
    );
    assert_eq!(missing_program_of_the_day(&day(json!(null)), &policy), None);
}

fn process(program: &str, arguments: &[&str]) -> Activity {
    step(Provider::Process {
        path: program.into(),
        arguments: arguments.iter().map(|text| (*text).to_string()).collect(),
        env: HashMap::new(),
        timeout_s: None,
    })
}

/// `policy` with an entry for each `process` step of `experiment`.
fn allowing_the_steps_of(experiment: &Experiment, policy: &ToolPolicy) -> Arc<ToolPolicy> {
    let providers = experiment.method.iter().map(|step| &step.provider);
    let file = PolicyFile {
        allow_steps: providers
            .filter_map(tumult_core::tool_policy::AllowedStep::exactly)
            .collect(),
        ..policy.file().clone()
    };
    let path = policy.path().expect("a policy file").to_path_buf();
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).unwrap())
}

#[test]
fn a_process_step_names_its_program_and_the_files_of_its_arguments_by_their_place() {
    let dir = a_folder();
    let programs = dir.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    tumult_test_utils::write_executable(programs.join("a-program"), "exit 0\n");
    let policy = needing(dir.path(), "sh", &[&programs]);
    let script = dir.path().join("fault.sh");
    std::fs::write(&script, "one").unwrap();
    let text = script.to_str().unwrap();
    let option = format!("--file={text}");
    let experiment = plan(vec![
        process(
            "a-program",
            &["-c", text, &option, dir.path().to_str().unwrap()],
        ),
        process(text, &["--file=/no/such/file"]),
    ]);
    let policy = allowing_the_steps_of(&experiment, &policy);
    let tools = || executor(policy.clone()).tools_of(&experiment).unwrap();

    let first = tools();
    std::fs::write(&script, "two").unwrap();
    let second = tools();

    let of_steps: Vec<&str> = first
        .keys()
        .map(String::as_str)
        .filter(|name| name.contains("method step"))
        .collect();
    assert_eq!(
        of_steps,
        [
            "file 2 of method step 1",
            "file 3 of method step 1",
            "the program of method step 1",
            "the program of method step 2",
        ]
    );
    assert!(
        !format!("{first:?}").contains("fault.sh"),
        "no value: {first:?}"
    );
    let changed: Vec<&str> = first
        .iter()
        .filter(|(name, digest)| second.get(*name) != Some(*digest))
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        changed,
        [
            "file 2 of method step 1",
            "file 3 of method step 1",
            "the program of method step 2",
        ]
    );
}

#[test]
fn the_lists_of_the_policy_that_choose_what_starts_are_bound_and_no_other() {
    let experiment = plan(vec![native("tumult-hold", "noop", json!({"text": "x"}))]);
    let dir = a_folder();
    let settings = |file: PolicyFile| {
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        let reader = Reader::Service {
            operator: Some(path),
        };
        let policy = Arc::new(ToolPolicy::load(&reader).unwrap());
        let mut tools = executor(policy).tools_of(&experiment).unwrap();
        tools.remove("the settings of the tool policy")
    };
    let image = "docker.io/library/alpine@sha256:".to_string() + &"a".repeat(64);
    let lists = [
        PolicyFile {
            step_path: vec!["/usr/bin".into()],
            ..PolicyFile::default()
        },
        PolicyFile {
            step_env: vec!["REGION".into()],
            ..PolicyFile::default()
        },
        PolicyFile {
            images: vec![image],
            ..PolicyFile::default()
        },
    ];

    let digests: std::collections::BTreeSet<String> = lists
        .into_iter()
        .map(|file| settings(file).expect("the list is bound"))
        .collect();

    assert_eq!(digests.len(), 3);
    let other = PolicyFile {
        http_hosts: vec!["orders.example".into()],
        targets: vec!["orders.example".into()],
        ..PolicyFile::default()
    };
    assert_eq!(settings(other), None);
}

#[test]
fn a_folder_of_k6_scripts_that_may_not_be_used_refuses_the_plan_and_names_no_folder() {
    let dir = a_folder();
    let folder = dir.path().join("load");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("orders.js");
    std::fs::write(&file, "const users = open('/etc/passwd');").unwrap();
    mode(&file, 0o444);
    mode(&folder, 0o555);
    let policy = listing_scripts(dir.path(), &folder);
    let experiment = Experiment {
        load: Some(load(&LoadTool::K6, &file)),
        ..plan(vec![])
    };
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_K6_BINARY", "/bin/sh");

    let executor = executor(policy);
    let tools = executor.tools_of(&experiment).unwrap_err();
    let refusals = executor.refusals_of(&experiment);
    let cleared = executor.clear_plan(&experiment).unwrap_err();
    mode(&folder, 0o755);

    assert_eq!(refusals, std::slice::from_ref(&tools));
    assert_eq!(cleared, tools);
    let text = tools.to_string();
    assert!(text.contains("names a file outside the folder"), "{text}");
    assert!(!text.contains(dir.path().to_str().unwrap()), "{text}");
}

/// The executor of a run whose files change while the probe before the load
/// runs.
struct ChangingOnTheProbe {
    inner: ProviderExecutor,
    change: Box<dyn Fn() + Send + Sync>,
}

impl ActivityExecutor for ChangingOnTheProbe {
    fn execute(&self, activity: &Activity) -> tumult_core::runner::ActivityOutcome {
        (self.change)();
        self.inner.execute(activity)
    }

    fn clear_plan(
        &self,
        experiment: &Experiment,
    ) -> Result<Option<tumult_core::tool_policy::ToolPolicyRecord>, PlanRefusal> {
        self.inner.clear_plan(experiment)
    }

    fn tool_policy(&self) -> Arc<ToolPolicy> {
        self.inner.tool_policy()
    }

    fn load_places(&self) -> tumult_core::tool_policy::LoadPlaces {
        self.inner.load_places()
    }
}

/// k6 gets the script and the module that were there when the plan was
/// cleared, though both changed before the load started.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k6_starts_from_the_bytes_that_were_read_when_the_plan_was_cleared() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = a_folder();
    let seen = dir.path().join("seen");
    let k6 = dir.path().join("k6");
    tumult_test_utils::write_executable(
        &k6,
        &format!(
            "#!/bin/sh\nfor last in \"$@\"; do :; done\n\
             cat \"$last\" \"${{last%/*}}/lib/x.js\" > '{}'\necho \"$last\" >> '{}'\n",
            seen.display(),
            seen.display()
        ),
    );
    env.set("TUMULT_K6_BINARY", &k6);
    let folder = dir.path().join("listed");
    let (script, module) = (folder.join("orders.js"), folder.join("lib/x.js"));
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    std::fs::write(&script, "import './lib/x.js'; // one\n").unwrap();
    std::fs::write(&module, "// module one\n").unwrap();
    let close = |open: bool| {
        let (file, dir) = if open { (0o644, 0o755) } else { (0o444, 0o555) };
        for (path, bits) in [
            (&folder, dir),
            (&folder.join("lib"), dir),
            (&script, file),
            (&module, file),
        ] {
            mode(path, bits);
        }
    };
    close(false);
    let policy = listing_scripts(dir.path(), &folder);
    let probe = Activity {
        activity_type: tumult_core::types::ActivityType::Probe,
        ..native("tumult-hold", "noop", json!({"text": "up"}))
    };
    let experiment = Experiment {
        load: Some(load(&LoadTool::K6, &script)),
        steady_state_hypothesis: Some(tumult_core::types::Hypothesis {
            title: "it is up".into(),
            probes: vec![probe],
        }),
        ..plan(vec![native("tumult-hold", "noop", json!({"text": "x"}))])
    };
    let (files, folders) = (
        [script.clone(), module.clone()],
        [folder.clone(), folder.join("lib")],
    );
    let changing = ChangingOnTheProbe {
        inner: executor(policy.clone()),
        change: Box::new(move || {
            for folder in &folders {
                mode(folder, 0o755);
            }
            for file in &files {
                mode(file, 0o644);
                std::fs::write(file, "// changed\n").unwrap();
                mode(file, 0o444);
            }
            for folder in &folders {
                mode(folder, 0o555);
            }
        }),
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(changing);

    let run = tokio::task::spawn_blocking(move || {
        tumult_core::runner::run_experiment(
            &experiment,
            &executor,
            &Arc::new(tumult_core::controls::ControlRegistry::new()),
            &tumult_core::runner::RunConfig::new(policy),
        )
    });
    run.await.unwrap().unwrap();
    close(true);

    let seen = std::fs::read_to_string(seen).unwrap();
    assert!(
        seen.starts_with("import './lib/x.js'; // one\n// module one\n"),
        "{seen}"
    );
    assert!(
        !seen.contains(folder.to_str().unwrap()),
        "it started the source: {seen}"
    );
}

fn on_the_cli(policy: ToolPolicy) -> Arc<ToolPolicy> {
    Arc::new(policy.on_seat(tumult_core::tool_policy::Seat::Cli))
}

/// Why the load of `tool` can not start under `policy`, on a machine whose
/// only k6 and oha are in no system folder.
fn missing_load(tool: &LoadTool, policy: &ToolPolicy) -> String {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_OHA_BINARY", "no-such-oha")
        .set("TUMULT_K6_BINARY", "no-such-k6");
    let experiment = Experiment {
        load: Some(load(tool, Path::new("http://127.0.0.1:1/"))),
        ..plan(vec![])
    };
    tumult_exec::check::missing_programs(&experiment, policy).expect("it is not there")
}

const LOAD_LACKS: &str = "and Tumult did not find it in the system folders of the steps. The \
                          operator names another program for it: ask the admin to install it. A \
                          program in another folder needs that folder under step_path in the tool \
                          policy";

#[test]
fn on_the_cli_a_missing_load_tool_names_its_setting_and_where_tumult_looks() {
    for (tool, name, setting) in [
        (LoadTool::K6, "k6", "TUMULT_K6_BINARY"),
        (LoadTool::Oha, "oha", "TUMULT_OHA_BINARY"),
    ] {
        let system = tumult_plugin::programs::system_path();
        let folders = system.to_string_lossy().replace(':', ", ");
        // Some machines let others write a system folder.
        let left_out = tumult_plugin::programs::left_out_of_the_path(None);
        let left_out: Vec<String> = left_out.iter().map(|f| f.display().to_string()).collect();
        let but = if left_out.is_empty() {
            String::new()
        } else {
            format!(
                ". It did not look in {}, because someone else than root or you may write there",
                left_out.join(", ")
            )
        };
        assert_eq!(
            missing_load(&tool, &on_the_cli(ToolPolicy::without_file())),
            format!(
                "the load needs the program {name}, {LOAD_LACKS}. Or set {setting} to the full \
                 path of the program. Tumult looked in: {folders}{but}"
            )
        );
    }

    let dir = a_folder();
    let programs = dir.path().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let listed = needing(dir.path(), "sh", &[&programs]);
    let reason = missing_load(&LoadTool::Oha, &on_the_cli((*listed).clone()));
    assert!(
        reason.contains("the step_path folders of the tool policy"),
        "{reason}"
    );
    assert!(reason.contains(programs.to_str().unwrap()), "{reason}");
}

#[test]
fn on_a_service_a_missing_load_tool_names_no_folder_and_no_setting() {
    let dir = a_folder();
    let policy = listing_scripts(dir.path(), dir.path());
    let said = missing_load(&LoadTool::Oha, &policy);
    // Some machines let others write a system folder, and Tumult says so.
    let said = said.split(". Tumult skipped").next().unwrap_or_default();
    assert_eq!(
        said,
        format!("the load needs the program oha, {LOAD_LACKS}")
    );
}

/// Only the step the policy allows binds its files. No file of another step
/// is opened, so its digest and whether it is there stay unknown.
#[test]
fn a_process_step_the_policy_refuses_binds_no_file() {
    let dir = a_folder();
    let script = dir.path().join("fault.sh");
    std::fs::write(&script, "one").unwrap();
    let step = process("sh", &[script.to_str().unwrap()]);
    let experiment = plan(vec![
        step.clone(),
        process("sh", &["-e", script.to_str().unwrap()]),
    ]);
    let names = |expires: &str| {
        let file = PolicyFile {
            allow_steps: vec![tumult_core::tool_policy::AllowedStep {
                expires: Some(expires.into()),
                ..tumult_core::tool_policy::AllowedStep::exactly(&step.provider).unwrap()
            }],
            ..PolicyFile::default()
        };
        let path = dir.path().join("tools.toon");
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        let reader = Reader::Service {
            operator: Some(path),
        };
        let policy = Arc::new(ToolPolicy::load(&reader).unwrap());
        let tools = executor(policy).tools_of(&experiment).unwrap();
        tools.into_keys().collect::<Vec<_>>()
    };

    assert_eq!(
        names("2999-01-01"),
        ["file 1 of method step 1", "the program of method step 1"]
    );
    assert_eq!(names("2020-01-01"), Vec::<String>::new());
}

/// k6 runs the script it starts with whatever its name ends in.
#[test]
fn the_script_k6_starts_with_is_checked_whatever_its_name() {
    let dir = a_folder();
    let folder = dir.path().join("load");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("notes.txt"), "open('/etc/passwd')").unwrap();
    std::fs::write(folder.join("load.es6"), "open('./notes.txt')").unwrap();
    for file in ["notes.txt", "load.es6"] {
        mode(&folder.join(file), 0o444);
    }
    mode(&folder, 0o555);
    let policy = listing_scripts(dir.path(), &folder);
    let tools = |file: &str| {
        let experiment = Experiment {
            load: Some(load(&LoadTool::K6, &folder.join(file))),
            ..plan(vec![])
        };
        executor(policy.clone()).tools_of(&experiment)
    };

    let (fine, refused) = (tools("load.es6"), tools("notes.txt"));
    mode(&folder, 0o755);

    assert!(fine.is_ok(), "{fine:?}");
    let refused = refused.unwrap_err().to_string();
    assert!(
        refused.contains("names a file outside the folder"),
        "{refused}"
    );
}

/// The shared load of a `GameDay` starts before the first experiment is
/// cleared. On a service it starts from a private copy too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shared_load_of_a_gameday_starts_from_a_private_copy() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = a_folder();
    let seen = dir.path().join("seen");
    let k6 = dir.path().join("k6");
    tumult_test_utils::write_executable(
        &k6,
        &format!(
            "#!/bin/sh\nfor last in \"$@\"; do :; done\necho \"$last\" > '{}'\n",
            seen.display()
        ),
    );
    env.set("TUMULT_K6_BINARY", &k6);
    let folder = dir.path().join("listed");
    std::fs::create_dir(&folder).unwrap();
    let scripts = [
        ("day.js", "export default function () {}"),
        ("bad.js", "import '/etc/x.js'"),
    ];
    let listing = |name: &str, text: &str| {
        let of_one = folder.join(name);
        std::fs::create_dir(&of_one).unwrap();
        let script = of_one.join("load.js");
        std::fs::write(&script, text).unwrap();
        mode(&script, 0o444);
        mode(&of_one, 0o555);
        (listing_scripts(dir.path(), &of_one), script)
    };
    let mut ends = Vec::new();
    for (name, text) in scripts {
        let (policy, script) = listing(name, text);
        let day = json!({
            "title": "a day",
            "experiments": [{"path": "one.toon"}],
            "load": {"tool": "k6", "script": script, "vus": 1, "duration_s": 1.0},
        });
        let day: tumult_core::types::GameDay = serde_json::from_value(day).unwrap();
        let experiments = [plan(vec![native(
            "tumult-hold",
            "noop",
            json!({"text": "x"}),
        )])];
        let executor: Arc<dyn ActivityExecutor> = Arc::new(executor(policy.clone()));
        let run = tokio::task::spawn_blocking(move || {
            tumult_core::runner::run_gameday(
                &day,
                &experiments,
                &executor,
                &Arc::new(tumult_core::controls::ControlRegistry::new()),
                &tumult_core::runner::RunConfig::new(policy),
            )
        });
        let refused = run.await.unwrap().err().map(|error| error.to_string());
        ends.push((refused, std::fs::read_to_string(&seen).ok()));
        let _gone = std::fs::remove_file(&seen);
        mode(&folder.join(name), 0o755);
    }

    let (none, started) = &ends[0];
    assert_eq!(*none, None);
    let started = started.as_deref().expect("k6 started");
    assert!(started.trim_end().ends_with("/load/load.js"), "{started}");
    assert!(!started.contains(folder.to_str().unwrap()), "{started}");
    let (refused, started) = &ends[1];
    let refused = refused.as_deref().unwrap_or_default();
    assert!(
        refused.contains("names a file outside the folder"),
        "{refused}"
    );
    assert_eq!(*started, None);
}
