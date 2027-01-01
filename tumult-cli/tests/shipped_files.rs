//! Every experiment that ships in the repository passes `tumult validate`
//! and `tumult run --dry-run`, with the script plugins that ship beside it.
//! A dry run makes every check of a run before its first step, so a file
//! that passes it starts. Nothing here runs a step.
#![cfg(unix)]

mod lab;

use std::path::{Path, PathBuf};

use lab::{fatal_error, Lab};

/// Directories that hold experiment files, relative to the workspace root.
/// The `GameDay` files among them are read by `tumult gameday run`; the
/// experiments of a `GameDay` are in these directories too.
const EXPERIMENT_DIRS: &[&str] = &[
    "examples",
    "demo/experiments",
    "demo/kronika/experiments",
    "gamedays",
    "scripts/proof/rip-phase2",
    "scripts/proof/rip-phase4",
    "scripts/docs-shots/experiments",
    "tumult-test-utils/recorded/experiments",
];

/// The `--var` values a file is run with, for the files that take any.
const VARS: &[(&str, &str)] = &[
    (
        "scripts/docs-shots/experiments/checkout-soak.toon",
        "port=8080",
    ),
    (
        "scripts/docs-shots/experiments/checkout-spike.toon",
        "port=8080",
    ),
    (
        "scripts/docs-shots/experiments/mq-consumer-pause.toon",
        "hold_s=30",
    ),
    // The proof gives the length of its soak hold (PROOF_HOLD_S, 25 s).
    ("scripts/proof/rip-phase4/checkout-soak.toon", "hold_s=25"),
];

/// The SLO file of each file whose objectives name an SLO, given with
/// `--slo`: a run without it stops before its first step.
const SLOS: &[(&str, &str)] = &[(
    "demo/kronika/experiments/api-worker-jobs-slo.toon",
    "demo/kronika/slos/jobs-availability.json",
)];

/// The variables of the configuration a file reads, for the files that
/// read any. A run resolves them before its first step.
const CONFIGURATION: &[(&str, &str, &str)] = &[
    (
        "demo/experiments/demo-postgres.toon",
        "DEMO_POSTGRES_PASSWORD",
        "demo",
    ),
    (
        "examples/k8s-zone-failover.toon",
        "CHAOS_ZONE_A_NODE",
        "node-a",
    ),
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits in the workspace root")
        .to_path_buf()
}

/// Every experiment file of the directories, by its path from the root.
fn experiment_files() -> Vec<String> {
    let mut files = Vec::new();
    for dir in EXPERIMENT_DIRS {
        let entries = std::fs::read_dir(workspace_root().join(dir))
            .unwrap_or_else(|e| panic!("read {dir}: {e}"));
        let mut found: Vec<String> = entries
            .map(|entry| entry.expect("directory entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "toon"))
            .map(|path| {
                path.file_name()
                    .expect("a file")
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| !name.ends_with(".gameday.toon") && !name.ends_with(".journal.toon"))
            .map(|name| format!("{dir}/{name}"))
            .collect();
        assert!(!found.is_empty(), "{dir} holds no experiment file");
        found.sort();
        files.extend(found);
    }
    files
}

/// `tumult` with `args` and then the values `file` is run with. The error
/// it ended with, or `None` when it passed.
fn refusal(lab: &Lab, file: &str, args: &[&str]) -> Option<String> {
    let path = workspace_root().join(file);
    let vars: Vec<String> = VARS
        .iter()
        .filter(|(listed, _)| *listed == file)
        .flat_map(|(_, var)| ["--var".to_string(), (*var).to_string()])
        .collect();
    let named: Vec<&str> = std::iter::once(path.to_str().expect("a path in UTF-8"))
        .chain(vars.iter().map(String::as_str))
        .collect();
    // The admin of the lab allows the process steps of the shipped file:
    // what this test checks is the file, not the tool policy.
    // The configuration of the file comes from the environment of the run.
    let mut env = tumult_test_utils::EnvGuard::lock();
    for (_, name, value) in CONFIGURATION.iter().filter(|(listed, ..)| *listed == file) {
        env.set(name, value);
    }
    lab.allow_the_steps_of(&named);
    drop(env);
    let mut command = lab.command(args);
    command.arg(&path).env_remove("TUMULT_PLUGIN_PATH");
    for (_, var) in VARS.iter().filter(|(listed, _)| *listed == file) {
        command.args(["--var", var]);
    }
    if args[0] == "run" {
        for (_, slo) in SLOS.iter().filter(|(listed, _)| *listed == file) {
            command.arg("--slo").arg(workspace_root().join(slo));
        }
    }
    for (_, name, value) in CONFIGURATION.iter().filter(|(listed, ..)| *listed == file) {
        command.env(name, value);
    }
    let output = command.output().expect("run tumult");
    if output.status.success() {
        return None;
    }
    Some(format!("{file}: {}", fatal_error(&output.stderr)))
}

#[test]
fn every_shipped_experiment_passes_validate_and_a_dry_run() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let files = experiment_files();

    let refused: Vec<String> = files
        .iter()
        .flat_map(|file| {
            [
                refusal(&lab, file, &["validate"]),
                refusal(&lab, file, &["run", "--dry-run"]),
            ]
        })
        .flatten()
        .collect();

    assert!(refused.is_empty(), "refused:\n{}", refused.join("\n"));
    assert!(files.len() > 70, "only {} files", files.len());
}

#[test]
fn every_file_with_values_is_a_shipped_experiment() {
    let files = experiment_files();
    let listed = VARS
        .iter()
        .map(|(file, _)| *file)
        .chain(SLOS.iter().map(|(file, _)| *file))
        .chain(CONFIGURATION.iter().map(|(file, ..)| *file));
    for file in listed {
        assert!(files.iter().any(|f| f == file), "{file} is not shipped");
    }
}

/// Every curated template, written by `tumult new --from` with its
/// defaults, passes `tumult validate` and `tumult run --dry-run`: each
/// function it names takes the values the template gives it.
#[test]
fn every_template_passes_validate_and_a_dry_run() {
    let lab = Lab::with_state("ok");
    lab.list_stand_in_programs();
    let templates = tumult_authoring::templates::all_templates();

    let refused: Vec<String> = templates
        .iter()
        .flat_map(|template| {
            let file = lab.path(&format!("{}.toon", template.name));
            let path = file.to_str().expect("a path in UTF-8");
            let written = lab.tumult(&["new", "--from", template.name, "--out", path]);
            assert!(
                written.status.success(),
                "{}: {}",
                template.name,
                fatal_error(&written.stderr)
            );
            [&["validate"][..], &["run", "--dry-run"][..]]
                .into_iter()
                .filter_map(|args| {
                    let mut named: Vec<&str> = args.to_vec();
                    named.push(path);
                    let output = lab.tumult(&named);
                    (!output.status.success())
                        .then(|| format!("{}: {}", template.name, fatal_error(&output.stderr)))
                })
                .collect::<Vec<_>>()
        })
        .collect();

    assert!(refused.is_empty(), "refused:\n{}", refused.join("\n"));
    assert!(templates.len() > 10, "only {} templates", templates.len());
}

/// The experiments whose fault lacks a guard, a rollback, an environment or
/// a blast radius, so a person runs them and the daemon refuses them from an
/// agent. No file of the demo is here: its checks and the Tour ask for those
/// runs as an agent. Add no file: give it what it lacks.
const ONLY_A_PERSON_RUNS: &[&str] = &[
    "examples/api-saturation.toon",
    "examples/aws-fis-experiment.toon",
    "examples/azure-chaos.toon",
    "examples/checkout-ramp-k6.toon",
    "examples/container-pause-recovery.toon",
    "examples/cpu-stress.toon",
    "examples/dns-redirect-chaos.toon",
    "examples/k8s-pod-chaos.toon",
    "examples/k8s-pod-latency.toon",
    "examples/k8s-pod-stress.toon",
    "examples/k8s-zone-failover.toon",
    "examples/kafka-broker-chaos.toon",
    "examples/mysql-chaos.toon",
    "examples/net-chaos.toon",
    "examples/network-latency.toon",
    "examples/pg-load-chaos.toon",
    "examples/pg-under-load.toon",
    "examples/postgres-failover.toon",
    "examples/postgres-restore-rpo.toon",
    "examples/pumba-latency.toon",
    "examples/redis-chaos.toon",
    "examples/ssh-remote.toon",
    "gamedays/pg-connection-kill.toon",
    "gamedays/pg-container-pause.toon",
    "gamedays/pg-cpu-stress.toon",
    "gamedays/pg-mem-stress.toon",
    "tumult-test-utils/recorded/experiments/billing-export-restart.toon",
    "tumult-test-utils/recorded/experiments/checkout-cache-restart.toon",
    "tumult-test-utils/recorded/experiments/payments-slow-ledger.toon",
    "tumult-test-utils/recorded/experiments/search-node-loss.toon",
];

#[test]
fn an_agent_may_ask_for_every_shipped_experiment_but_the_listed_ones() {
    let lacking: Vec<String> = experiment_files()
        .into_iter()
        .filter(|file| {
            let text = std::fs::read_to_string(workspace_root().join(file)).expect("the file");
            let experiment = tumult_core::engine::parse_experiment(&text).expect("an experiment");
            !tumult_intelligence::agent_policy::lacks(
                &experiment,
                tumult_intelligence::agent_policy::Asked::default(),
            )
            .is_empty()
        })
        .collect();

    assert_eq!(lacking, ONLY_A_PERSON_RUNS);
}

/// The folders a new user runs files from, read to any depth, so a file
/// added later is judged too.
const RUN_BY_A_USER: &[&str] = &["demo", "examples", "gamedays"];

/// The files and templates that need an entry of the tool policy, each with
/// the reason. Only an SSH command may be here: it runs on another host, so
/// an admin lists the exact command. Move any other step to a tool.
const NEEDS_AN_ENTRY: &[(&str, &str)] = &[
    (
        "demo/experiments/demo-ssh.toon",
        "commands on demo-sshd: docker/policies/demo.toon holds the entries",
    ),
    (
        "examples/ssh-remote.toon",
        "commands on the SSH server of the lab: its description names the entries",
    ),
    (
        "template ssh-stress",
        "commands on a host the user names: its description names the entries",
    ),
];

/// What the policy says of an SSH command no entry lists.
const NO_SSH_ENTRY: &str = "runs a command on another machine";

/// Every experiment and `GameDay` file under `folder`, by its path from the
/// root. A recorded journal is no file to run.
fn files_to_run(folder: &Path, found: &mut Vec<String>) {
    let entries = std::fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            files_to_run(&path, found);
            continue;
        }
        let name = path.to_string_lossy();
        if name.ends_with(".toon") && !name.ends_with(".journal.toon") {
            let from_root = path.strip_prefix(workspace_root()).expect("a shipped file");
            found.push(from_root.to_string_lossy().into_owned());
        }
    }
}

/// The experiments that the `GameDay` file at `path` runs, by file name.
fn experiments_of(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).expect("a GameDay file");
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix("- path: "))
        .map(|named| named.rsplit('/').next().unwrap_or(named).to_string())
        .collect()
}

/// The error of `tumult validate` when it refuses the file at
/// `path`, in a home with no tool policy file, or `None` when it passes.
fn refused_in_a_new_home(file: &str, path: &Path) -> Option<String> {
    let lab = Lab::without_admin("ok");
    let mut command = lab.command(&["validate", path.to_str().expect("a path in UTF-8")]);
    for (_, name, value) in CONFIGURATION.iter().filter(|(listed, ..)| *listed == file) {
        command.env(name, value);
    }
    let output = command.output().expect("run tumult");
    (!output.status.success()).then(|| fatal_error(&output.stderr))
}

#[test]
fn every_shipped_file_and_template_runs_with_no_policy_file_and_only_ssh_needs_an_entry() {
    let mut files = Vec::new();
    for folder in RUN_BY_A_USER {
        files_to_run(&workspace_root().join(folder), &mut files);
    }
    files.sort();
    let lab = Lab::without_admin("ok");
    let mut to_run: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|file| (file.clone(), workspace_root().join(file)))
        .collect();
    for template in tumult_authoring::templates::all_templates() {
        let path = lab.path(&format!("{}.toon", template.name));
        let out = path.to_str().expect("a path in UTF-8");
        let written = lab.tumult(&["new", "--from", template.name, "--out", out]);
        assert!(written.status.success(), "{}", fatal_error(&written.stderr));
        to_run.push((format!("template {}", template.name), path));
    }
    assert!(to_run.len() > 60, "only {} files", to_run.len());

    let mut wrong = Vec::new();
    for (file, path) in &to_run {
        // `validate` reads no GameDay. Its experiments are judged here, each
        // as a file of its own, so each must be one of the files.
        if file.ends_with(".gameday.toon") {
            for named in experiments_of(path) {
                if !to_run
                    .iter()
                    .any(|(judged, _)| judged.ends_with(&format!("/{named}")))
                {
                    wrong.push(format!("{file} runs {named}, which is not judged"));
                }
            }
            continue;
        }
        let needs_an_entry = NEEDS_AN_ENTRY.iter().any(|(listed, _)| listed == file);
        match refused_in_a_new_home(file, path) {
            None if needs_an_entry => {
                wrong.push(format!("{file} needs no entry: take it off the list"));
            }
            Some(why)
                if needs_an_entry
                    && why
                        .lines()
                        .filter(|line| line.starts_with("  activity "))
                        .all(|line| line.contains(NO_SSH_ENTRY))
                    && why.contains(NO_SSH_ENTRY) => {}
            None => {}
            Some(why) => wrong.push(format!("{file}: {why}")),
        }
    }
    for (listed, _) in NEEDS_AN_ENTRY {
        if !to_run.iter().any(|(file, _)| file == listed) {
            wrong.push(format!("{listed} is listed and does not ship"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_starter_of_tumult_init_runs_to_its_end_in_a_new_home_and_sees_its_fault() {
    let lab = Lab::without_admin("ok");
    let made = lab.tumult(&["init"]);
    assert!(made.status.success(), "{}", fatal_error(&made.stderr));

    let output = lab.tumult(&["run", "experiment.toon", "--no-ingest"]);

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let journal = lab.journal(&output);
    assert_eq!(
        journal.status,
        tumult_core::types::ExperimentStatus::Completed
    );
    let during = lab::result(&journal.method_results, "file-is-gone");
    assert_eq!(during.output.as_deref().map(str::trim), Some("missing"));
    assert!(
        journal.rollback_results.is_empty(),
        "the method puts the file back itself"
    );
}

/// Someone who picks a template reads which values it takes; one that takes
/// none has no line for them.
#[test]
fn the_list_of_templates_names_the_values_each_one_takes() {
    let ran = Lab::with_state("ok").tumult(&["templates"]);
    assert!(ran.status.success());
    let said = String::from_utf8(ran.stdout).unwrap();

    let templates = tumult_authoring::templates::all_templates();
    for template in &templates {
        for value in template.params {
            let shown = format!("{}={}", value.name, value.default);
            assert!(said.contains(&shown), "{}: {shown}", template.name);
        }
    }
    let with_values = templates.iter().filter(|one| !one.params.is_empty());
    assert_eq!(
        said.matches("values you can set: ").count(),
        with_values.count()
    );
}

#[test]
fn the_first_dr_test_measures_a_recovery_against_its_target() {
    let lab = Lab::without_admin("ok");
    let made = lab.tumult(&["new", "--from", "dr-starter", "--set", "down_s=3"]);
    assert!(made.status.success(), "{}", fatal_error(&made.stderr));

    let output = lab.tumult(&["run", "dr-starter.toon", "--no-ingest"]);

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let journal = lab.journal(&output);
    let objectives = journal.objectives.as_ref().expect("the objectives");
    assert_eq!(objectives.rto_target_s, Some(30.0));
    let measured = objectives.rto_measured_s.expect("a recovery time");
    assert!((1.0..30.0).contains(&measured), "{measured}");
    assert_eq!(
        objectives.verdicts[0].state,
        tumult_core::types::NfrState::Met
    );
}
