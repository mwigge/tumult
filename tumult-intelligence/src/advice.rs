//! Recommendation items from the findings of a store: one item for each
//! plugin with untested actions, then each failing experiment, then each
//! stale experiment, ranked in that order. A store with no runs gets one
//! item: run a first experiment.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use tumult_authoring::script_args::{script_arguments, ScriptArgument};
use tumult_authoring::{
    build_experiment_unvalidated, catalog_from_plugins, encode_experiment, AuthoringError,
    ProbeSpec, ScaffoldRequest,
};
use tumult_core::engine::validate_experiment;
use tumult_core::types::{Activity, Provider};
use tumult_plugin::discovery::DiscoveredPlugin;

use crate::findings::{Failing, Findings, Gap, Stale, STALE_AFTER_DAYS};
use crate::types::RecommendationItem;

/// What to check before an item that injects a fault.
const PRECONDITIONS: [&str; 2] = [
    "Confirm target service ownership and rollback path.",
    "Run during an approved resilience testing window.",
];

/// The target a draft names, and the value it gives each argument its
/// script needs, until the operator sets the real one. It is the default
/// target of `tumult new`.
const DRAFT_TARGET: &str = "demo-target";

/// The value of a draft for an argument whose declaration refuses
/// [`DRAFT_TARGET`].
const DRAFT_NAME: &str = "demo_target";

/// The value of a draft for an argument that takes an address: one of the
/// addresses kept for documentation (RFC 5737), which no host has.
const DRAFT_ADDRESS: &str = "192.0.2.10";

/// The values of a draft for an argument that takes a name with the
/// prefix of a test: a key under `tumult:` and a topic that starts with
/// `tumult-`.
const DRAFT_PREFIXED: [&str; 2] = ["tumult:demo-target", "tumult-demo-target"];

/// The end of the next step of a gap.
const CHECK_AND_RUN: &str = "Check it with `tumult validate`, then run it with `tumult run`.";

/// The items for a store and the notes they leave.
#[derive(Debug, Default)]
pub(crate) struct Advice {
    pub(crate) items: Vec<RecommendationItem>,
    pub(crate) notes: Vec<String>,
}

/// The ranked items for `findings`. With `include_draft`, an item that
/// suggests a new experiment carries a draft of it in TOON.
pub(crate) fn advice(findings: &Findings, include_draft: bool) -> Advice {
    let mut advice = Advice::default();
    advice.notes.extend(findings.catalog_hint.clone());
    if findings.runs == 0 {
        let draft = advice.draft(include_draft, "a first experiment", || {
            encode_experiment(&tumult_authoring::starter()?)
        });
        advice.items.push(first_run(draft));
        return advice.ranked();
    }
    for gap in &findings.gaps {
        let reads = Reads::of(gap);
        let draft = advice.draft(include_draft, &gap.plugin, || gap_draft(gap, &reads));
        advice.items.push(coverage_gap(gap, &reads, draft));
    }
    advice.items.extend(findings.failing.iter().map(failing));
    advice.items.extend(findings.stale.iter().map(stale));
    if advice.items.is_empty() {
        advice.notes.push(
            "The store shows no untested action, failing experiment or stale experiment."
                .to_string(),
        );
    }
    advice.ranked()
}

impl Advice {
    /// The draft `build` makes when drafts are on. A draft that cannot be
    /// built is left out, and a note says why.
    fn draft<E: std::fmt::Display>(
        &mut self,
        include_draft: bool,
        subject: &str,
        build: impl FnOnce() -> Result<String, E>,
    ) -> Option<String> {
        if !include_draft {
            return None;
        }
        match build() {
            Ok(toon) => Some(toon),
            Err(e) => {
                self.notes.push(format!("No draft for {subject}: {e}"));
                None
            }
        }
    }

    /// The items numbered from 1 in their order.
    fn ranked(mut self) -> Self {
        for (rank, item) in (1..).zip(self.items.iter_mut()) {
            item.rank = rank;
        }
        self
    }
}

fn preconditions() -> Vec<String> {
    PRECONDITIONS.iter().map(ToString::to_string).collect()
}

fn first_run(draft: Option<String>) -> RecommendationItem {
    RecommendationItem {
        rank: 0,
        title: "No runs yet: run a first experiment".to_string(),
        rationale: "The store holds no runs yet, so it shows no gaps, failures or stale runs."
            .to_string(),
        plugins: Vec::new(),
        actions: Vec::new(),
        preconditions: Vec::new(),
        expected_learning: Some(
            "That runs reach the store, so the next recommendation can read them.".to_string(),
        ),
        kind: "first_run".to_string(),
        subject: None,
        next_step: "Run `tumult init` to write experiment.toon, a first experiment that takes \
                    a file of its own run away and puts it back. Then run it with \
                    `tumult run experiment.toon`."
            .to_string(),
        draft_toon: draft,
    }
}

/// What the step of the first untested action of a gap can set.
enum Reads<'a> {
    /// A native plugin: it lists no arguments.
    Native,
    /// The script of the action could not be read, and why.
    Unreadable(String),
    /// The script plugin and the arguments the script of the action reads.
    Script(&'a DiscoveredPlugin, Vec<ScriptArgument>),
}

impl<'a> Reads<'a> {
    fn of(gap: &'a Gap) -> Self {
        let Some(found) = &gap.script else {
            return Self::Native;
        };
        match arguments_of(found, first_action(gap)) {
            Ok(arguments) => Self::Script(found, arguments),
            Err(why) => Self::Unreadable(why),
        }
    }
}

/// The path of the script that `found` names for `action`, from the
/// folder of the plugin.
fn script_path(found: &DiscoveredPlugin, action: &str) -> Option<PathBuf> {
    found
        .manifest
        .actions
        .iter()
        .find(|candidate| candidate.name == action)
        .map(|candidate| candidate.script.clone())
}

/// The arguments the script that `found` names for `action` reads.
fn arguments_of(found: &DiscoveredPlugin, action: &str) -> Result<Vec<ScriptArgument>, String> {
    let Some(path) = script_path(found, action) else {
        return Err(format!(
            "{} names no script for {action}",
            found.manifest.name
        ));
    };
    read_arguments(found, &path)
}

/// The arguments the script at `path` of `found` reads, from its tree.
fn read_arguments(found: &DiscoveredPlugin, path: &Path) -> Result<Vec<ScriptArgument>, String> {
    found
        .text_of(path)
        .map(script_arguments)
        .ok_or_else(|| format!("its script {} could not be read", path.display()))
}

/// A draft that injects the first untested action of `gap`, built by the
/// code of `tumult new`. Each step sets only the arguments its script
/// reads: the ones it needs, at [`DRAFT_TARGET`]. A rollback gets the
/// same: what its script and its manifest say it needs. A rollback the
/// plugin does not list is left out.
fn gap_draft(gap: &Gap, reads: &Reads<'_>) -> Result<String, String> {
    let (found, arguments) = match reads {
        Reads::Script(found, arguments) => (*found, arguments),
        Reads::Native => {
            return Err(
                "a native plugin lists no arguments, so a draft could not name its target"
                    .to_string(),
            )
        }
        Reads::Unreadable(why) => return Err(why.clone()),
    };
    let action = first_action(gap);
    let mut experiment = build_experiment_unvalidated(
        &ScaffoldRequest {
            title: format!("Test {action} of {}", gap.plugin),
            plugin: gap.plugin.clone(),
            action: action.to_string(),
            args: IndexMap::new(),
            target: DRAFT_TARGET.to_string(),
            probe: ProbeSpec::default_for(DRAFT_TARGET),
        },
        &catalog_from_plugins(std::slice::from_ref(found)),
    );
    let mut set = draft_values(arguments, &HashMap::new());
    set.extend(declared_required(found, action));
    for step in &mut experiment.method {
        set_arguments(step, set.clone());
        fit_declarations(found, step);
        refuse_unfit(found, step)?;
    }
    let mut rollbacks = Vec::new();
    for mut step in std::mem::take(&mut experiment.rollbacks) {
        let Some(undo) = script_function(&step).map(str::to_string) else {
            continue;
        };
        let Some(path) = script_path(found, &undo) else {
            continue;
        };
        let mut values = draft_values(&read_arguments(found, &path)?, &set);
        values.extend(declared_required(found, &undo));
        set_arguments(&mut step, values);
        fit_declarations(found, &mut step);
        refuse_unfit(found, &step)?;
        rollbacks.push(step);
    }
    experiment.rollbacks = rollbacks;
    validate_experiment(&experiment)
        .map_err(|e| AuthoringError::Validation(e.to_string()).to_string())?;
    encode_experiment(&experiment).map_err(|e| e.to_string())
}

/// The values a draft step sets: [`DRAFT_TARGET`] for each argument of
/// `arguments` that the script needs or that `set` already holds.
fn draft_values(
    arguments: &[ScriptArgument],
    set: &HashMap<String, serde_json::Value>,
) -> HashMap<String, serde_json::Value> {
    arguments
        .iter()
        .filter(|argument| argument.required || set.contains_key(&argument.name))
        .map(|argument| (argument.name.clone(), DRAFT_TARGET.into()))
        .collect()
}

/// Give each argument of the script step `step` that its declaration
/// refuses at [`DRAFT_TARGET`] the value [`DRAFT_NAME`] instead, such as a
/// database name that takes no `-`, or else an address, or else the least
/// number it takes.
pub(crate) fn fit_declarations(found: &DiscoveredPlugin, step: &mut Activity) {
    let Provider::Script {
        function,
        arguments,
        ..
    } = &mut step.provider
    else {
        return;
    };
    let Some(declared) = found.manifest.function(function) else {
        return;
    };
    for declaration in declared.arguments {
        let takes = |value: &str| tumult_plugin::declared::check_value(declaration, value).is_ok();
        if takes(DRAFT_TARGET) {
            continue;
        }
        let typed = typed_value(declaration);
        let fitting = [DRAFT_NAME, DRAFT_ADDRESS]
            .into_iter()
            .chain(DRAFT_PREFIXED)
            .chain(typed.as_deref())
            .find(|value| takes(value))
            .unwrap_or(DRAFT_NAME);
        if let Some(value) = arguments.get_mut(&declaration.name) {
            *value = fitting.into();
        }
    }
}

/// The arguments the manifest of `found` says `function` needs, at
/// [`DRAFT_TARGET`]: a script may read one with a default and still need it.
fn declared_required(
    found: &DiscoveredPlugin,
    function: &str,
) -> HashMap<String, serde_json::Value> {
    found
        .manifest
        .function(function)
        .map(|declared| {
            declared
                .arguments
                .iter()
                .filter(|argument| argument.required)
                .map(|argument| (argument.name.clone(), DRAFT_TARGET.into()))
                .collect()
        })
        .unwrap_or_default()
}

/// Fail when a draft value of the script step `step` is still one its
/// declaration refuses, such as `confirm`, which only a person may set.
fn refuse_unfit(found: &DiscoveredPlugin, step: &Activity) -> Result<(), String> {
    let Provider::Script {
        function,
        arguments,
        ..
    } = &step.provider
    else {
        return Ok(());
    };
    let Some(declared) = found.manifest.function(function) else {
        return Ok(());
    };
    for declaration in declared.arguments {
        let Some(value) = arguments.get(&declaration.name).and_then(|v| v.as_str()) else {
            continue;
        };
        if tumult_plugin::declared::check_value(declaration, value).is_err() {
            return Err(format!(
                "{function} needs {} from a person: no draft value fits it",
                declaration.name
            ));
        }
    }
    Ok(())
}

/// The value of a draft for an argument of a type that takes no name: the
/// first choice, the least number, or a switch left off.
fn typed_value(declaration: &tumult_plugin::manifest::ScriptArgument) -> Option<String> {
    match declaration.kind {
        // A choice of one value that the step must set is a confirmation:
        // only a person gives it.
        tumult_plugin::manifest::ArgumentType::Choice
            if declaration.required && declaration.values.len() == 1 =>
        {
            None
        }
        tumult_plugin::manifest::ArgumentType::Choice => declaration.values.first().cloned(),
        tumult_plugin::manifest::ArgumentType::Boolean => Some("false".into()),
        tumult_plugin::manifest::ArgumentType::Integer
        | tumult_plugin::manifest::ArgumentType::Number
        | tumult_plugin::manifest::ArgumentType::Duration => {
            Some(declaration.min.unwrap_or(1).to_string())
        }
        tumult_plugin::manifest::ArgumentType::Text
        | tumult_plugin::manifest::ArgumentType::Path => None,
    }
}

/// The function of a script step.
fn script_function(step: &Activity) -> Option<&str> {
    match &step.provider {
        Provider::Script { function, .. } => Some(function),
        _ => None,
    }
}

/// Make `values` the arguments of a script step.
fn set_arguments(step: &mut Activity, values: HashMap<String, serde_json::Value>) {
    if let Provider::Script { arguments, .. } = &mut step.provider {
        *arguments = values;
    }
}

fn first_action(gap: &Gap) -> &str {
    gap.actions.first().map_or("", String::as_str)
}

/// The next step of `gap`: the arguments its script reads, and which of
/// them to set.
fn next_step(gap: &Gap, reads: &Reads<'_>) -> String {
    let opening = format!(
        "Write an experiment that injects {} {}",
        gap.plugin,
        first_action(gap)
    );
    let arguments = match reads {
        Reads::Native => {
            return format!(
                "{opening} with a native step. A native plugin lists no arguments: its page \
                 in the plugin docs names them. {CHECK_AND_RUN}"
            )
        }
        Reads::Unreadable(_) => {
            return format!(
                "{opening}. Its script could not be read, so this names no argument. \
                 {CHECK_AND_RUN}"
            )
        }
        Reads::Script(_, arguments) => arguments,
    };
    if arguments.is_empty() {
        return format!(
            "{opening}. Its script runs on the host that runs tumult and reads no argument. \
             {CHECK_AND_RUN}"
        );
    }
    let all = names(arguments.iter());
    let needed = names(arguments.iter().filter(|argument| argument.required));
    let set = if needed.is_empty() {
        "With none set, it uses the defaults of the script.".to_string()
    } else {
        format!("Set {needed}: the draft gives each the value {DRAFT_TARGET}.")
    };
    format!(
        "{opening}. Its script runs on the host that runs tumult and reads {all}. {set} \
         {CHECK_AND_RUN}"
    )
}

/// The names of `arguments`, joined with commas.
fn names<'a>(arguments: impl Iterator<Item = &'a ScriptArgument>) -> String {
    arguments
        .map(|argument| argument.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn coverage_gap(gap: &Gap, reads: &Reads<'_>, draft: Option<String>) -> RecommendationItem {
    let plugin = &gap.plugin;
    RecommendationItem {
        rank: 0,
        title: format!("Untested actions: {plugin}"),
        rationale: format!(
            "No stored run injected these actions of {plugin}: {}.",
            gap.actions.join(", ")
        ),
        plugins: vec![plugin.clone()],
        actions: gap.actions.clone(),
        preconditions: preconditions(),
        expected_learning: Some(format!(
            "How the system copes with the faults of {plugin} that no run has tried."
        )),
        kind: "coverage_gap".to_string(),
        subject: Some(plugin.clone()),
        next_step: next_step(gap, reads),
        draft_toon: draft,
    }
}

fn failing(experiment: &Failing) -> RecommendationItem {
    let Failing {
        title,
        status,
        failed,
        judged,
    } = experiment;
    RecommendationItem {
        rank: 0,
        title: format!("Last run {status}: {title}"),
        rationale: format!(
            "Its last judged run {status}. {failed} of its {judged} judged runs failed. \
             An aborted or interrupted run is not judged."
        ),
        plugins: Vec::new(),
        actions: Vec::new(),
        preconditions: preconditions(),
        expected_learning: Some("Whether the fix holds under the same fault.".to_string()),
        kind: "failing".to_string(),
        subject: Some(title.clone()),
        next_step: "Read the journal of its last run, fix the cause, then run it again with \
                    `tumult run`."
            .to_string(),
        draft_toon: None,
    }
}

fn stale(experiment: &Stale) -> RecommendationItem {
    let Stale { title, days } = experiment;
    RecommendationItem {
        rank: 0,
        title: format!("No run for {days} days: {title}"),
        rationale: format!(
            "Its last run started {days} days ago. An experiment is stale after more than \
             {STALE_AFTER_DAYS} days without a run, the window of the risk scan and the \
             compliance score."
        ),
        plugins: Vec::new(),
        actions: Vec::new(),
        preconditions: preconditions(),
        expected_learning: Some(
            "Whether the system still behaves as its last run showed.".to_string(),
        ),
        kind: "stale".to_string(),
        subject: Some(title.clone()),
        next_step: "Run it again with `tumult run` to renew its evidence.".to_string(),
        draft_toon: None,
    }
}
