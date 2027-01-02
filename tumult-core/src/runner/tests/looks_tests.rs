//! A run keeps where each probe that ran looked from, and no other.

use super::*;
use crate::controls::ControlRegistry;
use crate::runner::BaselineMode;
use crate::types::{Layer, Look, SaidBy};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Knows the layer of each step named after one, and nothing of the others.
/// A step named `fails` fails. The action `fault` lasts until a stop, which
/// it asks for itself once a guard looked when it has a token.
#[derive(Default)]
struct Knows {
    asks_for_a_stop: Option<CancellationToken>,
    ran: Mutex<Vec<String>>,
}

impl ActivityExecutor for Knows {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        self.ran.lock().unwrap().push(activity.name.clone());
        ActivityOutcome {
            success: !activity.name.starts_with("fails"),
            output: Some("200".into()),
            error: None,
            duration_ms: 1,
        }
    }

    fn execute_until(&self, activity: &Activity, stop: &CancellationToken) -> ActivityOutcome {
        let begun = Instant::now();
        while activity.name == "fault" && !stop.is_cancelled() {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "nothing ended it"
            );
            let guarded = self.ran.lock().unwrap().iter().any(|ran| ran == "grey");
            if let Some(token) = self.asks_for_a_stop.as_ref().filter(|_| guarded) {
                token.cancel();
            }
            // sleep: gives the guard its turn
            std::thread::sleep(Duration::from_millis(5));
        }
        self.execute(activity)
    }

    fn layer_of(&self, step: &Activity) -> Option<Layer> {
        match step.name.trim_start_matches("fails-") {
            "black" => Some(Layer::Black),
            "grey" => Some(Layer::Grey),
            "none" => Some(Layer::Nothing),
            _ => None,
        }
    }
}

fn guard(probe: &str) -> Guard {
    Guard {
        name: format!("guard {probe}"),
        probe: test_probe(probe),
        min_breaches: 1,
        back_within_s: None,
    }
}

/// An experiment with the probes `steady` in its steady state.
fn checks(steady: &[&str], guards: &[&str], method: Vec<Activity>) -> Experiment {
    let mut exp = minimal_experiment();
    exp.steady_state_hypothesis = Some(Hypothesis {
        title: "it answers".into(),
        probes: steady.iter().map(|name| test_probe(name)).collect(),
    });
    exp.guards = guards.iter().map(|name| guard(name)).collect();
    exp.method = method;
    exp
}

fn run(exp: &Experiment, executor: Knows, config: &RunConfig) -> Journal {
    let executor: Arc<dyn ActivityExecutor> = Arc::new(executor);
    let controls = Arc::new(ControlRegistry::new());
    run_experiment_with_sampling(exp, &executor, &controls, config, &fast_sampling()).unwrap()
}

/// What `journal` keeps, as `step=layer`, `?` for not said.
fn kept(journal: &Journal) -> Vec<String> {
    let looks = journal.looks.as_ref().expect("a run of today says it");
    let said = |look: &Look| {
        let layer = look.layer.map_or("?", Layer::word);
        format!("{}={layer}", look.step)
    };
    looks.iter().map(said).collect()
}

#[test]
fn a_run_keeps_the_layer_of_each_probe_that_ran_once_and_of_no_action() {
    let exp = checks(
        &["black", "a script"],
        &["grey"],
        vec![test_action("black"), test_probe("none")],
    );

    let journal = run(&exp, Knows::default(), &default_config());

    assert!(journal.steady_state_after.is_some());
    assert_eq!(
        kept(&journal),
        ["black=Outside", "a script=?", "grey=Told", "none=Nothing"]
    );
}

#[test]
fn the_word_of_the_author_counts_and_the_journal_says_that_it_is_his() {
    let mut said = test_probe("grey");
    said.layer = Some(Layer::White);
    let exp = checks(&["black"], &[], vec![said]);

    let looks = run(&exp, Knows::default(), &default_config()).looks;

    let look = |step: &str, layer, by| Look {
        step: step.into(),
        layer: Some(layer),
        by,
    };
    assert_eq!(
        looks,
        Some(vec![
            look("black", Layer::Black, None),
            look("grey", Layer::White, Some(SaidBy::Step)),
        ])
    );
}

#[test]
fn a_run_that_ends_before_its_method_keeps_its_steady_state_alone() {
    let exp = checks(&["fails-black"], &["grey"], vec![test_probe("none")]);

    let journal = run(&exp, Knows::default(), &default_config());

    assert_eq!(journal.status, ExperimentStatus::Aborted);
    assert_eq!(kept(&journal), ["fails-black=Outside"]);
}

#[test]
fn a_guard_that_halts_the_run_looked_and_the_probes_after_it_did_not() {
    let exp = checks(
        &["black"],
        &["fails-grey", "none"],
        vec![test_action("fault"), test_probe("black")],
    );

    let journal = run(&exp, Knows::default(), &default_config());

    assert_eq!(journal.status, ExperimentStatus::Halted);
    assert_eq!(kept(&journal), ["black=Outside", "fails-grey=Told"]);
}

#[test]
fn a_run_that_was_stopped_keeps_what_its_guard_looked_at() {
    let exp = checks(
        &["black"],
        &["grey"],
        vec![test_action("fault"), test_probe("none")],
    );
    let token = CancellationToken::new();
    let config = RunConfig {
        cancellation_token: Some(token.clone()),
        ..default_config()
    };
    let executor = Knows {
        asks_for_a_stop: Some(token),
        ..Knows::default()
    };

    let journal = run(&exp, executor, &config);

    assert_eq!(journal.status, ExperimentStatus::Interrupted);
    assert_eq!(kept(&journal), ["black=Outside", "grey=Told"]);
}

#[test]
fn a_run_that_was_stopped_before_its_first_step_says_that_no_probe_looked() {
    let token = CancellationToken::new();
    token.cancel();
    for baseline_mode in [BaselineMode::Full, BaselineMode::Only] {
        let config = RunConfig {
            cancellation_token: Some(token.clone()),
            baseline_mode,
            ..default_config()
        };
        let exp = checks(&["black"], &["grey"], vec![test_probe("none")]);

        let journal = run(&exp, Knows::default(), &config);

        assert_eq!(journal.looks, Some(vec![]));
    }
}

#[test]
fn a_run_that_only_measures_the_baseline_keeps_its_probes_too() {
    let config = RunConfig {
        baseline_mode: BaselineMode::Only,
        ..default_config()
    };
    let exp = checks(&["black", "grey"], &["none"], vec![test_probe("none")]);

    let journal = run(&exp, Knows::default(), &config);

    assert_eq!(kept(&journal), ["black=Outside", "grey=Told"]);
}
