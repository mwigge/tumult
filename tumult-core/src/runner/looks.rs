//! Where the probes of a run looked from, for its journal.

use crate::types::{Activity, ActivityStatus, ActivityType, Experiment, Journal, Look, SaidBy};

use super::ActivityExecutor;

/// Where `probe` looks from: what its author wrote, else what `executor`
/// knows of the plugin it calls.
pub(super) fn look_of(probe: &Activity, executor: &dyn ActivityExecutor) -> Look {
    Look {
        step: probe.name.clone(),
        layer: probe.layer.or_else(|| executor.layer_of(probe)),
        by: probe.layer.map(|_| SaidBy::Step),
    }
}

/// The looks of the run of `experiment` that ended as `journal`: the checks of
/// the steady state, whatever their file calls them, the guards, then the probes of the method, only those
/// that ran. The looks of the guards are in `journal` already, for no result
/// of a step tells of them.
pub(super) fn of_run(
    experiment: &Experiment,
    executor: &dyn ActivityExecutor,
    journal: &Journal,
) -> Vec<Look> {
    let steady_state = experiment
        .steady_state_hypothesis
        .iter()
        .filter(|_| journal.steady_state_before.is_some())
        .flat_map(|hypothesis| &hypothesis.probes);
    let mut ran: Vec<&str> = journal
        .method_results
        .iter()
        .filter(|step| step.status != ActivityStatus::Skipped)
        .map(|step| step.name.as_str())
        .collect();
    // Two steps may have one name: each result stands for one of them.
    let method = experiment.method.iter().filter(|step| {
        let at = ran.iter().position(|name| *name == step.name);
        at.map(|at| ran.remove(at)).is_some()
    });
    let looks = |step: &Activity| look_of(step, executor);
    let guards = journal.looks.iter().flatten().cloned();
    steady_state
        .map(looks)
        .chain(guards)
        .chain(
            method
                .filter(|step| step.activity_type == ActivityType::Probe)
                .map(looks),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::ActivityOutcome;
    use crate::types::{ActivityResult, ExperimentStatus, Layer, SpanId, TraceId};

    /// Knows no layer and runs nothing.
    struct Silent;

    impl ActivityExecutor for Silent {
        fn execute(&self, activity: &Activity) -> ActivityOutcome {
            unreachable!("{} ran", activity.name)
        }
    }

    fn probe(name: &str, layer: Layer) -> Activity {
        let text = format!(
            "title: t\nmethod[1]:\n  - name: {name}\n    activity_type: probe\n    provider:\n      \
             type: native\n      plugin: p\n      function: f\n"
        );
        let mut parsed = crate::engine::parse_experiment(&text).unwrap();
        Activity {
            layer: Some(layer),
            ..parsed.method.remove(0)
        }
    }

    fn result(name: &str, status: ActivityStatus) -> ActivityResult {
        ActivityResult {
            name: name.into(),
            activity_type: ActivityType::Probe,
            status,
            started_at_ns: 0,
            duration_ms: 1,
            output: None,
            error: None,
            trace_id: TraceId::empty(),
            span_id: SpanId::empty(),
        }
    }

    #[test]
    fn a_skipped_probe_looked_at_nothing_and_each_result_stands_for_one_step() {
        let experiment = Experiment {
            method: vec![
                probe("page", Layer::Black),
                probe("status", Layer::Grey),
                probe("page", Layer::White),
                probe("page", Layer::Nothing),
            ],
            ..Experiment::default()
        };
        let journal = Journal {
            method_results: vec![
                result("page", ActivityStatus::Failed),
                result("status", ActivityStatus::Skipped),
                result("page", ActivityStatus::Succeeded),
            ],
            ..Journal::for_experiment(&experiment, "e".into(), ExperimentStatus::Completed, 0)
        };

        let looks = of_run(&experiment, &Silent, &journal);

        let layers: Vec<_> = looks.iter().map(|look| look.layer).collect();
        assert_eq!(layers, [Some(Layer::Black), Some(Layer::White)]);
    }

    #[test]
    fn a_check_of_the_steady_state_looks_also_when_its_file_calls_it_an_action() {
        let act = |name: &str| Activity {
            activity_type: ActivityType::Action,
            ..probe(name, Layer::Black)
        };
        let experiment = Experiment {
            steady_state_hypothesis: Some(crate::types::Hypothesis {
                title: "it answers".into(),
                probes: vec![act("alive")],
            }),
            method: vec![act("fault")],
            ..Experiment::default()
        };
        let mut journal =
            Journal::for_experiment(&experiment, "e".into(), ExperimentStatus::Completed, 0);
        journal.steady_state_before = Some(crate::types::HypothesisResult {
            title: "it answers".into(),
            met: true,
            probe_results: vec![result("alive", ActivityStatus::Succeeded)],
        });
        journal.method_results = vec![result("fault", ActivityStatus::Succeeded)];

        let looks = of_run(&experiment, &Silent, &journal);

        let steps: Vec<_> = looks.iter().map(|look| look.step.as_str()).collect();
        assert_eq!(steps, ["alive"]);
    }
}
