//! Controls — lifecycle hooks for cross-cutting concerns.
//!
//! Controls hook into the experiment lifecycle at defined points:
//! before/after experiment, before/after method, before/after each activity.
//! They are used for logging, tracing, safeguards, and custom integrations.

use std::sync::Arc;

use crate::runner::ActivityExecutor;
use crate::types::{Activity, ActivityType, Control, Provider};

/// Lifecycle event that a control can observe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleEvent {
    BeforeExperiment,
    AfterExperiment,
    BeforeMethod,
    AfterMethod,
    BeforeActivity { name: String },
    AfterActivity { name: String },
    BeforeRollback,
    AfterRollback,
    BeforeHypothesis,
    AfterHypothesis,
}

impl LifecycleEvent {
    /// Stable machine name for the event (`before_experiment`,
    /// `after_activity`, …). Declared controls receive it as
    /// `TUMULT_CONTROL_EVENT` so the hook can decide whether to act on a
    /// given event.
    #[must_use]
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::BeforeExperiment => "before_experiment",
            Self::AfterExperiment => "after_experiment",
            Self::BeforeMethod => "before_method",
            Self::AfterMethod => "after_method",
            Self::BeforeActivity { .. } => "before_activity",
            Self::AfterActivity { .. } => "after_activity",
            Self::BeforeRollback => "before_rollback",
            Self::AfterRollback => "after_rollback",
            Self::BeforeHypothesis => "before_hypothesis",
            Self::AfterHypothesis => "after_hypothesis",
        }
    }

    /// The activity name carried by `BeforeActivity`/`AfterActivity` events;
    /// `None` for all other events. Declared controls receive it as
    /// `TUMULT_CONTROL_ACTIVITY`.
    #[must_use]
    pub fn activity_name(&self) -> Option<&str> {
        match self {
            Self::BeforeActivity { name } | Self::AfterActivity { name } => Some(name),
            _ => None,
        }
    }
}

/// What Tumult tells a `process` control at one lifecycle event: the
/// event, and the activity for an activity event. It stays apart from the
/// step the control declares, so the step is judged as it is written, and
/// is added to its environment after the judge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlIdentity {
    event: String,
    activity: Option<String>,
}

impl ControlIdentity {
    /// The identity of `event`.
    #[must_use]
    pub fn of(event: &LifecycleEvent) -> Self {
        Self {
            event: event.event_name().to_string(),
            activity: event.activity_name().map(str::to_string),
        }
    }

    /// The variables a `process` control gets: `TUMULT_CONTROL_EVENT`,
    /// and `TUMULT_CONTROL_ACTIVITY` for an activity event.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![("TUMULT_CONTROL_EVENT".to_string(), self.event.clone())];
        if let Some(activity) = &self.activity {
            env.push(("TUMULT_CONTROL_ACTIVITY".to_string(), activity.clone()));
        }
        env
    }

    /// `activity` with the identity over any declared value: in the
    /// environment of a `process` step, as the arguments `control_event`
    /// and `control_activity` of a `script` or `native` step.
    #[must_use]
    pub fn given_to(&self, activity: &Activity) -> Activity {
        let mut given = activity.clone();
        match &mut given.provider {
            Provider::Process { env, .. } => {
                env.remove("TUMULT_CONTROL_EVENT");
                env.remove("TUMULT_CONTROL_ACTIVITY");
                env.extend(self.env());
            }
            Provider::Script { arguments, .. } | Provider::Native { arguments, .. } => {
                arguments.retain(|key, _| !crate::tool_policy::is_a_control_argument(key));
                arguments.insert("control_event".into(), self.event.clone().into());
                if let Some(activity) = &self.activity {
                    arguments.insert("control_activity".into(), activity.clone().into());
                }
            }
        }
        given
    }
}

/// A control handler that receives lifecycle events.
pub trait ControlHandler: Send + Sync {
    fn name(&self) -> &str;
    fn on_event(&self, event: &LifecycleEvent);
}

/// A control declared in the experiment's `controls:` section, executed by
/// the run at every lifecycle event.
///
/// The schema carries no event scoping, so the control's provider is invoked
/// once per event with the event identity injected, and the hook decides
/// whether to act:
///
/// The executor judges the step as declared, through
/// [`ActivityExecutor::execute_control`], then adds the identity over any
/// declared value. A step that declares it itself is refused:
///
/// * `process` providers receive `TUMULT_CONTROL_EVENT` (plus
///   `TUMULT_CONTROL_ACTIVITY` for activity events) as environment
///   variables;
/// * `script` providers receive them as `control_event` / `control_activity`
///   arguments, which the script executor exports as the same `TUMULT_*`
///   environment variables;
/// * `native` providers receive them as `control_event` / `control_activity`
///   entries in the arguments map.
///
/// A failing control is logged and never aborts the run: the registry
/// contains panics, and a non-success outcome is reported via `tracing`.
pub struct ProviderControl {
    control: Control,
    executor: Arc<dyn ActivityExecutor>,
}

impl ProviderControl {
    /// Creates a control that dispatches lifecycle events to `control`'s
    /// provider via `executor`.
    #[must_use]
    pub fn new(control: Control, executor: Arc<dyn ActivityExecutor>) -> Self {
        Self { control, executor }
    }

    /// Build the activity-shaped invocation: the declared provider. The
    /// event identity stays apart.
    fn invocation(&self) -> Activity {
        // The step is given as declared: the executor adds the event
        // identity after it judges the step.
        let provider = self.control.provider.clone();
        Activity {
            name: format!("control:{}", self.control.name),
            activity_type: ActivityType::Action,
            provider,
            tolerance: None,
            pause_before_s: None,
            pause_after_s: None,
            background: false,
            label_selector: None,
            layer: None,
        }
    }
}

impl ControlHandler for ProviderControl {
    fn name(&self) -> &str {
        &self.control.name
    }

    fn on_event(&self, event: &LifecycleEvent) {
        let outcome = self
            .executor
            .execute_control(&self.invocation(), &ControlIdentity::of(event));
        if !outcome.success {
            tracing::error!(
                control = %self.control.name,
                event = %event.event_name(),
                error = outcome.error.as_deref().unwrap_or("unknown error"),
                "declared control failed; continuing run"
            );
        }
    }
}

/// Extract a human-readable message from a caught panic payload.
pub(crate) fn panic_message(panic: &(dyn std::any::Any + Send + 'static)) -> String {
    if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// Registry of control handlers.
pub struct ControlRegistry {
    handlers: Vec<Box<dyn ControlHandler>>,
}

impl ControlRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            handlers: Vec::new(),
        }
    }

    /// Adds a handler that will receive every emitted lifecycle event.
    pub fn register(&mut self, handler: Box<dyn ControlHandler>) {
        self.handlers.push(handler);
    }

    /// Emit an event to all registered handlers.
    ///
    /// A panicking handler is contained at this boundary: the panic is
    /// caught, logged, and the remaining handlers still receive the event —
    /// a broken control must never abort a run or skip later handlers.
    pub fn emit(&self, event: &LifecycleEvent) {
        for handler in &self.handlers {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handler.on_event(event);
            }));
            if let Err(panic) = result {
                tracing::error!(
                    control = handler.name(),
                    event = ?event,
                    panic = %panic_message(&*panic),
                    "control handler panicked; continuing with remaining handlers"
                );
            }
        }
    }

    /// Number of registered handlers.
    #[must_use]
    pub fn handler_count(&self) -> usize {
        self.handlers.len()
    }

    /// Names of all registered handlers, in registration order.
    #[must_use]
    pub fn handler_names(&self) -> Vec<&str> {
        self.handlers.iter().map(|h| h.name()).collect()
    }
}

impl Default for ControlRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct CountingHandler {
        name: String,
        count: Arc<AtomicUsize>,
    }

    impl ControlHandler for CountingHandler {
        fn name(&self) -> &str {
            &self.name
        }
        fn on_event(&self, _event: &LifecycleEvent) {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn empty_registry_has_no_handlers() {
        let registry = ControlRegistry::new();
        assert_eq!(registry.handler_count(), 0);
    }

    #[test]
    fn register_and_count_handlers() {
        let mut registry = ControlRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        registry.register(Box::new(CountingHandler {
            name: "logger".into(),
            count: count.clone(),
        }));
        registry.register(Box::new(CountingHandler {
            name: "tracer".into(),
            count: count.clone(),
        }));
        assert_eq!(registry.handler_count(), 2);
        assert_eq!(registry.handler_names(), vec!["logger", "tracer"]);
    }

    #[test]
    fn emit_calls_all_handlers() {
        let mut registry = ControlRegistry::new();
        let count1 = Arc::new(AtomicUsize::new(0));
        let count2 = Arc::new(AtomicUsize::new(0));
        registry.register(Box::new(CountingHandler {
            name: "h1".into(),
            count: count1.clone(),
        }));
        registry.register(Box::new(CountingHandler {
            name: "h2".into(),
            count: count2.clone(),
        }));

        registry.emit(&LifecycleEvent::BeforeExperiment);
        assert_eq!(count1.load(Ordering::Relaxed), 1);
        assert_eq!(count2.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn emit_multiple_events() {
        let mut registry = ControlRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        registry.register(Box::new(CountingHandler {
            name: "counter".into(),
            count: count.clone(),
        }));

        registry.emit(&LifecycleEvent::BeforeExperiment);
        registry.emit(&LifecycleEvent::BeforeMethod);
        registry.emit(&LifecycleEvent::BeforeActivity {
            name: "kill-pod".into(),
        });
        registry.emit(&LifecycleEvent::AfterActivity {
            name: "kill-pod".into(),
        });
        registry.emit(&LifecycleEvent::AfterMethod);
        registry.emit(&LifecycleEvent::AfterExperiment);

        assert_eq!(count.load(Ordering::Relaxed), 6);
    }

    #[test]
    fn panicking_handler_is_contained_and_remaining_handlers_still_receive_events() {
        struct PanicHandler;
        impl ControlHandler for PanicHandler {
            fn name(&self) -> &'static str {
                "panicker"
            }
            fn on_event(&self, _event: &LifecycleEvent) {
                panic!("deliberate control panic");
            }
        }

        let mut registry = ControlRegistry::new();
        registry.register(Box::new(PanicHandler));
        let count = Arc::new(AtomicUsize::new(0));
        registry.register(Box::new(CountingHandler {
            name: "counter".into(),
            count: count.clone(),
        }));

        registry.emit(&LifecycleEvent::BeforeExperiment);

        assert_eq!(
            count.load(Ordering::Relaxed),
            1,
            "a panicking handler must not skip or abort the remaining handlers"
        );
    }

    // ── ProviderControl (declared experiment controls) ─────────

    use crate::runner::ActivityOutcome;
    use crate::types::Control;
    use std::sync::Mutex;

    /// Executor that records every activity it is asked to run.
    struct RecordingExecutor {
        activities: Arc<Mutex<Vec<crate::types::Activity>>>,
        success: bool,
    }

    impl crate::runner::ActivityExecutor for RecordingExecutor {
        fn execute(&self, activity: &crate::types::Activity) -> ActivityOutcome {
            self.activities.lock().unwrap().push(activity.clone());
            ActivityOutcome {
                success: self.success,
                output: None,
                error: if self.success {
                    None
                } else {
                    Some("boom".into())
                },
                duration_ms: 1,
            }
        }
    }

    /// Executor that keeps what it is given for a control: the declared
    /// step and the identity of the event, apart.
    struct ControlRecorder {
        calls: Arc<Mutex<Vec<(crate::types::Activity, ControlIdentity)>>>,
    }

    impl crate::runner::ActivityExecutor for ControlRecorder {
        fn execute(&self, _activity: &crate::types::Activity) -> ActivityOutcome {
            panic!("a control goes through execute_control");
        }

        fn execute_control(
            &self,
            activity: &crate::types::Activity,
            identity: &ControlIdentity,
        ) -> ActivityOutcome {
            self.calls
                .lock()
                .unwrap()
                .push((activity.clone(), identity.clone()));
            ActivityOutcome {
                success: true,
                output: None,
                error: None,
                duration_ms: 1,
            }
        }
    }

    /// The step a control declares is judged as it is written: the event
    /// identity comes apart from it, for the executor to add after the
    /// judge.
    #[test]
    fn a_process_control_is_judged_as_declared_and_gets_the_event_apart() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let executor: Arc<dyn crate::runner::ActivityExecutor> = Arc::new(ControlRecorder {
            calls: calls.clone(),
        });
        let declared = std::collections::HashMap::from([("MODE".to_string(), "fast".to_string())]);
        let mut registry = ControlRegistry::new();
        registry.register(Box::new(ProviderControl::new(
            process_control(declared.clone()),
            executor,
        )));

        registry.emit(&LifecycleEvent::BeforeActivity {
            name: "kill-pod".into(),
        });

        let calls = calls.lock().unwrap();
        let [(activity, identity)] = calls.as_slice() else {
            panic!("one call: {calls:?}");
        };
        let crate::types::Provider::Process { env, .. } = &activity.provider else {
            panic!("expected process provider");
        };
        assert_eq!(env, &declared);
        assert_eq!(
            identity.env(),
            vec![
                (
                    "TUMULT_CONTROL_EVENT".to_string(),
                    "before_activity".to_string()
                ),
                (
                    "TUMULT_CONTROL_ACTIVITY".to_string(),
                    "kill-pod".to_string()
                ),
            ]
        );
    }

    /// For a script or a native control too, the event comes from Tumult:
    /// a declared value gives way, and an event of the experiment carries
    /// no activity.
    #[test]
    fn the_engine_sets_the_event_of_a_script_or_native_control_over_a_declared_value() {
        let declared = std::collections::HashMap::from([
            ("control_event".to_string(), serde_json::json!("declared")),
            (
                "control_activity".to_string(),
                serde_json::json!("declared"),
            ),
            ("mode".to_string(), serde_json::json!("fast")),
        ]);
        let providers = [
            crate::types::Provider::Script {
                plugin: "hooks".into(),
                function: "notify".into(),
                arguments: declared.clone(),
                timeout_s: None,
            },
            crate::types::Provider::Native {
                plugin: "tumult-http".into(),
                function: "get".into(),
                arguments: declared.clone(),
            },
        ];
        for provider in providers {
            let activity = crate::types::Activity {
                name: "control:notify".into(),
                provider,
                ..crate::types::Activity::default()
            };
            let at_a_step = ControlIdentity::of(&LifecycleEvent::BeforeActivity {
                name: "kill-pod".into(),
            });
            let at_the_start = ControlIdentity::of(&LifecycleEvent::BeforeExperiment);

            for (identity, event, step) in [
                (at_a_step, "before_activity", Some("kill-pod")),
                (at_the_start, "before_experiment", None),
            ] {
                let given = identity.given_to(&activity);
                let arguments = match &given.provider {
                    crate::types::Provider::Script { arguments, .. }
                    | crate::types::Provider::Native { arguments, .. } => arguments,
                    crate::types::Provider::Process { .. } => unreachable!(),
                };
                assert_eq!(arguments["control_event"], serde_json::json!(event));
                assert_eq!(
                    arguments.get("control_activity"),
                    step.map(|step| serde_json::json!(step)).as_ref()
                );
                assert_eq!(arguments["mode"], serde_json::json!("fast"));
            }
        }
    }

    /// The step of a script or native control goes to the executor as it
    /// is declared, as a process step does.
    #[test]
    fn a_script_control_is_given_as_declared_with_the_event_apart() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let executor: Arc<dyn crate::runner::ActivityExecutor> = Arc::new(ControlRecorder {
            calls: calls.clone(),
        });
        let declared = crate::types::Provider::Script {
            plugin: "hooks".into(),
            function: "notify".into(),
            arguments: std::collections::HashMap::new(),
            timeout_s: None,
        };
        let mut registry = ControlRegistry::new();
        registry.register(Box::new(ProviderControl::new(
            Control {
                name: "notify".into(),
                provider: declared.clone(),
            },
            executor,
        )));

        registry.emit(&LifecycleEvent::BeforeExperiment);

        let calls = calls.lock().unwrap();
        let [(activity, _)] = calls.as_slice() else {
            panic!("one call: {calls:?}");
        };
        assert_eq!(activity.provider, declared);
    }

    fn process_control(env: std::collections::HashMap<String, String>) -> Control {
        Control {
            name: "notify".into(),
            provider: crate::types::Provider::Process {
                path: "notify.sh".into(),
                arguments: vec![],
                env,
                timeout_s: Some(5.0),
            },
        }
    }

    #[test]
    fn declared_control_executes_on_every_event_with_event_identity() {
        let activities = Arc::new(Mutex::new(Vec::new()));
        let executor: Arc<dyn crate::runner::ActivityExecutor> = Arc::new(RecordingExecutor {
            activities: activities.clone(),
            success: true,
        });

        let mut registry = ControlRegistry::new();
        registry.register(Box::new(ProviderControl::new(
            process_control(std::collections::HashMap::new()),
            executor,
        )));

        registry.emit(&LifecycleEvent::BeforeExperiment);
        registry.emit(&LifecycleEvent::BeforeActivity {
            name: "kill-pod".into(),
        });

        let recorded = activities.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        let crate::types::Provider::Process { env, .. } = &recorded[0].provider else {
            panic!("expected process provider");
        };
        assert_eq!(
            env.get("TUMULT_CONTROL_EVENT").unwrap(),
            "before_experiment"
        );
        assert!(!env.contains_key("TUMULT_CONTROL_ACTIVITY"));
        let crate::types::Provider::Process { env, .. } = &recorded[1].provider else {
            panic!("expected process provider");
        };
        assert_eq!(env.get("TUMULT_CONTROL_EVENT").unwrap(), "before_activity");
        assert_eq!(env.get("TUMULT_CONTROL_ACTIVITY").unwrap(), "kill-pod");
    }

    #[test]
    fn the_engine_sets_the_event_identity_over_a_declared_value() {
        let activities = Arc::new(Mutex::new(Vec::new()));
        let executor: Arc<dyn crate::runner::ActivityExecutor> = Arc::new(RecordingExecutor {
            activities: activities.clone(),
            success: true,
        });
        let control = process_control(std::collections::HashMap::from([
            ("TUMULT_CONTROL_EVENT".to_string(), "declared".to_string()),
            (
                "TUMULT_CONTROL_ACTIVITY".to_string(),
                "declared".to_string(),
            ),
        ]));

        let mut registry = ControlRegistry::new();
        registry.register(Box::new(ProviderControl::new(control, executor)));
        registry.emit(&LifecycleEvent::BeforeActivity {
            name: "kill-pod".into(),
        });

        let recorded = activities.lock().unwrap();
        let crate::types::Provider::Process { env, .. } = &recorded[0].provider else {
            panic!("expected process provider");
        };
        assert_eq!(env.get("TUMULT_CONTROL_EVENT").unwrap(), "before_activity");
        assert_eq!(env.get("TUMULT_CONTROL_ACTIVITY").unwrap(), "kill-pod");
    }

    #[test]
    fn failing_control_does_not_panic_or_skip_other_handlers() {
        let executor: Arc<dyn crate::runner::ActivityExecutor> = Arc::new(RecordingExecutor {
            activities: Arc::new(Mutex::new(Vec::new())),
            success: false,
        });
        let mut registry = ControlRegistry::new();
        registry.register(Box::new(ProviderControl::new(
            process_control(std::collections::HashMap::new()),
            executor,
        )));
        let count = Arc::new(AtomicUsize::new(0));
        registry.register(Box::new(CountingHandler {
            name: "counter".into(),
            count: count.clone(),
        }));

        registry.emit(&LifecycleEvent::BeforeMethod);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn event_names_and_activity_names_are_stable() {
        assert_eq!(
            LifecycleEvent::BeforeExperiment.event_name(),
            "before_experiment"
        );
        assert_eq!(
            LifecycleEvent::AfterActivity { name: "a".into() }.event_name(),
            "after_activity"
        );
        assert_eq!(
            LifecycleEvent::AfterActivity { name: "a".into() }.activity_name(),
            Some("a")
        );
        assert_eq!(LifecycleEvent::BeforeMethod.activity_name(), None);
    }

    #[test]
    fn lifecycle_events_are_distinct() {
        let events = [
            LifecycleEvent::BeforeExperiment,
            LifecycleEvent::AfterExperiment,
            LifecycleEvent::BeforeMethod,
            LifecycleEvent::AfterMethod,
            LifecycleEvent::BeforeRollback,
            LifecycleEvent::AfterRollback,
            LifecycleEvent::BeforeHypothesis,
            LifecycleEvent::AfterHypothesis,
        ];
        // All events should be different from each other
        for (i, a) in events.iter().enumerate() {
            for (j, b) in events.iter().enumerate() {
                if i != j {
                    assert_ne!(a, b);
                }
            }
        }
    }
}
