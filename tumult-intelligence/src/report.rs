//! Deterministic heuristic reporting derived from the analytics store and
//! plugin catalog.

use std::fmt::Write as _;
use std::path::Path;

use tumult_graph::AvailableAction;

/// The coverage, failure and staleness report over the store at
/// `store_path` and the plugin catalog. A catalog action counts as tested
/// when a stored run injected it (see [`tumult_graph::TestedFaults`]).
#[must_use]
pub fn heuristic_report(store_path: &Path) -> String {
    let mut output = String::new();
    let available_plugins = tumult_plugin::discovery::listed().into_manifests();
    let available_actions: Vec<AvailableAction> = available_plugins
        .iter()
        .flat_map(|plugin| {
            plugin
                .actions
                .iter()
                .map(move |action| AvailableAction::new(&plugin.name, &action.name))
        })
        .collect();

    writeln!(output, "=== Recommendations ===").ok();
    writeln!(output).ok();

    if !store_path.exists() {
        writeln!(
            output,
            "No analytics store found at {}. Run experiments to build history.",
            store_path.display()
        )
        .ok();
        writeln!(output, "Available actions: {}", available_actions.len()).ok();
        for action in available_actions.iter().take(15) {
            writeln!(output, "  - {}::{}", action.plugin, action.action).ok();
        }
        return output;
    }

    // Read-only open: coexists with a writer (tumultd / MCP server) holding
    // the store, and never takes the exclusive write lock for a report read.
    let Ok(store) = tumult_lake::AnalyticsStore::open_read_only(store_path) else {
        writeln!(output, "Analytics store could not be opened.").ok();
        return output;
    };

    write_coverage(&mut output, &store, &available_actions);
    write_pass_rate(&mut output, &store);

    // A run fails by its verdict: an aborted or interrupted run proves
    // nothing and is no failure.
    let failures = store
        .query(&format!(
            "SELECT title, count(*) as fails FROM experiments \
             WHERE {} = '{}' GROUP BY title \
             ORDER BY fails DESC LIMIT 5",
            tumult_lake::run_verdict_sql("status"),
            tumult_lake::RunVerdict::Fail.as_str()
        ))
        .unwrap_or_default();
    if !failures.is_empty() {
        writeln!(output).ok();
        writeln!(output, "Most failing experiments:").ok();
        for row in &failures {
            if row.len() >= 2 {
                writeln!(
                    output,
                    "  {} ({} failures)",
                    crate::sanitise::lake_value(&row[0]),
                    crate::sanitise::lake_value(&row[1])
                )
                .ok();
            }
        }
    }

    let stale = store
        .query(
            "SELECT title, max(started_at_ns) as last_run \
             FROM experiments GROUP BY title \
             ORDER BY last_run ASC LIMIT 5",
        )
        .unwrap_or_default();
    if !stale.is_empty() {
        writeln!(output).ok();
        writeln!(output, "Oldest experiments:").ok();
        for row in &stale {
            if let Some(title) = row.first() {
                writeln!(output, "  - {}", crate::sanitise::lake_value(title)).ok();
            }
        }
    }

    output
}

/// The coverage section: how many of `available` a stored run injected,
/// and the first of the others. A store whose graph cannot be read says so.
fn write_coverage(
    output: &mut String,
    store: &tumult_lake::AnalyticsStore,
    available: &[AvailableAction],
) {
    let tested = match tumult_query::tested_faults(store) {
        Ok(tested) => tested,
        Err(e) => {
            writeln!(output, "Coverage could not be read: {e}").ok();
            return;
        }
    };
    let untested: Vec<&AvailableAction> = available
        .iter()
        .filter(|action| !tested.contains(action))
        .collect();

    let tested_count = available.len().saturating_sub(untested.len());
    let coverage = if available.is_empty() {
        0.0
    } else {
        #[allow(clippy::cast_precision_loss)]
        {
            (tested_count as f64 / available.len() as f64) * 100.0
        }
    };
    writeln!(
        output,
        "Coverage: {tested_count}/{} actions tested ({coverage:.0}%)",
        available.len()
    )
    .ok();

    if untested.is_empty() {
        return;
    }
    writeln!(output).ok();
    writeln!(output, "Untested actions ({}):", untested.len()).ok();
    for action in untested.iter().take(15) {
        writeln!(output, "  - {}::{}", action.plugin, action.action).ok();
    }
    if untested.len() > 15 {
        writeln!(output, "  ... and {} more", untested.len() - 15).ok();
    }
}

/// The pass rate of the stored runs, by the rule of the lake
/// ([`tumult_lake::AnalyticsStore::run_tally`]). A store whose runs cannot
/// be counted says so.
fn write_pass_rate(output: &mut String, store: &tumult_lake::AnalyticsStore) {
    writeln!(output).ok();
    match store.run_tally() {
        Ok(tally) => writeln!(output, "Pass rate: {tally}").ok(),
        Err(e) => writeln!(output, "Pass rate could not be read: {e}").ok(),
    };
}

pub(crate) fn plugin_catalog() -> String {
    let plugins = tumult_plugin::discovery::listed().into_manifests();
    let mut output = String::new();
    for plugin in plugins {
        writeln!(output, "plugin: {}", plugin.name).ok();
        if !plugin.actions.is_empty() {
            writeln!(output, "  actions:").ok();
            for action in plugin.actions {
                writeln!(output, "    - {}: {}", action.name, action.description).ok();
            }
        }
        if !plugin.probes.is_empty() {
            writeln!(output, "  probes:").ok();
            for probe in plugin.probes {
                writeln!(output, "    - {}: {}", probe.name, probe.description).ok();
            }
        }
    }
    output
}
