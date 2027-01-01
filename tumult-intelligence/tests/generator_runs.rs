//! Every kind of draft, run to its end by the real engine against a stand-in
//! for its target: one that goes down with the fault and comes back with the
//! undo, and one that never comes back. The stand-in lets in only the user
//! that the registered steps name, as the server does.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tumult_core::controls::ControlRegistry;
use tumult_core::engine::parse_experiment;
use tumult_core::execution::RollbackStrategy;
use tumult_core::runner::{
    run_experiment_with_sampling, ActivityExecutor, ActivityOutcome, RunConfig, SamplingConfig,
};
use tumult_core::types::{
    Activity, ActivityStatus, Experiment, ExperimentStatus, HaltRecord, Journal, Provider,
};
use tumult_intelligence::agent_policy::MAX_PLANNED_OUTAGE_S;
use tumult_intelligence::generator::{
    generate, target_of_definition, Candidate, FitTable, Knowledge, Property, Target,
};

/// How long a second of a draft takes in a test, in seconds.
#[derive(Clone, Copy)]
struct Second(f64);

impl Second {
    fn times(self, of_the_draft: f64) -> Duration {
        Duration::from_secs_f64(of_the_draft * self.0)
    }
}

/// The second of the first try of a run, and of each next one until it ends as
/// it should. The times of a draft are the same shares of each other at every
/// length, so a wrong rule or draft fails each try. How much later than asked
/// a busy machine wakes a thread does not grow with the second. macOS was some
/// 0.3 s late: six seconds of a draft in the first try, and a small part of
/// one in the last.
const SECONDS: [Second; 4] = [Second(0.05), Second(0.2), Second(0.8), Second(2.0)];

/// The journal of `run`, tried with each of [`SECONDS`] until it is `wanted`.
fn tried(wanted: impl Fn(Second, &Journal) -> bool, run: impl Fn(Second) -> Journal) -> Journal {
    let [first, longer @ ..] = SECONDS;
    let (mut second, mut journal) = (first, run(first));
    for next in longer {
        if wanted(second, &journal) {
            break;
        }
        (second, journal) = (next, run(next));
    }
    journal
}

fn completed(_: Second, journal: &Journal) -> bool {
    journal.status == ExperimentStatus::Completed
}

/// What the target does now.
#[derive(Clone, Copy, PartialEq)]
enum Now {
    Up,
    /// It refuses every probe until an undo.
    Down,
    /// It answers no probe until then.
    Hangs(Instant),
}

/// A target and the tools that reach it.
struct StandIn {
    second: Second,
    now: Mutex<Now>,
    comes_back: bool,
    /// The arguments that let a step in, such as the user of the server: a
    /// step of a tool that takes one has to give this value.
    lets_in: BTreeMap<String, String>,
}

/// The plugin and the function of a step, its arguments as text and its time
/// limit.
fn call_of(activity: &Activity) -> (String, String, BTreeMap<String, String>, f64) {
    let (plugin, function, arguments, timeout_s) = match &activity.provider {
        Provider::Script {
            plugin,
            function,
            arguments,
            timeout_s,
        } => (plugin, function, arguments, timeout_s.unwrap_or(60.0)),
        Provider::Native {
            plugin,
            function,
            arguments,
        } => (plugin, function, arguments, 10.0),
        Provider::Process { .. } => panic!("a draft holds no process"),
    };
    let text = arguments.iter().map(|(name, value)| {
        let value = value.as_str().map_or(value.to_string(), str::to_string);
        (name.clone(), value)
    });
    (plugin.clone(), function.clone(), text.collect(), timeout_s)
}

/// What each probe answers of a healthy target.
fn healthy(function: &str) -> &'static str {
    match function {
        "container-status" => "running",
        "container-running" => "true",
        "ready" => "accepting connections",
        "redis-ping" => "PONG",
        "check" => "{\"status\":200}",
        "all_pods_ready" => "{\"total\":2,\"ready\":2}",
        _ => "1",
    }
}

fn answered(success: bool, said: &str) -> ActivityOutcome {
    ActivityOutcome {
        success,
        output: success.then(|| said.to_string()),
        error: (!success).then(|| said.to_string()),
        duration_ms: 1,
    }
}

impl StandIn {
    fn hangs_for(&self, of_the_draft: f64) {
        let for_ever = Duration::from_secs(3_600);
        let length = if self.comes_back {
            self.second.times(of_the_draft)
        } else {
            for_ever
        };
        *self.now.lock().unwrap() = Now::Hangs(Instant::now() + length);
    }

    fn probe(&self, function: &str, timeout_s: f64) -> ActivityOutcome {
        let now = *self.now.lock().unwrap();
        match now {
            Now::Up => answered(true, healthy(function)),
            Now::Down => answered(false, "refused"),
            Now::Hangs(until) => {
                let left = until.saturating_duration_since(Instant::now());
                let waits = self.second.times(timeout_s);
                // sleep: the target hangs, and the probe waits for it
                std::thread::sleep(left.min(waits));
                answered(left < waits, healthy(function))
            }
        }
    }
}

impl ActivityExecutor for StandIn {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let (plugin, function, arguments, timeout_s) = call_of(activity);
        let undoes = matches!(function.as_str(), "start-container" | "unpause-container");
        let takes = |name: &str| arguments.contains_key(name);
        for (name, value) in &self.lets_in {
            let of_the_server = match name.as_str() {
                "pg_user" => plugin == "tumult-db-postgres",
                "mysql_user" => plugin == "tumult-db-mysql",
                other => panic!("the tool of {other}"),
            };
            if of_the_server && arguments.get(name) != Some(value) {
                return answered(false, &format!("{name} is not {value}: {arguments:?}"));
            }
        }
        let duration = || {
            arguments
                .get("duration")
                .and_then(|d| d.parse::<f64>().ok())
        };
        match function.as_str() {
            "pause-container" | "kill-container" => {
                *self.now.lock().unwrap() = Now::Down;
                answered(true, "done")
            }
            _ if undoes => {
                assert!(takes("container_id"), "{arguments:?}");
                if self.comes_back {
                    *self.now.lock().unwrap() = Now::Up;
                }
                answered(true, "done")
            }
            "simulate-hang" => {
                self.hangs_for(duration().unwrap_or(5.0));
                answered(true, "done")
            }
            "block-clients" => {
                self.hangs_for(duration().unwrap_or(5_000.0) / 1_000.0);
                answered(true, "done")
            }
            "kill-connections"
            | "inject-latency"
            | "exhaust-connections"
            | "lock-table"
            | "pod_network_latency"
            | "pod_stress" => answered(true, "done"),
            _ => self.probe(&function, timeout_s),
        }
    }
}

/// Run `draft` against `target`, until it completes: see [`tried`].
fn run(draft: &str, target: &StandIn) -> Journal {
    tried(completed, |second| run_once(draft, target, second))
}

/// Run `draft` against a target as `target` is before any run.
fn run_once(draft: &str, target: &StandIn, second: Second) -> Journal {
    let target = StandIn {
        second,
        ..up(target.comes_back, &target.lets_in)
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(target);
    run_on(draft, &executor, second)
}

/// Run `draft`, each second of it as long as `second`.
fn run_on(draft: &str, executor: &Arc<dyn ActivityExecutor>, second: Second) -> Journal {
    let mut experiment = parse_experiment(draft).expect("a draft parses");
    for step in experiment
        .method
        .iter_mut()
        .chain(&mut experiment.rollbacks)
    {
        step.pause_after_s = step.pause_after_s.map(|pause| pause * second.0);
    }
    for guard in &mut experiment.guards {
        guard.back_within_s = guard.back_within_s.map(|limit| limit * second.0);
    }
    let sampling = SamplingConfig {
        interval: second.times(1.0),
        recovery_timeout: second.times(30.0),
        recovery_interval: second.times(1.0),
        ..SamplingConfig::default()
    };
    let config = RunConfig {
        rollback_strategy: RollbackStrategy::OnDeviation,
        ..RunConfig::without_policy_file()
    };
    let controls = Arc::new(ControlRegistry::new());
    run_experiment_with_sampling(&experiment, executor, &controls, &config, &sampling)
        .expect("the run starts")
}

fn up(comes_back: bool, lets_in: &BTreeMap<String, String>) -> StandIn {
    StandIn {
        second: SECONDS[0],
        now: Mutex::new(Now::Up),
        comes_back,
        lets_in: lets_in.clone(),
    }
}

/// The candidates of `targets`, whatever ran before.
fn candidates(targets: &[Target]) -> Vec<Candidate> {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let knowledge = Knowledge::default();
    generate(targets, &table, &knowledge, &plugins, usize::MAX).candidates
}

/// A workload of Kubernetes, and a database of each kind, reached by its host
/// and by its container.
fn databases() -> Vec<Target> {
    let mut shop = Target::new("ext:shop", "shop", "ext")
        .with(Property::Namespace, "web", "a test")
        .with(Property::Selector, "app=shop", "a test");
    shop.technology = Some("kubernetes".into());
    shop.environment = Some("staging".into());
    let mut targets = vec![shop];
    for technology in ["postgresql", "mysql", "redis"] {
        for by_host in [true, false] {
            let label = format!("{technology}-{by_host}");
            let mut target = Target::new(format!("ext:{label}"), &label, "ext")
                .with(Property::Database, "orders", "a test")
                .with(Property::Table, "lines", "a test");
            target = if by_host {
                target.with(Property::Host, "db.shop", "a test")
            } else {
                target.with(Property::Container, "db-1", "a test")
            };
            target.technology = Some(technology.into());
            target.environment = Some("staging".into());
            targets.push(target);
        }
    }
    targets
}

/// The faults that take the target down for a while, by design.
const TAKES_DOWN: [&str; 4] = [
    "tumult-containers::kill-container",
    "tumult-containers::pause-container",
    "tumult-db-redis::block-clients",
    "tumult-db-redis::simulate-hang",
];

/// One candidate of each fault, or load, of [`databases`].
fn one_of_each() -> BTreeMap<String, Candidate> {
    let mut each = BTreeMap::new();
    for candidate in candidates(&databases()) {
        each.entry(candidate.function.clone()).or_insert(candidate);
    }
    let faults: BTreeSet<String> = FitTable::bundled()
        .unwrap()
        .entries
        .iter()
        .filter(|entry| entry.ending.is_some())
        .map(tumult_intelligence::generator::FitEntry::id)
        .collect();
    let offered: BTreeSet<String> = each.keys().cloned().collect();
    assert_eq!(offered, faults, "a draft of each fault the table offers");
    each
}

#[test]
fn a_draft_passes_on_a_target_that_comes_back() {
    let failed_looks = |journal: &Journal| {
        let during = journal.during_result.as_ref();
        during.is_some_and(|during| during.probes.iter().any(|probe| probe.breach_count > 0))
    };
    for (function, candidate) in one_of_each() {
        let takes_it_down = function.contains("container");
        let as_wanted = |second, journal: &Journal| {
            completed(second, journal) && (failed_looks(journal) || !takes_it_down)
        };
        let journal = tried(as_wanted, |second| {
            run_once(&candidate.draft, &up(true, &BTreeMap::new()), second)
        });
        assert_eq!(
            journal.status,
            ExperimentStatus::Completed,
            "{function}: {:?}\n{}",
            journal.halt,
            candidate.draft
        );
        assert!(journal.rollback_results.is_empty(), "{function}");
        let down = TAKES_DOWN.contains(&function.as_str());
        let failed_looks = failed_looks(&journal);
        if takes_it_down {
            assert!(failed_looks, "{function} took the target down");
        }
        assert!(down || !failed_looks, "{function}");
    }
}

#[test]
fn a_target_that_does_not_come_back_halts_the_run_and_is_undone_once_more() {
    let each = one_of_each();
    for function in TAKES_DOWN {
        let candidate = &each[function];
        // One try: nothing that comes late makes this target come back.
        let target = up(false, &BTreeMap::new());
        let journal = run_once(&candidate.draft, &target, SECONDS[0]);
        assert_eq!(
            journal.status,
            ExperimentStatus::Halted,
            "{function}: {:?}\n{}",
            journal.analysis,
            candidate.draft
        );
        assert_eq!(
            journal.rollback_results.len(),
            usize::from(candidate.rollback.is_some()),
            "{function}"
        );
        for result in &journal.rollback_results {
            assert_eq!(result.status, ActivityStatus::Succeeded, "{function}");
        }
    }
}

/// The longest hang that a caller may ask for is planned too.
#[test]
fn a_fault_that_a_caller_makes_longer_gets_the_guard_and_the_time_for_it() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let each = one_of_each();
    for (function, value) in [
        ("tumult-db-redis::simulate-hang", "20"),
        ("tumult-db-redis::block-clients", "20000"),
    ] {
        let values = BTreeMap::from([("duration".to_string(), value.to_string())]);
        let made = tumult_intelligence::generator::draft_of(
            &each[function].id,
            &values,
            &databases(),
            &table,
            &Knowledge::default(),
            &plugins,
        )
        .expect("a draft");
        let guard = &parse_experiment(&made.draft).unwrap().guards[0];
        assert_eq!(
            guard.back_within_s,
            Some(MAX_PLANNED_OUTAGE_S),
            "{function}"
        );
        let journal = run(&made.draft, &up(true, &BTreeMap::new()));
        assert_eq!(journal.status, ExperimentStatus::Completed, "{function}");
    }
}

/// A claim of a draft holds while its target is down.
#[test]
fn a_draft_says_that_the_target_comes_back_or_that_it_stays_healthy() {
    for (function, candidate) in one_of_each() {
        let experiment = parse_experiment(&candidate.draft).unwrap();
        let described = experiment.description.clone().unwrap_or_default();
        assert_eq!(described, candidate.proves.hypothesis);
        let down = TAKES_DOWN.contains(&function.as_str());
        assert_eq!(
            described.contains("again within "),
            down,
            "{function}: {described}"
        );
        assert_eq!(described.contains("stays healthy"), !down, "{described}");
        let guard = &experiment.guards[0];
        assert_eq!(guard.back_within_s.is_some(), down, "{function}");
        assert_eq!(guard.min_breaches, 2, "{function}");
        // The guard can halt the run: its looks fit in the method.
        let method: f64 = experiment
            .method
            .iter()
            .filter_map(|s| s.pause_after_s)
            .sum();
        assert!(method > guard.back_within_s.unwrap_or(2.0), "{function}");
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The shipped experiments, by file.
fn shipped() -> Vec<(String, Experiment)> {
    let mut found = Vec::new();
    for dir in ["examples", "demo/experiments", "demo/kronika/experiments"] {
        for file in std::fs::read_dir(root().join(dir)).expect("the folder reads") {
            let path = file.expect("an entry").path();
            if path.extension().is_some_and(|e| e == "toon") {
                let text = std::fs::read_to_string(&path).expect("the file reads");
                let experiment = parse_experiment(&text).expect("a shipped file parses");
                found.push((path.display().to_string(), experiment));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(found.len() > 40);
    found
}

/// The arguments of the tools of `experiment` that name a user, with the one
/// value each has.
fn users_of(experiment: &Experiment) -> BTreeMap<String, String> {
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|h| &h.probes);
    experiment
        .method
        .iter()
        .chain(probes)
        .filter(|step| !matches!(step.provider, Provider::Process { .. }))
        .flat_map(|step| call_of(step).2)
        .filter(|(name, _)| name.ends_with("_user"))
        .collect()
}

/// Each candidate of each shipped file runs to its end as the user that the
/// file names, and holds no password: only the name of a declared secret.
#[test]
fn each_candidate_of_the_shipped_files_reaches_its_target_as_the_file_does() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let mut ran = BTreeSet::new();
    for (file, experiment) in shipped() {
        let target = target_of_definition(&file, &experiment, &table, &plugins, "the file");
        let Some(mut target) = target else {
            continue;
        };
        target.environment.get_or_insert_with(|| "staging".into());
        let users = users_of(&experiment);
        let candidates = candidates(&[target]);
        // Side by side: most of a run is waiting.
        std::thread::scope(|threads| {
            for candidate in &candidates {
                threads.spawn(|| {
                    // The name of a secret, and never a value.
                    let of_one = |line: &&str| line.contains("password");
                    for line in candidate.draft.lines().filter(of_one) {
                        let is_a_name = line.trim() == "password:" || line.contains("${secrets.");
                        assert!(is_a_name, "{file}: {line}");
                    }
                    let journal = run(&candidate.draft, &up(true, &users));
                    let before = journal.steady_state_before.iter();
                    let said: Vec<_> = before
                        .flat_map(|state| &state.probe_results)
                        .chain(&journal.method_results)
                        .filter_map(|result| result.error.as_ref())
                        .collect();
                    let (function, draft) = (&candidate.function, &candidate.draft);
                    assert_eq!(
                        journal.status,
                        ExperimentStatus::Completed,
                        "{file}: {function}: {said:?}\n{draft}"
                    );
                });
            }
        });
        let name = file.rsplit('/').next().unwrap().to_string();
        ran.extend(candidates.into_iter().map(|c| (name.clone(), c.function)));
    }
    let offered = |file: &str| -> Vec<&str> {
        let of_it = ran.iter().filter(|(name, _)| name == file);
        of_it.map(|(_, function)| function.as_str()).collect()
    };
    let containers = [
        "tumult-containers::kill-container",
        "tumult-containers::pause-container",
    ];
    let mut of_postgres = containers.to_vec();
    of_postgres.push("tumult-db-postgres::kill-connections");
    assert_eq!(offered("demo-container.toon"), of_postgres);
    // It also logs in from outside, with the password of a declared secret.
    let from_outside = [
        "tumult-db-postgres::exhaust-connections",
        "tumult-db-postgres::inject-latency",
    ];
    of_postgres.splice(2..2, from_outside);
    assert_eq!(offered("demo-postgres.toon"), of_postgres);
    assert_eq!(offered("demo-process.toon"), containers);
    // Its tools get in with a password that is written out.
    assert_eq!(offered("mysql-chaos.toon"), containers);
}

/// The steady state of a fault that logs in logs in too, as the same user.
#[test]
fn the_check_of_a_database_logs_in_as_the_user_of_the_fault() {
    let mut target = Target::new("def:orders", "orders", "ext")
        .with(Property::Container, "db-1", "a test")
        .with(Property::Database, "orders", "a test");
    target.technology = Some("postgresql".into());
    target.environment = Some("staging".into());
    let user = tumult_intelligence::generator::Known {
        value: "demo".into(),
        source: "the registered definition orders".into(),
    };
    target.reached_with.insert("pg_user".into(), user);
    let users = BTreeMap::from([("pg_user".to_string(), "demo".to_string())]);
    for candidate in candidates(&[target]) {
        assert_eq!(
            candidate.probe.function, "tumult-db-postgres::query-scalar",
            "it runs a query, which pg_isready does not"
        );
        let draft = parse_experiment(&candidate.draft).unwrap();
        let checks = draft.steady_state_hypothesis.iter().flat_map(|h| &h.probes);
        for probe in checks.chain(draft.guards.iter().map(|guard| &guard.probe)) {
            assert_eq!(call_of(probe).2["pg_user"], "demo", "{}", candidate.draft);
        }
        // With another user no step of the draft runs, and nothing is hurt.
        let other = BTreeMap::from([("pg_user".to_string(), "root".to_string())]);
        assert_eq!(
            run_once(&candidate.draft, &up(true, &other), SECONDS[0]).status,
            ExperimentStatus::Aborted
        );
        assert_eq!(
            run(&candidate.draft, &up(true, &users)).status,
            ExperimentStatus::Completed
        );
    }
}

/// A target that is back `back_s` seconds after its fault, whatever the undo
/// does, and whose probe takes `look_s` seconds. `None`: the fault says it is
/// done and does nothing, as `DEBUG SLEEP` on a server that refuses it.
struct Slow {
    second: Second,
    down_at: Mutex<Option<Instant>>,
    back_s: Option<f64>,
    look_s: f64,
}

impl ActivityExecutor for Slow {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let (_, function, _, _) = call_of(activity);
        if activity.activity_type == tumult_core::types::ActivityType::Action {
            let faults = TAKES_DOWN
                .iter()
                .any(|f| f.ends_with(&format!("::{function}")));
            if faults && self.back_s.is_some() {
                *self.down_at.lock().unwrap() = Some(Instant::now());
            }
            return answered(true, "done");
        }
        let down_at = *self.down_at.lock().unwrap();
        let down = down_at
            .zip(self.back_s)
            .is_some_and(|(at, back_s)| at.elapsed() < self.second.times(back_s));
        // sleep: the time that one look takes
        std::thread::sleep(self.second.times(self.look_s));
        if down {
            answered(false, "starting")
        } else {
            answered(true, healthy(&function))
        }
    }
}

fn run_slow(draft: &str, back_s: Option<f64>, look_s: f64, second: Second) -> Journal {
    let target = Slow {
        second,
        down_at: Mutex::new(None),
        back_s,
        look_s,
    };
    let executor: Arc<dyn ActivityExecutor> = Arc::new(target);
    run_on(draft, &executor, second)
}

/// A fault that did nothing shows nothing: the run does not pass, and says
/// that no look saw the target down.
#[test]
fn an_outage_that_no_look_saw_does_not_pass() {
    let each = one_of_each();
    for function in TAKES_DOWN {
        let journal = run_slow(&each[function].draft, None, 0.05, SECONDS[0]);
        assert_eq!(journal.status, ExperimentStatus::Failed, "{function}");
        let fault = &journal.method_results[0];
        assert_eq!(fault.status, ActivityStatus::Failed, "{function}");
        let said = fault.error.clone().unwrap_or_default();
        assert!(said.contains("not seen"), "{function}: {said}");
        assert!(said.contains("shows nothing"), "{function}: {said}");
    }
}

/// The time in the text is the limit, however long one look takes.
#[test]
fn a_target_that_is_back_later_than_the_draft_says_halts_the_run() {
    let each = one_of_each();
    let kill = &each["tumult-containers::kill-container"];
    let limit = "again within 10 seconds";
    assert!(kill.proves.hypothesis.contains(limit), "{}", kill.draft);
    std::thread::scope(|threads| {
        for look_s in [0.05, 0.3, 0.7, 1.0, 2.5] {
            for (back_s, status) in [
                (4.0, ExperimentStatus::Completed),
                (11.0, ExperimentStatus::Halted),
                (14.0, ExperimentStatus::Halted),
                (30.0, ExperimentStatus::Halted),
            ] {
                threads.spawn(move || {
                    let limit_s = |Second(length)| 10.0 * length;
                    let in_time = |second, halt: &HaltRecord| {
                        #[allow(clippy::cast_precision_loss)] // some milliseconds
                        let halted = halt.time_to_halt_ms as f64;
                        halted < limit_s(second) * 1_600.0 + 60.0
                    };
                    let as_wanted = |second, journal: &Journal| {
                        let halt = journal.halt.as_ref();
                        journal.status == status && halt.is_none_or(|halt| in_time(second, halt))
                    };
                    let last = Cell::new(SECONDS[0]);
                    let journal = tried(as_wanted, |second| {
                        last.set(second);
                        run_slow(&kill.draft, Some(back_s), look_s, second)
                    });
                    assert_eq!(
                        journal.status, status,
                        "a look of {look_s} s, back after {back_s} s: {:?}",
                        journal.halt
                    );
                    if let Some(halt) = journal.halt {
                        let limit = format!("back within {} s", limit_s(last.get()));
                        assert!(halt.safe_condition.contains(&limit), "{halt:?}");
                        assert!(in_time(last.get(), &halt), "{look_s}: {halt:?}");
                    }
                });
            }
        }
    });
}

/// A server that hangs: a look waits for the end of the hang or for its own
/// limit, and the step that makes it returns after a second.
struct Hanging {
    second: Second,
    until: Mutex<Option<Instant>>,
    hang_s: f64,
}

impl ActivityExecutor for Hanging {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let (_, _, _, timeout_s) = call_of(activity);
        if activity.activity_type == tumult_core::types::ActivityType::Action {
            *self.until.lock().unwrap() = Some(Instant::now() + self.second.times(self.hang_s));
            // sleep: the step waits for a refusal
            std::thread::sleep(self.second.times(1.0));
            return answered(true, "done");
        }
        let until = *self.until.lock().unwrap();
        let left = until.map_or(Duration::ZERO, |until| {
            until.saturating_duration_since(Instant::now())
        });
        let limit = self.second.times(timeout_s);
        // sleep: the target hangs, and the probe waits for it
        std::thread::sleep(left.min(limit));
        answered(left < limit, "PONG")
    }
}

/// The shortest hang that a caller may ask for is one that a look sees.
#[test]
fn the_shortest_hang_that_a_draft_takes_is_seen() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let each = one_of_each();
    std::thread::scope(|threads| {
        for function in [
            "tumult-db-redis::simulate-hang",
            "tumult-db-redis::block-clients",
        ] {
            let candidate = &each[function];
            let (table, plugins) = (&table, &plugins);
            let least = candidate.may_set[0].min.unwrap();
            let in_a_second = if function.ends_with("clients") {
                1_000
            } else {
                1
            };
            let made = move |length: i64| {
                let values = BTreeMap::from([("duration".to_string(), length.to_string())]);
                let (targets, knowledge) = (databases(), Knowledge::default());
                let id = &candidate.id;
                tumult_intelligence::generator::draft_of(
                    id, &values, &targets, table, &knowledge, plugins,
                )
            };
            assert!(made(least - 1).is_err(), "{function}");
            #[allow(clippy::cast_precision_loss)] // some seconds
            let hang_s = least as f64 / f64::from(in_a_second);
            for _ in 0..4 {
                threads.spawn(move || {
                    let draft = made(least).unwrap().draft;
                    let journal = tried(completed, |second| {
                        let target = Hanging {
                            second,
                            until: Mutex::new(None),
                            hang_s,
                        };
                        let executor: Arc<dyn ActivityExecutor> = Arc::new(target);
                        run_on(&draft, &executor, second)
                    });
                    assert_eq!(
                        journal.status,
                        ExperimentStatus::Completed,
                        "{function} for {hang_s} s: {:?} {:?}",
                        journal.method_results[0].error,
                        journal.halt
                    );
                });
            }
        }
    });
}
