//! What one run looked at and what it acted on: the `looks` of
//! `GET /api/experiments/{id}`. It stands beside `evidence` and never in it,
//! so the digest of a run that someone wrote down stays the same.
//!
//! The checks are what the run stored. The signals are counted each time the
//! page is read and stored nowhere, for they can arrive after the run.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use tumult_authoring::catalog::{acts_on, ActsOn};
use tumult_core::types::{Layer, Provider};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{scope, Reader};

use super::starmap::RUNNER_SERVICES;
use crate::sql_util::bound_rows;

/// What the run `id` keeps of where its checks looked from: NULL for a run
/// from before 3.2.0.
fn checks_sql(id: &str) -> Bound {
    let mut binds = Binds::new();
    let sql = format!(
        "SELECT CAST(looks AS JSON) AS looks FROM experiments WHERE experiment_id = {}",
        binds.text(id)
    );
    Bound { sql, binds }
}

/// The plugin and the function of each action of the run `id`, as its trace
/// says it. A rollback may have the name of a step, and comes after it.
fn functions_sql(id: &str) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let sql = format!(
        "SELECT span_attrs['resilience.action.name'] AS step, \
         arg_min(span_attrs['resilience.target.component'], ts_ns) AS component \
         FROM spans \
         WHERE span_name = 'resilience.action' \
         AND trace_id IN (SELECT trace_id FROM spans WHERE experiment_id = {id}) \
         GROUP BY step"
    );
    Bound { sql, binds }
}

/// The plan of the run `id`, as it was registered. A registered plan never
/// changes, and a run that did not start in Krönika has none.
fn plan_sql(id: &str) -> Bound {
    let mut binds = Binds::new();
    let sql = format!(
        "SELECT g.definition_toon AS plan FROM runs AS r \
         INNER JOIN run_registry AS g ON g.id = r.registry_id \
         WHERE r.experiment_id = {} LIMIT 1",
        binds.text(id)
    );
    Bound { sql, binds }
}

/// Whose signals are counted, and of which time.
struct Target<'a> {
    system: &'a str,
    /// The environment of the run. A signal that names another is not of the
    /// target of the run.
    environment: Option<&'a str>,
    from_ns: i64,
    to_ns: i64,
}

/// A table of signals, and where its rows say whose they are.
pub(super) struct Signals {
    pub(super) table: &'static str,
    /// Where one stands who reads them.
    pub(super) layer: Layer,
    /// The name of the service that sent a row.
    pub(super) service: String,
    /// Where a row may name the system under test itself.
    pub(super) system: Vec<String>,
    /// Its own map, where a row may name its environment. A span has a column.
    attrs: Option<&'static str>,
    /// The rows that no part of Tumult sent.
    pub(super) of_others: String,
}

impl Signals {
    /// The environment that a row names, or NULL.
    pub(super) fn environment(&self, binds: &mut Binds) -> String {
        self.attrs.map_or_else(
            || "target_environment".into(),
            |attrs| scope::environment_of(self.table, attrs, binds),
        )
    }

    /// Whether a row is of `name`, bound already: by the name of its service
    /// or of its system.
    pub(super) fn is_of(&self, name: &str) -> String {
        let named: String = self
            .system
            .iter()
            .map(|column| format!(" OR {column} = {name}"))
            .collect();
        format!("({} = {name}{named})", self.service)
    }
}

/// Every table of signals of a service. The page of a run and the table of
/// the coverage by layer both read them here, so they agree on whose a
/// signal is.
pub(super) fn tables(binds: &mut Binds) -> Vec<Signals> {
    let key = binds.text("resilience.target.system");
    let service = binds.text("service.name");
    let runners: Vec<String> = RUNNER_SERVICES.iter().map(|s| binds.text(s)).collect();
    let runners = runners.join(", ");
    let of_others = |service: &str| format!("COALESCE({service}, '') NOT IN ({runners})");
    let system_in = |map: &str| format!("map_extract_value({map}, {key})");
    let spans = Signals {
        table: "spans",
        layer: Layer::White,
        service: "service_name".into(),
        system: vec!["target_system".into()],
        attrs: None,
        // The root of a run names its target, also when its runner goes by
        // another name than those of Tumult.
        of_others: format!("{} AND experiment_id IS NULL", of_others("service_name")),
    };
    let logs = Signals {
        table: "logs",
        layer: Layer::Grey,
        service: "service_name".into(),
        system: vec![system_in("log_attrs"), system_in("resource_attrs")],
        attrs: Some("log_attrs"),
        of_others: of_others("service_name"),
    };
    let sent_by = format!("map_extract_value(resource_attrs, {service})");
    let metrics = ["metric_sums", "metric_gauges", "metric_histograms"].map(|table| Signals {
        table,
        layer: Layer::Grey,
        service: sent_by.clone(),
        system: vec![system_in("attrs"), system_in("resource_attrs")],
        attrs: Some("attrs"),
        of_others: of_others(&sent_by),
    });
    [spans, logs].into_iter().chain(metrics).collect()
}

/// The count of the rows of `rows` that are of `target`, in the environments
/// `scopes`.
fn count_sql(rows: &Signals, target: &Target<'_>, scopes: &[String], binds: &mut Binds) -> String {
    let name = binds.text(target.system);
    let of_the_run = target.environment.map(|run| {
        let environment = rows.environment(binds);
        let run = binds.text(run);
        format!("({environment} IS NULL OR {environment} = {run})")
    });
    // Bound only when it is read: a lake refuses a value no placeholder asks for.
    let in_scope = (!scopes.is_empty())
        .then(|| rows.environment(binds))
        .and_then(|environment| scope::in_list(&environment, scopes, binds));
    format!(
        "(SELECT count(*) FROM {} WHERE ts_ns BETWEEN {} AND {} AND {} AND {}{}{})",
        rows.table,
        target.from_ns,
        target.to_ns,
        rows.is_of(&name),
        rows.of_others,
        scope::and(of_the_run),
        scope::and(in_scope),
    )
}

/// How many spans, log lines and metric points the lake has of `target`.
fn signals_sql(target: &Target<'_>, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let counts: Vec<String> = tables(&mut binds)
        .iter()
        .map(|rows| count_sql(rows, target, scopes, &mut binds))
        .collect();
    let sql = format!(
        "SELECT {} AS spans, {} AS \"logs\", {} AS metrics",
        counts[0],
        counts[1],
        counts[2..].join(" + ")
    );
    Bound { sql, binds }
}

/// The signals of the target of the run `info` from the time of the run, or
/// `null` for a run that names no target or has no time.
fn signals(
    reader: &Reader,
    info: &Value,
    evidence: &Value,
    scopes: &[String],
) -> Result<Value, String> {
    let Some(system) = info["target_system"].as_str() else {
        return Ok(Value::Null);
    };
    let traced = || {
        let from_ns = info["started_ns"].as_i64()?;
        Some((from_ns, from_ns + info["duration_ns"].as_i64()?))
    };
    let stored = evidence["started_at_ns"]
        .as_i64()
        .zip(evidence["ended_at_ns"].as_i64());
    let Some((from_ns, to_ns)) = stored.or_else(traced) else {
        return Ok(Value::Null);
    };
    let environment = info["target_environment"].as_str();
    let target = Target {
        system,
        environment,
        from_ns,
        to_ns,
    };
    let counted = bound_rows(reader, &signals_sql(&target, scopes))?;
    let mut signals = counted.into_iter().next().unwrap_or_default();
    signals["target"] = system.into();
    signals["environment"] = environment.into();
    Ok(signals)
}

/// The step and the `plugin::function` of each step of the method in the plan
/// of the run `id`. A step that runs a program has none.
fn planned(reader: &Reader, id: &str) -> Result<BTreeMap<String, String>, String> {
    let rows = bound_rows(reader, &plan_sql(id))?;
    let Some(plan) = rows.first().and_then(|row| row["plan"].as_str()) else {
        return Ok(BTreeMap::new());
    };
    let plan = match tumult_core::engine::parse_experiment(plan) {
        Ok(plan) => plan,
        Err(error) => {
            tracing::warn!(experiment_id = id, %error, "the plan of the run does not read");
            return Ok(BTreeMap::new());
        }
    };
    let named = plan.method.into_iter().filter_map(|step| {
        let (Provider::Native {
            plugin, function, ..
        }
        | Provider::Script {
            plugin, function, ..
        }) = step.provider
        else {
            return None;
        };
        Some((step.name, format!("{plugin}::{function}")))
    });
    Ok(named.collect())
}

/// What the actions of the method that ran acted on, in their order. The
/// place comes from the plugin. The trace of the run names it, and so does its
/// plan, which is there before the trace arrives. A wait acts on nothing.
fn faults(reader: &Reader, id: &str, evidence: &Value) -> Result<Vec<Value>, String> {
    let text = |value: &Value| value.as_str().map(str::to_string);
    let mut named = planned(reader, id)?;
    named.extend(
        bound_rows(reader, &functions_sql(id))?
            .iter()
            .filter_map(|row| Some((text(&row["step"])?, text(&row["component"])?))),
    );
    let steps = evidence["steps"].as_array().into_iter().flatten();
    Ok(steps
        .filter(|step| {
            step["phase"] == "method"
                && step["activity_type"] == "action"
                && step["status"] != "skipped"
        })
        .filter_map(|step| {
            let component = named
                .get(step["name"].as_str()?)
                .and_then(|component| component.split_once("::"));
            let place = match component.map(|(plugin, _)| acts_on(plugin)) {
                Some(ActsOn::Nothing) => return None,
                Some(ActsOn::Place(place)) => Some(place),
                Some(ActsOn::NotKnown) | None => None,
            };
            Some(json!({
                "step": step["name"],
                "function": component.map(|(_, function)| function),
                "place": place,
            }))
        })
        .collect())
}

/// What the run `info` with the id `id` looked at and acted on. `evidence` is
/// its evidence, and `scopes` are the environments the reader sees.
pub(crate) fn of_run(
    reader: &Reader,
    id: &str,
    info: &Value,
    evidence: &Value,
    scopes: &[String],
) -> Result<Value, String> {
    let kept = bound_rows(reader, &checks_sql(id))?;
    Ok(json!({
        "checks": kept.first().map(|row| &row["looks"]),
        "load": !evidence["load"].is_null(),
        "signals": signals(reader, info, evidence, scopes)?,
        "gaps": super::layers::gaps_of_run(reader, info, scopes)?,
        "acts_on": faults(reader, id, evidence)?,
    }))
}

/// The statements of what a run looked at, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let target = |environment| Target {
        system: "orders",
        environment,
        from_ns: 1_774_900_000_000_000_000,
        to_ns: 1_774_900_060_000_000_000,
    };
    tumult_test_utils::sql_statements![
        checks_sql("run-1"),
        functions_sql("run-1"),
        plan_sql("run-1"),
        signals_sql(&target(None), &[]),
        signals_sql(&target(Some("prod")), &["prod".to_string()]),
    ]
}
