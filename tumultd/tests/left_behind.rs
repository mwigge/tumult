//! After a crash of the daemon, the recovery finds what the run left
//! behind: it ends the k6 the run started, and says so when it can not
//! tell that nothing is left. The daemon is a real process that gets
//! SIGKILL; the k6 is a stand-in that waits.
#![cfg(target_os = "linux")]

mod daemon;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use daemon::{add_user, write_policy, Daemon, WITHIN};
use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;
use tumult_lake::run_state;

/// The run: it starts the k6, then waits, so a crash finds it with its load
/// running. Its rollback is the stop step.
const UNDER_LOAD: &str = "title: under load
method[2]:
  - name: start-load
    activity_type: action
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-start
      arguments:
        k6_script: examples/http-api.js
  - name: wait
    activity_type: probe
    pause_before_s: 600.0
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-metrics
rollbacks[1]:
  - name: stop-load
    activity_type: action
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-stop
";

/// The programs the steps start, from the system folders.
const PROGRAMS: [&str; 13] = [
    "cat", "dirname", "head", "mkdir", "python3", "rm", "sed", "setsid", "sh", "sleep", "tail",
    "tr", "wc",
];

fn on_the_machine(program: &str) -> PathBuf {
    tumult_core::spawn::environment::STEP_PATH
        .iter()
        .map(|folder| Path::new(folder).join(program))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{program} is not on this machine"))
}

/// The daemon of a test and the run it crashed in.
struct Crashed {
    dir: tempfile::TempDir,
    operator: String,
    admin: String,
    run: String,
    k6: Started,
}

/// A process a test looks after: it gets SIGKILL when the test ends.
struct Started(i32);

impl Started {
    /// Whether the process runs and is no zombie.
    fn lives(&self) -> bool {
        std::fs::read_to_string(format!("/proc/{}/stat", self.0))
            .ok()
            .and_then(|stat| {
                let rest = stat.rsplit_once(')')?.1.to_string();
                rest.split_whitespace().next().map(str::to_string)
            })
            .is_some_and(|state| state != "Z")
    }

    fn end(&self) {
        if self.lives() {
            // SAFETY: a process this test started, by its pid.
            unsafe { libc::kill(self.0, libc::SIGKILL) };
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        self.end();
    }
}

/// Start [`UNDER_LOAD`] on a daemon, and kill the daemon once the k6 runs
/// and its step ended.
async fn crashed_under_load() -> Crashed {
    crashed_in(UNDER_LOAD, "k6", |dir| {
        run_folder(dir).join("k6.pid").exists() && claims(&run_folder(dir).join("sessions")) > 0
    })
    .await
}

/// How many files the folder `sessions` holds.
fn claims(sessions: &Path) -> usize {
    std::fs::read_dir(sessions).map_or(0, Iterator::count)
}

/// Run `definition` on a daemon, and kill the daemon once the stand-in for the
/// load tool `tool` runs and `ready` holds for the folder of the test.
async fn crashed_in(definition: &str, tool: &str, ready: impl Fn(&Path) -> bool) -> Crashed {
    let dir = tempfile::tempdir().expect("a temp dir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("a folder of programs");
    for program in PROGRAMS {
        std::os::unix::fs::symlink(on_the_machine(program), bin.join(program)).expect("a link");
    }
    let seen = dir.path().join("load.seen");
    tumult_test_utils::write_executable(
        bin.join(tool),
        &format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\necho $$ > {}\nexec sleep 600\n",
            seen.display()
        ),
    );
    let operator = add_user(dir.path(), "olga", "operator");
    let admin = add_user(dir.path(), "root", "admin");
    write_policy(
        dir.path(),
        &PolicyFile {
            step_path: vec![bin.display().to_string()],
            http_hosts: vec!["shop.invalid".into()],
            service_functions: vec![
                "tumult-loadtest/k6-start".into(),
                "tumult-loadtest/k6-stop".into(),
            ],
            ..PolicyFile::default()
        },
    );
    let daemon = Daemon::start(dir.path()).await;
    let run = daemon.launch(&operator, &admin, definition).await;
    let deadline = Instant::now() + WITHIN;
    let k6 = loop {
        let pid = std::fs::read_to_string(&seen).unwrap_or_default();
        if let Ok(pid) = pid.trim().parse() {
            break Started(pid);
        }
        assert!(Instant::now() < deadline, "the k6 did not start");
        // sleep: poll interval of a bounded wait for the k6.
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    while !ready(dir.path()) {
        assert!(Instant::now() < deadline, "the load was not claimed");
        // sleep: poll interval of a bounded wait for the claim.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    daemon.crash();
    assert!(k6.lives(), "the k6 outlives the daemon");
    Crashed {
        dir,
        operator,
        admin,
        run,
        k6,
    }
}

/// The private folder of the run that crashed.
fn private_folder(dir: &Path) -> PathBuf {
    std::fs::read_dir(dir.join("tmp"))
        .expect("the temp folder")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("tumult-run-plugins-"))
        })
        .expect("the private folder of the run")
}

/// The folder of the run of the load plugin.
fn run_folder(dir: &Path) -> PathBuf {
    private_folder(dir).join("0/run")
}

fn audit(detail: &Value) -> Vec<&str> {
    detail["audit"]
        .as_array()
        .expect("the audit")
        .iter()
        .filter_map(|row| row["event"].as_str())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_recovery_after_a_crash_ends_the_k6_its_run_left() {
    let crashed = crashed_under_load().await;
    // A claim of a pid that was given again: another start time.
    let mut other = std::process::Command::new("setsid")
        .args(["sleep", "600"])
        .spawn()
        .expect("a process of another session");
    std::fs::write(
        run_folder(crashed.dir.path()).join(format!("sessions/{}", other.id())),
        "1\n",
    )
    .expect("a claim of a pid given again");

    let daemon = Daemon::start(crashed.dir.path()).await;
    let detail = daemon.settled(&crashed.operator, &crashed.run).await;
    let other_ran = other.try_wait().expect("ask").is_none();
    let _ = other.kill();
    let _ = other.wait();

    assert!(!crashed.k6.lives(), "the k6 still sends load: {detail}");
    assert!(other_ran, "a process the run did not start was signalled");
    assert_eq!(detail["run"]["state"], run_state::ABORTED, "{detail}");
    assert!(audit(&detail).contains(&"rollback_completed"), "{detail}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recovery_that_finds_no_claim_and_a_k6_that_runs_does_not_say_it_is_done() {
    let crashed = crashed_under_load().await;
    std::fs::remove_dir_all(private_folder(crashed.dir.path())).expect("the folder of the run");

    let daemon = Daemon::start(crashed.dir.path()).await;
    let detail = daemon.settled(&crashed.operator, &crashed.run).await;

    assert!(crashed.k6.lives(), "nothing proves the claim of the k6");
    assert_eq!(
        detail["run"]["state"],
        run_state::ROLLBACK_PENDING,
        "{detail}"
    );
    assert!(!audit(&detail).contains(&"rollback_completed"), "{detail}");
    let error = detail["run"]["error"].as_str().unwrap_or_default();
    assert!(error.starts_with("a fault may still be active"), "{detail}");
    let folder = crashed.dir.path().display().to_string();
    assert!(!detail.to_string().contains(&folder), "{detail}");

    // Once the admin ended the process, a retry completes the rollback.
    crashed.k6.end();
    let (status, answer) = daemon
        .post(
            &format!("/api/runs/{}/retry-rollback", crashed.run),
            &crashed.admin,
            &json!({}),
        )
        .await;
    assert_eq!(status, 200, "{answer}");
    let detail = daemon.settled(&crashed.operator, &crashed.run).await;
    assert_eq!(detail["run"]["state"], run_state::ABORTED, "{detail}");
}

/// The daemon that starts again can not take its policy file. No step of
/// the rollback may run then, and the load ends all the same.
#[tokio::test(flavor = "multi_thread")]
async fn the_k6_of_a_crashed_run_ends_also_when_the_policy_file_can_not_be_taken() {
    use std::os::unix::fs::PermissionsExt as _;
    let crashed = crashed_under_load().await;
    let policy = crashed.dir.path().join("tools.toon");
    let mode = |mode| std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(mode));
    mode(0o666).expect("a mode");

    let daemon = Daemon::start(crashed.dir.path()).await;
    let detail = daemon.settled(&crashed.operator, &crashed.run).await;

    assert!(!crashed.k6.lives(), "the k6 still sends load: {detail}");
    assert_eq!(
        detail["run"]["state"],
        run_state::ROLLBACK_PENDING,
        "{detail}"
    );

    mode(0o600).expect("a mode");
    let (status, answer) = daemon
        .post(
            &format!("/api/runs/{}/retry-rollback", crashed.run),
            &crashed.admin,
            &json!({}),
        )
        .await;
    assert_eq!(status, 200, "{answer}");
    let detail = daemon.settled(&crashed.operator, &crashed.run).await;
    assert_eq!(detail["run"]["state"], run_state::ABORTED, "{detail}");
}

/// A run whose `load:` block starts `tool` with `script`, and whose one step
/// waits.
fn with_a_load_block(tool: &str, script: &str) -> String {
    format!(
        "title: a load block
load:
  tool: {tool}
  script: {script}
  vus: 1
  duration_s: 600.0
method[1]:
  - name: wait
    activity_type: probe
    pause_before_s: 600.0
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-metrics
rollbacks[1]:
  - name: stop-load
    activity_type: action
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-stop
"
    )
}

/// The runner starts the k6 or the oha of a `load:` block itself. It is
/// claimed as the session of a script is, so the next daemon ends it.
#[tokio::test(flavor = "multi_thread")]
async fn the_recovery_after_a_crash_ends_the_load_block_of_its_run() {
    for (tool, script) in [
        ("k6", "examples/http-api.js"),
        ("oha", "http://shop.invalid/"),
    ] {
        // Right after the process started, so the crash can come before its
        // claim is written too: its environment then tells.
        let crashed = crashed_in(&with_a_load_block(tool, script), tool, |_| true).await;

        // A claim beside it, of a pid that was given again.
        let mut other = std::process::Command::new("setsid")
            .args(["sleep", "600"])
            .spawn()
            .expect("a process of another session");
        let sessions = private_folder(crashed.dir.path()).join("load/run/sessions");
        std::fs::create_dir_all(&sessions).expect("the claims of the load");
        std::fs::write(sessions.join(other.id().to_string()), "1\n").expect("a claim");

        let daemon = Daemon::start(crashed.dir.path()).await;
        let detail = daemon.settled(&crashed.operator, &crashed.run).await;
        let other_ran = other.try_wait().expect("ask").is_none();
        let _ = other.kill();
        let _ = other.wait();

        assert!(!crashed.k6.lives(), "{tool} still sends load: {detail}");
        assert!(other_ran, "a process the run did not start was signalled");
        assert_eq!(detail["run"]["state"], run_state::ABORTED, "{detail}");
        assert!(audit(&detail).contains(&"rollback_completed"), "{detail}");
    }
}

/// Change the stored recovery plan of the run `run` with the JSON merge
/// patch `patch`.
fn patch_the_plan(crashed: &Crashed, patch: &str) {
    let store = tumult_lake::Store::open(&crashed.dir.path().join("lake.duckdb")).expect("a lake");
    store
        .writer()
        .expect("a writer")
        .execute(
            &format!(
                "UPDATE run_recovery_plans SET plan_json = json_merge_patch(plan_json, '{patch}')"
            ),
            [],
        )
        .expect("the plan");
}

/// The daemon can not tell what is left. Its start never says that the
/// rollback is complete. A person who asks for a retry finishes the run,
/// and the run and its audit say what nobody checked, and who asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_of_which_nobody_can_tell_what_is_left_waits_for_a_person_and_then_ends() {
    for (why, patch) in [
        ("a run of 3.1.1", r#"{"traces": null}"#),
        ("traces that can not be read", r#"{"traces": 5}"#),
        (
            "pids of the host, seen from elsewhere",
            r#"{"traces": {"pids": {"init_start": 1, "container": false}}}"#,
        ),
    ] {
        let crashed = crashed_under_load().await;
        patch_the_plan(&crashed, patch);

        let daemon = Daemon::start(crashed.dir.path()).await;
        let detail = daemon.settled(&crashed.operator, &crashed.run).await;
        assert_eq!(
            detail["run"]["state"],
            run_state::ROLLBACK_PENDING,
            "{why}: {detail}"
        );
        assert!(
            !audit(&detail).contains(&"rollback_completed"),
            "{why}: {detail}"
        );

        let answer = retry(&daemon, &crashed, &json!({})).await;
        assert_eq!(answer["rollback"], "completed", "{why}: {answer}");
        let detail = daemon.settled(&crashed.operator, &crashed.run).await;
        assert_eq!(
            detail["run"]["state"],
            run_state::ABORTED,
            "{why}: {detail}"
        );
        let completed = detail["audit"]
            .as_array()
            .expect("the audit")
            .iter()
            .find(|row| row["event"] == "rollback_completed")
            .expect("the end of the rollback");
        assert_eq!(completed["actor"], "root", "{why}: {detail}");
        for said in [
            &answer["note"],
            &detail["run"]["error"],
            &completed["detail"],
        ] {
            let said = said.as_str().unwrap_or_default();
            assert!(
                said.contains("the rollback steps ran") && said.contains("nobody could check"),
                "{why}: {detail}"
            );
        }
        let error = detail["run"]["error"].as_str().unwrap_or_default();
        assert!(error.contains("root"), "{why}: {detail}");
    }
}

async fn retry(daemon: &Daemon, crashed: &Crashed, body: &Value) -> Value {
    let path = format!("/api/runs/{}/retry-rollback", crashed.run);
    let (status, answer) = daemon.post(&path, &crashed.admin, body).await;
    assert_eq!(status, 200, "{answer}");
    answer
}

/// A run whose rollback can never complete does not wait for good: an
/// admin closes it, and it says what may still be active.
#[tokio::test(flavor = "multi_thread")]
async fn an_admin_closes_a_run_whose_rollback_can_not_complete() {
    let crashed = crashed_under_load().await;
    std::fs::remove_dir_all(private_folder(crashed.dir.path())).expect("the folder of the run");
    let daemon = Daemon::start(crashed.dir.path()).await;
    daemon.settled(&crashed.operator, &crashed.run).await;

    let answer = retry(&daemon, &crashed, &json!({})).await;
    assert_eq!(answer["rollback"], "still pending", "{answer}");
    let answer = retry(&daemon, &crashed, &json!({"close": true})).await;

    assert_eq!(answer["rollback"], "closed", "{answer}");
    let detail = daemon.settled(&crashed.operator, &crashed.run).await;
    assert_eq!(detail["run"]["state"], run_state::ABORTED, "{detail}");
    assert_eq!(detail["run"]["rollback_status"], "failed", "{detail}");
    let error = detail["run"]["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with("closed by root") && error.contains("a fault may still be active"),
        "{detail}"
    );
    assert!(audit(&detail).contains(&"rollback_closed"), "{detail}");
    assert!(!audit(&detail).contains(&"rollback_completed"), "{detail}");
}
