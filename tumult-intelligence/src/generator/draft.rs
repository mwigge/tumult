//! A draft experiment from a fault and a target, with no model: each value
//! of a step comes from the node, the manifest or a rule of the fit table,
//! and the draft is kept only when it passes every check a run makes before
//! its first step.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use tumult_core::tool_policy::{Place, Seat, ToolPolicy};
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentTarget, Guard, Hypothesis, Provider, Tolerance,
};
use tumult_plugin::discovery::DiscoveryReport;
use tumult_plugin::manifest::{ArgumentType, ReachedFrom};

use super::fit::{
    ArgumentSource, Ending, FitEntry, FitTable, FunctionKind, Lasts, Property, TargetClass, LOOK_S,
};
use super::refusal::Refusal;
use super::secret::{not_taken, Given};
use super::summary::{self, Summary};
use super::target::Target;

/// The seconds a fault step may take before the run stops it. Each fault
/// the generator offers ends by itself well inside it.
pub const FAULT_TIMEOUT_S: f64 = 120.0;

/// The seconds a probe step may take.
pub const PROBE_TIMEOUT_S: f64 = 10.0;

/// The breaches in a row of the guard before it halts the run. A planned outage
/// is no breach until its time is over.
pub(super) const GUARD_BREACHES: u32 = 2;

/// The seconds that the steps of an outage and the looks at it may take
/// beside the planned ones.
const MARGIN_S: i64 = 5;

/// The source of a value that a caller set.
pub(super) const SET_BY_THE_CALLER: &str = "the one who asked for the draft";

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
    pub(crate) summary: Summary,
}

/// An outage that a fault makes by design, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Planned {
    /// How long the target is down.
    pub(crate) down_s: f64,
    /// How long after the start of the fault it answers again, at the latest.
    pub(crate) back_within_s: f64,
    /// Whether a probe of it waits for its time limit meanwhile.
    pub(super) hangs: bool,
}

impl Planned {
    /// How long the method lasts: the target is watched for a while after it
    /// is back.
    fn method_s(self) -> f64 {
        (self.back_within_s * 1.5).ceil()
    }
}

/// The outage that `entry` plans with `values` set by a caller; `None` for a
/// fault that is not to take its target down.
pub(crate) fn planned(entry: &FitEntry, values: &BTreeMap<String, String>) -> Option<Planned> {
    let outage = entry.outage.as_ref()?;
    let (down_s, hangs) = match &outage.lasts {
        #[allow(clippy::cast_precision_loss)] // some seconds
        Lasts::Held(seconds) => (*seconds as f64, false),
        Lasts::Hangs {
            argument,
            in_a_second,
        } => {
            let default = || {
                let declared = entry.arguments.iter().find(|a| a.name == *argument)?;
                declared.default.as_ref()
            };
            let length: f64 = values.get(argument).or_else(default)?.parse().ok()?;
            #[allow(clippy::cast_precision_loss)] // 1 or 1000
            let in_a_second = *in_a_second as f64;
            (length / in_a_second, true)
        }
    };
    #[allow(clippy::cast_precision_loss)] // some seconds
    let allowed = (outage.back_within_s + MARGIN_S) as f64;
    Some(Planned {
        down_s,
        back_within_s: (down_s + allowed).ceil(),
        hangs,
    })
}

/// What to do about a value of a caller that the fault does not take.
pub(super) const ANOTHER_VALUE: &str = "Give another value, or leave it out";

/// The reason of a target whose experiment names no environment.
pub(super) fn names_no_environment(target: &Target) -> Refusal {
    Refusal::new(
        format!("{} names no environment", target.label),
        "Add environment under target in its experiment",
    )
}

/// The arguments of a step of `entry` aimed at `target`, or why it can not
/// be aimed there.
///
/// A target argument takes the property of the node of its kind: every one
/// the node records. When the step runs in the container the node names,
/// an optional host that the function reads from inside the container is
/// left to its default there, which is that container. A port is set with
/// its host. An argument that says how the target is reached, such as a user,
/// takes what the registered steps give. A secret is set by its reference, and
/// only as the step gives it that the address is of. A required
/// argument that names no target takes a rule of the fit table, else the
/// default of its manifest.
/// A function that names no target acts on the machine that runs Tumult,
/// and is never aimed at a node.
///
/// # Errors
///
/// Returns the reason when a required argument has no value, when the
/// function names a target and the node gives none of it, when the declaration
/// of an argument refuses the value the node gives, or when the registered
/// steps get in with a secret that they do not refer to by its name, or with a
/// value of the configuration.
pub(crate) fn aim(entry: &FitEntry, target: &Target) -> Result<Vec<SetArgument>, Refusal> {
    let in_container = entry
        .arguments
        .iter()
        .any(|a| a.from == Some(Property::Container))
        && target.properties.contains_key(&Property::Container);
    let mut set = Vec::new();
    for argument in &entry.arguments {
        if let Some(value) = value_of(argument, target, in_container)? {
            check(argument, &value.value)?;
            set.push(value);
        }
    }
    drop_unaimed_ports(entry, &mut set);
    let aims = entry
        .arguments
        .iter()
        .filter(|a| a.from.is_some_and(Property::names_the_target))
        .collect::<Vec<_>>();
    if aims.is_empty() {
        return Err(Refusal::yourself(
            format!(
                "{} names no target, so it would act on the machine that runs Tumult",
                entry.id()
            ),
            "Write this test yourself if you want that",
        ));
    }
    let aimed = set.iter().any(|s| aims.iter().any(|a| a.name == s.name));
    if !aimed {
        let left_out = aims.iter().find_map(|a| target.left_out.get(&a.from?));
        if let Some(reason) = left_out {
            return Err(reason.clone());
        }
        let wanted: BTreeSet<&str> = aims
            .iter()
            .filter_map(|a| a.from.map(Property::as_str))
            .collect();
        return Err(Refusal::new(
            format!(
                "Tumult knows no {} of {}",
                wanted.into_iter().collect::<Vec<_>>().join(" or "),
                target.label
            ),
            "Name one in a step of its experiment",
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
) -> Result<Option<SetArgument>, Refusal> {
    let needs = |what: &str| format!("it needs {}, {what}", argument.name);
    if argument.secret {
        return secret_of(argument, target, in_container);
    }
    if let Some(value) = &argument.value {
        return Ok(Some(set(argument, value, "a rule of the fit table")));
    }
    if let Some(property) = argument.from {
        // Another table is not what a probe or a fault that asks for none
        // is about.
        if property == Property::Table && !argument.required {
            return Ok(None);
        }
        let inside = argument
            .declared
            .as_ref()
            .is_some_and(|d| d.reached_from == Some(ReachedFrom::Container));
        if in_container && inside && !argument.required {
            return Ok(None);
        }
        if target.unclean.contains(property.as_str()) && target.properties.contains_key(&property) {
            return Err(Refusal::new(
                format!(
                    "{}: the name holds characters that a draft does not carry",
                    argument.name
                ),
                "Rename it, or write this test yourself",
            ));
        }
        if let Some(known) = target.properties.get(&property) {
            return Ok(Some(set(argument, &known.value, &known.source)));
        }
        if let Some(reason) = target.left_out.get(&property).filter(|_| argument.required) {
            return Err(reason.clone());
        }
        if argument.required {
            let what = property.as_str();
            return Err(Refusal::new(
                needs(&format!("a {what} that Tumult does not know")),
                format!("Name the {what} in a step of its experiment"),
            ));
        }
        return Ok(None);
    }
    if argument.reaches {
        if let Some(reason) = target.withheld.get(&argument.name) {
            return Err(reason.because(needs(&format!("and {}", reason.why))));
        }
        if let Some(known) = target.reached_with.get(&argument.name) {
            if target.unclean.contains(&argument.name) {
                return Err(format!(
                    "{}: the value holds characters that a draft does not carry",
                    argument.name
                )
                .into());
            }
            return Ok(Some(set(argument, &known.value, &known.source)));
        }
    }
    if !argument.required {
        return Ok(None);
    }
    match &argument.default {
        Some(default) => Ok(Some(set(argument, default, "the default of the manifest"))),
        None => Err(needs("and nothing says what it is").into()),
    }
}

/// The reference that the secret `argument` takes on `target`, none when the
/// target asks for none. It is the one of the step that the address is of, and
/// only when the draft goes the same way: inside the container or from outside.
fn secret_of(
    argument: &ArgumentSource,
    target: &Target,
    in_container: bool,
) -> Result<Option<SetArgument>, Refusal> {
    let name = &argument.name;
    let sent = target.sent.as_ref();
    let sent = sent.filter(|sent| sent.in_the_container == in_container);
    let given = sent.and_then(|sent| sent.given.get(name));
    if let (Some(sent), Some(Given::Reference(reference))) = (sent, given) {
        return Ok(Some(set(argument, &reference.written(), &sent.source)));
    }
    if argument.required || target.asks_for(name, in_container) {
        return Err(not_taken(name, given));
    }
    Ok(None)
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
fn check(argument: &ArgumentSource, value: &str) -> Result<(), Refusal> {
    let Some(declared) = &argument.declared else {
        return Ok(());
    };
    tumult_plugin::declared::check_value(declared, value).map_err(|why| {
        Refusal::new(
            format!(
                "the test does not take the value that is known for {}: {why}",
                argument.name
            ),
            format!("Change {} in its experiment", argument.name),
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

pub(super) fn activity(name: &str, kind: ActivityType, provider: Provider) -> Activity {
    Activity {
        name: name.to_string(),
        activity_type: kind,
        provider,
        tolerance: None,
        pause_before_s: None,
        pause_after_s: None,
        background: false,
        label_selector: None,
        layer: None,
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

/// The properties of the node that the fault step `set` aims with.
fn aimed_with(entry: &FitEntry, set: &[SetArgument]) -> BTreeSet<Property> {
    set.iter()
        .filter_map(|s| entry.arguments.iter().find(|a| a.name == s.name))
        .filter_map(|a| a.from)
        .collect()
}

/// The first value of `set` that names this machine, by the rule of the
/// tool policy: `localhost`, a name runtimes give this machine, or a
/// loopback or unspecified address in any of its forms. A container is
/// never one: the fault acts inside it.
fn this_machine_in<'s>(entry: &FitEntry, set: &'s [SetArgument]) -> Option<&'s str> {
    set.iter()
        .filter(|s| {
            entry.arguments.iter().any(|a| {
                a.name == s.name
                    && matches!(
                        a.from,
                        Some(
                            Property::Host
                                | Property::HostPort
                                | Property::Address
                                | Property::AddressList
                                | Property::Url
                        )
                    )
            })
        })
        .find(|s| s.value.split(',').any(|one| names_this_machine(one.trim())))
        .map(|s| s.value.as_str())
}

/// Whether `value`, a host, `host:port`, an address or a URL, names this
/// machine.
pub(super) fn names_this_machine(value: &str) -> bool {
    let rest = value.split_once("://").map_or(value, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    // The host without its port; a bare IPv6 address goes in brackets, as
    // an entry of the policy has it.
    let entry = match host.strip_prefix('[') {
        Some(inner) => format!("[{}]", inner.split(']').next().unwrap_or(inner)),
        None if host.matches(':').count() > 1 => format!("[{host}]"),
        None => host.split(':').next().unwrap_or(host).to_string(),
    };
    tumult_core::tool_policy::HostPattern::parse(&entry)
        .is_ok_and(|pattern| pattern.names_every_port_of_this_machine())
}

/// The first probe of [`ordered_probes`] that can be aimed at the same
/// thing as the fault: the node with only the properties the fault step
/// aims with, so the probe reads what the fault changes.
fn probe_for<'t>(
    table: &'t FitTable,
    fault: &FitEntry,
    fault_set: &[SetArgument],
    target: &Target,
) -> Result<(&'t FitEntry, Vec<SetArgument>), Refusal> {
    let classes = target.classes();
    let mut same = target.clone();
    let used = aimed_with(fault, fault_set);
    same.properties
        .retain(|property, _| used.contains(property) || *property == Property::Database);
    let mut why = Vec::new();
    for probe in ordered_probes(table, fault, &classes) {
        match aim(probe, &same) {
            Ok(arguments) => return Ok((probe, arguments)),
            Err(reason) => why.push(reason),
        }
    }
    let Some(first) = why.into_iter().min() else {
        return Err(format!(
            "no check fits {}, so nothing would show whether it stays healthy",
            target.label
        )
        .into());
    };
    Err(first.because(format!(
        "no check of {} looks at what the fault acts on, so nothing would show whether it \
             stays healthy ({})",
        target.label, first.why
    )))
}

/// The undo of `entry` as a step, when the fault ends by its rollback: it
/// sets those arguments of the fault that the undo declares, and the values
/// the fit table gives. With these it does nothing when the fault is undone
/// already.
///
/// # Errors
///
/// Returns the reason when the plugin has no such undo.
fn undo_of(
    entry: &FitEntry,
    fault: &[SetArgument],
    plugins: &DiscoveryReport,
) -> Result<Option<(Activity, Step)>, String> {
    let Some(Ending::Rollback { undo, set }) = &entry.ending else {
        return Ok(None);
    };
    let declared = plugins
        .find(&entry.plugin)
        .and_then(|found| found.manifest.function(undo))
        .map(|function| function.arguments.to_vec())
        .ok_or_else(|| format!("{} has no undo {undo}", entry.plugin))?;
    let mut arguments: Vec<SetArgument> = fault
        .iter()
        .filter(|s| declared.iter().any(|d| d.name == s.name))
        .cloned()
        .collect();
    for value in set {
        arguments.push(SetArgument {
            name: value.name.clone(),
            value: value.value.clone(),
            source: "a rule of the fit table".to_string(),
        });
    }
    arguments.sort();
    // The undo is no entry of the table: its values go to the provider as
    // text, as a script reads them.
    let undo_entry = FitEntry {
        plugin: entry.plugin.clone(),
        function: undo.clone(),
        kind: FunctionKind::Action,
        fits: entry.fits.clone(),
        arguments: Vec::new(),
        healthy: None,
        native: entry.native,
        ending: None,
        outage: None,
        goes_on_for_s: None,
    };
    let step = Step {
        function: undo_entry.id(),
        arguments: arguments.clone(),
    };
    let provider = provider(&undo_entry, &arguments, FAULT_TIMEOUT_S);
    Ok(Some((activity(undo, ActivityType::Action, provider), step)))
}

/// The table of `target` that `entry` acts on, when it acts on one.
fn table_of<'t>(entry: &FitEntry, target: &'t Target) -> Option<&'t str> {
    let takes_one = |a: &ArgumentSource| a.required && a.from == Some(Property::Table);
    let known = target.properties.get(&Property::Table)?;
    entry
        .arguments
        .iter()
        .any(takes_one)
        .then_some(known.value.as_str())
}

/// The words of the blast radius of `entry` on `target` in `environment`:
/// what it acts on, what the test `does` to it, and how that ends. `planned`
/// is the time that the target is down.
pub(crate) fn blast_radius(
    entry: &FitEntry,
    target: &Target,
    environment: &str,
    planned: Option<Planned>,
    does: &str,
) -> String {
    let classes = target.classes();
    let class = TargetClass::ALL
        .into_iter()
        .find(|c| classes.contains(c) && entry.fits.contains(c))
        .map_or("system", TargetClass::in_words);
    let label = &target.label;
    // The name of the definition can be that of another system than the one
    // its step acts on.
    let acts_in = target
        .properties
        .get(&Property::Container)
        .filter(|known| known.value != *label && entry.fits.contains(&TargetClass::Container))
        .map(|known| format!(" (the container {})", known.value))
        .or_else(|| Some(format!(" (the table {})", table_of(entry, target)?)))
        .unwrap_or_default();
    let ends = match (planned, &entry.ending) {
        (Some(planned), Some(Ending::Rollback { .. })) => format!(
            "The run stops when it is not back within {}, and a run that stops undoes the change.",
            summary::lasts(planned.back_within_s)
        ),
        (_, Some(Ending::Itself { .. })) => {
            "The test acts on it alone, and the change ends by itself.".to_string()
        }
        _ => "The test acts on it alone, and undoes the change at the end.".to_string(),
    };
    format!("One {class}, {label}{acts_in}, in {environment}. {does}. {ends}")
}

/// Set each argument of `values` in `step`, the arguments of the fault
/// `entry`.
///
/// # Errors
///
/// Returns the reason for a name that is not one a caller may set, and for a
/// value outside its range.
fn set_by_the_caller(
    entry: &FitEntry,
    step: &mut Vec<SetArgument>,
    values: &BTreeMap<String, String>,
) -> Result<(), Refusal> {
    for (name, value) in values {
        let argument = entry.arguments.iter().find_map(|a| {
            a.may_set
                .as_ref()
                .filter(|m| m.name == *name)
                .map(|m| (a, m))
        });
        let Some((argument, may)) = argument else {
            return Err(not_to_set(entry));
        };
        let refused = |why: &str| Refusal::new(format!("{name}: {why}"), ANOTHER_VALUE);
        if let Some(declared) = &argument.declared {
            tumult_plugin::declared::check_value(declared, value).map_err(|why| refused(&why))?;
        }
        if let (Some(min), Some(max)) = (may.min, may.max) {
            let number: f64 = value.parse().map_err(|_| refused("it must be a number"))?;
            #[allow(clippy::cast_precision_loss)]
            let inside = (min as f64..=max as f64).contains(&number);
            if !inside {
                return Err(refused(&format!("it must be {min} to {max}")));
            }
        }
        step.retain(|s| s.name != *name);
        step.push(set(argument, value, SET_BY_THE_CALLER));
    }
    step.sort();
    Ok(())
}

/// The refusal of an argument that a caller may not set in `entry`. It does
/// not repeat the name: that came from the caller.
fn not_to_set(entry: &FitEntry) -> Refusal {
    let may: Vec<&str> = entry.may_set().map(|m| m.name.as_str()).collect();
    if may.is_empty() {
        return Refusal::new(
            format!("{} has no value to set", entry.id()),
            "Leave values out",
        );
    }
    Refusal::new(
        format!("values may set only {} of {}", may.join(", "), entry.id()),
        "Leave the others out",
    )
}

/// What the check of a draft reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reads {
    /// Whether the target answers as it should.
    Health,
    /// Whether the container of the target runs, and nothing of what is in it.
    ContainerState,
}

impl Reads {
    fn of(probe: &FitEntry) -> Self {
        if probe
            .fits
            .iter()
            .all(|class| *class == TargetClass::Container)
        {
            return Self::ContainerState;
        }
        Self::Health
    }

    /// The title of the steady state of `label`.
    fn steady_state(self, label: &str) -> String {
        match self {
            Self::Health => format!("{label} is healthy"),
            Self::ContainerState => format!("the container of {label} runs"),
        }
    }

    /// What a run on `label` shows when it passes, in one or two sentences.
    fn proves(self, label: &str, planned: Option<Planned>) -> String {
        let Some(Planned {
            down_s,
            back_within_s,
            ..
        }) = planned
        else {
            return match self {
                Self::Health => format!(
                    "{label} stays healthy while the change lasts, and is healthy after it."
                ),
                Self::ContainerState => format!(
                    "The container of {label} runs while the change lasts, and after it. {}",
                    not_the_health_of(label)
                ),
            };
        };
        let [down, limit] = [down_s, back_within_s].map(summary::lasts);
        match self {
            Self::Health => format!(
                "{label} is healthy again within {limit} of the start of the change, which takes \
                 it down for {down}."
            ),
            Self::ContainerState => format!(
                "The container of {label} runs again within {limit} of the start of the change, \
                 which takes it down for {down}. {}",
                not_the_health_of(label)
            ),
        }
    }
}

/// What a check of the state of a container leaves open.
fn not_the_health_of(label: &str) -> String {
    format!(
        "The run looks at the state of the container only: it does not look at the health of \
         {label}. Register an experiment that has an HTTP check of {label}, and the next draft uses \
         it."
    )
}

/// The health check of the definition of `target`, as the check of a draft and
/// its step. The steady state keeps its time limit; see [`quick`] for the one
/// of the guard.
fn own_check(target: &Target) -> Option<(Activity, Step)> {
    let check = target.check.as_ref()?;
    let arguments: HashMap<String, serde_json::Value> =
        serde_json::from_str(&check.arguments).ok()?;
    let set = arguments.iter().map(|(name, value)| SetArgument {
        name: name.clone(),
        value: value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_string),
        source: check.source.clone(),
    });
    let mut step = Step {
        function: "tumult-http::check".to_string(),
        arguments: set.collect(),
    };
    step.arguments.sort();
    // The check judges the answer by its own arguments; a guard needs a
    // tolerance too, and this one takes every answer that the check took.
    let any_status = Tolerance::Regex {
        pattern: "\"status\":[1-5][0-9][0-9]".to_string(),
    };
    let provider = Provider::Native {
        plugin: "tumult-http".to_string(),
        function: "check".to_string(),
        arguments,
    };
    let mut activity = activity("check-is-healthy", ActivityType::Probe, provider);
    activity.tolerance = Some(any_status);
    Some((activity, step))
}

/// `probe` with a time limit of [`LOOK_S`] at most, for a guard that
/// looks at a target that answers no one for a while.
fn quick(probe: &mut Provider) {
    match probe {
        Provider::Script { timeout_s, .. } => {
            *timeout_s = Some(timeout_s.unwrap_or(LOOK_S).min(LOOK_S));
        }
        // The one native check of an outage is `tumult-http::check`.
        Provider::Native { arguments, .. } => {
            let own = arguments
                .get("timeout_s")
                .and_then(serde_json::Value::as_f64);
            let limit = own.unwrap_or(LOOK_S).min(LOOK_S);
            arguments.insert("timeout_s".to_string(), limit.into());
        }
        Provider::Process { .. } => {}
    }
}

/// The draft of `entry` on `target` with `values` set by a caller, or why
/// there is none. A draft whose fault only the state of the container would
/// show is checked by the health check of the registered definition, when it
/// has one that the checks of a run let through.
///
/// # Errors
///
/// As [`draft_with`].
pub(crate) fn draft(
    entry: &FitEntry,
    target: &Target,
    table: &FitTable,
    plugins: &DiscoveryReport,
    values: &BTreeMap<String, String>,
) -> Result<Draft, Refusal> {
    if let Some(own) = own_check(target) {
        let checked = draft_with(Some(own), entry, target, table, plugins, values);
        if checked.is_ok() {
            return checked;
        }
    }
    draft_with(None, entry, target, table, plugins, values)
}

/// The draft of `entry` on `target` with `values` set by a caller, checked by
/// `own` when nothing better than the state of the container is known, or why
/// there is none.
///
/// # Errors
///
/// Returns the reason when a caller may not set one of `values`, when the
/// node names no environment, a step can not
/// be aimed at the node, or the draft fails a check a run makes before its
/// first step: `tumult validate`, the argument checks and the tool policy
/// of the CLI with no policy file.
fn draft_with(
    own: Option<(Activity, Step)>,
    entry: &FitEntry,
    target: &Target,
    table: &FitTable,
    plugins: &DiscoveryReport,
    values: &BTreeMap<String, String>,
) -> Result<Draft, Refusal> {
    if let Some(reason) = target.uncarried() {
        return Err(reason);
    }
    let environment = target
        .environment
        .clone()
        .ok_or_else(|| names_no_environment(target))?;
    if entry.ending.is_none() {
        return Err(format!(
            "nothing says how {} ends, so Tumult does not suggest it",
            entry.id()
        )
        .into());
    }
    let mut fault_arguments = aim(entry, target)?;
    set_by_the_caller(entry, &mut fault_arguments, values)?;
    if let Some(value) = this_machine_in(entry, &fault_arguments) {
        return Err(Refusal::new(
            format!(
                "{} is at {value}, the machine that runs Tumult, so the fault would act on that \
                 machine",
                target.label
            ),
            "Name the host of the target in its experiment",
        ));
    }
    let (probe, probe_arguments) = probe_for(table, entry, &fault_arguments, target)?;
    let (reads, (check, probe)) = match (Reads::of(probe), own) {
        (Reads::ContainerState, Some(own)) => (Reads::Health, own),
        (reads, _) => (reads, check_step(probe, probe_arguments)?),
    };
    let planned = planned(entry, values);
    let mut fault = activity(
        &entry.function,
        ActivityType::Action,
        self::provider(entry, &fault_arguments, FAULT_TIMEOUT_S),
    );
    #[allow(clippy::cast_precision_loss)] // some seconds
    let goes_on_for_s = entry.goes_on_for_s.unwrap_or_default() as f64;
    fault.pause_after_s = Some(goes_on_for_s + SETTLE_S);
    let summary = summary::of_a_fault(entry, &target.label, &fault_arguments, planned, reads)?;
    let undo = undo_of(entry, &fault_arguments, plugins)?;
    let mut method = vec![fault];
    let mut halts = guard(target, check.clone(), GUARD_BREACHES);
    if let Some(planned) = planned {
        halts.back_within_s = Some(planned.back_within_s);
        let rest_s = planned.method_s() - planned.down_s;
        match &undo {
            // The method undoes the fault, and waits for the target.
            Some((undo, _)) => {
                method[0].pause_after_s = Some(planned.down_s);
                let mut undo = undo.clone();
                undo.pause_after_s = Some(rest_s);
                method.push(undo);
            }
            None => method[0].pause_after_s = Some(planned.method_s()),
        }
        let over_the_network = matches!(halts.probe.provider, Provider::Native { .. });
        if planned.hangs || over_the_network {
            quick(&mut halts.probe.provider);
        }
    }
    let secrets = target.sent.as_ref().map_or_else(Default::default, |sent| {
        sent.declarations_of(fault_arguments.iter().chain(&probe.arguments))
    });
    let experiment = Experiment {
        secrets,
        title: summary.does.clone(),
        description: Some(reads.proves(&target.label, planned)),
        tags: vec![
            tumult_authoring::domain_for(&entry.plugin)
                .tag()
                .to_string(),
            "generated".to_string(),
        ],
        target: Some(declared(target, &environment)),
        steady_state_hypothesis: Some(Hypothesis {
            title: reads.steady_state(&target.label),
            probes: vec![check.clone()],
        }),
        guards: vec![halts],
        blast_radius: Some(blast_radius(
            entry,
            target,
            &environment,
            planned,
            &summary.does,
        )),
        max_concurrent_faults: Some(1),
        method,
        // The same undo once more, for a run that stops before its own.
        rollbacks: undo.iter().map(|(step, _)| net(step)).collect(),
        // A target already down before the method must stay as it was.
        rollbacks_only_after_method: true,
        ..Default::default()
    };
    passes_every_check(&experiment, plugins)?;
    Ok(Draft {
        experiment,
        fault: Step {
            function: entry.id(),
            arguments: fault_arguments,
        },
        probe,
        rollback: undo.map(|(_, step)| step),
        summary,
    })
}

/// The target block of a draft on `target` in `environment`.
pub(super) fn declared(target: &Target, environment: &str) -> ExperimentTarget {
    ExperimentTarget {
        system: target.label.clone(),
        technology: target.technology.clone(),
        environment: Some(environment.to_string()),
        criticality: None,
        namespace: None,
        version: None,
    }
}

/// `undo` as a rollback, under a name of its own.
fn net(undo: &Activity) -> Activity {
    Activity {
        name: format!("ensure-{}", undo.name),
        ..undo.clone()
    }
}

/// The guard of a draft on `target`: the run halts when `check` fails
/// `min_breaches` times in a row.
pub(super) fn guard(target: &Target, check: Activity, min_breaches: u32) -> Guard {
    Guard {
        name: format!("{}-guard", target.label),
        probe: check,
        min_breaches,
        back_within_s: None,
    }
}

/// The step of the probe `entry` aimed at `target`, with its healthy answer.
///
/// # Errors
///
/// As [`aim`], and when the table has no healthy answer for it.
pub(super) fn probe_step(entry: &FitEntry, target: &Target) -> Result<(Activity, Step), Refusal> {
    Ok(check_step(entry, aim(entry, target)?)?)
}

/// The step of the probe `entry` with `arguments`, and its healthy answer.
fn check_step(entry: &FitEntry, arguments: Vec<SetArgument>) -> Result<(Activity, Step), String> {
    let healthy = entry
        .healthy
        .clone()
        .ok_or_else(|| format!("{} has no healthy answer", entry.id()))?;
    let mut check = activity(
        &format!("{}-is-healthy", entry.function),
        ActivityType::Probe,
        provider(entry, &arguments, PROBE_TIMEOUT_S),
    );
    check.tolerance = Some(healthy);
    let step = Step {
        function: entry.id(),
        arguments,
    };
    Ok((check, step))
}

/// Whether `experiment` passes what a run checks before its first step:
/// `tumult validate`, the argument checks of each step, and the judge of
/// the CLI with no policy file. A `process` step is refused first.
pub(super) fn passes_every_check(
    experiment: &Experiment,
    plugins: &DiscoveryReport,
) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_with_a_process_step_or_a_tool_that_is_not_there_does_not_pass() {
        let with = |provider: Provider| Experiment {
            title: "a draft".into(),
            method: vec![Activity {
                name: "fault".into(),
                provider,
                ..Default::default()
            }],
            ..Default::default()
        };
        let process = with(Provider::Process {
            path: "true".into(),
            arguments: vec![],
            env: HashMap::new(),
            timeout_s: None,
        });
        let unknown = with(Provider::Native {
            plugin: "tumult-nope".into(),
            function: "execute".into(),
            arguments: HashMap::new(),
        });
        let refused = |draft: &Experiment| {
            passes_every_check(draft, &DiscoveryReport::default()).unwrap_err()
        };

        assert_eq!(refused(&process), "a draft never holds a process step");
        assert!(refused(&unknown).contains("tumult-nope"));
    }

    fn secret(required: bool) -> ArgumentSource {
        ArgumentSource {
            name: "db_password".into(),
            required,
            from: Some(Property::Host),
            value: Some("hunter".into()),
            default: Some("hunter".into()),
            secret: true,
            reaches: false,
            declared: None,
            may_set: None,
        }
    }

    #[test]
    fn a_secret_is_never_set_and_a_required_one_leaves_the_draft_out() {
        let target = Target::new("ext:db", "db", "ext").with(Property::Host, "db.lab", "a test");

        assert_eq!(value_of(&secret(false), &target, false), Ok(None));
        let refused = value_of(&secret(true), &target, false).unwrap_err();
        assert!(refused.why.contains("does not give it"), "{refused}");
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
            reaches: false,
            declared: Some(declared),
            may_set: None,
        }
    }

    #[test]
    fn a_step_that_names_no_container_takes_the_host_also_of_a_target_in_one() {
        let inside =
            r#"{"name": "host", "type": "text", "target": "host", "reached_from": "container"}"#;
        let host = argument("host", false, Some(Property::Host), inside);
        let entry = entry(false, TargetClass::Postgres, vec![host]);
        let target = Target::new("ext:db", "db", "ext")
            .with(Property::Host, "db.lab", "a test")
            .with(Property::Container, "demo-db", "a test");

        assert_eq!(aim(&entry, &target).map(|set| set.len()), Ok(1));
    }

    #[test]
    fn a_step_with_a_value_that_names_no_target_is_not_aimed() {
        const HOST: &str = r#"{"name": "host", "type": "text"}"#;
        let number = r#"{"name": "count", "type": "integer"}"#;
        let host = argument("host", false, Some(Property::Host), HOST);
        let mut count = argument("count", true, None, number);
        count.value = Some("5".into());
        let entry = entry(false, TargetClass::Postgres, vec![host, count]);
        let nowhere = Target::new("ext:db", "db", "ext");
        let there = Target::new("ext:db", "db", "ext").with(Property::Host, "db.lab", "a test");

        assert!(aim(&entry, &nowhere).is_err());
        assert_eq!(aim(&entry, &there).map(|set| set.len()), Ok(2));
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
            ending: None,
            outage: None,
            goes_on_for_s: None,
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
    fn in_a_container_a_host_read_from_inside_it_is_left_out_and_any_other_host_is_set() {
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
                r#"{"name": "host", "type": "text", "target": "host", "reached_from": "container"}"#,
            )
        };
        let elsewhere = argument(
            "host",
            false,
            Some(Property::Host),
            r#"{"name": "host", "type": "text", "target": "host"}"#,
        );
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

        let other = entry(false, TargetClass::Container, vec![container(), elsewhere]);

        assert_eq!(names(&aim(&optional, &node()).unwrap()), ["container_id"]);
        assert_eq!(
            names(&aim(&required, &node()).unwrap()),
            ["container_id", "host", "port"]
        );
        assert_eq!(
            names(&aim(&other, &node()).unwrap()),
            ["container_id", "host"]
        );
    }

    #[test]
    fn a_value_that_needed_cleaning_is_never_an_argument() {
        let container = argument(
            "container_id",
            true,
            Some(Property::Container),
            r#"{"name": "container_id", "type": "text", "target": "container"}"#,
        );
        let fault = entry(false, TargetClass::Container, vec![container]);
        let dirty = Target::new("ext:db", "db", "ext")
            .with(Property::Container, "db-1\u{1b}[2J", "a test")
            .cleaned();

        let refused = aim(&fault, &dirty).unwrap_err();

        assert!(
            refused
                .why
                .contains("the name holds characters that a draft does not carry"),
            "{refused}"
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

        assert!(
            refused
                .why
                .contains("does not take the value that is known for host"),
            "{refused}"
        );
    }

    #[test]
    fn this_machine_is_named_by_a_host_an_address_a_port_or_a_url() {
        for value in [
            "localhost",
            "LOCALHOST:6379",
            "127.0.0.1:5432",
            "[::1]:80",
            "::",
            "0.0.0.0",
            "http://localhost:8080/health",
            "https://user@127.0.0.1/",
            "http://[::1]/",
        ] {
            assert!(names_this_machine(value), "{value}");
        }
        for value in [
            "db.shop",
            "10.0.0.5:5432",
            "http://web.shop/",
            "fd00::1",
            "redis-1",
        ] {
            assert!(!names_this_machine(value), "{value}");
        }
    }

    #[test]
    fn a_function_that_names_no_target_is_never_aimed_at_a_node() {
        let mut cache = Target::new("host:cache", "cache", "host");
        cache.technology = Some("redis".into());
        let table = FitTable::bundled().unwrap();
        let block = table.entry("tumult-db-redis", "block-clients").unwrap();
        let workers = argument(
            "workers",
            false,
            None,
            r#"{"name": "workers", "type": "integer"}"#,
        );
        let local = entry(false, TargetClass::Host, vec![workers]);

        let refused = aim(block, &cache).unwrap_err();
        let local_refused = aim(&local, &cache).unwrap_err();

        assert!(refused.why.contains("Tumult knows no "), "{refused}");
        assert!(
            local_refused
                .why
                .contains("would act on the machine that runs Tumult"),
            "{local_refused}"
        );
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

        let (activity, step) = undo_of(pause, &fault, &tumult_plugin::discovery::bundled())
            .unwrap()
            .expect("pause ends by its rollback");

        assert_eq!(step.function, "tumult-containers::unpause-container");
        assert_eq!(names(&step.arguments), ["container_id", "if_not"]);
        assert_eq!(step.arguments[1].value, "not-paused");
        let block = table.entry("tumult-db-redis", "block-clients").unwrap();
        assert_eq!(
            undo_of(block, &[], &tumult_plugin::discovery::bundled()),
            Ok(None)
        );
        let Provider::Script { function, .. } = activity.provider else {
            panic!("a script step");
        };
        assert_eq!(function, "unpause-container");
    }

    #[test]
    fn the_blast_radius_says_what_goes_down_for_how_long_and_how_it_ends() {
        let mut db = node();
        db.technology = Some("redis".into());
        let table = FitTable::bundled().unwrap();
        let said = |plugin: &str, function: &str, target: &Target| {
            let entry = table.entry(plugin, function).unwrap();
            let planned = planned(entry, &BTreeMap::new());
            blast_radius(entry, target, "lab", planned, "Do it to db")
        };

        assert_eq!(
            said("tumult-containers", "pause-container", &db),
            "One container, db (the container db-1), in lab. Do it to db. The run stops when it is \
             not back within 10 seconds, and a run that stops undoes the change."
        );
        assert_eq!(
            said("tumult-db-redis", "block-clients", &db),
            "One Redis server, db, in lab. Do it to db. The test acts on it alone, and the change \
             ends by itself."
        );
        db.technology = Some("mysql".into());
        let of_mysql = said("tumult-db-mysql", "kill-connections", &db);
        assert!(of_mysql.starts_with("One MySQL database, db, in lab."));
        db.label = "db-1".into();
        let same = said("tumult-containers", "pause-container", &db);
        assert!(same.starts_with("One container, db-1, in lab."), "{same}");
        let pause = table.entry("tumult-containers", "pause-container").unwrap();
        let undone = blast_radius(pause, &db, "lab", None, "Do it to db");
        assert!(
            undone.ends_with("undoes the change at the end."),
            "{undone}"
        );
    }

    /// The seconds of the outage, of the limit of the guard, and of the method.
    #[test]
    fn a_guard_waits_for_the_planned_outage_and_a_margin_and_the_method_for_the_guard() {
        const PAUSE: &str = "tumult-containers::pause-container";
        const KILL: &str = "tumult-containers::kill-container";
        const HANG: &str = "tumult-db-redis::simulate-hang";
        const BLOCK: &str = "tumult-db-redis::block-clients";
        let table = FitTable::bundled().unwrap();
        for (function, duration, down_s, back_within_s, method_s) in [
            (PAUSE, None, 4.0, 10.0, 15.0),
            (KILL, None, 2.0, 10.0, 15.0),
            (HANG, None, 5.0, 15.0, 23.0),
            (HANG, Some("20"), 20.0, 30.0, 45.0),
            (BLOCK, None, 5.0, 15.0, 23.0),
            (BLOCK, Some("4000"), 4.0, 14.0, 21.0),
        ] {
            let (plugin, name) = function.split_once("::").unwrap();
            let entry = table.entry(plugin, name).unwrap();
            let values = duration.map(|d| ("duration".to_string(), d.to_string()));
            let planned = planned(entry, &values.into_iter().collect()).expect("an outage");
            let got = (planned.down_s, planned.back_within_s);
            assert_eq!(got, (down_s, back_within_s), "{function} {duration:?}");
            assert!(
                (planned.method_s() - method_s).abs() < f64::EPSILON,
                "{function}"
            );
        }
        let kill = table
            .entry("tumult-db-postgres", "kill-connections")
            .unwrap();
        assert_eq!(planned(kill, &BTreeMap::new()), None);
    }
}
