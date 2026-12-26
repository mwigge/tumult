//! A service that traces a run claims its k6 or its oha while it runs, as a
//! bundled script claims its session. A run that ends in any way ends the
//! load once and leaves no claim. The load tools are stand-ins.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{
    run_experiment, ActivityExecutor, ActivityOutcome, RunConfig, SamplingConfig,
};
use tumult_core::tool_policy::{LoadPlaces, Seat, ToolPolicy};
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, Guard, LoadConfig, LoadTool, Tolerance,
};
use tumult_test_utils::EnvGuard;

/// How a run comes to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Normal,
    Stop,
    Halt,
}

/// The fields of `/proc/<pid>/stat` after the name, for a process that is no
/// zombie.
fn stat(pid: u32) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<String> = text
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .map(str::to_string)
        .collect();
    (fields[0] != "Z").then_some(fields)
}

/// Read `path` once a line is in it, within 10 s.
fn once_written(path: &Path) -> String {
    let begun = Instant::now();
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.ends_with('\n') {
            return text;
        }
        assert!(
            begun.elapsed() < Duration::from_secs(10),
            "no {}",
            path.display()
        );
        // sleep: the stand-in writes in the background.
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// An executor of a service: it has a folder for the claim of the load, and
/// its one step looks at the claim while the load runs.
struct Service {
    dir: PathBuf,
    end: End,
    stop: CancellationToken,
    looked: AtomicBool,
    seen: Mutex<Vec<String>>,
}

impl Service {
    fn claims(&self) -> PathBuf {
        self.dir.join("load/run/sessions")
    }

    /// The load leads its own session, and its claim names its pid and the
    /// time it started. The environment names the folder of the run.
    fn look(&self) {
        let pid: u32 = once_written(&self.dir.join("leader"))
            .trim()
            .parse()
            .unwrap();
        once_written(&self.dir.join("child"));
        let fields = stat(pid).expect("the load runs");
        assert_eq!(fields[3], pid.to_string(), "the leader of its session");
        let claim = once_written(&self.claims().join(pid.to_string()));
        assert_eq!(claim.trim(), fields[19], "the start time");
        let environment = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
        let named = format!("TUMULT_RUN_DIR={}", self.dir.join("load/run").display());
        assert!(
            environment
                .split(|byte| *byte == 0)
                .any(|entry| entry == named.as_bytes()),
            "a load that is not claimed yet is found by its environment"
        );
        self.looked.store(true, Ordering::SeqCst);
    }
}

impl ActivityExecutor for Service {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.seen.lock().unwrap().push(activity.name.clone());
        let mut output = "ok";
        match activity.name.as_str() {
            "fault" => {
                self.look();
                if self.end == End::Stop {
                    self.stop.cancel();
                }
            }
            "guard-probe" if self.end == End::Halt && self.looked.load(Ordering::SeqCst) => {
                output = "UNSAFE";
            }
            _ => {}
        }
        ActivityOutcome {
            success: true,
            output: Some(output.into()),
            error: None,
            duration_ms: 1,
        }
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        let outcome = self.execute(activity);
        let begun = Instant::now();
        while self.end == End::Halt
            && !stop.is_cancelled()
            && begun.elapsed() < Duration::from_secs(20)
        {
            // sleep: the step waits for the halt of its guard.
            std::thread::sleep(Duration::from_millis(10));
        }
        outcome
    }

    fn load_claims(&self) -> Result<Option<PathBuf>, String> {
        std::fs::create_dir_all(self.claims()).map_err(|error| error.to_string())?;
        Ok(Some(self.claims()))
    }

    fn load_places(&self) -> LoadPlaces {
        LoadPlaces {
            bundled: vec![self.dir.clone()],
            ..LoadPlaces::default()
        }
    }
}

fn step(name: &str, activity_type: ActivityType) -> Activity {
    Activity {
        name: name.into(),
        activity_type,
        ..Activity::default()
    }
}

fn experiment(tool: LoadTool, end: End) -> Experiment {
    let script = match tool {
        LoadTool::K6 => "load.js",
        _ => "http://127.0.0.1:9/",
    };
    let mut probe = step("guard-probe", ActivityType::Probe);
    probe.tolerance = Some(Tolerance::Regex {
        pattern: "^ok$".into(),
    });
    let guards = if end == End::Halt {
        vec![Guard {
            name: "safety".into(),
            probe,
            min_breaches: 1,
            back_within_s: None,
        }]
    } else {
        Vec::new()
    };
    Experiment {
        title: "claimed".into(),
        load: Some(LoadConfig {
            tool,
            script: script.into(),
            vus: Some(1),
            duration_s: Some(1.0),
            thresholds: std::collections::HashMap::new(),
            profile: None,
            max_rps: None,
        }),
        method: vec![step("fault", ActivityType::Action)],
        rollbacks: vec![step("undo", ActivityType::Action)],
        guards,
        ..Experiment::default()
    }
}

#[test]
fn a_run_that_ends_in_any_way_ends_its_claimed_load_once_and_leaves_no_claim() {
    let mut env = EnvGuard::lock();
    for (tool, setting) in [
        (LoadTool::K6, "TUMULT_K6_BINARY"),
        (LoadTool::Oha, "TUMULT_OHA_BINARY"),
    ] {
        for end in [End::Normal, End::Stop, End::Halt] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("load.js"), "").unwrap();
            // A wrapper, as an operator can name one: the load is its child.
            let life = if end == End::Normal { "1" } else { "600" };
            let at = dir.path().display();
            let binary = tumult_test_utils::fake_bin(
                dir.path(),
                "load-tool",
                &format!(
                    "[ \"$1\" = --version ] && exit 0\necho start >> {at}/starts\nsleep {life} &\n\
                     echo $! > {at}/child\necho $$ > {at}/leader\nwait"
                ),
            );
            env.set(setting, binary);
            let stop = CancellationToken::new();
            let service = Arc::new(Service {
                dir: dir.path().to_path_buf(),
                end,
                stop: stop.clone(),
                looked: AtomicBool::new(false),
                seen: Mutex::new(Vec::new()),
            });
            let executor: Arc<dyn ActivityExecutor> = service.clone();
            let config = RunConfig {
                cancellation_token: Some(stop),
                ..RunConfig::new(Arc::new(ToolPolicy::without_file().on_seat(Seat::Cli)))
            };

            let ran = experiment(tool.clone(), end);
            assert!(SamplingConfig::for_experiment(&ran).is_ok());
            let journal =
                run_experiment(&ran, &executor, &Arc::new(ControlRegistry::new()), &config)
                    .unwrap_or_else(|error| panic!("{tool} {end:?}: {error}"));

            match end {
                End::Normal => {}
                End::Stop => assert_eq!(journal.status, ExperimentStatus::Interrupted),
                End::Halt => assert_eq!(journal.status, ExperimentStatus::Halted),
            }
            let what = format!("{tool} {end:?}");
            assert!(service.looked.load(Ordering::SeqCst), "{what}");
            assert_eq!(
                std::fs::read_to_string(dir.path().join("starts")).unwrap(),
                "start\n",
                "{what}"
            );
            for name in ["leader", "child"] {
                let pid = once_written(&dir.path().join(name)).trim().parse().unwrap();
                let begun = Instant::now();
                while stat(pid).is_some() && begun.elapsed() < Duration::from_secs(2) {
                    // sleep: a killed process is gone a moment later.
                    std::thread::sleep(Duration::from_millis(10));
                }
                let left = stat(pid).is_some();
                if left {
                    // SAFETY: a stand-in this test started, by its pid.
                    unsafe { libc::kill(i32::try_from(pid).unwrap(), libc::SIGKILL) };
                }
                assert!(!left, "{what}: the {name} still runs");
            }
            assert_eq!(
                std::fs::read_dir(service.claims()).unwrap().count(),
                0,
                "{what}: a claim is left"
            );
            if end != End::Normal {
                let seen = service.seen.lock().unwrap();
                assert_eq!(seen.last().map(String::as_str), Some("undo"), "{what}");
            }
        }
    }
}

/// A load whose claim can not be written does not run on with nobody to
/// know: the run fails before its method, and the load is ended.
#[test]
fn a_load_that_can_not_be_claimed_is_ended_and_does_not_start_the_run() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("load.js"), "").unwrap();
    let at = dir.path().display();
    let binary = tumult_test_utils::fake_bin(
        dir.path(),
        "load-tool",
        &format!("echo $$ > {at}/leader\nexec sleep 600"),
    );
    env.set("TUMULT_K6_BINARY", binary);
    let service = Arc::new(Unclaimable(dir.path().to_path_buf()));
    let executor: Arc<dyn ActivityExecutor> = service;

    let ended = run_experiment(
        &experiment(LoadTool::K6, End::Normal),
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
    );

    let error = ended.expect_err("the load did not start").to_string();
    assert!(error.contains("could not be claimed"), "{error}");
    assert!(!error.contains(&at.to_string()), "{error}");
    let leader = std::fs::read_to_string(dir.path().join("leader")).unwrap_or_default();
    if let Ok(pid) = leader.trim().parse() {
        assert!(stat(pid).is_none(), "the load still runs");
    }
}

/// A service whose folder for claims is not there.
struct Unclaimable(PathBuf);

impl ActivityExecutor for Unclaimable {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        panic!("{} ran", activity.name);
    }

    fn load_claims(&self) -> Result<Option<PathBuf>, String> {
        Ok(Some(self.0.join("gone/run/sessions")))
    }

    fn load_places(&self) -> LoadPlaces {
        LoadPlaces {
            bundled: vec![self.0.clone()],
            ..LoadPlaces::default()
        }
    }
}

/// An executor that no service traces: the load starts as before, and
/// nothing is claimed.
#[test]
fn an_executor_that_says_nothing_of_a_claim_has_none() {
    struct Plain;
    impl ActivityExecutor for Plain {
        fn execute(&self, activity: &Activity) -> ActivityOutcome {
            panic!("{} ran", activity.name);
        }
    }

    assert_eq!(Plain.load_claims(), Ok(None));
    assert_eq!(Plain.traces(), Ok(None));
}
