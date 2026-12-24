//! A file a call names may name other files: the experiments and the load
//! script of a `GameDay`, the playbooks of an autopilot policy. They are in
//! the workspace too, links included, or nothing runs.

use std::path::{Path, PathBuf};

use super::*;

/// A workspace with a folder next to it that no call may reach. Both hold
/// the experiment `test.toon`, which adds a line to a file when it runs.
struct Fenced {
    _tmp: tempfile::TempDir,
    _env: tumult_test_utils::EnvGuard,
    workspace: PathBuf,
    outside: PathBuf,
    ran_inside: PathBuf,
    ran_outside: PathBuf,
}

impl Fenced {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = private_home(tmp.path());
        let workspace = tmp.path().join("workspace");
        let outside = tmp.path().join("outside");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let ran_inside = tmp.path().join("ran-inside");
        let ran_outside = tmp.path().join("ran-outside");
        crate::tools::test_support::write_marking_experiment(&workspace, &ran_inside);
        crate::tools::test_support::write_marking_experiment(&outside, &ran_outside);
        // A k6 and an oha that only write down their arguments.
        for (tool, setting) in [("k6", "TUMULT_K6_BINARY"), ("oha", "TUMULT_OHA_BINARY")] {
            let log = tmp.path().join(format!("{tool}.log"));
            let script = format!("echo \"$@\" >> '{}'", log.display());
            env.set(
                setting,
                tumult_test_utils::fake_bin(tmp.path(), tool, &script),
            );
        }
        Self {
            workspace,
            outside,
            ran_inside,
            ran_outside,
            _env: env,
            _tmp: tmp,
        }
    }

    /// What the load tool `tool` writes down when it starts.
    fn log_of(&self, tool: &str) -> PathBuf {
        self.workspace.with_file_name(format!("{tool}.log"))
    }

    /// Write `content` as `day.gameday.toon` and run it.
    async fn run_day(&self, content: &str) -> CallToolResult {
        std::fs::write(self.workspace.join("day.gameday.toon"), content).unwrap();
        open_handler(&self.workspace)
            .handle_call_tool_request(
                call_params(
                    "tumult_gameday_run",
                    serde_json::json!({"gameday_path": "day.gameday.toon", "force": true}),
                    None,
                ),
                stub_runtime(),
            )
            .await
            .expect("a GameDay gives a result")
    }

    /// The day was refused and the reason holds `because`; no experiment
    /// and no load started, and no journal was written.
    fn assert_nothing_ran(&self, result: &CallToolResult, because: &str) {
        let text = result_text(result);
        let [k6, oha] = ["k6", "oha"].map(|tool| self.log_of(tool));
        for started in [&self.ran_inside, &self.ran_outside, &k6, &oha] {
            assert!(!started.exists(), "{} is there: {text}", started.display());
        }
        assert_eq!(result.is_error, Some(true), "{text}");
        assert!(text.contains(because), "{because:?} is not in: {text}");
        assert!(!self.workspace.join("day.gameday.journal.toon").exists());
    }
}

/// A `GameDay` of `experiments`, with `head` before them.
fn day(head: &str, experiments: &[&str]) -> String {
    let steps: Vec<String> = experiments
        .iter()
        .map(|path| format!("  - path: {path}\n    compliance_maps[0]:\n"))
        .collect();
    format!(
        "title: A day\n{head}experiments[{}]:\n{}",
        experiments.len(),
        steps.concat()
    )
}

/// The load block of a day whose `tool` gets `script`.
fn load(tool: &str, script: &str) -> String {
    format!("load:\n  tool: {tool}\n  script: \"{script}\"\n  vus: 1\n  duration_s: 1.0\n")
}

fn link(from: &Path, to: &Path) {
    std::os::unix::fs::symlink(to, from).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_that_names_an_experiment_outside_the_workspace_runs_nothing() {
    let fenced = Fenced::new();
    let outside = fenced.outside.join("test.toon");
    link(&fenced.workspace.join("linked.toon"), &outside);
    link(&fenced.workspace.join("linked-folder"), &fenced.outside);

    for named in [
        outside.to_str().unwrap(),
        "../outside/test.toon",
        "linked.toon",
        "linked-folder/test.toon",
    ] {
        let result = fenced.run_day(&day("", &["test.toon", named])).await;
        fenced.assert_nothing_ran(&result, &format!("experiment {named}"));
        assert!(
            result_text(&result).contains("a path inside the workspace"),
            "{named}: {}",
            result_text(&result)
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_runs_an_experiment_by_an_absolute_path_in_the_workspace() {
    let fenced = Fenced::new();
    let inside = fenced.workspace.join("test.toon");

    let result = fenced
        .run_day(&day("", &["test.toon", inside.to_str().unwrap()]))
        .await;

    assert!(result.is_error.is_none(), "{}", result_text(&result));
    assert_eq!(
        std::fs::read_to_string(&fenced.ran_inside).unwrap(),
        "run\nrun\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_with_a_load_script_outside_the_workspace_runs_nothing() {
    let fenced = Fenced::new();
    let outside = fenced.outside.join("load.js");
    std::fs::write(&outside, "// a load").unwrap();
    link(&fenced.workspace.join("linked.js"), &outside);

    for script in [outside.to_str().unwrap(), "../outside/load.js", "linked.js"] {
        let result = fenced
            .run_day(&day(&load("k6", script), &["test.toon"]))
            .await;
        fenced.assert_nothing_ran(&result, "the load script is refused");
    }
}

/// A k6 script of a `GameDay` starts at the workspace, and runs only from
/// a folder the operator lists in `load_scripts`: a caller can write a file
/// in the workspace.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_script_of_a_gameday_runs_only_from_a_folder_the_operator_listed() {
    let fenced = Fenced::new();
    let folder = fenced.workspace.join("k6");
    std::fs::create_dir(&folder).unwrap();
    let script = folder.join("load.js");
    std::fs::write(&script, "// a load").unwrap();
    let k6_load = day(&load("k6", "k6/load.js"), &["test.toon"]);

    let refused = fenced.run_day(&k6_load).await;
    fenced.assert_nothing_ran(&refused, "tumult tools allow-load-folder");

    let admin = fenced.workspace.join(".admin").join(".tumult");
    std::fs::create_dir_all(&admin).unwrap();
    let policy = tumult_core::tool_policy::PolicyFile {
        load_scripts: vec![folder.canonicalize().unwrap()],
        ..Default::default()
    };
    let file = admin.join("tools.toon");
    std::fs::write(&file, policy.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    // The service can change a script in a folder it may write: refused.
    let writable = fenced.run_day(&k6_load).await;
    fenced.assert_nothing_ran(&writable, "read-only");
    let read_only = |mode: u32| std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(&script, read_only(0o444)).unwrap();
    std::fs::set_permissions(&folder, read_only(0o555)).unwrap();
    fenced.run_day(&k6_load).await;
    std::fs::set_permissions(&folder, read_only(0o755)).unwrap();

    let log = std::fs::read_to_string(fenced.log_of("k6")).expect("k6 was started");
    // From the private copy of the listed folder, not from its source.
    let folder = folder.canonicalize().unwrap();
    assert!(log.trim_end().ends_with("/load/load.js"), "k6 got: {log}");
    assert!(!log.contains(folder.to_str().unwrap()), "k6 got: {log}");
}

/// A day follows the rule an experiment follows: the policy judges its k6
/// script, and takes a bundled one, and one of a listed folder outside the
/// workspace.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_starts_a_bundled_load_script_and_one_of_a_listed_folder_elsewhere() {
    let mode = |mode: u32| std::os::unix::fs::PermissionsExt::from_mode(mode);
    let fenced = Fenced::new();
    std::fs::create_dir(fenced.outside.join("k6")).unwrap();
    let folder = fenced.outside.join("k6").canonicalize().unwrap();
    let listed = folder.join("load.js");
    std::fs::write(&listed, "// a load").unwrap();
    let admin = fenced.workspace.join(".admin").join(".tumult");
    std::fs::create_dir_all(&admin).unwrap();
    let policy = tumult_core::tool_policy::PolicyFile {
        load_scripts: vec![folder.clone()],
        ..Default::default()
    };
    let file = admin.join("tools.toon");
    std::fs::write(&file, policy.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&file, mode(0o600)).unwrap();
    std::fs::set_permissions(&listed, mode(0o444)).unwrap();
    std::fs::set_permissions(&folder, mode(0o555)).unwrap();

    let mut started = Vec::new();
    // A listed folder is started from the private copy of the run.
    for (script, end) in [
        ("examples/http-api.js", "/examples/http-api.js"),
        (listed.to_str().unwrap(), "/load/load.js"),
    ] {
        let result = fenced
            .run_day(&day(&load("k6", script), &["test.toon"]))
            .await;
        let log = std::fs::read_to_string(fenced.log_of("k6")).unwrap_or_default();
        started.push((
            script,
            log.trim_end().ends_with(end) && !log.contains(folder.to_str().unwrap()),
            result_text(&result),
        ));
    }
    std::fs::set_permissions(&folder, mode(0o755)).unwrap();

    for (script, ran, said) in started {
        assert!(ran, "k6 did not start {script}: {said}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_whose_oha_load_names_no_web_address_runs_nothing() {
    let fenced = Fenced::new();
    for script in ["--urls-from-file", "/etc/hostname", "file:///etc/hostname"] {
        let result = fenced
            .run_day(&day(&load("oha", script), &["test.toon"]))
            .await;
        fenced.assert_nothing_ran(&result, &format!("load script {script}"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_oha_load_of_a_gameday_takes_an_http_and_an_https_address() {
    let fenced = Fenced::new();
    // On a server the host of the URL of an oha load must be listed.
    let admin = fenced.workspace.join(".admin").join(".tumult");
    std::fs::create_dir_all(&admin).unwrap();
    let policy = tumult_core::tool_policy::PolicyFile {
        http_hosts: vec!["shop.invalid".into()],
        ..Default::default()
    };
    let file = admin.join("tools.toon");
    std::fs::write(&file, policy.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    for address in ["http://shop.invalid/", "https://shop.invalid/"] {
        fenced
            .run_day(&day(&load("oha", address), &["test.toon"]))
            .await;

        let log = std::fs::read_to_string(fenced.log_of("oha")).expect("oha was started");
        assert!(log.trim_end().ends_with(address), "oha got: {log}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gameday_with_a_plan_or_a_requirement_that_is_not_valid_runs_nothing() {
    let fenced = Fenced::new();
    let unknown_requirement = "regulatory:\n  frameworks[1]: DORA\n  requirements[1]:\n    \
                               - id: Art. 999\n      description: none\n      evidence: none\n";
    for (head, because) in [
        ("plan:\n  aim: platinum\n", "plan.aim"),
        (unknown_requirement, "Art. 999"),
    ] {
        let result = fenced.run_day(&day(head, &["test.toon"])).await;
        fenced.assert_nothing_ran(&result, because);
    }

    let unknown_map = "title: A day\nexperiments[1]:\n  - path: test.toon\n    \
                       compliance_maps[1]: DORA Art. 999\n";
    let result = fenced.run_day(unknown_map).await;
    fenced.assert_nothing_ran(&result, "Art. 999");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gameday_create_refuses_a_line_break_in_every_name_it_writes_down() {
    let fenced = Fenced::new();
    // Nothing runs, so the operator names no tool policy file.
    let handler = TumultHandler::with_auth(fenced.workspace.clone(), McpAuth::none());
    let injected = "x\ndescription: not what the caller was shown";
    for (argument, arguments) in [
        (
            "name",
            serde_json::json!({"name": injected, "experiments": ["test.toon"]}),
        ),
        (
            "experiments",
            serde_json::json!({"name": "day", "experiments": ["test.toon", injected]}),
        ),
        (
            "load_script",
            serde_json::json!({
                "name": "day",
                "experiments": ["test.toon"],
                "load_tool": "k6",
                "load_script": injected,
            }),
        ),
        (
            "name",
            serde_json::json!({"name": "x\rtitle: y", "experiments": ["test.toon"]}),
        ),
    ] {
        let result = handler
            .handle_call_tool_request(
                call_params("tumult_gameday_create", arguments, None),
                stub_runtime(),
            )
            .await
            .expect("create gives a result");
        let text = result_text(&result);
        assert_eq!(result.is_error, Some(true), "{argument}: {text}");
        assert!(text.contains(&format!("{argument} ")), "{argument}: {text}");
        assert!(text.contains("line break"), "{argument}: {text}");
    }
    let written: Vec<_> = std::fs::read_dir(&fenced.workspace)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(written, ["test.toon"]);
}
