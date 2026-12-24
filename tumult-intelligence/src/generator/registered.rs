//! The targets the lake knows by their registered definitions, and the
//! candidates of the generator for them. A definition names its target
//! system, technology and environment, and its steps name the values a
//! step can aim at: the container, the host, the URL.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tumult_core::types::{ActivityType, Experiment, LoadTool, Provider};
use tumult_lake::{AnalyticsError, AnalyticsStore, QueryRow};
use tumult_plugin::discovery::DiscoveryReport;

use super::fit::{script_sources, ArgumentSource, FitTable, Property};
use super::generate::{draft_of, generate, Candidate, Generated, NotDrafted, MAX_LIMIT};
use super::knowledge::Knowledge;
use super::ownership::{leave_out_other_systems, take_its_server, StepRead, OF_A_SERVER};
use super::rules::Fired;
use super::target::{secret_in_address, Check, Known, Secret, Target};

/// Each version of each registered experiment definition, the newest of a
/// name first. A `GameDay` is a campaign of definitions, not one experiment,
/// and a draft came from the generator: it is no new target.
const DEFINITIONS: &str = "\
SELECT
    r.name,
    r.definition_toon
FROM run_registry AS r
WHERE r.kind IS NULL
ORDER BY r.name, r.registered_at_ns DESC, r.definition_toon";

/// The targets of the registered definitions, and the names of those that
/// do not parse.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Registered {
    pub targets: Vec<Target>,
    /// Definitions the generator could not read, with the reason.
    pub unreadable: Vec<String>,
}

/// Where each argument of `plugin::function` takes its value from, by its
/// name: from the fit table, else from the declarations of its manifest.
fn arguments_declared(
    table: &FitTable,
    plugins: &DiscoveryReport,
    plugin: &str,
    function: &str,
) -> BTreeMap<String, ArgumentSource> {
    let of_the_manifest = || {
        let manifest = &plugins.find(plugin)?.manifest;
        let declared = manifest.function(function)?;
        Some(script_sources(manifest, declared.arguments))
    };
    let arguments = match table.entry(plugin, function) {
        Some(entry) => entry.arguments.clone(),
        None => of_the_manifest().unwrap_or_default(),
    };
    arguments.into_iter().map(|a| (a.name.clone(), a)).collect()
}

/// The arguments of a step, as text.
fn arguments_of(provider: &Provider) -> Option<(&str, &str, BTreeMap<String, String>)> {
    let (plugin, function, arguments) = match provider {
        Provider::Native {
            plugin,
            function,
            arguments,
        }
        | Provider::Script {
            plugin,
            function,
            arguments,
            ..
        } => (plugin, function, arguments),
        Provider::Process { .. } => return None,
    };
    let text = arguments
        .iter()
        .map(|(name, value)| {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_string);
            (name.clone(), value)
        })
        .collect();
    Some((plugin.as_str(), function.as_str(), text))
}

/// The target `experiment` names, with the address its load goes to and the
/// values its steps aim at: those of the one server that the target is (see
/// [`take_its_server`]), the first step that names a value first. `None` when
/// it names no target.
#[must_use]
pub fn target_of_definition(
    id: &str,
    experiment: &Experiment,
    table: &FitTable,
    plugins: &DiscoveryReport,
    source: &str,
) -> Option<Target> {
    let declared = experiment.target.as_ref()?;
    let mut target = Target::new(id, &declared.system, "ext");
    target.technology.clone_from(&declared.technology);
    target.environment.clone_from(&declared.environment);
    target.source = source.to_string();
    // The address a person put a load on comes before one a probe looks at.
    if let Some(load) = experiment.load.as_ref().filter(|l| l.tool == LoadTool::Oha) {
        let url = load.script.to_string_lossy();
        target = target.with(Property::Url, &url, source);
    }
    let probes = experiment
        .steady_state_hypothesis
        .iter()
        .flat_map(|h| h.probes.iter());
    target.check = probes
        .clone()
        .chain(&experiment.method)
        .find_map(|step| check_of(&step.provider, source));
    let steps: Vec<StepRead> = experiment
        .method
        .iter()
        .chain(probes)
        .filter_map(|step| {
            let (plugin, function, arguments) = arguments_of(&step.provider)?;
            Some(StepRead {
                plugin: plugin.to_string(),
                acts: step.activity_type == ActivityType::Action,
                declared: arguments_declared(table, plugins, plugin, function),
                arguments,
            })
        })
        .collect();
    for step in take_its_server(&mut target, &steps, table, source) {
        for (name, value) in &step.arguments {
            let from = step.declared.get(name).and_then(|argument| argument.from);
            let Some(property) = from.filter(|from| !OF_A_SERVER.contains(from)) else {
                continue;
            };
            if !target.properties.contains_key(&property) {
                target.set(property, value, source);
            }
        }
        if !target.names().is_empty() {
            learn_how_it_is_reached(&mut target, &step.declared, &step.arguments, source);
        }
    }
    target.leave_out_secret_addresses();
    Some(target)
}

/// The arguments of `tumult-http::check` that say what a healthy answer is.
/// The others can hold a secret, as a header does.
const OF_A_CHECK: [&str; 8] = [
    "url",
    "method",
    "expect_status",
    "body_contains",
    "body_regex",
    "json_pointer",
    "json_equals",
    "timeout_s",
];

/// The health check that `provider` is, when a draft can hold it: with no
/// header or body, no value of the configuration, and an address without a
/// secret.
fn check_of(provider: &Provider, source: &str) -> Option<Check> {
    let Provider::Native {
        plugin,
        function,
        arguments,
    } = provider
    else {
        return None;
    };
    let url = arguments.get("url")?.as_str()?;
    let held: BTreeMap<_, _> = arguments.iter().collect();
    let text = serde_json::to_string(&held).ok()?;
    let is_a_check = plugin == "tumult-http"
        && function == "check"
        && arguments
            .keys()
            .all(|name| OF_A_CHECK.contains(&name.as_str()))
        && !text.contains("${")
        && secret_in_address(url, "").is_none();
    is_a_check.then(|| Check {
        url: url.to_string(),
        arguments: text,
        source: source.to_string(),
    })
}

/// What a step says of how `target` is reached: the values of its arguments
/// that reach a target, and whether it gives a secret to get in. Every step
/// that comes here is on the server of the target.
fn learn_how_it_is_reached(
    target: &mut Target,
    declared: &BTreeMap<String, ArgumentSource>,
    arguments: &BTreeMap<String, String>,
    source: &str,
) {
    let takes = |property: Property| {
        declared
            .values()
            .filter(move |argument| argument.from == Some(property))
            .filter_map(|argument| arguments.get(&argument.name))
    };
    let in_the_container = takes(Property::Container).next().is_some();
    for argument in declared.values() {
        let given = arguments.get(&argument.name);
        if argument.secret {
            target.secrets.insert(Secret {
                argument: argument.name.clone(),
                in_the_container,
                given: given.is_some(),
            });
            continue;
        }
        let Some(value) = given.filter(|_| argument.reaches) else {
            continue;
        };
        if value.contains("${") {
            let reason = "the registered steps take it from the configuration or a secret, and a \
                          draft holds no value of these";
            target
                .withheld
                .insert(argument.name.clone(), reason.to_string());
            continue;
        }
        let known = target.reached_with.entry(argument.name.clone());
        let known = known.or_insert_with(|| Known {
            value: value.clone(),
            source: source.to_string(),
        });
        if known.value != *value && !known.source.contains(ANOTHER) {
            known.source = format!("{}, {ANOTHER} step of it names another", known.source);
        }
    }
}

/// The word that says that a value is one of two.
const ANOTHER: &str = "and another";

/// Tell each of `targets` what the other definitions of the same server in the
/// same environment know of how it is reached. A value of its own stays, and
/// its source says who names another one. Where the others disagree, the
/// value is withheld: the generator does not pick one.
fn share_how_they_are_reached(targets: &mut [Target]) {
    let all = targets.to_vec();
    for target in targets.iter_mut().filter(|t| t.environment.is_some()) {
        let names = target.names();
        let same = |other: &&Target| {
            other.id != target.id
                && other.environment == target.environment
                && !names.is_disjoint(&other.names())
        };
        let others: Vec<&Target> = all.iter().filter(same).collect();
        let mut told: BTreeMap<&String, BTreeMap<&String, &String>> = BTreeMap::new();
        for other in &others {
            for (argument, known) in &other.reached_with {
                let values = told.entry(argument).or_default();
                values.entry(&known.value).or_insert(&known.source);
            }
        }
        let secrets = others.iter().flat_map(|other| other.secrets.clone());
        target.secrets.extend(secrets);
        for (argument, values) in told {
            if let Some(own) = target.reached_with.get_mut(argument) {
                let apart = values.iter().find(|(value, _)| ***value != own.value);
                if let Some((_, source)) = apart.filter(|_| !own.source.contains(ANOTHER)) {
                    own.source = format!("{}, {ANOTHER} is named by {source}", own.source);
                }
                continue;
            }
            let sources: Vec<&str> = values.values().map(|source| source.as_str()).collect();
            match values.iter().next() {
                Some((value, source)) if values.len() == 1 => {
                    let known = Known {
                        value: (*value).clone(),
                        source: (*source).clone(),
                    };
                    target.reached_with.insert(argument.clone(), known);
                }
                _ => {
                    let reason = format!(
                        "the registered definitions disagree on it: {}",
                        sources.join(" and ")
                    );
                    target.withheld.entry(argument.clone()).or_insert(reason);
                }
            }
        }
    }
}

/// The targets of the registered definitions in `store`.
///
/// # Errors
///
/// Returns the error of the query.
pub fn registered_targets(
    store: &AnalyticsStore,
    table: &FitTable,
    plugins: &DiscoveryReport,
) -> Result<Registered, AnalyticsError> {
    targets_in(store, table, plugins, &[])
}

/// [`registered_targets`] of the environments `envs`, and of every one when
/// there are none in the list: the newest version of each definition in each
/// environment.
/// A definition of another environment, or one whose environment is not
/// known, is not told of, not even as one that can not be read.
fn targets_in(
    store: &AnalyticsStore,
    table: &FitTable,
    plugins: &DiscoveryReport,
    envs: &[String],
) -> Result<Registered, AnalyticsError> {
    let mut registered = Registered::default();
    // The name that is read, the environments its versions named so far, and
    // whether its newest version could not be read.
    let mut of_name = (String::new(), BTreeSet::new(), false);
    for row in store.query(DEFINITIONS)? {
        let [name, toon] = columns(row);
        if of_name.0 != name {
            of_name = (name.clone(), BTreeSet::new(), false);
        }
        let (_, seen, unreadable) = &mut of_name;
        if *unreadable {
            continue;
        }
        let parsed = tumult_core::engine::parse_experiment(&toon);
        let environment = parsed
            .as_ref()
            .ok()
            .and_then(|experiment| experiment.target.as_ref()?.environment.clone());
        let is_in = |env: &String| envs.contains(env);
        if !envs.is_empty() && !environment.as_ref().is_some_and(is_in) {
            continue;
        }
        // An older version that can not be read is told of no more.
        let first = seen.is_empty();
        if !seen.insert(environment) || (parsed.is_err() && !first) {
            continue;
        }
        *unreadable = parsed.is_err();
        let experiment = match parsed {
            Ok(experiment) => experiment,
            Err(e) => {
                let name = crate::sanitise::lake_value(&name);
                let error = crate::sanitise::lake_value(&e.to_string());
                registered.unreadable.push(format!("{name}: {error}"));
                continue;
            }
        };
        let source = format!("the registered definition {name}");
        let id = format!("def:{name}");
        if let Some(target) = target_of_definition(&id, &experiment, table, plugins, &source) {
            registered.targets.push(target);
        }
    }
    leave_out_other_systems(&mut registered.targets);
    share_how_they_are_reached(&mut registered.targets);
    Ok(registered)
}

fn columns(row: QueryRow) -> [String; 2] {
    let values: Vec<String> = row.into();
    std::array::from_fn(|i| values.get(i).cloned().unwrap_or_default())
}

/// The candidates of the generator for the registered definitions of the
/// lake at `path`, with the bundled plugins: at most `limit`, the most
/// urgent first. Also the names of the definitions it could not read.
///
/// # Errors
///
/// As [`Lake::read`].
pub fn suggest(path: &Path, limit: usize) -> Result<(Generated, Vec<String>), String> {
    let lake = Lake::read(path, &[])?;
    let generated = lake.suggest(limit);
    Ok((generated, lake.registered.unreadable))
}

/// What the generator reads of a lake, for the environments of one caller.
#[derive(Debug)]
pub struct Lake {
    path: PathBuf,
    registered: Registered,
    knowledge: Knowledge,
    table: FitTable,
    plugins: DiscoveryReport,
}

impl Lake {
    /// The lake at `path` as one sees it who may see the environments
    /// `envs`, and every one when there are none in the list.
    ///
    /// # Errors
    ///
    /// Returns a message when the lake or the fit table can not be read. It
    /// names no path, so a remote caller learns nothing of the server.
    pub fn read(path: &Path, envs: &[String]) -> Result<Self, String> {
        let read = |e: AnalyticsError| {
            tracing::warn!(
                name: "intelligence.generator.lake_unreadable",
                { error.message = %e },
                "the generator can not read the lake"
            );
            "the lake can not be read".to_string()
        };
        let store = AnalyticsStore::open_read_only(path).map_err(read)?;
        let table =
            FitTable::bundled().map_err(|e| format!("the fit table can not be read: {e}"))?;
        let plugins = tumult_plugin::discovery::bundled();
        Ok(Self {
            path: path.to_path_buf(),
            registered: targets_in(&store, &table, &plugins, envs).map_err(read)?,
            knowledge: Knowledge::read_in(&store, envs).map_err(read)?,
            table,
            plugins,
        })
    }

    /// The definitions that could not be read, with the reason. None for a
    /// caller with environments: such a definition names none.
    #[must_use]
    pub fn unreadable(&self) -> &[String] {
        &self.registered.unreadable
    }

    /// How many targets the definitions name.
    #[must_use]
    pub fn targets(&self) -> usize {
        self.registered.targets.len()
    }

    /// At most `limit` candidates, the most urgent first.
    #[must_use]
    pub fn suggest(&self, limit: usize) -> Generated {
        generate(
            &self.registered.targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
            limit,
        )
    }

    /// The candidates for the target system `system` alone, in any case, the
    /// most urgent first, and the faults that fit it and are not offered.
    /// `None` when no definition names the system.
    #[must_use]
    pub fn suggest_for(&self, system: &str) -> Option<Generated> {
        let targets: Vec<Target> = self
            .registered
            .targets
            .iter()
            .filter(|target| target.label.eq_ignore_ascii_case(system))
            .cloned()
            .collect();
        if targets.is_empty() {
            return None;
        }
        Some(generate(
            &targets,
            &self.table,
            &self.knowledge,
            &self.plugins,
            MAX_LIMIT,
        ))
    }

    /// The candidate `id` with `values` set in its fault step, for a draft.
    /// Everyone who sees the environment of a draft may read it, so the draft
    /// is the one that a caller with that environment alone would get. It says
    /// that a run is long ago by the time that this caller sees.
    ///
    /// # Errors
    ///
    /// As [`draft_of`]. A candidate with no such reason gives no draft.
    pub fn draft(
        &self,
        id: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<Candidate, NotDrafted> {
        let of = |lake: &Self| {
            draft_of(
                id,
                values,
                &lake.registered.targets,
                &lake.table,
                &lake.knowledge,
                &lake.plugins,
            )
        };
        let environment = of(self)?.environment.value;
        let mut there = Self::read(&self.path, std::slice::from_ref(&environment))
            .map_err(NotDrafted::Refused)?;
        there.knowledge.as_of_ns = self.knowledge.as_of_ns;
        let mut candidate = match of(&there) {
            Err(NotDrafted::NoSuchCandidate) => {
                return Err(NotDrafted::Refused(format!(
                    "the reason for it names no environment, and a draft for {environment} says \
                     only what holds there. Run it in {environment} once, or write the file"
                )))
            }
            drafted => drafted?,
        };
        candidate.why = candidate
            .why
            .into_iter()
            .map(Fired::for_one_environment)
            .collect();
        Ok(candidate)
    }
}
