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
    ) -> Result<Vec<PackageRecord>, PlanRefusal> {
        let load = if experiment.load.is_some() {
            " load"
        } else {
            ""
        };
        self.note(format!("ready {}{load}", experiment.title));
        if let Some(stops) = &self.stops {
            stops.cancel();
            assert!(stop.is_some_and(CancellationToken::is_cancelled));
        }
        if experiment.title == "refused" || self.stops.is_some() {
            return Err(PlanRefusal::NotTaken("no package".into()));
        }
        let of = |name: &str| PackageRecord {
            name: format!("{name} package"),
            version: "1".into(),
            manager: "apt".into(),
            asked_by: AskedBy::Setting,
        };
        Ok(vec![of(&experiment.title)])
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
    assert!(matches!(result, Err(RunnerError::ToolPolicy(_))));
    assert_eq!(calls, ["ready one", "ready refused"]);
}

#[test]
fn the_shared_load_of_a_game_day_is_made_ready_once_before_it_starts() {
    let (result, calls) = day(&["one", "two"], true);
    assert!(matches!(result, Err(RunnerError::LoadStart(_))));
    assert_eq!(calls, ["clear ", "ready  load", "ready one", "ready two"]);
}
