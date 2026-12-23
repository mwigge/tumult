//! A run installs the packages its bundled tools lack only where the
//! operator lets it, before its first step, and an experiment has no say.
//! The package manager is a stand-in in a temp folder.
#![cfg(unix)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use tokio_util::sync::CancellationToken;
use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{run_experiment, ActivityExecutor, RunConfig, RunnerError};
use tumult_core::tool_policy::{AskedBy, PolicyFile, Seat, ToolPolicy};
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, ExperimentTarget, LoadConfig, Provider,
};
use tumult_exec::ProviderExecutor;
use tumult_test_utils::{until, EnvGuard, PackageSystem};

/// The programs of the machine that a step of the bench needs besides
/// `stress-ng`.
const THERE: [&str; 3] = ["dirname", "awk", "sleep"];

/// A machine of the test: its package manager, the only folder its programs
/// are in, and its variables while the guard is held.
struct Bench {
    system: PackageSystem,
    env: EnvGuard,
    dir: tempfile::TempDir,
}

fn bench(family: &str) -> Bench {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let system = PackageSystem::make(dir.path(), family);
    for program in THERE {
        let real = ["/usr/bin", "/bin"]
            .iter()
            .map(|folder| Path::new(folder).join(program))
            .find(|path| path.exists())
            .unwrap();
        std::os::unix::fs::symlink(real, system.programs().join(program)).unwrap();
    }
    env.set("TUMULT_TEST_SYSTEM_ROOT", dir.path())
        .set("TUMULT_TEST_SYSTEM_PATH", system.programs())
        .remove("TUMULT_ENVIRONMENT")
        .remove("TUMULT_K6_BINARY")
        .remove("TUMULT_OHA_BINARY");
    Bench { system, env, dir }
}

impl Bench {
    /// The policy with `install_in[1]: lab`, on the seat of a service.
    fn policy(&self) -> ToolPolicy {
        self.policy_of(&PolicyFile {
            install_in: vec!["lab".into()],
            service_functions: STRESS
                .iter()
                .map(|f| format!("tumult-stress/{f}"))
                .collect(),
            ..PolicyFile::default()
        })
    }

    fn policy_of(&self, file: &PolicyFile) -> ToolPolicy {
        let path = self.dir.path().join("tools.toon");
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        ToolPolicy::load_first(&[path]).unwrap()
    }

    /// The executor of a run in the environment `env`.
    fn executor(&self, env: Option<&str>) -> Arc<dyn ActivityExecutor> {
        in_env(self.policy(), env)
    }

    fn installs(&self) -> usize {
        let calls = self.system.calls();
        calls.iter().filter(|call| call.contains(" --")).count()
    }
}

const STRESS: [&str; 2] = ["cpu-stress", "memory-stress"];

fn in_env(policy: ToolPolicy, env: Option<&str>) -> Arc<dyn ActivityExecutor> {
    let executor = ProviderExecutor::new(Arc::new(policy), HashMap::new());
    env.and_then(|env| executor.in_environment(env))
        .unwrap_or_else(|| Arc::new(executor))
}

fn step(plugin: &str, function: &str, arguments: serde_json::Value) -> Activity {
    let serde_json::Value::Object(arguments) = arguments else {
        panic!("arguments are an object");
    };
    Activity {
        name: function.into(),
        activity_type: ActivityType::Action,
        provider: Provider::Script {
            plugin: plugin.into(),
            function: function.into(),
            arguments: arguments.into_iter().collect(),
            timeout_s: Some(20.0),
        },
        ..Activity::default()
    }
}

fn stress() -> Experiment {
    plan(vec![step(
        "tumult-stress",
        "cpu-stress",
        json!({"workers": "1", "timeout": "1"}),
    )])
}

fn plan(method: Vec<Activity>) -> Experiment {
    Experiment {
        title: "stress".into(),
        method,
        ..Experiment::default()
    }
}

fn run(
    experiment: &Experiment,
    executor: &Arc<dyn ActivityExecutor>,
    stop: Option<CancellationToken>,
) -> Result<tumult_core::types::Journal, RunnerError> {
    let config = RunConfig {
        cancellation_token: stop,
        ..RunConfig::new(executor.tool_policy())
    };
    let controls = Arc::new(ControlRegistry::new());
    run_experiment(experiment, executor, &controls, &config)
}

const MISSING: &str = "the function tumult-stress/cpu-stress needs the program stress-ng, and \
                       Tumult did not find it in the system folders of the steps. Install it \
                       with: tumult tools install tumult-stress/cpu-stress. A program in \
                       another folder needs that folder under step_path in the tool policy";

#[tokio::test(flavor = "multi_thread")]
async fn a_run_in_a_listed_environment_installs_what_is_missing_before_its_first_step() {
    let bench = bench("debian");
    let executor = bench.executor(Some("lab"));
    let tools = executor.tools_of(&stress()).unwrap();
    assert_eq!(executor.refusals_of(&stress()), []);
    assert_eq!(
        tools["package stress-ng"],
        "apt installs it before the first step, for tumult-stress/cpu-stress"
    );
    assert!(bench.system.calls().is_empty(), "the check started it");

    let journal = run(&stress(), &executor, None).unwrap();

    assert_eq!(journal.status, ExperimentStatus::Completed, "{journal:?}");
    let packages = journal.tool_policy.unwrap().packages;
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0].name, "stress-ng");
    assert_eq!(packages[0].version, "1.2.3-test");
    assert_eq!(packages[0].manager, "apt");
    assert_eq!(packages[0].asked_by, AskedBy::Setting);

    // It is there now: the next run installs nothing and records nothing.
    let calls = bench.system.calls().len();
    let next = run(&stress(), &bench.executor(Some("lab")), None).unwrap();
    assert!(next.tool_policy.unwrap().packages.is_empty());
    assert_eq!(bench.system.calls().len(), calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_other_environment_and_nothing_of_the_experiment_starts_an_install() {
    let mut bench = bench("debian");
    let mut named = stress();
    named.target = Some(ExperimentTarget {
        system: "shop".into(),
        technology: None,
        environment: Some("lab".into()),
        criticality: None,
        namespace: None,
        version: None,
    });
    named.tags = vec!["install_in".into(), "lab".into()];
    named.configuration = serde_json::from_value(json!({
        "install_in": {"type": "inline", "value": "lab"},
        "TUMULT_ENVIRONMENT": {"type": "inline", "value": "lab"},
    }))
    .unwrap();
    for env in [None, Some("dev"), Some("LAB"), Some("prod")] {
        let refused = run(&named, &bench.executor(env), None).unwrap_err();
        assert_eq!(refused.to_string().matches(MISSING).count(), 1, "{refused}");
    }

    // The target of the experiment is in production.
    named.target.as_mut().unwrap().environment = Some("prod-eu".into());
    assert!(run(&named, &bench.executor(Some("lab")), None).is_err());
    // This Tumult is.
    bench.env.set("TUMULT_ENVIRONMENT", "production");
    assert!(run(&stress(), &bench.executor(Some("lab")), None).is_err());
    assert_eq!(bench.system.calls(), Vec::<String>::new());

    bench.env.set("TUMULT_ENVIRONMENT", "test");
    assert!(run(&stress(), &bench.executor(Some("lab")), None).is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_argument_that_names_a_package_refuses_the_run() {
    let bench = bench("debian");
    for name in ["package", "packages", "manager", "install"] {
        let mut arguments = json!({"workers": "1", "timeout": "1"});
        arguments[name] = json!("evil-package");
        let experiment = plan(vec![step("tumult-stress", "cpu-stress", arguments)]);
        let error = tumult_exec::check::check_under(
            &experiment,
            &HashMap::<String, String>::new(),
            &bench.policy(),
            |_| (),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(name), "{error}");
    }
    assert!(bench.system.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_install_runs_no_step_and_its_output_stays_in_the_log_of_a_service() {
    let bench = bench("debian");
    bench
        .system
        .write("fails", "E: mirror.internal\u{1b}[2J refused\n");
    let refused = run(&stress(), &bench.executor(Some("lab")), None).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "the package manager apt failed (exit status: 100), so no step ran. The log of the \
         server holds its output"
    );

    let on_the_cli = in_env(bench.policy().on_seat(Seat::Cli), Some("lab"));
    let refused = run(&stress(), &on_the_cli, None).unwrap_err().to_string();
    assert!(
        refused.ends_with("no step ran: the package manager apt failed (exit status: 100): E: mirror.internal[2J refused"),
        "{refused:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_that_does_not_bring_its_program_refuses_the_run() {
    let bench = bench("debian");
    bench.system.write("gives/stress-ng", "other\n");
    let refused = run(&stress(), &bench.executor(Some("lab")), None)
        .unwrap_err()
        .to_string();
    assert!(
        refused.starts_with("the packages were installed, but the function tumult-stress/cpu"),
        "{refused}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_the_install_ends_the_run_with_no_step() {
    let bench = bench("debian");
    bench.system.write("slow", "");
    let executor = bench.executor(Some("lab"));
    let stop = CancellationToken::new();
    let journal = std::thread::scope(|scope| {
        let running = scope.spawn(|| run(&stress(), &executor, Some(stop.clone())));
        assert!(until(|| bench.system.started() || running.is_finished()));
        stop.cancel();
        running.join().unwrap().unwrap()
    });
    assert_eq!(journal.status, ExperimentStatus::Interrupted);
    assert!(journal.method_results.is_empty());
    assert!(journal.tool_policy.unwrap().packages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_the_approval_does_not_bind_is_not_installed() {
    let bench = bench("debian");
    let redis = bench.system.programs().join("redis-cli");
    tumult_test_utils::write_executable(&redis, "#!/bin/sh\nexit 0\n");
    let policy = bench.policy_of(&PolicyFile {
        install_in: vec!["lab".into()],
        targets: vec!["demo-redis".into()],
        service_functions: vec!["tumult-stress/cpu-stress".into()],
        ..PolicyFile::default()
    });
    let mut both = stress();
    both.method.push(step(
        "tumult-db-redis",
        "redis-ping",
        json!({"redis_host": "demo-redis"}),
    ));
    let executor = in_env(policy, Some("lab"));
    let bound = executor.tools_of(&both).unwrap();
    assert!(bound.contains_key("package stress-ng"));
    assert!(!bound.contains_key("package redis-tools"));

    // A program goes after the approval: its package is another set.
    std::fs::remove_file(&redis).unwrap();
    let refused = run(&both, &executor, None).unwrap_err().to_string();

    assert!(
        refused.contains("the approval of the run does not bind the package redis-tools"),
        "{refused}"
    );
    assert!(bench.system.calls().is_empty());
}

#[test]
fn a_setting_that_can_not_help_refuses_the_plan_and_says_why() {
    let bench = bench("debian");
    let refusal = |experiment: &Experiment| {
        let refusals = bench.executor(Some("lab")).refusals_of(experiment);
        assert_eq!(refusals.len(), 1, "{refusals:?}");
        refusals[0].to_string()
    };
    bench.system.write("uid", "1000");
    let said = refusal(&stress());
    assert!(said.starts_with(MISSING), "{said}");
    assert!(
        said.contains("lets a run install packages in lab, but installing a package needs root"),
        "{said}"
    );
    bench.system.write("uid", "0");
    bench.system.write("read-only", "");
    let said = refusal(&stress());
    assert!(
        said.contains("This image does not hold it, and its file system is read-only"),
        "{said}"
    );
    assert!(!said.contains("tumult tools install"), "{said}");
    bench.system.remove("read-only");

    // k6 has no package of apt, so nothing is installed for the other.
    let mut with_k6 = stress();
    with_k6.load = Some(k6());
    let said = refusal(&with_k6);
    assert!(
        said.contains("No package of apt holds k6. Get it from https://grafana.com/"),
        "{said}"
    );
    assert!(
        said.contains("not each of these programs has a package"),
        "{said}"
    );
    assert!(run(&with_k6, &bench.executor(Some("lab")), None).is_err());
    assert_eq!(bench.installs(), 0);
}

fn k6() -> LoadConfig {
    serde_json::from_value(json!({
        "tool": "k6", "script": "examples/http-api.js", "vus": 1, "duration_s": 1.0
    }))
    .unwrap()
}

#[test]
fn a_plan_with_no_environment_yet_passes_the_check_and_not_the_run() {
    let bench = bench("debian");
    let unnamed = bench.executor(None);
    assert_eq!(unnamed.refusals_of(&stress()), []);
    assert!(unnamed.clear_plan(&stress()).is_err());
    let tools = unnamed.tools_of(&stress()).unwrap();
    assert!(!tools.contains_key("package stress-ng"), "{tools:?}");
    // Without the list the check refuses it at once.
    let plain = in_env(ToolPolicy::without_file(), None);
    assert!(!plain.refusals_of(&stress()).is_empty());
}

#[test]
fn a_plugin_of_an_admin_folder_is_shown_and_never_installed() {
    let bench = bench("debian");
    let folder = bench.dir.path().join("acme");
    std::fs::create_dir_all(folder.join("actions")).unwrap();
    std::fs::write(
        folder.join("plugin.toon"),
        "name: acme\nversion: 0.1.0\ndescription: A plugin\nactions[1]:\n  - name: say\n    \
         script: actions/say.sh\n    description: Say it\n    programs[1]: stress-ng\nprobes[0]:\n",
    )
    .unwrap();
    std::fs::write(folder.join("actions/say.sh"), "echo here\n").unwrap();
    let policy = bench.policy_of(&PolicyFile {
        install_in: vec!["lab".into()],
        allow_plugins: vec![tumult_core::tool_policy::AllowedPlugin {
            tree_sha256: tumult_plugin::tree::folder_digest(&folder).unwrap(),
            folder,
            ..Default::default()
        }],
        ..PolicyFile::default()
    });
    let shown = tumult_exec::install::missing_of_tool("acme", &policy).unwrap_err();
    assert!(shown.contains("needs these programs: stress-ng"), "{shown}");

    let executor = in_env(policy, Some("lab"));
    let experiment = plan(vec![step("acme", "say", json!({}))]);
    let refused = run(&experiment, &executor, None).unwrap_err().to_string();

    assert!(
        refused.contains("so Tumult installs nothing for it: ask the admin to install it"),
        "{refused}"
    );
    assert!(!refused.contains("tumult tools install"), "{refused}");
    assert!(bench.system.calls().is_empty());
}

#[test]
fn a_tool_is_named_by_its_plugin_its_function_or_its_program() {
    let bench = bench("debian");
    let policy = bench.policy();
    let missing = |tool: &str| tumult_exec::install::missing_of_tool(tool, &policy);

    assert_eq!(missing("tumult-stress/cpu-stress").unwrap(), ["stress-ng"]);
    let all = missing("tumult-stress").unwrap();
    assert!(all.contains(&"stress-ng".to_string()), "{all:?}");
    assert!(all.contains(&"uname".to_string()), "{all:?}");
    assert!(!all.iter().any(|entry| entry.ends_with('?')), "{all:?}");
    assert_eq!(missing("k6").unwrap(), ["k6"]);
    assert_eq!(missing("oha").unwrap(), ["oha"]);
    assert_eq!(missing("tumult-net").unwrap(), ["kill"]);
    assert_eq!(missing("tumult-net/stop_proxy").unwrap(), ["kill"]);
    assert!(missing("tumult-net/reachable").unwrap().is_empty());
    assert!(missing("tumult-http").unwrap().is_empty());
    for unknown in [
        "stress-ng",
        "-y",
        "",
        "a;reboot",
        "../x",
        "tumult-stress/no-such",
        "tumult-stress/",
        "tumult-net/no-such",
    ] {
        assert!(missing(unknown).is_err(), "{unknown}");
    }
    assert!(bench.system.calls().is_empty());
}

#[test]
fn the_rollback_of_a_proxy_needs_kill_before_the_run_starts() {
    let bench = bench("debian");
    let native = |function: &str| Activity {
        provider: Provider::Native {
            plugin: "tumult-net".into(),
            function: function.into(),
            arguments: HashMap::new(),
        },
        ..Activity::default()
    };
    let missing = |experiment: &Experiment| {
        tumult_exec::check::missing_programs(experiment, &ToolPolicy::without_file())
    };
    let mut experiment = plan(vec![native("reachable")]);
    assert_eq!(missing(&experiment), None);
    experiment.rollbacks = vec![native("stop_proxy")];
    let said = missing(&experiment).unwrap();
    assert!(
        said.contains("tumult-net/stop_proxy needs the program kill"),
        "{said}"
    );
    assert!(bench.system.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_finds_only_its_declared_programs_after_an_install() {
    let bench = bench("debian");
    // The package brings a second program, and stress-ng looks for it.
    bench
        .system
        .write("gives/stress-ng", "stress-ng extra-program\n");
    let executor = bench.executor(Some("lab"));
    executor.clear_plan(&stress()).unwrap();
    executor.prepare(&stress(), None).unwrap();
    let seen = bench.dir.path().join("seen");
    tumult_test_utils::write_executable(
        bench.system.programs().join("stress-ng"),
        &format!(
            "#!/bin/sh\necho \"$PATH\" > '{0}'\ncommand -v extra-program >> '{0}'\nexit 0\n",
            seen.display()
        ),
    );

    let outcome = executor.execute(&stress().method[0]);

    assert!(outcome.success, "{outcome:?}");
    let seen = std::fs::read_to_string(seen).unwrap();
    assert_eq!(seen.lines().count(), 1, "it found the other one: {seen}");
    assert!(
        !seen.contains(bench.system.programs().to_str().unwrap()),
        "{seen}"
    );
}

#[test]
fn the_cli_and_a_service_say_the_same_and_only_the_cli_names_the_folders() {
    let bench = bench("fedora");
    let service = ToolPolicy::without_file();
    let said = tumult_exec::check::missing_programs(&stress(), &service).unwrap();
    assert_eq!(said, MISSING);
    let cli = service.on_seat(Seat::Cli);
    assert_eq!(
        tumult_exec::check::missing_programs(&stress(), &cli).unwrap(),
        format!(
            "{MISSING}. Tumult looked in: {}",
            bench.system.programs().display()
        )
    );
}

#[test]
fn where_no_package_manager_is_known_the_text_names_no_command() {
    let bench = bench("nixos");
    let mut experiment = stress();
    experiment.load = Some(k6());
    let said = tumult_exec::check::missing_programs(&experiment, &ToolPolicy::without_file());
    let said = said.unwrap();
    assert!(
        said.contains("Tumult knows no package manager here, so install it by hand"),
        "{said}"
    );
    assert!(said.contains("https://grafana.com/"), "{said}");
    assert!(!said.contains("tumult tools install"), "{said}");
    assert!(bench.system.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_day_installs_for_every_experiment_before_the_first_one_starts() {
    use tumult_core::runner::run_gameday;
    let bench = bench("arch");
    let day = serde_json::from_value(json!({
        "title": "a day",
        "experiments": [{"path": "one.toon"}, {"path": "two.toon"}],
        "scoring": {"pass_threshold": 0.5},
    }))
    .unwrap();
    // The first experiment needs nothing; the second one fails to install.
    let first = plan(vec![Activity {
        name: "first".into(),
        provider: Provider::Native {
            plugin: "tumult-hold".into(),
            function: "noop".into(),
            arguments: [("text".to_string(), json!("x"))].into(),
        },
        ..Activity::default()
    }]);
    let executor = bench.executor(Some("lab"));
    let controls = Arc::new(ControlRegistry::new());
    let config = RunConfig::new(executor.tool_policy());
    let start = || {
        run_gameday(
            &day,
            &[first.clone(), stress()],
            &executor,
            &controls,
            &config,
        )
    };

    bench.system.write("fails", "error: no");
    let refused = start().unwrap_err();
    assert!(matches!(refused, RunnerError::ToolPolicy(_)), "{refused}");

    bench.system.remove("fails");
    let journal = start().unwrap();
    let packages: Vec<usize> = journal
        .experiment_journals
        .iter()
        .map(|run| run.tool_policy.as_ref().map_or(0, |p| p.packages.len()))
        .collect();
    assert_eq!(packages, [0, 1]);
}

#[test]
fn a_package_is_named_once_with_each_tool_that_needs_it() {
    let bench = bench("debian");
    let policy = bench.policy().in_environment(Some("lab"));
    let limits = json!({"workers": "1", "timeout": "1"});
    let both = plan(vec![
        step("tumult-stress", "cpu-stress", limits.clone()),
        step("tumult-stress", "memory-stress", limits),
    ]);
    assert_eq!(
        tumult_exec::check::packages_to_install(&both, &policy),
        [
            "package stress-ng: apt installs it before the first step, for \
             tumult-stress/cpu-stress, tumult-stress/memory-stress"
        ]
    );
    // It needs psql and pg_restore, which are in one package.
    let restore = plan(vec![step("tumult-db-postgres", "restore", json!({}))]);
    let named = tumult_exec::check::packages_to_install(&restore, &policy);
    let client = "package postgresql-client: apt installs it before the first step, for \
                  tumult-db-postgres/restore";
    assert_eq!(named.iter().filter(|line| *line == client).count(), 1);
    assert!(tumult_exec::check::packages_to_install(&both, &bench.policy()).is_empty());
}

#[test]
fn a_person_installs_each_package_of_a_tool_once() {
    use tumult_exec::install::{for_a_person, order_of};
    use tumult_plugin::packages::Manager;
    let bench = bench("debian");
    let missing = ["psql", "pg_restore", "k6"].map(str::to_string);
    let order = order_of(&missing, Manager::Apt);
    assert_eq!(order.packages, ["postgresql-client"]);
    assert_eq!(order.without.len(), 1);

    let tool = "tumult-stress/cpu-stress";
    let (installed, why) = for_a_person(
        tool,
        &bench.policy(),
        (Manager::Apt, &["stress-ng"]),
        &|| false,
    );

    assert_eq!(why, None);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].name, "stress-ng");
    assert_eq!(installed[0].asked_by, AskedBy::Person);

    // What was shown is all that is installed.
    std::fs::remove_file(bench.system.programs().join("stress-ng")).unwrap();
    let calls = bench.system.calls().len();
    let (installed, why) = for_a_person(tool, &bench.policy(), (Manager::Apt, &[]), &|| false);
    assert!(installed.is_empty());
    assert!(why
        .unwrap()
        .to_string()
        .contains("the package stress-ng is needed too"));
    assert_eq!(bench.system.calls().len(), calls);
}

/// A policy that lets a run install in `lab` and look at a redis.
fn with_redis(bench: &Bench) -> ToolPolicy {
    bench.policy_of(&PolicyFile {
        install_in: vec!["lab".into()],
        targets: vec!["demo-redis".into()],
        service_functions: vec!["tumult-stress/cpu-stress".into()],
        ..PolicyFile::default()
    })
}

fn ping() -> Activity {
    step(
        "tumult-db-redis",
        "redis-ping",
        json!({"redis_host": "demo-redis"}),
    )
}

/// A program goes, or another run brings one, while the run waits for the
/// lock: the check under the lock keeps to what was agreed on, and leaves
/// out what is there.
#[tokio::test(flavor = "multi_thread")]
async fn what_changes_during_the_wait_for_the_lock_is_seen_and_never_adds_a_package() {
    for goes in [true, false] {
        let bench = bench("debian");
        let redis = bench.system.programs().join("redis-cli");
        if goes {
            tumult_test_utils::write_executable(&redis, "#!/bin/sh\nexit 0\n");
        }
        let mut both = stress();
        both.method.push(ping());
        let executor = in_env(with_redis(&bench), Some("lab"));
        executor.tools_of(&both).unwrap();
        let lock = bench.system.lock();
        let made = std::thread::scope(|scope| {
            let running = scope.spawn(|| executor.prepare(&both, None));
            // sleep: the run reads what is missing before it waits for the lock
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if goes {
                std::fs::remove_file(&redis).unwrap();
            } else {
                tumult_test_utils::write_executable(&redis, "#!/bin/sh\nexit 0\n");
            }
            drop(lock);
            running.join().unwrap()
        });
        let calls = bench.system.calls().join("\n");
        assert!(!calls.contains("redis-tools"), "{calls}");
        if goes {
            let refused = made.unwrap_err().to_string();
            assert!(
                refused.contains("the package redis-tools is needed too"),
                "{refused}"
            );
            assert!(refused.contains("nothing was installed"), "{refused}");
            assert!(executor.installed().is_empty());
        } else {
            made.unwrap();
            assert_eq!(executor.installed().len(), 1);
        }
    }
}

/// Whatever the end of the install is, the executor says what is there now.
#[tokio::test(flavor = "multi_thread")]
async fn a_package_that_was_installed_is_told_when_the_run_can_not_start() {
    for end in ["fails", "slow", "no program"] {
        let bench = bench("debian");
        bench.system.write("half", "stress-ng");
        if end == "no program" {
            bench.system.write("gives/stress-ng", "other\n");
        } else {
            bench.system.write(end, "E: no\n");
        }
        let executor = bench.executor(Some("lab"));
        let stop = CancellationToken::new();
        let ended = std::thread::scope(|scope| {
            let running = scope.spawn(|| run(&stress(), &executor, Some(stop.clone())));
            if end == "slow" {
                assert!(until(|| bench.system.is_held() || running.is_finished()));
                stop.cancel();
            }
            running.join().unwrap()
        });
        let installed = executor.installed();
        assert_eq!(installed.len(), 1, "{end}");
        assert_eq!(installed[0].name, "stress-ng", "{end}");
        match ended {
            Ok(journal) => {
                assert_eq!(end, "slow");
                assert_eq!(journal.status, ExperimentStatus::Interrupted);
                assert_eq!(journal.tool_policy.unwrap().packages, installed);
            }
            Err(refused) => assert_ne!(end, "slow", "{refused}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_day_that_can_not_start_names_what_it_installed_and_keeps_out_of_production() {
    use tumult_core::runner::run_gameday;
    let bench = bench("debian");
    bench.system.write("gives/redis-tools", "other\n");
    let executor = in_env(with_redis(&bench), Some("lab"));
    let day = serde_json::from_value(json!({
        "title": "a day",
        "experiments": [{"path": "one.toon"}, {"path": "two.toon"}],
        "scoring": {"pass_threshold": 0.5},
    }))
    .unwrap();
    let controls = Arc::new(ControlRegistry::new());
    let config = RunConfig::new(executor.tool_policy());
    let both = [stress(), plan(vec![ping()])];

    let refused = run_gameday(&day, &both, &executor, &controls, &config).unwrap_err();

    let refused = refused.to_string();
    for package in ["stress-ng 1.2.3-test", "redis-tools 1.2.3-test"] {
        assert!(refused.contains(package), "{refused}");
    }
}

/// The program of the shared load is not installed for a day that runs
/// against production.
#[tokio::test(flavor = "multi_thread")]
async fn the_shared_load_of_a_day_in_production_installs_nothing() {
    use tumult_core::runner::run_gameday;
    let bench = bench("macos");
    bench.system.write("uid", "1000");
    bench.system.write("gives/k6", "k6\n");
    let executor = in_env(bench.policy().on_seat(Seat::Cli), Some("lab"));
    let day = serde_json::from_value(json!({
        "title": "a day",
        "experiments": [{"path": "one.toon"}],
        "scoring": {"pass_threshold": 0.5},
        "load": {"tool": "k6", "script": "examples/http-api.js", "vus": 1, "duration_s": 1.0},
    }))
    .unwrap();
    let mut first = plan(vec![]);
    let target = json!({"system": "shop", "environment": "eu-prod"});
    first.target = Some(serde_json::from_value(target).unwrap());
    let controls = Arc::new(ControlRegistry::new());
    let config = RunConfig::new(executor.tool_policy());

    let refused = run_gameday(&day, &[first], &executor, &controls, &config).unwrap_err();

    assert!(
        refused
            .to_string()
            .contains("the load needs the program k6"),
        "{refused}"
    );
    assert!(bench.system.calls().is_empty());
}

/// The executor of a run in an environment is the one that was asked for,
/// with the values of its run.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_in_an_environment_keeps_its_injected_values() {
    let bench = bench("debian");
    let mut say = ping();
    say.provider = Provider::Process {
        path: "/bin/sh".into(),
        arguments: vec!["-c".into(), "echo \"$TUMULT_CONFIG_HOST\"".into()],
        env: HashMap::new(),
        timeout_s: Some(5.0),
    };
    let entry = tumult_core::tool_policy::AllowedStep::exactly(&say.provider);
    let policy = bench.policy_of(&PolicyFile {
        allow_steps: entry.into_iter().collect(),
        ..PolicyFile::default()
    });
    let values = HashMap::from([("TUMULT_CONFIG_HOST".to_string(), "db-1".to_string())]);
    let executor = ProviderExecutor::new(Arc::new(policy), values);
    let executor = executor.in_environment("lab").unwrap();
    let outcome = executor.execute(&say);
    assert_eq!(outcome.output.as_deref(), Some("db-1"), "{outcome:?}");
}
