//! What a run needs is made ready after its plan is cleared and before
//! anything of it runs.

use std::sync::Mutex;

use super::*;
use crate::controls::ControlRegistry;
use crate::tool_policy::{AskedBy, PackageRecord, PlanRefusal, ToolPolicyRecord};

/// Notes each call, gives one package for each plan with a method, and
/// refuses the plan titled `refused`.
#[derive(Default)]
struct Preparing {
    calls: Mutex<Vec<String>>,
    packages: Mutex<Vec<PackageRecord>>,
    /// Fired while the plan is made ready.
    stops: Option<CancellationToken>,
}

impl Preparing {
    fn note(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl ActivityExecutor for Preparing {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.note(format!("step {}", activity.name));
        ActivityOutcome {
            success: true,
            output: Some("200".into()),
            error: None,
            duration_ms: 0,
        }
    }

    fn clear_plan(&self, experiment: &Experiment) -> Result<Option<ToolPolicyRecord>, PlanRefusal> {
        self.note(format!("clear {}", experiment.title));
        Ok(None)
    }

    fn prepare(
        &self,
        experiment: &Experiment,
        stop: Option<&CancellationToken>,
    ) -> Result<(), PlanRefusal> {
        let load = if experiment.load.is_some() {
            " load"
        } else {
            ""
        };
        let production = if experiment.targets_production() {
            " in production"
        } else {
            ""
        };
        self.note(format!("ready {}{load}{production}", experiment.title));
        self.packages.lock().unwrap().push(PackageRecord {
            name: format!("{} package", experiment.title),
            version: "1".into(),
            manager: "apt".into(),
            asked_by: AskedBy::Setting,
        });
        if let Some(stops) = &self.stops {
            stops.cancel();
            assert!(stop.is_some_and(CancellationToken::is_cancelled));
        }
        if experiment.title == "refused" || self.stops.is_some() {
            return Err(PlanRefusal::NotTaken("no package".into()));
        }
        Ok(())
    }

    fn installed(&self) -> Vec<PackageRecord> {
        self.packages.lock().unwrap().clone()
    }
}

fn titled(title: &str) -> Experiment {
    Experiment {
        title: title.into(),
        ..minimal_experiment()
    }
}

fn packages(journal: &Journal) -> Vec<&str> {
    let record = journal.tool_policy.as_ref();
    record.map_or(Vec::new(), |record| {
        record.packages.iter().map(|p| p.name.as_str()).collect()
    })
}

fn run(
    title: &str,
    executor: &Arc<Preparing>,
    stop: Option<CancellationToken>,
) -> Result<Journal, RunnerError> {
    let config = RunConfig {
        cancellation_token: stop,
        ..RunConfig::without_policy_file()
    };
    let executor: Arc<dyn ActivityExecutor> = executor.clone();
    let controls = Arc::new(ControlRegistry::new());
    run_experiment(&titled(title), &executor, &controls, &config)
}

#[test]
fn a_run_is_made_ready_before_its_first_step_and_its_journal_says_with_what() {
    let executor = Arc::new(Preparing::default());
    let journal = run("one", &executor, None).unwrap();
    assert_eq!(packages(&journal), ["one package"]);
    let calls = executor.calls();
    assert_eq!(calls[..2], ["clear one", "ready one"]);
    assert!(calls.len() > 2, "{calls:?}");
}

#[test]
fn a_run_that_can_not_be_made_ready_runs_no_step() {
    let executor = Arc::new(Preparing::default());
    let refused = run("refused", &executor, None).unwrap_err();
    assert!(
        matches!(&refused, RunnerError::ToolPolicy(reason) if reason.to_string() == "no package"),
        "{refused}"
    );
    assert_eq!(executor.calls(), ["clear refused", "ready refused"]);
}

#[test]
fn a_stop_while_the_run_is_made_ready_interrupts_it() {
    let stop = CancellationToken::new();
    let executor = Arc::new(Preparing {
        stops: Some(stop.clone()),
        ..Preparing::default()
    });
    let journal = run("one", &executor, Some(stop)).unwrap();
    assert_eq!(journal.status, ExperimentStatus::Interrupted);
    assert_eq!(packages(&journal), ["one package"]);
    assert_eq!(executor.calls(), ["clear one", "ready one"]);
}

/// The calls of a game day of the experiments `titles` under a load that
/// does not start when `load` is set, and its result.
fn day(
    titles: &[&str],
    load: bool,
) -> (
    Result<crate::types::GameDayJournal, RunnerError>,
    Vec<String>,
) {
    let mut gameday = super::gameday_tests::gameday_under(None);
    let one = gameday.experiments[0].clone();
    gameday.experiments = vec![one; titles.len()];
    if load {
        gameday.load = Some(super::gameday_tests::short_load(LoadTool::Oha));
    }
    let preparing = Arc::new(Preparing::default());
    let executor: Arc<dyn ActivityExecutor> = preparing.clone();
    let experiments: Vec<Experiment> = titles.iter().map(|title| titled(title)).collect();
    let config = RunConfig {
        load_executor: Some(Arc::new(super::load_tests::NoStart)),
        ..RunConfig::without_policy_file()
    };
    let controls = Arc::new(ControlRegistry::new());
    let result = run_gameday(&gameday, &experiments, &executor, &controls, &config);
    (result, preparing.calls())
}

#[test]
fn a_game_day_makes_every_experiment_ready_before_the_first_one_starts() {
    let (result, calls) = day(&["one", "two"], false);
    let runs = result.unwrap().experiment_journals;
    assert_eq!(calls[..3], ["ready one", "ready two", "clear one"]);
    assert_eq!(packages(&runs[0]), ["one package", "one package"]);
    assert_eq!(packages(&runs[1]), ["two package", "two package"]);

    let (result, calls) = day(&["one", "refused"], false);
    let refused = result.unwrap_err();
    assert!(matches!(refused, RunnerError::ToolPolicy(_)));
    assert_eq!(
        refused.to_string(),
        "no package. Installed before that: one package 1 with apt, asked by the setting; \
         refused package 1 with apt, asked by the setting"
    );
    assert_eq!(calls, ["ready one", "ready refused"]);
}

#[test]
fn the_shared_load_of_a_game_day_is_made_ready_once_before_it_starts() {
    let (result, calls) = day(&["one", "two"], true);
    assert!(matches!(result, Err(RunnerError::LoadStart(_))));
    assert_eq!(calls, ["clear ", "ready  load", "ready one", "ready two"]);
}

/// Run a day of the experiments `experiments` whose stop fires in the first
/// `prepare`; its journal and the calls.
fn stopped_day(load: bool) -> (crate::types::GameDayJournal, Vec<String>) {
    let mut gameday = super::gameday_tests::gameday_under(None);
    let one = gameday.experiments[0].clone();
    gameday.experiments = vec![one; 2];
    if load {
        gameday.load = Some(super::gameday_tests::short_load(LoadTool::Oha));
    }
    let stop = CancellationToken::new();
    let preparing = Arc::new(Preparing {
        stops: Some(stop.clone()),
        ..Preparing::default()
    });
    let executor: Arc<dyn ActivityExecutor> = preparing.clone();
    let config = RunConfig {
        cancellation_token: Some(stop),
        load_executor: Some(Arc::new(super::load_tests::NoStart)),
        ..RunConfig::without_policy_file()
    };
    let controls = Arc::new(ControlRegistry::new());
    let experiments = [titled("one"), titled("two")];
    let day = run_gameday(&gameday, &experiments, &executor, &controls, &config);
    (day.unwrap(), preparing.calls())
}

#[test]
fn a_stop_while_a_day_is_made_ready_stops_the_day_and_starts_no_load() {
    let (journal, calls) = stopped_day(false);
    assert_eq!(calls, ["ready one"]);
    assert!(journal.experiment_journals.is_empty());
    let stopped = journal.stopped.unwrap();
    assert_eq!(stopped.position, 1);
    assert_eq!(
        stopped.reason,
        "the game day was cancelled. Installed before that: one package 1 with apt, asked by \
         the setting"
    );

    // Its load would fail to start, and would end the day with an error.
    let (journal, calls) = stopped_day(true);
    assert_eq!(calls, ["clear ", "ready  load"]);
    assert!(journal.stopped.is_some());
}

/// The first experiment runs, the second one has no journal to name the
/// package that was installed for it.
#[test]
fn a_day_that_stops_later_names_what_was_installed_for_the_runs_it_left_out() {
    let mut gameday = super::gameday_tests::gameday_under(None);
    let one = gameday.experiments[0].clone();
    gameday.experiments = vec![one; 2];
    let executor: Arc<dyn ActivityExecutor> = Arc::new(Preparing::default());
    let mut empty = titled("empty");
    empty.method = vec![];
    let config = RunConfig::without_policy_file();
    let controls = Arc::new(ControlRegistry::new());
    let day = run_gameday(
        &gameday,
        &[titled("one"), empty],
        &executor,
        &controls,
        &config,
    );

    let stopped = day.unwrap().stopped.unwrap();

    assert_eq!(stopped.position, 2);
    assert!(
        stopped
            .reason
            .ends_with("Installed before that: empty package 1 with apt, asked by the setting"),
        "{}",
        stopped.reason
    );
}

/// The load runs against the target of the day.
#[test]
fn the_shared_load_of_a_day_with_a_target_in_production_is_made_ready_as_one() {
    let mut gameday =
        super::gameday_tests::gameday_under(Some(super::gameday_tests::short_load(LoadTool::Oha)));
    let one = gameday.experiments[0].clone();
    gameday.experiments = vec![one; 2];
    let mut second = titled("two");
    second.target = Some(ExperimentTarget {
        system: "shop".into(),
        technology: None,
        environment: Some("eu-prod".into()),
        criticality: None,
        namespace: None,
        version: None,
    });
    let preparing = Arc::new(Preparing::default());
    let executor: Arc<dyn ActivityExecutor> = preparing.clone();
    let config = RunConfig {
        load_executor: Some(Arc::new(super::load_tests::NoStart)),
        ..RunConfig::without_policy_file()
    };
    let controls = Arc::new(ControlRegistry::new());
    let day = run_gameday(
        &gameday,
        &[titled("one"), second],
        &executor,
        &controls,
        &config,
    );
    assert!(day.is_err());
    assert_eq!(
        preparing.calls()[1..3],
        ["ready  load in production", "ready one"]
    );
}
