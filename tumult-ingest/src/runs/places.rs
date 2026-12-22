//! The places where a run of an earlier process may have left a process, and
//! the end of its recovery.
//!
//! The recovery plan of a run holds the traces of the run. A recovery runs
//! steps of its own, and the service can crash in it too. So it adds its own
//! traces to the stored plan before its first step.

use std::sync::Arc;

use serde_json::Value;
use tumult_core::runner::{settle, ActivityExecutor, NotEnded, RunTraces, Settled};
use tumult_core::types::{ActivityResult, LoadTool, Provider};

use super::exec_write;
use super::recovery_plan::traces_in;
use crate::IngestWriter;

/// The field of a stored plan that holds the traces of the recoveries of
/// its run.
const RECOVERIES: &str = "recoveries";

/// What a run of an early version stored: nothing that finds a process.
const NOTHING_STORED: &str = "an earlier version of Tumult started the run, and it stored \
     nothing to find the processes of the run by";

/// Where to look for what a run and its recoveries left.
#[derive(Clone)]
pub(super) struct Places {
    /// The traces of the run and of its earlier recoveries, or why they are
    /// not known.
    before: Result<Vec<RunTraces>, NotEnded>,
    executor: Arc<dyn ActivityExecutor>,
}

impl Places {
    /// The places of the run `orphan`, whose rollback `executor` runs.
    pub(super) fn of(orphan: &Value, executor: Arc<dyn ActivityExecutor>) -> Self {
        Self {
            before: stored_traces(orphan),
            executor,
        }
    }

    /// Store the traces of this recovery with the run `orphan`, so that the
    /// next start finds what it left. An earlier recovery that left nothing
    /// is dropped.
    ///
    /// # Errors
    ///
    /// They could not be stored. The recovery may go on, but the run may not
    /// say that it is done.
    pub(super) async fn store(&self, ingest: &IngestWriter, orphan: &Value) -> Result<(), String> {
        let executor = Arc::clone(&self.executor);
        let plan = orphan["recovery_plan_json"].clone();
        let changed = tokio::task::spawn_blocking(move || with_own_traces(plan, &executor))
            .await
            .map_err(|error| error.to_string())??;
        let Some(plan) = changed else {
            return Ok(());
        };
        let run_id = orphan["id"].as_str().unwrap_or_default().to_string();
        exec_write(ingest, move |writer| {
            writer
                .store_recovery_plan(&run_id, &plan.to_string())
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// Bring the run to its end, with `roll_back` when its rollback is due.
    pub(super) async fn settle(
        self,
        roll_back: Option<impl FnMut() -> Vec<ActivityResult> + Send + 'static>,
    ) -> Result<Settled, String> {
        tokio::task::spawn_blocking(move || settle(|| self.look(), roll_back))
            .await
            .map_err(|error| format!("rollback task: {error}"))
    }

    /// End what is claimed in each place, and say what is left. A process
    /// that runs says more than a place where nothing tells.
    fn look(&self) -> Result<(), NotEnded> {
        let stored = match &self.before {
            Ok(before) => before
                .iter()
                .map(|traces| self.executor.end_left_behind(traces))
                .collect(),
            Err(unknown) => vec![Err(unknown.clone())],
        };
        let mut left: Vec<NotEnded> = stored
            .into_iter()
            .chain([self.executor.end_own()])
            .filter_map(Result::err)
            .collect();
        left.sort_by_key(|left| matches!(left, NotEnded::Unknown(_)));
        left.into_iter().next().map_or(Ok(()), Err)
    }
}

/// Whether a run of an early version stored `plan`: none, or what a recovery
/// wrote for it since, which holds the places of recoveries only.
pub(super) fn holds_no_plan(plan: &Value) -> bool {
    plan.is_null()
        || plan
            .as_object()
            .is_some_and(|plan| plan.len() == 1 && plan.contains_key(RECOVERIES))
}

/// The stored traces of the run `orphan` and of its recoveries.
fn stored_traces(orphan: &Value) -> Result<Vec<RunTraces>, NotEnded> {
    let plan = &orphan["recovery_plan_json"];
    let of_the_run = match traces_in(plan) {
        Some(stored) => stored.map_err(NotEnded::Unknown)?,
        None if may_leave_a_process(orphan) => {
            return Err(NotEnded::Unknown(NOTHING_STORED.into()))
        }
        None => None,
    };
    let recoveries = recoveries_in(plan).map_err(NotEnded::Unknown)?;
    Ok(of_the_run.into_iter().chain(recoveries).collect())
}

/// The traces of the earlier recoveries in the stored `plan`.
fn recoveries_in(plan: &Value) -> Result<Vec<RunTraces>, String> {
    let Some(stored) = plan.get(RECOVERIES) else {
        return Ok(Vec::new());
    };
    serde_json::from_value(stored.clone())
        .map_err(|_| "the stored traces of a recovery can not be read".to_string())
}

/// `plan` with the traces of this recovery, and without those of an earlier
/// one that left nothing. `None` when `executor` starts no program.
fn with_own_traces(
    plan: Value,
    executor: &Arc<dyn ActivityExecutor>,
) -> Result<Option<Value>, String> {
    let Some(own) = executor.traces()? else {
        return Ok(None);
    };
    let mut recoveries = recoveries_in(&plan)?;
    recoveries.retain(|traces| executor.end_left_behind(traces).is_err());
    recoveries.push(own);
    let mut plan = match plan {
        Value::Null => serde_json::Map::new(),
        Value::Object(plan) => plan,
        _ => return Err("the stored recovery plan can not be read".into()),
    };
    let recoveries = serde_json::to_value(recoveries).map_err(|error| error.to_string())?;
    plan.insert(RECOVERIES.into(), recoveries);
    Ok(Some(Value::Object(plan)))
}

/// Whether a step or the load of the run `orphan` starts a program: a
/// `script` or a `process` step, or a load. So may one whose definition can
/// not be read.
fn may_leave_a_process(orphan: &Value) -> bool {
    let toon = orphan["definition_toon"].as_str().unwrap_or_default();
    let Ok(definition) = tumult_core::engine::parse_experiment(toon) else {
        return true;
    };
    // No version starts jmeter: it has no adapter.
    let loads = definition
        .load
        .as_ref()
        .is_some_and(|load| load.tool != LoadTool::Jmeter);
    loads
        || tumult_core::tool_policy::Place::providers_of(&definition)
            .iter()
            .any(|(_, provider)| !matches!(provider, Provider::Native { .. }))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;
    use tumult_core::runner::ActivityOutcome;
    use tumult_core::types::Activity;

    use super::*;

    fn traces(folder: &str) -> RunTraces {
        RunTraces {
            folder: folder.into(),
            home: None,
            since: Some(7),
            pids: None,
        }
    }

    /// An executor of its own place `/own`, that finds something in each
    /// place of `left`.
    #[derive(Default)]
    struct Finds {
        left: Vec<(&'static str, NotEnded)>,
        own: Option<NotEnded>,
        looked: Mutex<Vec<String>>,
    }

    impl ActivityExecutor for Finds {
        fn execute(&self, activity: &Activity) -> ActivityOutcome {
            unreachable!("no step runs: {}", activity.name)
        }

        fn traces(&self) -> Result<Option<RunTraces>, String> {
            Ok(Some(traces("/own")))
        }

        fn end_left_behind(&self, traces: &RunTraces) -> Result<(), NotEnded> {
            let folder = traces.folder.display().to_string();
            self.looked.lock().unwrap().push(folder.clone());
            self.left
                .iter()
                .find(|(place, _)| *place == folder)
                .map_or(Ok(()), |(_, left)| Err(left.clone()))
        }

        fn end_own(&self) -> Result<(), NotEnded> {
            self.own.clone().map_or(Ok(()), Err)
        }
    }

    fn runs() -> NotEnded {
        NotEnded::StillRuns("it runs".into())
    }

    fn unknown() -> NotEnded {
        NotEnded::Unknown("nobody knows".into())
    }

    #[test]
    fn a_recovery_adds_its_place_and_drops_an_earlier_one_that_left_nothing() {
        let executor: Arc<dyn ActivityExecutor> = Arc::new(Finds {
            left: vec![("/dirty", runs())],
            ..Finds::default()
        });
        let plan = json!({
            "definition": "kept",
            "recoveries": [traces("/clean"), traces("/dirty")],
        });

        let stored = with_own_traces(plan, &executor).unwrap().unwrap();

        assert_eq!(
            stored,
            json!({"definition": "kept", "recoveries": [traces("/dirty"), traces("/own")]})
        );
        // A run of an early version has no plan: it gets one of recoveries.
        assert_eq!(
            with_own_traces(Value::Null, &executor).unwrap(),
            Some(json!({"recoveries": [traces("/own")]}))
        );
        assert!(with_own_traces(json!("text"), &executor).is_err());
        assert!(with_own_traces(json!({"recoveries": 3}), &executor).is_err());
    }

    #[test]
    fn a_plan_of_recoveries_only_is_no_plan() {
        for (plan, none) in [
            (Value::Null, true),
            (json!({"recoveries": []}), true),
            (json!({"definition": {}, "recoveries": []}), false),
            (json!({"not": "a plan"}), false),
            (json!({}), false),
            (json!(5), false),
        ] {
            assert_eq!(holds_no_plan(&plan), none, "{plan}");
        }
    }

    #[test]
    fn every_place_is_looked_at_and_a_process_that_runs_is_said_first() {
        let orphan = json!({"recovery_plan_json": {
            "traces": traces("/run"),
            "recoveries": [traces("/one"), traces("/two")],
        }});
        for (left, own, want) in [
            (vec![], None, Ok(())),
            (vec![("/run", unknown())], None, Err(unknown())),
            (
                vec![("/run", unknown()), ("/two", runs())],
                None,
                Err(runs()),
            ),
            (vec![], Some(runs()), Err(runs())),
            (vec![("/one", unknown())], Some(runs()), Err(runs())),
        ] {
            let executor = Arc::new(Finds {
                left,
                own,
                ..Finds::default()
            });

            let said = Places::of(&orphan, executor.clone()).look();

            assert_eq!(said, want);
            assert_eq!(*executor.looked.lock().unwrap(), ["/run", "/one", "/two"]);
        }
    }

    #[test]
    fn traces_that_are_missing_or_can_not_be_read_do_not_tell() {
        for plan in [
            Value::Null,
            json!({"recoveries": []}),
            json!({"traces": 3}),
            json!({"traces": null, "recoveries": 3}),
        ] {
            let orphan = json!({"recovery_plan_json": plan, "definition_toon": "not a definition"});
            assert!(
                matches!(stored_traces(&orphan), Err(NotEnded::Unknown(_))),
                "{plan}"
            );
        }
        let none = json!({"recovery_plan_json": {"traces": null}});
        assert_eq!(stored_traces(&none), Ok(Vec::new()));
    }
}
