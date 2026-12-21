//! What the lake knows that the rules of the generator read: which faults
//! ran on which target and how each run ended, the SLOs of each service and
//! whether any run measured them, and the declared dependencies.
//!
//! Nothing here reads a clock: the time a rule compares with is the start
//! of the newest run in the lake.

use serde::Serialize;
use tumult_lake::{AnalyticsError, AnalyticsStore, QueryRow};

/// Each fault a run injected, with the target of the run, how the run
/// ended and when it started. A run names its target by the system of its
/// definition, or a fault by the service its arguments name.
const FAULT_RUNS: &str = "\
SELECT DISTINCT
    coalesce(run.attrs ->> 'target_system', svc.label) AS target,
    fault.attrs ->> 'plugin' AS plugin,
    fault.attrs ->> 'function' AS fault_function,
    run.attrs ->> 'status' AS status,
    cast(run.attrs ->> 'started_at_ns' AS BIGINT) AS started_at_ns
FROM graph_edges AS yielded
INNER JOIN graph_nodes AS run ON yielded.dst = run.id
INNER JOIN graph_edges AS injects
    ON yielded.src = injects.src AND injects.rel = 'injects'
INNER JOIN graph_nodes AS fault ON injects.dst = fault.id
LEFT JOIN graph_edges AS observed
    ON fault.id = observed.src AND observed.rel = 'observed_on'
LEFT JOIN graph_nodes AS svc ON observed.dst = svc.id
WHERE
    yielded.rel = 'yielded'
    AND fault.attrs ->> 'plugin' IS NOT NULL
    AND coalesce(run.attrs ->> 'target_system', svc.label) IS NOT NULL
ORDER BY target, plugin, fault_function, started_at_ns, status";

/// The start of the newest run.
const NEWEST_RUN: &str = "SELECT max(started_at_ns) AS newest FROM experiments";

/// The newest version of each SLO in use, its service, and whether a run
/// measured it.
const SLOS: &str = "\
SELECT
    d.slo_id,
    d.spec_json ->> 'service' AS service,
    exists(
        SELECT 1 FROM run_slo_impacts AS i WHERE i.slo_id = d.slo_id
    ) AS measured
FROM slo_definitions AS d
WHERE
    d.status = 'active'
    AND d.version = (
        SELECT max(n.version) FROM slo_definitions AS n
        WHERE n.slo_id = d.slo_id
    )
ORDER BY d.slo_id";

/// Each declared dependency, by the names of its two services.
const DEPENDENCIES: &str = "\
SELECT DISTINCT
    src.label AS dependent,
    dst.label AS dependency
FROM graph_edges AS e
INNER JOIN graph_nodes AS src ON e.src = src.id
INNER JOIN graph_nodes AS dst ON e.dst = dst.id
WHERE e.rel = 'depends_on'
ORDER BY dependent, dependency";

/// One fault that one run injected on one target.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FaultRun {
    /// The name of the target, as the run names it.
    pub target: String,
    /// `plugin::function`.
    pub function: String,
    /// How the run ended, such as `completed` or `deviated`.
    pub status: String,
    pub started_at_ns: i64,
}

/// One SLO in use.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SloOn {
    pub slo_id: String,
    /// The service it is about.
    pub service: String,
    /// Whether a run measured it.
    pub measured: bool,
}

/// What the lake knows, for the rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Knowledge {
    /// The start of the newest run: the time the rules compare with.
    pub as_of_ns: Option<i64>,
    pub runs: Vec<FaultRun>,
    pub slos: Vec<SloOn>,
    /// `(dependent, dependency)` by name.
    pub depends_on: Vec<(String, String)>,
}

impl Knowledge {
    /// The same knowledge with each text cleaned as lake text is and each
    /// list sorted, so neither a control character nor the order the rows
    /// came in changes what the generator says.
    #[must_use]
    pub fn sorted(mut self) -> Self {
        let clean = |text: &mut String| *text = crate::sanitise::lake_value(text);
        for run in &mut self.runs {
            clean(&mut run.target);
            clean(&mut run.function);
            clean(&mut run.status);
        }
        for slo in &mut self.slos {
            clean(&mut slo.slo_id);
            clean(&mut slo.service);
        }
        for (dependent, dependency) in &mut self.depends_on {
            clean(dependent);
            clean(dependency);
        }
        self.runs.sort();
        self.runs.dedup();
        self.slos.sort();
        self.slos.dedup();
        self.depends_on.sort();
        self.depends_on.dedup();
        self
    }

    /// What `store` knows.
    ///
    /// # Errors
    ///
    /// Returns the error of the first query that fails, or of a row whose
    /// time is not a number.
    pub fn read(store: &AnalyticsStore) -> Result<Self, AnalyticsError> {
        let runs = store
            .query(FAULT_RUNS)?
            .into_iter()
            .map(fault_run)
            .collect::<Result<_, _>>()?;
        let slos = store.query(SLOS)?.into_iter().map(slo_on).collect();
        let depends_on = store
            .query(DEPENDENCIES)?
            .into_iter()
            .map(|row| {
                let [dependent, dependency] = columns(row);
                (dependent, dependency)
            })
            .collect();
        let newest = store.query(NEWEST_RUN)?;
        let as_of_ns = newest
            .into_iter()
            .next()
            .map(|row| columns::<1>(row)[0].clone())
            .filter(|value| value != "NULL")
            .map(|value| number(&value))
            .transpose()?;
        Ok(Self {
            as_of_ns,
            runs,
            slos,
            depends_on,
        }
        .sorted())
    }
}

/// The first `N` columns of `row`; a missing column reads as `NULL`.
fn columns<const N: usize>(row: QueryRow) -> [String; N] {
    let values: Vec<String> = row.into();
    std::array::from_fn(|i| values.get(i).cloned().unwrap_or_else(|| "NULL".into()))
}

fn number(value: &str) -> Result<i64, AnalyticsError> {
    value
        .parse()
        .map_err(|e| AnalyticsError::Internal(format!("a run time {value} is not a number: {e}")))
}

fn fault_run(row: QueryRow) -> Result<FaultRun, AnalyticsError> {
    let [target, plugin, function, status, started] = columns(row);
    Ok(FaultRun {
        target,
        function: format!("{plugin}::{function}"),
        status,
        started_at_ns: number(&started)?,
    })
}

fn slo_on(row: QueryRow) -> SloOn {
    let [slo_id, service, measured] = columns(row);
    SloOn {
        slo_id,
        service,
        measured: measured == "true",
    }
}
