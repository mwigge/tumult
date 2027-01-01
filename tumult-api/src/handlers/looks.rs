//! What one run looked at and what it acted on: the `looks` of
//! `GET /api/experiments/{id}`. It stands beside `evidence` and never in it,
//! so the digest of a run that someone wrote down stays the same.
//!
//! The checks are what the run stored. The signals are counted each time the
//! page is read and stored nowhere, for they can arrive after the run.

use serde_json::{json, Map, Value};
use tumult_authoring::catalog::{acts_on, ActsOn};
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

/// Whose signals are counted, and of which time.
struct Target<'a> {
    system: &'a str,
    /// The environment of the run. A signal that names another is not of the
    /// target of the run.
    environment: Option<&'a str>,
    from_ns: i64,
    to_ns: i64,
}

/// Where the rows of a table say whose they are.
struct Rows<'a> {
    table: &'a str,
    /// The name of the service that sent the row.
    service: &'a str,
    /// Where a row may name the system under test itself.
    system: &'a [String],
    environment: &'a str,
    /// What else has to hold.
    only: &'a str,
}

/// The count of `rows` that are of `target`, in the environments `scopes`. A
/// row is of the target by the name of its service or of its system, and never
/// when a part of Tumult sent it.
fn count_sql(rows: &Rows<'_>, target: &Target<'_>, scopes: &[String], binds: &mut Binds) -> String {
    let Rows {
        table,
        service,
        environment,
        only,
        ..
    } = rows;
    let name = binds.text(target.system);
    let named: String = rows
        .system
        .iter()
        .map(|column| format!(" OR {column} = {name}"))
        .collect();
    let runners: Vec<String> = RUNNER_SERVICES.iter().map(|s| binds.text(s)).collect();
    let of_the_run = target.environment.map(|run| {
        let run = binds.text(run);
        format!("({environment} IS NULL OR {environment} = {run})")
    });
    format!(
        "(SELECT count(*) FROM {table} \
         WHERE ts_ns BETWEEN {} AND {} \
         AND ({service} = {name}{named}) \
         AND COALESCE({service}, '') NOT IN ({}){only}{}{})",
        target.from_ns,
        target.to_ns,
        runners.join(", "),
        scope::and(of_the_run),
        scope::and(scope::in_list(environment, scopes, binds)),
    )
}

/// How many spans, log lines and metric points the lake has of `target`.
fn signals_sql(target: &Target<'_>, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let key = binds.text("resilience.target.system");
    let system_in = |map: &str| format!("map_extract_value({map}, {key})");
    let spans = Rows {
        table: "spans",
        service: "service_name",
        system: &["target_system".to_string()],
        environment: "target_environment",
        // The root of a run names its target, also when its runner goes by
        // another name than those of Tumult.
        only: " AND experiment_id IS NULL",
    };
    let spans = count_sql(&spans, target, scopes, &mut binds);
    let logs = Rows {
        table: "logs",
        service: "service_name",
        system: &[system_in("log_attrs"), system_in("resource_attrs")],
        environment: &scope::environment_of("logs", "log_attrs", &mut binds),
        only: "",
    };
    let logs = count_sql(&logs, target, scopes, &mut binds);
    let service = format!(
        "map_extract_value(resource_attrs, {})",
        binds.text("service.name")
    );
    let metrics = ["metric_sums", "metric_gauges", "metric_histograms"].map(|table| {
        let points = Rows {
            table,
            service: &service,
            system: &[system_in("attrs"), system_in("resource_attrs")],
            environment: &scope::environment_of(table, "attrs", &mut binds),
            only: "",
        };
        count_sql(&points, target, scopes, &mut binds)
    });
    let sql = format!(
        "SELECT {spans} AS spans, {logs} AS logs, {} AS metrics",
        metrics.join(" + ")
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

/// What the actions of the method that ran acted on, in their order. The
/// place comes from the plugin, which only the trace of the run names. A wait
/// acts on nothing.
fn faults(reader: &Reader, id: &str, evidence: &Value) -> Result<Vec<Value>, String> {
    let named: Map<String, Value> = bound_rows(reader, &functions_sql(id))?
        .into_iter()
        .filter_map(|row| Some((row["step"].as_str()?.to_string(), row["component"].clone())))
        .collect();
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
                .and_then(Value::as_str)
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
        signals_sql(&target(None), &[]),
        signals_sql(&target(Some("prod")), &["prod".to_string()]),
    ]
}
