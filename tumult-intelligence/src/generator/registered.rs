//! The targets the lake knows by their registered definitions, and the
//! candidates of the generator for them. A definition names its target
//! system, technology and environment, and its steps name the values a
//! step can aim at: the container, the host, the URL.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use tumult_core::types::{Experiment, Provider};
use tumult_lake::{AnalyticsError, AnalyticsStore, QueryRow};
use tumult_plugin::discovery::DiscoveryReport;

use super::fit::{FitTable, Property};
use super::generate::{generate, Generated};
use super::knowledge::Knowledge;
use super::target::Target;

/// The newest version of each registered experiment definition. A
/// `GameDay` is a campaign of definitions, not one experiment.
const DEFINITIONS: &str = "\
SELECT r.name, r.definition_toon
FROM run_registry AS r
WHERE
    r.kind IS DISTINCT FROM 'gameday'
    AND r.registered_at_ns = (
        SELECT max(n.registered_at_ns) FROM run_registry AS n
        WHERE n.name = r.name
    )
ORDER BY r.name, r.definition_toon";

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

/// The target `experiment` names, with each value its steps aim at, the
/// first step that names a value first. `None` when it names no target.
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
    let mut registered = Registered::default();
    for row in store.query(DEFINITIONS)? {
        let [name, toon] = columns(row);
        let experiment = match tumult_core::engine::parse_experiment(&toon) {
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
/// Returns a message when the lake or the fit table can not be read. It
/// names no path, so a remote caller learns nothing of the server.
pub fn suggest(path: &Path, limit: usize) -> Result<(Generated, Vec<String>), String> {
    let read = |e: AnalyticsError| {
        tracing::warn!(
            name: "intelligence.generator.lake_unreadable",
            { error.message = %e },
            "the generator can not read the lake"
        );
        "the lake can not be read".to_string()
    };
    let store = AnalyticsStore::open_read_only(path).map_err(read)?;
    let table = FitTable::bundled().map_err(|e| format!("the fit table can not be read: {e}"))?;
    let plugins = tumult_plugin::discovery::bundled();
    let registered = registered_targets(&store, &table, &plugins).map_err(read)?;
    let knowledge = Knowledge::read(&store).map_err(read)?;
    let generated = generate(&registered.targets, &table, &knowledge, &plugins, limit);
    Ok((generated, registered.unreadable))
}
