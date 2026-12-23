//! A run says that it is done only when nothing of it is left. Each test
//! runs a real daemon and a plugin whose steps leave something behind.
#![cfg(target_os = "linux")]

mod daemon;
mod lab;

use std::time::Duration;

use daemon::Daemon;
use lab::{audit, Lab, Left};
use serde_json::{json, Value};
use tumult_lake::run_state;

const UNDO: (&str, &str) = ("undo", "rm -f @OUT@/fault\necho undone >> @OUT@/undone\n");

/// The run waits for a person: it did not say that its rollback is done.
fn assert_waits(detail: &Value, what: &str) {
    assert_eq!(
        detail["run"]["state"],
        run_state::ROLLBACK_PENDING,
        "{what}: {detail}"
    );
    let error = detail["run"]["error"].as_str().unwrap_or_default();
    assert!(
        error.contains("a fault may still be active"),
        "{what}: {detail}"
    );
    assert_ne!(detail["run"]["rollback_status"], "completed", "{what}");
}

/// The method outlives the crash and makes its fault after the rollback
/// ran. The rollback runs once more, so the fault is gone at the end.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_that_makes_its_fault_after_the_rollback_of_a_recovery_is_undone_again() {
    let lab = Lab::new(&[
        (
            "inject",
            "echo $$ > @OUT@/pid\nn=0\n\
             until [ -e @OUT@/undone ] || [ $n = 600 ]; do sleep 0.1; n=$((n+1)); done\n\
             touch @OUT@/fault\n",
        ),
        UNDO,
    ]);
    let daemon = Daemon::start(lab.path()).await;
    let run = lab.launch(&daemon).await;
    let step = lab.process("pid").await;
    daemon.crash();

    let daemon = Daemon::start(lab.path()).await;
    let detail = daemon.settled(&lab.operator, &run).await;

    assert!(!step.lives(), "{detail}");
    assert!(!lab.out("fault").exists(), "the fault is active: {detail}");
    assert_eq!(detail["run"]["state"], run_state::ABORTED, "{detail}");
    let undone = std::fs::read_to_string(lab.out("undone")).expect("the rollback ran");
    assert_eq!(undone.lines().count(), 2, "{detail}");
}

/// The daemon gets SIGKILL in the rollback of its recovery. The next start
/// looks for that rollback step too.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_step_that_a_killed_recovery_left_is_found_by_the_next_start() {
    let lab = Lab::new(&[
        ("inject", "echo $$ > @OUT@/pid\nsleep 1\n"),
        (
            "undo",
            "[ -e @OUT@/first ] && exit 0\necho $$ > @OUT@/first\nexec sleep 300\n",
        ),
    ]);
    let daemon = Daemon::start(lab.path()).await;
    let run = lab.launch(&daemon).await;
    lab.line_of("pid").await;
    daemon.crash();
    // It does not serve before its recovery is over, which it never is.
    let recovering = Daemon::spawn(lab.path());
    let first = lab.process("first").await;
    recovering.crash();
    assert!(first.lives(), "the rollback step outlives the recovery");

    let daemon = Daemon::start(lab.path()).await;
    let detail = daemon.settled(&lab.operator, &run).await;

    assert_waits(&detail, "a rollback step still runs");
    assert!(!audit(&detail).contains(&"rollback_completed"), "{detail}");
    first.end();
    let path = format!("/api/runs/{run}/retry-rollback");
    let (status, answer) = daemon.post(&path, &lab.admin, &json!({})).await;
    assert_eq!((status, &answer["rollback"]), (200, &json!("completed")));
}

/// A claim that is a fifo holds nobody: not the end of a run, and not the
/// start of a daemon.
#[tokio::test(flavor = "multi_thread")]
async fn a_claim_that_is_a_fifo_holds_no_run_and_no_start() {
    let lab = Lab::new(&[
        (
            "inject",
            "mkdir -p $TUMULT_RUN_DIR/sessions\nmkfifo $TUMULT_RUN_DIR/sessions/3999999\n\
             echo $$ > @OUT@/pid\nsleep 1\n",
        ),
        UNDO,
    ]);
    let mut daemon = Daemon::start(lab.path()).await;
    // More runs than the queue has workers.
    for _ in 0..4 {
        let run = lab.launch(&daemon).await;
        daemon.settled(&lab.operator, &run).await;
    }
    std::fs::remove_file(lab.out("pid")).expect("the pid of the last run");
    let run = lab.launch(&daemon).await;
    lab.line_of("pid").await;
    daemon.crash();

    daemon = Daemon::start(lab.path()).await;
    let detail = daemon.settled(&lab.operator, &run).await;

    assert!(lab.out("undone").exists(), "{detail}");
}

/// A step claims a session of the same user that the run did not start. It
/// gets no signal, whatever the claim says, and the run can not say that
/// nothing is left.
#[tokio::test(flavor = "multi_thread")]
async fn a_forged_claim_signals_no_session_of_somebody_else() {
    for (crash, leader_gone) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("crash: {crash}, leader gone: {leader_gone}");
        let lab = Lab::new(&[
            (
                "inject",
                "mkdir -p $TUMULT_RUN_DIR/sessions\nread PID START < @OUT@/victim\n\
                 echo $START > $TUMULT_RUN_DIR/sessions/$PID\necho $$ > @OUT@/pid\nsleep 1\n",
            ),
            UNDO,
        ]);
        // A session of this test.
        let script = if leader_gone {
            "sleep 600 & echo $! > $0"
        } else {
            "echo $$ > $0; exec sleep 600"
        };
        let mut leader = std::process::Command::new("setsid")
            .args(["sh", "-c", script])
            .arg(lab.out("somebody"))
            .spawn()
            .expect("a session of this test");
        let somebody = lab.process("somebody").await;
        if leader_gone {
            leader.wait().expect("the leader ends");
        }
        let start = if leader_gone {
            "0".to_string()
        } else {
            let stat = std::fs::read_to_string(format!("/proc/{}/stat", somebody.0)).unwrap();
            let rest = stat.rsplit_once(')').unwrap().1;
            rest.split_whitespace().nth(19).unwrap().to_string()
        };
        std::fs::write(lab.out("victim"), format!("{} {start}\n", leader.id())).expect("the claim");

        let daemon = Daemon::start(lab.path()).await;
        let run = lab.launch(&daemon).await;
        lab.line_of("pid").await;
        let daemon = if crash {
            daemon.crash();
            Daemon::start(lab.path()).await
        } else {
            daemon
        };
        let detail = daemon.settled(&lab.operator, &run).await;
        // sleep: a process signalled by mistake ends a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;

        let lives = somebody.lives();
        somebody.end();
        let _ = leader.wait();
        assert!(lives, "a session of somebody else was ended ({what})");
        assert_waits(&detail, &what);
    }
}

/// How a run comes to its end.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Pass,
    Stop,
    Timeout,
}

/// A step leaves a session with no claim. The run waits, however it ends,
/// and its verdict is still there. Once the process is gone, a retry ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_a_claim_keeps_the_run_from_its_end() {
    for end in [End::Pass, End::Stop, End::Timeout] {
        let held = if end == End::Pass {
            "setsid sleep 300 >/dev/null 2>&1 </dev/null &\necho $! > @OUT@/left\n"
        } else {
            "setsid sleep 300 &\necho $! > @OUT@/left\n"
        };
        let lab = Lab::new(&[("inject", held), UNDO]);
        let daemon = Daemon::start(lab.path()).await;
        let more = if end == End::Timeout {
            "      timeout_s: 3.0\n"
        } else {
            ""
        };
        let run = lab.launch_with(&daemon, more).await;
        let left: Left = lab.process("left").await;
        if end == End::Stop {
            let path = format!("/api/runs/{run}/stop");
            let (status, answer) = daemon.post(&path, &lab.operator, &json!({})).await;
            assert_eq!(status, 200, "{answer}");
        }

        let detail = daemon.settled(&lab.operator, &run).await;

        assert!(left.lives(), "{end:?}: nothing proves the session");
        assert_waits(&detail, &format!("{end:?}"));
        let text = detail.to_string();
        assert!(!text.contains("tumult-run-"), "{end:?}: {text}");
        assert!(
            detail["run"]["experiment_id"].is_string(),
            "the verdict of the run is there: {detail}"
        );
        // A stop of a run that already ended is refused, with its state.
        let (status, answer) = daemon
            .post(&format!("/api/runs/{run}/stop"), &lab.operator, &json!({}))
            .await;
        assert_eq!(status, 409, "{answer}");
        assert_eq!(answer["state"], run_state::ROLLBACK_PENDING, "{answer}");

        left.end();
        let path = format!("/api/runs/{run}/retry-rollback");
        let (_, answer) = daemon.post(&path, &lab.admin, &json!({})).await;
        assert_eq!(answer["rollback"], "completed", "{end:?}: {answer}");
        let detail = daemon.settled(&lab.operator, &run).await;
        assert!(detail["run"]["experiment_id"].is_string(), "{detail}");
    }
}

/// A viewer reads the logs and the traces of the daemon. Neither names the
/// folder of a run, after a stop or a timeout of a script step.
#[tokio::test(flavor = "multi_thread")]
async fn a_viewer_reads_no_folder_of_a_run_in_the_logs_and_the_traces() {
    let lab = Lab::new(&[("inject", "echo $$ > @OUT@/pid\nsleep 60\n"), UNDO]);
    let daemon = Daemon::start(lab.path()).await;
    let run = lab.launch(&daemon).await;
    lab.line_of("pid").await;
    let path = format!("/api/runs/{run}/stop");
    daemon.post(&path, &lab.operator, &json!({})).await;
    daemon.settled(&lab.operator, &run).await;
    let run = lab.launch_with(&daemon, "      timeout_s: 1.0\n").await;
    daemon.settled(&lab.operator, &run).await;
    daemon.terminate();

    let daemon = Daemon::start(lab.path()).await;
    let logs = daemon.get("/api/logs?limit=1000", &lab.viewer).await;
    let traces = daemon.get("/api/traces?limit=200", &lab.viewer).await;

    assert!(logs.to_string().contains("script timed out"), "{logs}");
    let mut read = vec![logs.to_string(), traces.to_string()];
    let ids: std::collections::BTreeSet<String> = traces
        .to_string()
        .split('"')
        .filter(|word| word.len() == 32 && word.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_string)
        .collect();
    assert!(!ids.is_empty(), "{traces}");
    for id in ids {
        read.push(
            daemon
                .get(&format!("/api/traces/{id}"), &lab.viewer)
                .await
                .to_string(),
        );
    }
    assert!(
        read.iter().any(|text| text.contains("actions/inject.sh")),
        "the script is named without its folder"
    );
    for text in read {
        let at = text.find("tumult-run-");
        assert!(at.is_none(), "{}", &text[at.unwrap().saturating_sub(200)..]);
    }
}

/// Claims its session, then starts a program with an empty environment in
/// its place, as a program that writes its title over it.
const CLAIMED_AND_SILENT: &str = "setsid python3 -c 'import os\n\
     folder = os.environ[\"TUMULT_RUN_DIR\"] + \"/sessions\"\n\
     os.makedirs(folder, exist_ok=True)\n\
     start = open(\"/proc/self/stat\").read().rsplit(\")\", 1)[1].split()[19]\n\
     open(folder + \"/\" + str(os.getpid()), \"w\").write(start)\n\
     open(\"@OUT@/left\", \"w\").write(str(os.getpid()) + \"\\n\")\n\
     os.execve(\"/bin/sleep\", [\"sleep\", \"300\"], {})' >/dev/null 2>&1 </dev/null &\n\
     sleep 1\n";

/// The private folders of runs in the temp folder of the daemon.
fn kept_folders(lab: &Lab) -> Vec<String> {
    std::fs::read_dir(lab.path().join("tmp"))
        .expect("the temp folder of the daemon")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("tumult-run-plugins-"))
        .collect()
}

/// The claims of a run that waits outlive its executor: neither a retry nor
/// the next start takes a folder that is gone for "nothing is left".
#[tokio::test(flavor = "multi_thread")]
async fn a_claimed_session_that_shows_nothing_is_not_forgotten() {
    for restart in [false, true] {
        let lab = Lab::new(&[("inject", CLAIMED_AND_SILENT), UNDO]);
        let daemon = Daemon::start(lab.path()).await;
        let run = lab.launch(&daemon).await;
        let left = lab.process("left").await;
        let detail = daemon.settled(&lab.operator, &run).await;
        assert_waits(&detail, "it ends");
        // sleep: the executor of the run goes a moment after its last state.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(kept_folders(&lab).len(), 1, "its claims stay");

        let path = format!("/api/runs/{run}/retry-rollback");
        let daemon = if restart {
            daemon.crash();
            // A cleaner of the temp folder came by.
            for folder in kept_folders(&lab) {
                std::fs::remove_dir_all(lab.path().join("tmp").join(folder)).expect("it goes");
            }
            let daemon = Daemon::start(lab.path()).await;
            let detail = daemon.settled(&lab.operator, &run).await;
            assert!(left.lives(), "{detail}");
            assert_waits(&detail, "after a restart");
            daemon
        } else {
            daemon
        };
        let (status, answer) = daemon.post(&path, &lab.admin, &json!({})).await;

        assert_eq!(status, 200, "{answer}");
        assert!(left.lives(), "{answer}");
        // A person ends it, and the answer says that nobody could check.
        let said = answer["note"].as_str().unwrap_or_default();
        assert!(said.contains("nobody could check"), "{answer}");
        // sleep: so does the executor of the retry.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(kept_folders(&lab), Vec::<String>::new(), "the run is over");
    }
}

/// The run passed and looks at what it left. A stop that is accepted then
/// still gets its rollback.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_run_looks_at_what_it_left_undoes_the_fault() {
    let lab = Lab::new(&[
        (
            "inject",
            "touch @OUT@/fault\nsetsid sleep 4 >/dev/null 2>&1 </dev/null &\n\
             echo $! > @OUT@/left\n",
        ),
        UNDO,
    ]);
    let daemon = Daemon::start(lab.path()).await;
    let run = lab.launch(&daemon).await;
    let _left = lab.process("left").await;
    // sleep: the method ends, and the look of the run begins.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let path = format!("/api/runs/{run}/stop");
    let (status, answer) = daemon.post(&path, &lab.operator, &json!({})).await;
    let detail = daemon.settled(&lab.operator, &run).await;

    assert_eq!(status, 200, "{answer}: {detail}");
    assert!(!lab.out("fault").exists(), "the fault is active: {detail}");
    assert_eq!(detail["run"]["rollback_status"], "completed", "{detail}");
}

/// A cleaner takes the claims of a run that waits and leaves its folder.
/// Neither the next start nor a retry reads that as "nothing is left".
#[tokio::test(flavor = "multi_thread")]
async fn a_cleaner_that_takes_the_claims_only_does_not_end_the_run() {
    let lab = Lab::new(&[("inject", CLAIMED_AND_SILENT), UNDO]);
    let daemon = Daemon::start(lab.path()).await;
    let run = lab.launch(&daemon).await;
    let left = lab.process("left").await;
    let detail = daemon.settled(&lab.operator, &run).await;
    assert_waits(&detail, "it ends");
    daemon.crash();
    let claims = run_folders_of(&lab)
        .into_iter()
        .map(|part| part.join("sessions"));
    for claim in claims
        .filter_map(|sessions| std::fs::read_dir(sessions).ok())
        .flatten()
    {
        std::fs::remove_file(claim.expect("a claim").path()).expect("it goes");
    }

    let daemon = Daemon::start(lab.path()).await;
    let detail = daemon.settled(&lab.operator, &run).await;

    assert!(left.lives(), "{detail}");
    assert_waits(&detail, "after a restart");
}

/// The folders that the steps of the runs that wait had as `TUMULT_RUN_DIR`.
fn run_folders_of(lab: &Lab) -> Vec<std::path::PathBuf> {
    kept_folders(lab)
        .iter()
        .map(|folder| lab.path().join("tmp").join(folder))
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .map(|part| part.expect("a part").path().join("run"))
        .collect()
}

/// A step links a folder of somebody else into the folder of its run. The
/// reduction of a run that waits leaves it as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_out_of_the_folder_of_a_run_that_waits_empties_nothing() {
    let links = "mkdir -p @OUT@/data/run\ntouch @OUT@/data/file @OUT@/data/run/file\n\
         python3 -c 'import os; os.symlink(\"@OUT@/data\", \
         os.environ[\"TUMULT_RUN_DIR\"] + \"/../../work\")'\n";
    let inject = format!("{links}{CLAIMED_AND_SILENT}");
    let lab = Lab::new(&[("inject", &inject), UNDO]);
    let daemon = Daemon::start(lab.path()).await;
    let run = lab.launch(&daemon).await;
    let _left = lab.process("left").await;
    let detail = daemon.settled(&lab.operator, &run).await;
    assert_waits(&detail, "it ends");
    // The reduction removes the link itself, a moment after the last state.
    let folders = kept_folders(&lab);
    let link = lab.path().join("tmp").join(&folders[0]).join("work");
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while std::fs::symlink_metadata(&link).is_ok() {
        assert!(std::time::Instant::now() < deadline, "the link stays");
        // sleep: poll interval of a bounded wait for the end of the clean-up.
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    for file in ["data/file", "data/run/file"] {
        assert!(lab.out(file).exists(), "{file} is gone: {detail}");
    }
}
