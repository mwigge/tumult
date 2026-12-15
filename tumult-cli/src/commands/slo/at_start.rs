//! The test advice of the SLOs a run names, read from the lake when the
//! run starts, so its journal says why the test ran then. A run is never
//! held for it: in freeze it warns, and an SLO without advice gets a notice
//! that says why.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use tumult_core::slo::{named_slos, TestAdvice, TestBand};
use tumult_core::types::Experiment;
use tumult_lake::{AdviceAtStart, AnalyticsStore, Reader, Store};

/// The test advice of each SLO the objectives of `experiment` name, read
/// from the lake at `TUMULT_LAKE_PATH` when the run starts. Says on stderr
/// which SLO has none and why, and warns of an SLO in freeze. It never
/// stops the run.
pub(crate) fn advice_at_start(experiment: &Experiment) -> BTreeMap<String, TestAdvice> {
    let named = named_slos(&experiment.nfr);
    if named.is_empty() {
        return BTreeMap::new();
    }
    let found = read(&named);
    for (slo, why) in &found.missing {
        crate::errln!("notice: the journal keeps no test advice for the SLO {slo}: {why}");
    }
    for (slo, advice) in &found.advice {
        if advice.band == TestBand::Freeze {
            crate::errln!(
                "warning: the SLO {slo} is in freeze: {} The run starts: a run you start is \
                 never held.",
                advice.reason
            );
        }
    }
    found.advice
}

/// The advice of the SLOs `named` from the lake, or for each of them why
/// the lake cannot give it.
fn read(named: &[&str]) -> AdviceAtStart {
    match the_lake() {
        Ok(reader) => reader.advice_at_start(named.iter().copied(), now_ns()),
        Err(why) => AdviceAtStart {
            advice: BTreeMap::new(),
            missing: named
                .iter()
                .map(|slo| ((*slo).to_string(), why.clone()))
                .collect(),
        },
    }
}

/// A read-only connection to the lake the run reports to, or why there is
/// none. A run never makes the lake to read it.
fn the_lake() -> Result<Reader, String> {
    let path = AnalyticsStore::default_path().map_err(|e| e.to_string())?;
    if !path.exists() {
        return Err(format!("there is no lake at {}", path.display()));
    }
    Store::at(&path)
        .read_only()
        .map_err(|e| format!("the lake cannot be opened: {e}"))
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        })
}
