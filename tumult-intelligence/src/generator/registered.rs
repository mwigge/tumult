//! The targets the lake knows by their registered definitions, and the
//! candidates of the generator for them. A definition names its target
//! system, technology and environment, and its steps name the values a
//! step can aim at: the container, the host, the URL.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tumult_core::types::{Experiment, LoadTool, Provider};
use tumult_lake::{AnalyticsError, AnalyticsStore, QueryRow};
use tumult_plugin::discovery::DiscoveryReport;

use super::fit::{FitTable, Property};
use super::generate::{draft_of, generate, Candidate, Generated, NotDrafted, MAX_LIMIT};
use super::knowledge::Knowledge;
use super::rules::Fired;
use super::target::Target;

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

/// The property each argument of `plugin::function` takes: from the fit
/// table, else from the target kinds its manifest declares.
fn properties_of(
    table: &FitTable,
    plugins: &DiscoveryReport,
    plugin: &str,
    function: &str,
) -> BTreeMap<String, Property> {
    if let Some(entry) = table.entry(plugin, function) {
        return entry
            .arguments
            .iter()
            .filter_map(|a| a.from.map(|p| (a.name.clone(), p)))
            .collect();
    }
    let declared = plugins
        .find(plugin)
        .and_then(|found| found.manifest.function(function));
    let Some(declared) = declared else {
        return BTreeMap::new();
    };
    declared
        .arguments
        .iter()
        .filter_map(|a| {
            a.target
                .map(|kind| (a.name.clone(), Property::of_target(kind)))
        })
        .collect()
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

/// The target `experiment` names, with the address its load goes to and each
/// value its steps aim at, the first step that names a value first. `None` when it names no target.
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
    for step in experiment.method.iter().chain(probes) {
        let Some((plugin, function, arguments)) = arguments_of(&step.provider) else {
            continue;
        };
        let properties = properties_of(table, plugins, plugin, function);
        for (name, value) in arguments {
            let Some(property) = properties.get(&name) else {
                continue;
            };
            if !target.properties.contains_key(property) {
                target = target.with(*property, &value, source);
            }
        }
    }
    Some(target)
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
