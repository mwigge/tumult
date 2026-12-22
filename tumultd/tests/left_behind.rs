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
const PROGRAMS: [&str; 11] = [
    "cat", "dirname", "head", "mkdir", "python3", "rm", "sed", "setsid", "sh", "sleep", "wc",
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
    let dir = tempfile::tempdir().expect("a temp dir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("a folder of programs");
    for program in PROGRAMS {
        std::os::unix::fs::symlink(on_the_machine(program), bin.join(program)).expect("a link");
    }
    let seen = dir.path().join("k6.seen");
    tumult_test_utils::write_executable(
        bin.join("k6"),
        &format!("#!/bin/sh\necho $$ > {}\nexec sleep 600\n", seen.display()),
    );
    let operator = add_user(dir.path(), "olga", "operator");
    let admin = add_user(dir.path(), "root", "admin");
    write_policy(
        dir.path(),
        &PolicyFile {
            step_path: vec![bin.display().to_string()],
            service_functions: vec![
                "tumult-loadtest/k6-start".into(),
                "tumult-loadtest/k6-stop".into(),
            ],
            ..PolicyFile::default()
        },
    );
    let daemon = Daemon::start(dir.path()).await;
    let run = daemon.launch(&operator, &admin, UNDER_LOAD).await;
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
    let claims = run_folder(dir.path()).join("sessions");
    while std::fs::read_dir(&claims).map_or(0, Iterator::count) == 0
        || !run_folder(dir.path()).join("k6.pid").exists()
    {
        assert!(Instant::now() < deadline, "the k6 was not claimed");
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
