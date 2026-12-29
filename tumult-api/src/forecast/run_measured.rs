//! What a run measured, before any comparison: what its guard and its checks
//! saw, as the journal says it, and the values each check read, in their unit.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use tumult_forecast::stats;
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::Reader;

use super::{number, MS_NS};
use crate::sql_util::bound_rows;

/// What the checks of a run saw of an outage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Seen {
    /// No check failed.
    NoOutage,
    /// Seconds from the first failed check to the first good one after the
    /// last failure: the `mttr_s` of the journal.
    BackAfter(f64),
    /// The checks did not pass again.
    NotBack,
    /// They did, and an action of the method failed: such a run does not
    /// measure the recovery from its fault.
    NotMeasured,
}

impl Seen {
    /// From the row of the run. `None` for a run stored before 3.0.4, which
    /// has no word on it.
    fn of(run: &Value) -> Option<Self> {
        if !run["impact_observed"].as_bool()? {
            return Some(Self::NoOutage);
        }
        if let Some(seconds) = run["mttr_s"].as_f64() {
            return Some(Self::BackAfter(seconds));
        }
        if run["recovered_at_ns"].is_null() {
            return Some(Self::NotBack);
        }
        Some(Self::NotMeasured)
    }
}

/// What the journal of a run says beside its samples.
#[derive(Debug, Default)]
pub(super) struct Measured {
    pub(super) seen: Option<Seen>,
    /// The planned outages, each with the time its guard gave.
    pub(super) planned_outages: Vec<Value>,
    /// How long each check of the steady state took before the method, in
    /// milliseconds.
    before: BTreeMap<String, f64>,
}

impl Measured {
    pub(super) fn load(reader: &Reader, experiment_id: &str) -> Result<Self, String> {
        let run = bound_rows(reader, &run_sql(experiment_id))?
            .into_iter()
            .next()
            .unwrap_or_default();
        let before = bound_rows(reader, &before_sql(experiment_id))?;
        Ok(Self {
            seen: Seen::of(&run),
            planned_outages: run["planned_outages"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
            before: before
                .iter()
                .filter_map(|look| {
                    let name = look["name"].as_str()?;
                    Some((name.to_owned(), look["duration_ms"].as_f64()?))
                })
                .collect(),
        })
    }
}

/// The readings of one probe: `(ts_ns, value)`, in time order.
#[derive(Debug, Default)]
pub(super) struct Readings {
    /// Those from before the fault, when the run kept any.
    before: Vec<f64>,
    /// Those from the start of the fault on.
    since: Vec<(i64, f64)>,
    failed: usize,
}

impl Readings {
    pub(super) fn add(&mut self, phase: &str, ts_ns: i64, value: f64, ok: bool) {
        if !matches!(phase, "during" | "post") {
            self.before.push(value);
            return;
        }
        self.since.push((ts_ns, value));
        self.failed += usize::from(!ok);
    }

    /// The value before the fault, the highest and the lowest since, and the
    /// last, in the unit of the probe `name`.
    pub(super) fn values(&self, name: &str, measured: &Measured) -> Value {
        let before = if self.before.is_empty() {
            measured.before.get(name).copied()
        } else {
            Some(stats::quantile(&self.before, 0.5))
        };
        let highest = self
            .since
            .iter()
            .copied()
            .reduce(|top, next| if next.1 > top.1 { next } else { top });
        let lowest = self.since.iter().map(|(_, v)| *v).reduce(f64::min);
        json!({
            "unit": unit_of(name),
            "before": before.map(number),
            "highest": highest.map(|(_, v)| number(v)),
            "highest_ts_ms": highest.map(|(ts_ns, _)| ts_ns / MS_NS),
            "lowest": lowest.map(number),
            "last": self.since.last().map(|(_, v)| number(*v)),
        })
    }

    /// How many reads since the start of the fault failed. `null` for a number
    /// of the load, which checks nothing.
    pub(super) fn checks(&self, name: &str) -> Value {
        if is_of_the_load(name) {
            return Value::Null;
        }
        json!({"total": self.since.len(), "failed": self.failed})
    }
}

fn is_of_the_load(name: &str) -> bool {
    tumult_lake::arrow_convert::load_series_names().contains(&name)
}

/// The unit of the values of the probe `name`: a probe is stored with how long
/// it took, and each number of the load has a unit of its own.
fn unit_of(name: &str) -> &'static str {
    match name {
        "load.throughput_rps" => "requests/s",
        "load.error_rate" => "share",
        "load.window_s" => "s",
        "load.requests_sent" | "load.requests_ok" | "load.requests_timed_out" => "requests",
        _ => "ms",
    }
}

/// What the journal of the run `experiment_id` says of its outage.
fn run_sql(experiment_id: &str) -> Bound {
    let mut binds = Binds::new();
    let sql = format!(
        "SELECT impact_observed, recovered_at_ns, mttr_s, \
         CAST(planned_outages AS JSON) AS planned_outages \
         FROM experiments WHERE experiment_id = {}",
        binds.text(experiment_id)
    );
    Bound { sql, binds }
}

/// The checks of the steady state of the run `experiment_id` before its
/// method, in time order.
fn before_sql(experiment_id: &str) -> Bound {
    let mut binds = Binds::new();
    let sql = format!(
        "SELECT name, CAST(duration_ms AS DOUBLE) AS duration_ms FROM activity_results \
         WHERE experiment_id = {} AND phase = 'hypothesis_before' ORDER BY started_at_ns ASC",
        binds.text(experiment_id)
    );
    Bound { sql, binds }
}

/// The statements of what a run measured, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![run_sql("exp-1"), before_sql("exp-1")]
}
