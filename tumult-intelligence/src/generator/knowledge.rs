//! What the lake knows that the rules of the generator read: which faults
//! ran on which target and how each run ended, the SLOs of each service and
//! whether any run measured them, and the declared dependencies.
//!
//! Nothing here reads a clock: the time a rule compares with is the start
//! of the newest run in the lake.

use std::collections::BTreeSet;

use serde::Serialize;
use tumult_lake::{AlertsOfAName, AnalyticsError, AnalyticsStore, IncidentOnService, QueryRow};

use super::alerts::PutAway;

/// Each fault a run injected, with the target of the run, how the run
/// ended and when it started. A run names its target by the system of its
/// definition, or a fault by the service its arguments name.
const FAULT_RUNS: &str = "\
SELECT DISTINCT
    run.attrs ->> 'target_environment' AS environment,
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
ORDER BY environment, target, plugin, fault_function, started_at_ns, status";

/// The start of the newest run in each environment.
const NEWEST_RUNS: &str = "\
SELECT
    run.attrs ->> 'target_environment' AS environment,
    max(e.started_at_ns) AS newest
FROM experiments AS e
LEFT JOIN graph_nodes AS run ON run.id = concat('run:', e.experiment_id)
GROUP BY environment
ORDER BY environment";

/// The newest version of each SLO in use, its environment and its service.
const SLOS: &str = "\
SELECT
    d.spec_json ->> 'environment' AS environment,
    d.slo_id,
    d.spec_json ->> 'service' AS service
FROM slo_definitions AS d
WHERE
    d.status = 'active'
    AND d.version = (
        SELECT max(n.version) FROM slo_definitions AS n
        WHERE n.slo_id = d.slo_id
    )
ORDER BY d.slo_id";

/// Each SLO that a run measured, with the environment of the run.
const MEASURED: &str = "\
SELECT DISTINCT
    run.attrs ->> 'target_environment' AS environment,
    i.slo_id
FROM run_slo_impacts AS i
LEFT JOIN graph_nodes AS run ON run.id = concat('run:', i.experiment_id)
ORDER BY environment, i.slo_id";

/// The busiest minute of each service in the 30 days before its newest
/// request, of those with 60 requests or more: how many requests
/// it served and how long they took. A minute in which a run of Tumult put a
/// load on something is left out: that was no traffic of its own. Only a run
/// in one of the environments `$1`, a JSON list, counts, and any run when the
/// list is empty.
const PEAKS: &str = "\
WITH served AS (
    SELECT
        nullif(target_environment, '') AS environment,
        service_name AS service,
        ts_ns // 60000000000 AS started_minute,
        duration_ns
    FROM spans
    WHERE upper(span_kind) = 'SERVER' AND service_name <> ''
    QUALIFY
        ts_ns > max(ts_ns) OVER (
            PARTITION BY nullif(target_environment, ''), service_name
        ) - 2592000000000000
),

minutes AS (
    SELECT
        environment,
        service,
        started_minute,
        count(*) AS requests,
        avg(duration_ns) / 1000000.0 AS mean_ms,
        quantile_cont(duration_ns, 0.95) / 1000000.0 AS p95_ms
    FROM served
    WHERE NOT EXISTS (
        SELECT 1 FROM load_results AS l
        LEFT JOIN graph_nodes AS run ON run.id = concat('run:', l.experiment_id)
        WHERE
            (
                $1 = '[]'
                OR list_contains(
                    from_json($1, '[\"VARCHAR\"]'), run.attrs ->> 'target_environment'
                )
            )
            AND l.started_at_ns < (served.started_minute + 1) * 60000000000
            AND l.ended_at_ns >= served.started_minute * 60000000000
    )
    GROUP BY environment, service, started_minute
    HAVING count(*) >= 60
)

SELECT
    environment,
    service,
    requests,
    started_minute * 60000000000 AS at_ns,
    mean_ms,
    p95_ms
FROM minutes
QUALIFY
    row_number() OVER (
        PARTITION BY environment, service
        ORDER BY requests DESC, started_minute
    ) = 1
ORDER BY environment, service";

/// Each target a run put a load on, with the environment of the run and when
/// the last load on it started.
const LOADED: &str = "\
SELECT
    run.attrs ->> 'target_environment' AS environment,
    run.attrs ->> 'target_system' AS target,
    max(l.started_at_ns) AS last_at_ns
FROM load_results AS l
INNER JOIN graph_nodes AS run ON run.id = concat('run:', l.experiment_id)
WHERE run.attrs ->> 'target_system' IS NOT NULL
GROUP BY environment, target
ORDER BY environment, target";

/// Each declared dependency, by the names of its two services. The declared
/// topology is of the whole organisation and names no environment: the Star
/// Map hides it from a user with environments, and so does the generator.
const DEPENDENCIES: &str = "\
SELECT DISTINCT
    src.label AS dependent,
    dst.label AS dependency
FROM graph_edges AS e
INNER JOIN graph_nodes AS src ON e.src = src.id
INNER JOIN graph_nodes AS dst ON e.dst = dst.id
WHERE e.rel = 'depends_on'
ORDER BY dependent, dependency";

/// How the store writes a column with no value.
const NO_VALUE: &str = "NULL";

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
    /// The environment of the run, when it names one.
    pub environment: Option<String>,
}

/// One SLO in use.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SloOn {
    pub slo_id: String,
    /// The service it is about.
    pub service: String,
    /// Whether a run measured it.
    pub measured: bool,
    /// The environment it is about, when it names one.
    pub environment: Option<String>,
}

/// The busiest minute of one service.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Peak {
    pub service: String,
    /// The requests of that minute.
    pub requests: i64,
    /// The start of that minute.
    pub at_ns: i64,
    /// How long one of them took on average.
    pub mean_ms: f64,
    /// The 95th percentile of how long they took.
    pub p95_ms: f64,
    /// The environment of the service, when its telemetry names one.
    pub environment: Option<String>,
}

/// A target that a run put a load on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Loaded {
    pub target: String,
    /// When the last load on it started.
    pub last_at_ns: i64,
    /// The environment of the run, when it names one.
    pub environment: Option<String>,
}

/// What the lake knows, for the rules.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Knowledge {
    /// The start of the newest run: the time the rules compare with.
    pub as_of_ns: Option<i64>,
    pub runs: Vec<FaultRun>,
    pub slos: Vec<SloOn>,
    /// `(dependent, dependency)` by name.
    pub depends_on: Vec<(String, String)>,
    /// The busiest minute of each service.
    pub peaks: Vec<Peak>,
    /// The targets a run put a load on.
    pub loaded: Vec<Loaded>,
    /// The alerts of other tools that no run was near. [`Self::read_in`]
    /// leaves them out: [`super::Lake::read`] adds them.
    pub alerts: Vec<AlertsOfAName>,
    /// The incidents of incident tools that no run was near, for each service
    /// they are linked to. [`super::Lake::read`] adds them too.
    pub incidents: Vec<IncidentOnService>,
    /// The suggestions from alerts that a person put away.
    pub put_away: Vec<PutAway>,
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
            run.environment.iter_mut().for_each(clean);
        }
        for slo in &mut self.slos {
            clean(&mut slo.slo_id);
            clean(&mut slo.service);
            slo.environment.iter_mut().for_each(clean);
        }
        for (dependent, dependency) in &mut self.depends_on {
            clean(dependent);
            clean(dependency);
        }
        for peak in &mut self.peaks {
            clean(&mut peak.service);
            peak.environment.iter_mut().for_each(clean);
        }
        for loaded in &mut self.loaded {
            clean(&mut loaded.target);
            loaded.environment.iter_mut().for_each(clean);
        }
        for alerts in &mut self.alerts {
            clean(&mut alerts.name);
            clean(&mut alerts.service);
            clean(&mut alerts.environment);
        }
        self.alerts.sort();
        for incident in &mut self.incidents {
            incident.title.iter_mut().for_each(clean);
            clean(&mut incident.service);
            clean(&mut incident.environment);
        }
        self.incidents.sort();
        // Two services that read the same once they are clean: the busiest.
        self.peaks.sort_by(|a, b| {
            (&a.service, &a.environment, b.requests, a.at_ns).cmp(&(
                &b.service,
                &b.environment,
                a.requests,
                b.at_ns,
            ))
        });
        self.peaks
            .dedup_by(|b, a| a.service == b.service && a.environment == b.environment);
        self.loaded.sort();
        self.loaded.dedup();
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
        Self::read_in(store, &[])
    }

    /// What `store` knows of the environments `envs`, and of every one when
    /// there are none in the list. A run, an SLO, a load or a time of another
    /// environment, or of one that is not known, changes nothing in it. Nor
    /// does the declared topology, which names no environment.
    ///
    /// # Errors
    ///
    /// As [`Self::read`].
    pub fn read_in(store: &AnalyticsStore, envs: &[String]) -> Result<Self, AnalyticsError> {
        let runs = rows_in(store, FAULT_RUNS, envs)?
            .into_iter()
            .map(fault_run)
            .collect::<Result<_, _>>()?;
        let measured: BTreeSet<String> = rows_in(store, MEASURED, envs)?
            .into_iter()
            .map(|[_, slo]: [String; 2]| slo)
            .collect();
        let slos = rows_in(store, SLOS, envs)?
            .into_iter()
            .map(|[environment, slo_id, service]: [String; 3]| SloOn {
                measured: measured.contains(&slo_id),
                environment: named(environment),
                slo_id,
                service,
            })
            .collect();
        let declared = if envs.is_empty() {
            store.query(DEPENDENCIES)?
        } else {
            Vec::new()
        };
        let depends_on = declared
            .into_iter()
            .map(|row| {
                let [dependent, dependency] = columns(row);
                (dependent, dependency)
            })
            .collect();
        let of_envs = serde_json::Value::from(envs).to_string();
        let peaks = in_one_of(store.query_with_param(PEAKS, &of_envs)?, envs)
            .into_iter()
            .map(peak)
            .collect::<Result<_, _>>()?;
        let loaded = rows_in(store, LOADED, envs)?
            .into_iter()
            .map(|[environment, target, last_at]: [String; 3]| {
                Ok(Loaded {
                    target,
                    last_at_ns: number(&last_at)?,
                    environment: named(environment),
                })
            })
            .collect::<Result<_, AnalyticsError>>()?;
        let newest: Vec<i64> = rows_in(store, NEWEST_RUNS, envs)?
            .into_iter()
            .map(|[_, newest]: [String; 2]| number(&newest))
            .collect::<Result<_, _>>()?;
        let as_of_ns = newest.into_iter().max();
        Ok(Self {
            as_of_ns,
            runs,
            slos,
            depends_on,
            peaks,
            loaded,
            alerts: Vec::new(),
            incidents: Vec::new(),
            put_away: Vec::new(),
        }
        .sorted())
    }
}

/// The first `N` columns of `row`; a missing column reads as `NULL`.
fn columns<const N: usize>(row: QueryRow) -> [String; N] {
    let values: Vec<String> = row.into();
    std::array::from_fn(|i| values.get(i).cloned().unwrap_or_else(|| NO_VALUE.into()))
}

/// The environment in the column `value`; `None` for no value.
fn named(value: String) -> Option<String> {
    (value != NO_VALUE).then_some(value)
}

/// The rows of `sql`, whose first column is an environment, that are of one
/// of `envs`; every row when there are none in the list.
fn rows_in<const N: usize>(
    store: &AnalyticsStore,
    sql: &str,
    envs: &[String],
) -> Result<Vec<[String; N]>, AnalyticsError> {
    Ok(in_one_of(store.query(sql)?, envs))
}

/// The rows of `rows`, whose first column is an environment, that are of one
/// of `envs`; every row when there are none in the list.
fn in_one_of<const N: usize>(rows: Vec<QueryRow>, envs: &[String]) -> Vec<[String; N]> {
    let is_in = |env: &String| env != NO_VALUE && envs.contains(env);
    rows.into_iter()
        .map(columns)
        .filter(|row: &[String; N]| envs.is_empty() || is_in(&row[0]))
        .collect()
}

fn number(value: &str) -> Result<i64, AnalyticsError> {
    value
        .parse()
        .map_err(|e| AnalyticsError::Internal(format!("a run time {value} is not a number: {e}")))
}

fn peak(row: [String; 6]) -> Result<Peak, AnalyticsError> {
    let [environment, service, requests, at_ns, mean_ms, p95_ms] = row;
    let duration = |ms: &str| {
        ms.parse()
            .map_err(|e| AnalyticsError::Internal(format!("a duration {ms} is not a number: {e}")))
    };
    Ok(Peak {
        service,
        requests: number(&requests)?,
        at_ns: number(&at_ns)?,
        mean_ms: duration(&mean_ms)?,
        p95_ms: duration(&p95_ms)?,
        environment: named(environment),
    })
}

fn fault_run(row: [String; 6]) -> Result<FaultRun, AnalyticsError> {
    let [environment, target, plugin, function, status, started] = row;
    Ok(FaultRun {
        target,
        function: format!("{plugin}::{function}"),
        status,
        started_at_ns: number(&started)?,
        environment: named(environment),
    })
}
