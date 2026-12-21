//! A draft experiment from a fault and a target, with no model: each value
//! of a step comes from the node, the manifest or a rule of the fit table,
//! and the draft is kept only when it passes every check a run makes before
//! its first step.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use tumult_core::tool_policy::{Place, Seat, ToolPolicy};
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentTarget, Guard, Hypothesis, Provider,
};
use tumult_plugin::discovery::DiscoveryReport;
use tumult_plugin::manifest::ArgumentType;

use super::fit::{ArgumentSource, FitEntry, FitTable, FunctionKind, Property, TargetClass};
use super::target::Target;

/// The seconds a fault step may take before the run stops it. Each fault
/// the generator offers ends by itself well inside it.
pub const FAULT_TIMEOUT_S: f64 = 120.0;

/// The seconds a probe step may take.
pub const PROBE_TIMEOUT_S: f64 = 10.0;

/// The breaches in a row of the guard before it halts the run.
const GUARD_BREACHES: u32 = 2;

/// The pause after the fault, before the steady state is checked again.
const SETTLE_S: f64 = 5.0;

/// One argument a step sets, and where its value came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SetArgument {
    pub name: String,
    pub value: String,
    /// Such as `the Star Map detail endpoint`, `the default of the
    /// manifest` or `a rule of the fit table`.
    pub source: String,
}

/// A step of the draft, with its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    /// `plugin::function`.
    pub function: String,
    /// The arguments it sets, sorted by name.
    pub arguments: Vec<SetArgument>,
}

/// A draft and the steps it was built from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Draft {
    pub(crate) experiment: Experiment,
    pub(crate) fault: Step,
    pub(crate) probe: Step,
    pub(crate) rollback: Option<Step>,
}

/// The arguments of a step of `entry` aimed at `target`, or why it can not
/// be aimed there.
///
/// A target argument takes the property of the node of its kind. When the
/// function takes a container and the node names one, the step runs in the
/// container, so an optional host or address is left to its default. A
/// port is set with its host. A secret is never set. A required argument
/// that names no target takes a rule of the fit table, else the default of
/// its manifest.
///
/// # Errors
///
/// Returns the reason when a required argument has no value, when the
/// function names a target and the node gives none of it, or when the
/// declaration of an argument refuses the value the node gives.
pub(crate) fn aim(entry: &FitEntry, target: &Target) -> Result<Vec<SetArgument>, String> {
    let in_container = entry
        .arguments
        .iter()
        .any(|a| a.from == Some(Property::Container))
        && target.properties.contains_key(&Property::Container);
    let mut set = Vec::new();
    for argument in &entry.arguments {
        if let Some(value) = value_of(argument, target, in_container)? {
            check(entry, argument, &value.value)?;
            set.push(value);
        }
    }
    drop_unaimed_ports(entry, &mut set);
    let aims = entry
        .arguments
        .iter()
        .filter(|a| a.from.is_some_and(Property::names_the_target))
        .collect::<Vec<_>>();
    let aimed = set.iter().any(|s| aims.iter().any(|a| a.name == s.name));
    // A host function on a host runs on the machine that runs Tumult: it
    // names no target.
    let local =
        entry.fits.contains(&TargetClass::Host) && target.classes().contains(&TargetClass::Host);
    if !aims.is_empty() && !aimed && !local {
        let wanted: BTreeSet<&str> = aims
            .iter()
            .filter_map(|a| a.from.map(Property::as_str))
            .collect();
        return Err(format!(
            "{} can not be aimed at {}: the node records no {}",
            entry.id(),
            target.label,
            wanted.into_iter().collect::<Vec<_>>().join(" or ")
        ));
    }
    set.sort();
    Ok(set)
}

/// The value `argument` takes on `target`, none when it is left out.
fn value_of(
    argument: &ArgumentSource,
    target: &Target,
    in_container: bool,
) -> Result<Option<SetArgument>, String> {
    let missing = |what: &str| Err(format!("it needs {}, {what}", argument.name));
    if argument.secret {
        if argument.required {
            return missing("a secret, and a draft never holds one");
        }
        return Ok(None);
    }
    if let Some(value) = &argument.value {
        return Ok(Some(set(argument, value, "a rule of the fit table")));
    }
    if let Some(property) = argument.from {
        // A port goes with its host, which drop_unaimed_ports checks.
        let own = matches!(property, Property::Container | Property::Port);
        let skip = in_container && !own && !argument.required;
        if skip {
            return Ok(None);
        }
        if let Some(known) = target.properties.get(&property) {
            return Ok(Some(set(argument, &known.value, &known.source)));
        }
        if argument.required {
            return missing(&format!(
                "a {} that the node does not record",
                property.as_str()
            ));
        }
        return Ok(None);
    }
    if !argument.required {
        return Ok(None);
    }
    match &argument.default {
        Some(default) => Ok(Some(set(argument, default, "the default of the manifest"))),
        None => missing("which no node property and no rule gives"),
    }
}

fn set(argument: &ArgumentSource, value: &str, source: &str) -> SetArgument {
    SetArgument {
        name: argument.name.clone(),
        value: value.to_string(),
        source: source.to_string(),
    }
}

/// Leave out a port whose host argument the step does not set: the port
/// belongs to that host.
fn drop_unaimed_ports(entry: &FitEntry, set: &mut Vec<SetArgument>) {
    let names: BTreeSet<String> = set.iter().map(|s| s.name.clone()).collect();
    set.retain(|s| {
        let Some(argument) = entry.arguments.iter().find(|a| a.name == s.name) else {
            return true;
        };
        let host = argument.declared.as_ref().and_then(|d| d.port_of.as_ref());
        host.is_none_or(|host| names.contains(host))
    });
}

/// Whether the declaration of `argument` takes `value`.
fn check(entry: &FitEntry, argument: &ArgumentSource, value: &str) -> Result<(), String> {
    let Some(declared) = &argument.declared else {
        return Ok(());
    };
    tumult_plugin::declared::check_value(declared, value).map_err(|why| {
        format!(
            "{} refuses the value of {} that the node gives: {why}",
            entry.id(),
            argument.name
        )
    })
}

/// The arguments of `step` as the provider holds them: a number where the
/// function takes a number.
fn provider_arguments(
    entry: &FitEntry,
    step: &[SetArgument],
) -> HashMap<String, serde_json::Value> {
    step.iter()
        .map(|s| {
            let argument = entry.arguments.iter().find(|a| a.name == s.name);
            let numeric = argument
                .and_then(|a| a.declared.as_ref())
                .is_some_and(|d| matches!(d.kind, ArgumentType::Integer | ArgumentType::Number));
            let native_number = entry.native && s.value.parse::<i64>().is_ok();
            let value = match s.value.parse::<i64>() {
                Ok(number) if numeric || native_number => serde_json::Value::from(number),
                _ => serde_json::Value::from(s.value.clone()),
            };
            (s.name.clone(), value)
        })
        .collect()
}

/// The provider of a step of `entry` with `step`.
fn provider(entry: &FitEntry, step: &[SetArgument], timeout_s: f64) -> Provider {
    let arguments = provider_arguments(entry, step);
    if entry.native {
        return Provider::Native {
            plugin: entry.plugin.clone(),
            function: entry.function.clone(),
            arguments,
        };
    }
    Provider::Script {
        plugin: entry.plugin.clone(),
        function: entry.function.clone(),
        arguments,
        timeout_s: Some(timeout_s),
    }
}

fn activity(name: &str, kind: ActivityType, provider: Provider) -> Activity {
    Activity {
        name: name.to_string(),
        activity_type: kind,
        provider,
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
    }
}

/// The probes that fit `classes`: those of the most specific class first,
/// and in a class those of the plugin of `fault` first, as they read what
/// the fault changes.
fn ordered_probes<'t>(
    table: &'t FitTable,
    fault: &FitEntry,
    classes: &BTreeSet<TargetClass>,
) -> Vec<&'t FitEntry> {
    let mut ordered: Vec<&FitEntry> = Vec::new();
    for class in TargetClass::ALL.into_iter().filter(|c| classes.contains(c)) {
        let mut of_class = table.probes_for(&BTreeSet::from([class]));
        of_class.sort_by_key(|probe| probe.plugin != fault.plugin);
        for probe in of_class {
            if !ordered.contains(&probe) {
                ordered.push(probe);
            }
        }
    }
    ordered
}

/// The first probe of [`ordered_probes`] that can be aimed at `target`,
/// with its arguments.
fn probe_for<'t>(
    table: &'t FitTable,
    fault: &FitEntry,
    target: &Target,
) -> Result<(&'t FitEntry, Vec<SetArgument>), String> {
    let classes = target.classes();
    let mut why = Vec::new();
    for probe in ordered_probes(table, fault, &classes) {
        match aim(probe, target) {
            Ok(arguments) => return Ok((probe, arguments)),
            Err(reason) => why.push(reason),
        }
    }
    if why.is_empty() {
        return Err(format!("no probe fits {}", target.label));
    }
    Err(format!(
        "no probe that fits {} can be aimed at it ({})",
        target.label,
        why.join("; ")
    ))
}

/// The undo of `entry` as a rollback step, when the authoring table names
/// one and the fit table holds the plugin: it sets those arguments of the
/// fault that it declares.
fn rollback_for(
    entry: &FitEntry,
    fault: &[SetArgument],
    plugins: &DiscoveryReport,
) -> Option<(Activity, Step)> {
    let undo = tumult_authoring::rollback_action(&entry.plugin, &entry.function)?;
    let declared = plugins
        .find(&entry.plugin)?
        .manifest
        .function(undo)?
        .arguments
        .to_vec();
    let arguments: Vec<SetArgument> = fault
        .iter()
        .filter(|s| declared.iter().any(|d| d.name == s.name))
        .cloned()
        .collect();
    // The undo is no entry of the table: its values go to the provider as
    // text, as a script reads them.
    let undo_entry = FitEntry {
        plugin: entry.plugin.clone(),
        function: undo.to_string(),
        kind: FunctionKind::Action,
        fits: entry.fits.clone(),
        arguments: Vec::new(),
        healthy: None,
        native: entry.native,
    };
    let step = Step {
        function: undo_entry.id(),
        arguments: arguments.clone(),
    };
    let provider = provider(&undo_entry, &arguments, FAULT_TIMEOUT_S);
    Some((activity(undo, ActivityType::Action, provider), step))
}

/// The words of the blast radius of `entry` on `target` in `environment`.
pub(crate) fn blast_radius(entry: &FitEntry, target: &Target, environment: &str) -> String {
    let classes = target.classes();
    let class = TargetClass::ALL
        .into_iter()
        .find(|c| classes.contains(c) && entry.fits.contains(c))
        .map_or("target", TargetClass::as_str);
    let mut words = format!(
        "One {class}, {}, in {environment}: {} acts on it alone and ends by itself or by its rollback.",
        target.label,
        entry.id()
    );
    if entry.fits.contains(&TargetClass::Host) && !entry.native {
        words.push_str(" It runs on the machine that runs Tumult, so run it there.");
    }
    words
}

/// The draft of `entry` on `target`, or why there is none.
///
/// # Errors
///
/// Returns the reason when the node names no environment, a step can not
/// be aimed at the node, or the draft fails a check a run makes before its
/// first step: `tumult validate`, the argument checks and the tool policy
/// of the CLI with no policy file.
pub(crate) fn draft(
    entry: &FitEntry,
    target: &Target,
    table: &FitTable,
    plugins: &DiscoveryReport,
    proves: &str,
) -> Result<Draft, String> {
    let environment = target
        .environment
        .clone()
        .ok_or_else(|| format!("{} names no environment", target.label))?;
    let fault_arguments = aim(entry, target)?;
    let (probe, probe_arguments) = probe_for(table, entry, target)?;
    let healthy = probe
        .healthy
        .clone()
        .ok_or_else(|| format!("{} has no healthy answer", probe.id()))?;
    let mut check = activity(
        &format!("{}-is-healthy", probe.function),
        ActivityType::Probe,
        self::provider(probe, &probe_arguments, PROBE_TIMEOUT_S),
    );
    check.tolerance = Some(healthy);
    let mut fault = activity(
        &entry.function,
        ActivityType::Action,
        self::provider(entry, &fault_arguments, FAULT_TIMEOUT_S),
    );
    fault.pause_after_s = Some(SETTLE_S);
    let rollback = rollback_for(entry, &fault_arguments, plugins);
    let experiment = Experiment {
        title: format!("{} on {}", entry.function, target.label),
        description: Some(proves.to_string()),
        tags: vec![
            tumult_authoring::domain_for(&entry.plugin)
                .tag()
                .to_string(),
            "generated".to_string(),
        ],
        target: Some(ExperimentTarget {
            system: target.label.clone(),
            technology: target.technology.clone(),
            environment: Some(environment.clone()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        steady_state_hypothesis: Some(Hypothesis {
            title: format!("{} is healthy", target.label),
            probes: vec![check.clone()],
        }),
        guards: vec![Guard {
            name: format!("{}-guard", target.label),
            probe: check,
            min_breaches: GUARD_BREACHES,
        }],
        blast_radius: Some(blast_radius(entry, target, &environment)),
        max_concurrent_faults: Some(1),
        method: vec![fault],
        rollbacks: rollback.iter().map(|(a, _)| a.clone()).collect(),
        ..Default::default()
    };
    passes_every_check(&experiment, plugins)?;
    Ok(Draft {
        experiment,
        fault: Step {
            function: entry.id(),
            arguments: fault_arguments,
        },
        probe: Step {
            function: probe.id(),
            arguments: probe_arguments,
        },
        rollback: rollback.map(|(_, step)| step),
    })
}

/// Whether `experiment` passes what a run checks before its first step:
/// `tumult validate`, the argument checks of each step, and the judge of
/// the CLI with no policy file. A `process` step is refused first.
fn passes_every_check(experiment: &Experiment, plugins: &DiscoveryReport) -> Result<(), String> {
    let process = Place::providers_of(experiment)
        .into_iter()
        .any(|(_, provider)| matches!(provider, Provider::Process { .. }));
    if process {
        return Err("a draft never holds a process step".to_string());
    }
    tumult_authoring::validate_built(experiment).map_err(|e| e.to_string())?;
    tumult_exec::check::check_experiment(experiment, &HashMap::new(), plugins)
        .map_err(|e| e.to_string())?;
    tumult_exec::check::clear_plan(experiment, &ToolPolicy::without_file().on_seat(Seat::Cli))
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The provider of a fault step of `entry` with `arguments`.
pub(crate) fn fault_provider(entry: &FitEntry, arguments: &[SetArgument]) -> Provider {
    provider(entry, arguments, FAULT_TIMEOUT_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(required: bool) -> ArgumentSource {
        ArgumentSource {
            name: "db_password".into(),
            required,
            from: Some(Property::Host),
            value: Some("hunter".into()),
            default: Some("hunter".into()),
            secret: true,
            declared: None,
        }
    }

    #[test]
    fn a_secret_is_never_set_and_a_required_one_leaves_the_draft_out() {
        let target = Target::new("ext:db", "db", "ext").with(Property::Host, "db.lab", "a test");

        assert_eq!(value_of(&secret(false), &target, false), Ok(None));
        let refused = value_of(&secret(true), &target, false).unwrap_err();
        assert!(refused.contains("a draft never holds one"), "{refused}");
    }

    /// An argument of `name` that takes `from`, declared by `declared`.
    fn argument(
        name: &str,
        required: bool,
        from: Option<Property>,
        declared: &str,
    ) -> ArgumentSource {
        let declared: tumult_plugin::manifest::ScriptArgument =
            serde_json::from_str(declared).expect("a declaration");
        ArgumentSource {
            name: name.into(),
            required,
            from,
            value: None,
            default: None,
            secret: false,
            declared: Some(declared),
        }
    }

    /// A script function of the plugin `lab` with `arguments`.
    fn entry(native: bool, fits: TargetClass, arguments: Vec<ArgumentSource>) -> FitEntry {
        FitEntry {
            plugin: "lab".into(),
            function: "fault".into(),
            kind: FunctionKind::Action,
            fits: BTreeSet::from([fits]),
            arguments,
            healthy: None,
            native,
        }
    }

    /// A node with a container, a host and a port.
    fn node() -> Target {
        Target::new("ext:db", "db", "ext")
            .with(Property::Container, "db-1", "a test")
            .with(Property::Host, "db.lab", "a test")
            .with(Property::Port, "5432", "a test")
    }

    fn names(set: &[SetArgument]) -> Vec<&str> {
        set.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn in_a_container_an_optional_host_and_its_port_are_left_out_and_a_required_host_is_set() {
        let container = || {
            argument(
                "container_id",
                false,
                Some(Property::Container),
                r#"{"name": "container_id", "type": "text", "target": "container"}"#,
            )
        };
        let host = |required| {
            argument(
                "host",
                required,
                Some(Property::Host),
                r#"{"name": "host", "type": "text", "target": "host"}"#,
            )
        };
        let port = argument(
            "port",
            false,
            Some(Property::Port),
            r#"{"name": "port", "type": "integer", "port_of": "host"}"#,
        );
        let optional = entry(
            false,
            TargetClass::Container,
            vec![container(), host(false), port.clone()],
        );
        let required = entry(
            false,
            TargetClass::Container,
            vec![container(), host(true), port],
        );

        assert_eq!(names(&aim(&optional, &node()).unwrap()), ["container_id"]);
        assert_eq!(
            names(&aim(&required, &node()).unwrap()),
            ["container_id", "host", "port"]
        );
    }

    #[test]
    fn a_value_the_declaration_refuses_leaves_the_draft_out() {
        let host = argument(
            "host",
            true,
            Some(Property::Host),
            r#"{"name": "host", "type": "text", "required": true, "pattern": "^[a-z]+$"}"#,
        );
        let refused = aim(&entry(false, TargetClass::Host, vec![host]), &node()).unwrap_err();

        assert!(refused.contains("refuses the value of host"), "{refused}");
    }

    #[test]
    fn a_host_function_on_a_node_of_another_class_must_be_aimed() {
        let mut cache = Target::new("host:cache", "cache", "host");
        cache.technology = Some("redis".into());
        let table = FitTable::bundled().unwrap();
        let block = table.entry("tumult-db-redis", "block-clients").unwrap();

        let refused = aim(block, &cache).unwrap_err();

        assert!(refused.contains("the node records no"), "{refused}");
        let stress = table.entry("tumult-stress", "cpu-stress").unwrap();
        assert!(aim(stress, &cache).is_ok());
    }

    #[test]
    fn a_number_goes_to_the_provider_as_a_number_only_where_the_function_takes_one() {
        let count = argument(
            "count",
            true,
            None,
            r#"{"name": "count", "type": "integer"}"#,
        );
        let label = argument("label", true, None, r#"{"name": "label", "type": "text"}"#);
        let script = entry(false, TargetClass::Host, vec![count.clone(), label.clone()]);
        let native = entry(true, TargetClass::Host, vec![count, label]);
        let step = [
            set(&script.arguments[0], "5", "a test"),
            set(&script.arguments[1], "7", "a test"),
        ];
        let words = [set(&script.arguments[1], "seven", "a test")];

        let of_script = provider_arguments(&script, &step);
        let of_native = provider_arguments(&native, &step);

        assert_eq!(of_script["count"], serde_json::json!(5));
        assert_eq!(of_script["label"], serde_json::json!("7"));
        assert_eq!(of_native["label"], serde_json::json!(7));
        assert_eq!(
            provider_arguments(&native, &words)["label"],
            serde_json::json!("seven")
        );
    }

    #[test]
    fn a_rollback_runs_the_undo_with_the_arguments_of_the_fault_it_declares() {
        let table = FitTable::bundled().unwrap();
        let pause = table.entry("tumult-containers", "pause-container").unwrap();
        let fault = [
            set(&pause.arguments[0], "db-1", "a test"),
            SetArgument {
                name: "signal".into(),
                value: "KILL".into(),
                source: "a test".into(),
            },
        ];

        let (activity, step) =
            rollback_for(pause, &fault, &tumult_plugin::discovery::bundled()).unwrap();

        assert_eq!(step.function, "tumult-containers::unpause-container");
        assert_eq!(names(&step.arguments), ["container_id"]);
        let Provider::Script { function, .. } = activity.provider else {
            panic!("a script step");
        };
        assert_eq!(function, "unpause-container");
    }

    #[test]
    fn the_blast_radius_names_the_class_the_fault_acts_on_and_where_a_host_fault_runs() {
        let mut db = node();
        db.technology = Some("postgresql".into());
        db.environment = Some("staging".into());
        let table = FitTable::bundled().unwrap();
        let pause = table.entry("tumult-containers", "pause-container").unwrap();
        let mut box_ = Target::new("host:box", "box", "host");
        box_.technology = Some("redis".into());
        let stress = table.entry("tumult-stress", "cpu-stress").unwrap();
        let check = table.entry("tumult-http", "check").unwrap();
        let mut web = Target::new("svc:web", "web", "service");
        web.technology = Some("linux".into());

        assert_eq!(
            blast_radius(pause, &db, "staging"),
            "One container, db, in staging: tumult-containers::pause-container acts on it \
             alone and ends by itself or by its rollback."
        );
        assert!(blast_radius(stress, &box_, "lab")
            .ends_with("rollback. It runs on the machine that runs Tumult, so run it there."));
        assert!(blast_radius(check, &web, "lab").ends_with("by its rollback."));
    }
}
