//! The findings of a store that recommendations are built from: the plugin
//! actions no stored run injected, the experiments whose last judged run
//! failed, and the experiments no one ran for more than 30 days.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

use tumult_graph::{AvailableAction, TestedFaults};
use tumult_lake::{AnalyticsError, AnalyticsStore, QueryRow, RunVerdict};
use tumult_plugin::catalog::FaultCatalog;
use tumult_plugin::discovery::{listed, DiscoveredPlugin};

use crate::error::RecommendError;

/// Every stored run: the title of its experiment, how it ended and when it
/// started, oldest first.
const STORED_RUNS: &str = "SELECT title, status, started_at_ns FROM experiments \
     ORDER BY started_at_ns, experiment_id";

/// Nanoseconds in one day.
const DAY_NS: i64 = tumult_risk::model::DAY_NS;

/// An experiment is stale when its last run is older than this. It is the
/// window of the risk scan and of the compliance score: 30 days.
pub(crate) const STALE_AFTER_NS: i64 = tumult_risk::model::STALE_AFTER_NS;

/// [`STALE_AFTER_NS`] in days, for the words of a stale item.
pub(crate) const STALE_AFTER_DAYS: i64 = STALE_AFTER_NS / DAY_NS;

/// What a store shows that is worth doing something about.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    /// How many runs the store holds.
    pub(crate) runs: usize,
    /// The plugins with untested actions, the most untested first.
    pub(crate) gaps: Vec<Gap>,
    /// Where script plugins are looked for, when the catalog has none.
    pub(crate) catalog_hint: Option<String>,
    /// The experiments whose last judged run failed, the most failures first.
    pub(crate) failing: Vec<Failing>,
    /// The experiments not run for more than 30 days, the oldest first.
    pub(crate) stale: Vec<Stale>,
}

/// The actions of one plugin that no stored run injected, in the order of
/// its manifest.
#[derive(Debug, Clone)]
pub(crate) struct Gap {
    pub(crate) plugin: String,
    pub(crate) actions: Vec<String>,
    /// The script plugin and its folder. None for a native plugin.
    pub(crate) script: Option<DiscoveredPlugin>,
}

/// An experiment whose last judged run failed. A judged run passed or
/// failed; an aborted or interrupted run proves nothing and is not judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failing {
    pub(crate) title: String,
    /// How the last judged run ended: `deviated`, `failed` or `halted`.
    pub(crate) status: String,
    pub(crate) failed: usize,
    pub(crate) judged: usize,
}

/// An experiment whose last run is older than [`STALE_AFTER_NS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stale {
    pub(crate) title: String,
    /// Whole days since its last run started.
    pub(crate) days: i64,
}

/// One stored run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredRun {
    pub(crate) title: String,
    pub(crate) status: String,
    pub(crate) started_at_ns: i64,
}

/// The findings of the store at `path` at the time `now_ns`, against the
/// fault catalog: the script plugins that discovery finds and the native
/// plugins of the runner.
///
/// # Errors
///
/// [`RecommendError::StoreNotFound`] when no file is at `path`, and
/// [`RecommendError::StoreRead`] when the store cannot be opened or read.
pub(crate) fn read_findings(path: &Path, now_ns: i64) -> Result<Findings, RecommendError> {
    if !path.exists() {
        return Err(RecommendError::StoreNotFound {
            path: path.to_path_buf(),
        });
    }
    let store_error = |source| RecommendError::StoreRead {
        path: path.to_path_buf(),
        source,
    };
    // Read-only: works beside a writer (tumultd, the MCP server) that
    // holds the store.
    let store = AnalyticsStore::open_read_only(path).map_err(store_error)?;
    let runs = stored_runs(&store).map_err(store_error)?;
    let tested = tumult_query::tested_faults(&store).map_err(store_error)?;
    let discovery = listed();
    let scripts = discovery.plugins.clone();
    let catalog = FaultCatalog::new(discovery, tumult_exec::native_registry());
    let (failing, stale) = experiment_findings(&runs, now_ns);
    Ok(Findings {
        runs: runs.len(),
        gaps: coverage_gaps(&catalog, &scripts, &tested),
        catalog_hint: catalog.hint(),
        failing,
        stale,
    })
}

fn stored_runs(store: &AnalyticsStore) -> Result<Vec<StoredRun>, AnalyticsError> {
    store
        .query(STORED_RUNS)?
        .into_iter()
        .map(stored_run)
        .collect()
}

fn stored_run(row: QueryRow) -> Result<StoredRun, AnalyticsError> {
    let columns: Vec<String> = row.into();
    let [title, status, started] = <[String; 3]>::try_from(columns).map_err(|columns| {
        AnalyticsError::Internal(format!("a stored run has {} columns, not 3", columns.len()))
    })?;
    let started_at_ns = started.parse().map_err(|e| {
        AnalyticsError::Internal(format!(
            "a run of {} started at {}, which is not a number: {e}",
            crate::sanitise::lake_value(&title),
            crate::sanitise::lake_value(&started)
        ))
    })?;
    // The title and the status stay as the lake holds them: runs are grouped
    // by the raw title and judged by the raw status. Each is cleaned where a
    // finding gives it out, in `experiment_findings`.
    Ok(StoredRun {
        title,
        status,
        started_at_ns,
    })
}

/// The faults of each plugin of `catalog` that `tested` does not hold, the
/// plugin with the most first and then by name. A plugin whose faults were
/// all injected has no gap. `scripts` are the script plugins of the catalog.
pub(crate) fn coverage_gaps(
    catalog: &FaultCatalog,
    scripts: &[DiscoveredPlugin],
    tested: &TestedFaults,
) -> Vec<Gap> {
    let mut gaps: Vec<Gap> = Vec::new();
    for fault in &catalog.faults {
        if tested.contains(&AvailableAction::new(&fault.plugin, &fault.action)) {
            continue;
        }
        if let Some(gap) = gaps.iter_mut().find(|gap| gap.plugin == fault.plugin) {
            gap.actions.push(fault.action.clone());
            continue;
        }
        gaps.push(Gap {
            plugin: fault.plugin.clone(),
            actions: vec![fault.action.clone()],
            script: scripts
                .iter()
                .find(|found| found.manifest.name == fault.plugin)
                .cloned(),
        });
    }
    gaps.sort_by(|a, b| a.plugin.cmp(&b.plugin));
    gaps.sort_by_key(|gap| Reverse(gap.actions.len()));
    gaps
}

/// What the runs of one experiment show, folded oldest first.
#[derive(Debug, Default)]
struct History {
    last_run_ns: i64,
    /// How the last judged run ended, when it failed.
    last_failure: Option<String>,
    failed: usize,
    judged: usize,
}

impl History {
    fn add(&mut self, run: &StoredRun) {
        self.last_run_ns = self.last_run_ns.max(run.started_at_ns);
        match tumult_lake::run_verdict(&run.status) {
            Some(RunVerdict::Pass) => {
                self.judged += 1;
                self.last_failure = None;
            }
            Some(RunVerdict::Fail) => {
                self.judged += 1;
                self.failed += 1;
                self.last_failure = Some(run.status.to_lowercase());
            }
            Some(RunVerdict::NoEvidence) | None => {}
        }
    }
}

/// The failing and the stale experiments of `runs`, oldest first, at the
/// time `now_ns`. Runs are grouped by their raw title, and each title and
/// status a finding gives out is cleaned. An experiment whose last judged run failed is failing
/// and not also stale: running it again answers both.
pub(crate) fn experiment_findings(runs: &[StoredRun], now_ns: i64) -> (Vec<Failing>, Vec<Stale>) {
    let mut histories: BTreeMap<&str, History> = BTreeMap::new();
    for run in runs {
        histories.entry(&run.title).or_default().add(run);
    }
    let mut failing = Vec::new();
    let mut stale = Vec::new();
    for (title, history) in histories {
        if let Some(status) = history.last_failure {
            failing.push(Failing {
                title: crate::sanitise::lake_value(title),
                status: crate::sanitise::lake_value(&status),
                failed: history.failed,
                judged: history.judged,
            });
            continue;
        }
        let age_ns = now_ns - history.last_run_ns;
        if age_ns > STALE_AFTER_NS {
            stale.push(Stale {
                title: crate::sanitise::lake_value(title),
                days: age_ns / DAY_NS,
            });
        }
    }
    failing.sort_by_key(|f| Reverse(f.failed));
    stale.sort_by_key(|s| Reverse(s.days));
    (failing, stale)
}
