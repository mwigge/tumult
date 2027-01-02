//! Schema v3 DDL.
//!
//! Wide, ClickHouse-exporter-aligned tables plus `MAP(VARCHAR, VARCHAR)`
//! attribute maps for the dynamic tail (e.g. `resilience.baseline.probe.{name}.*`).
//! Low-cardinality, high-selectivity `resilience.*` keys are materialized as
//! columns by the ingest layer; everything else stays in the maps.
//!
//! v2 adds the manual-evidence tables (`manual_experiments`,
//! `manual_experiment_audit`, `evidence_attachments`) — see `manual.rs`.
//!
//! v3 unifies the tumult-analytics schema family into the same database
//! under unchanged table names: `experiments` / `activity_results` /
//! `load_results` (journal detail), the four `agentic_*` tables, the three
//! `autopilot_*` tables, and the ChaosGraph `graph_nodes` / `graph_edges`
//! tables (DDL owned by `tumult_graph::sql`, executed at migrate time).
//! One database file, one writer, one `schema_meta`.
//!
//! v4 adds the daemon-run tables (`run_registry`, `runs`, `run_audit`) —
//! see `runs.rs`.
//!
//! v5 rebuilds the v4 run tables without primary keys or secondary indexes:
//! a daemon killed mid-write can return with DuckDB's ART indexes desynced
//! from the table after WAL replay, and every UPDATE then fails fatally
//! ("Failed to delete all rows from index"), poisoning the store exactly
//! when orphan reconciliation must write. Run tables are tiny; scans are
//! free and uniqueness is enforced in code.
//!
//! v6 adds the auth tables (`users`, `sessions`, `tokens`,
//! `user_env_scopes`) — additive and index-free under the same rule as the
//! v5 run tables — plus the `run_audit.actor` column carrying the session
//! identity on run audit events (NULL for system events).
//!
//! v7 adds the approval tables (`approval_requests`, `approval_decisions`)
//! — same additive index-free rule — plus the `run_audit` hash chain
//! (`prev_hash` / `new_hash`), making the run trail tamper-evident like
//! `manual_experiment_audit`. See `approvals.rs`.
//!
//! v8 rebuilds `manual_experiments` without a primary key or secondary
//! indexes — the same v5 crash-robustness rule, closing a gap: the table
//! receives UPDATEs throughout its draft → submitted → verified lifecycle,
//! so a daemon killed mid-write could return with ART indexes desynced and
//! every subsequent lifecycle UPDATE would fail fatally. The audit and
//! attachment tables keep theirs: they are INSERT-only, so desynced indexes
//! can never break a write. Uniqueness of `id` is enforced by uuid
//! generation; lookups at this scale are free scans.
//!
//! v9 adds the optional `tokens.expires_at_ns` column (NULL = never
//! expires, so pre-v9 tokens keep working) — additive and idempotent like
//! the v6/v7 ALTERs below.
//!
//! v10 adds the `run_schedules` table (interval-based recurring runs) —
//! additive and index-free under the same rule as the v5 run tables.
//!
//! v11 adds the `webhooks` and `webhook_cursors` tables (admin-managed
//! outbound event notifications) — additive and index-free likewise.
//!
//! v12 adds GameDay campaign columns: `run_registry.kind` (`'gameday'`;
//! NULL = experiment) and `runs.gameday_id` (a campaign child's parent
//! run; NULL = standalone) — additive ALTERs like v9.
//!
//! v13 adds `webhook_dead_letters`: audit events whose webhook delivery
//! failed permanently (bounded retries exhausted) — the dispatcher never
//! advances a cursor past a failed event without recording it here.
//! Additive and index-free under the same rule as the v11 webhook tables.
//!
//! v14 adds private run_recovery_plans containing immutable input references
//! and configuration hashes; no resolved credentials are persisted.
//!
//! v15 keeps private execution fingerprints out of public audit chains.
//!
//! v16 adds the objectives family (`objectives.rs`): `experiments.test_kind`
//! plus RTO/RPO target and measured columns (additive ALTERs), the raw
//! `probe_samples` time series, and `nfr_verdicts` (one row per objective
//! evaluated against a run).
//!
//! v17 adds `risk_suppressions` (`risk.rs`): the hash-chained record of
//! passive-scan findings an operator accepted, with an optional expiry.
//! v18 adds `perf_verdicts` (`perf.rs`): one row per performance
//! regression verdict between two `service.version`s of a target —
//! additive and index-free apart from the target lookup index.
//!
//! v19 adds `forecasts` (`forecast.rs`): the cache of quantile forecasts
//! with model provenance (model, version, weights hash, context window),
//! indexed by series key for the cache lookup and pruned after 30 days.
//!
//! v20 adds the function register (`ict.rs`): `ict_legal_entities`,
//! `ict_functions`, `ict_function_services` and the daily
//! `requirement_status_daily` and `maturity_daily` snapshots — additive
//! and index-free. Every statement is `IF NOT EXISTS`, so a database at
//! v18 or at v19 migrates to v20 the same way.
//!
//! v21 adds `logs.event_name` and `logs.scope_attrs` (additive ALTERs like
//! v9): the OTLP `EventName` and the instrumentation-scope attributes of a
//! log record, NULL on rows stored before v21. It also adds
//! `entity_versions` (`entities.rs`): one row per distinct state of an
//! entity reported through entity events, index-free under the v5 rule
//! because heartbeats and deletes UPDATE it, with the `entities_current`
//! view over the latest row of each entity. Every statement is
//! `IF NOT EXISTS` or `CREATE OR REPLACE`, so a database at v20 migrates on
//! open.
//!
//! v22 makes a manual record a DR record (`manual.rs`): planned and actual
//! RTO and RPO, the data verified flag, participants, the plan it fulfils
//! and the version of its seal as columns of `manual_experiments`, added
//! after the v8 rebuild; the steps, actions and links of a record; and,
//! for later changes of v22, the plans, their audit, the sign-offs, the
//! file columns of `evidence_attachments` and the `link_hash` of
//! `manual_experiment_audit` and `manual_plan_audit`.
//! Every statement is `IF NOT EXISTS`, so a database at v21 migrates on
//! open and its records keep their version 1 seal.
//!
//! v23 adds `probe_samples.reading` (`objectives.rs`), an additive ALTER:
//! the number a probe printed when its tolerance reads one, NULL on rows
//! stored before v23. `value` keeps the probe duration. A database at v21
//! or v22 migrates on open.
//!
//! v24 adds what a DR run measured (`objectives.rs`), additive ALTERs:
//! `experiments.impact_observed`, `outage_started_at_ns`,
//! `recovered_at_ns` and `mttr_s`, and `nfr_verdicts.recovered` and
//! `reason`, NULL on rows stored before v24. A database at v21, v22 or v23
//! migrates on open.
//!
//! v25 adds the view `dr_tests` (`dr.rs`): one row per DR test, a run of
//! kind `dr` or a submitted or verified manual record of a DR type, with
//! its targets, what it measured and its verdict. No table changes; the
//! version moves so that an older build, which has no such view, refuses
//! the lake.
//!
//! v26 adds the plan scenarios of RTS 2024/1774 a test names:
//! `experiments.dora_scenarios` (`objectives.rs`), the JSON list of the
//! regulatory block of a run, and `manual_experiments.scenarios`
//! (`manual.rs`), a `VARCHAR[]` like `framework_refs`, both NULL on the rows
//! stored before. Additive ALTERs; a database at v25 migrates on open.
//!
//! v27 is the first step after the ledger of `crate::migrate`: it writes
//! the default of `approval_requests.break_glass` again, which a lake first
//! made by DuckDB 1.5 (2.19.0 to 2.22.0) keeps as `CAST('f' AS BOOLEAN)`.
//! From v27 on, each version is one step of `crate::migrate`, and the
//! open of 3.0.5 that brought a lake to v26 is its step 26.
//!
//! v28 keeps the inputs of the DORA score (DORA gap G11), step 28 of
//! `crate::migrate`: the tables `ict_register_history`, each version of
//! the function register, and `house_params_history`, each set of house
//! parameters, and on `requirement_status_daily` and `maturity_daily` the
//! register version, the parameters hash and the requirement registry
//! version a day was scored with, NULL on the rows stored before v28.
//!
//! v29 keeps the service level objectives a team defines, step 29 of
//! `crate::migrate`: `slo_definitions`, every version of each SLO,
//! `slo_daily`, the good and the valid events of an SLO on
//! a day, `run_slo_impacts`, what a run did to each SLO it checked, and
//! `nfr_verdicts.slo_id`, the SLO an objective came from, NULL on the rows
//! stored before v29.
//!
//! v30 keeps the incidents a financial entity imports (DORA gap G8),
//! step 30 of `crate::migrate`: `incident_imports`, one row per import of
//! a file, `incident_versions`, one row per report of an incident, and
//! `incident_links`, what an incident touches. The view `incident_latest`
//! ([`incidents`]) reads the newest version of each incident.
//!
//! v31 keeps the changes of a service that a person or a CI job records
//! (DORA gap G19), step 31 of `crate::migrate`: the insert-only table
//! `service_changes` (`crate::changes`), one row per recorded change.
//!
//! v32 keeps the registers of information a financial entity imports
//! (DORA gap G9), step 32 of `crate::migrate`: `roi_imports`, one row per
//! import of a file, and one row per row it read of `B_06.01`
//! (`roi_functions`), `B_05.01` (`roi_providers`), `B_02.02`
//! (`roi_service_links`) and `B_07.01` (`roi_assessments`).
//!
//! v33 keeps whether the file of a report of an incident gives the time
//! it was sent, step 33 of `crate::migrate`:
//! `incident_versions.submitted_at_given`, true on the rows stored before
//! v33.
//!
//! v34 keeps the test advice band each SLO had when a run started, step 34
//! of `crate::migrate`: `run_slo_impacts.band_at_start`, NULL on the rows
//! stored before v34 and when the run could not read the budget.
//!
//! v35 gives each API token a kind, step 35 of `crate::migrate`:
//! `tokens.kind`, `api` or `mcp`, `api` on the rows stored before v35.
//!
//! v36 binds an approval to the tools of its plan and names the people of a
//! run, step 36 of `crate::migrate`: `approval_requests.tools` and `binding`, and
//! `experiments.requested_by`, `approved_by` and `break_glass_by`, all NULL
//! on the rows stored before v36.
//!
//! v37 keeps the drafts of experiments, step 37 of `crate::migrate`:
//! `experiment_drafts`, one row a version, each a definition of
//! `run_registry` with the kind `draft`.
//!
//! v38 keeps the alerts that other tools sent, step 38 of
//! `crate::migrate`: `alert_events` (`crate::alerts`), one row for one alert
//! from its start to its end, and `tokens.environment`, the one environment
//! of a token of the kind `alerts`, NULL for every other token.
//!
//! v39 keeps the declared topology by source, step 39 of `crate::migrate`:
//! `topology_services` and `topology_dependencies`, what each source
//! declares. The declared nodes and edges of the graph are made from them.
//!
//! v40 keeps what the connectors read from the tools of a team, step 40 of
//! `crate::migrate`: `outside_services`, `outside_calls` and
//! `outside_series_hourly` (`crate::outside`), how far each connector has
//! read (`connector_feeds`), the runs it told its tool of
//! (`connector_runs`), and `alert_events.connector` and `confirmed_ns`,
//! NULL for an alert that only a message told of.
//!
//! v41 keeps the causes of an incident that a person confirmed from a text
//! such as a post-mortem (`crate::causes`), step 41 of `crate::migrate`:
//! `incident_causes`. The text is not kept.
//!
//! v42 keeps the incidents that a connector reads from an incident tool in
//! `incident_versions`, step 42 of `crate::migrate`, with `environment`,
//! `tool_json` and `text_asked_ns`, NULL for a report to an authority
//! (`crate::tool_incidents`). Their titles and post-mortems are in
//! `incident_texts`. The view `incident_latest` reads the reports only.
//!
//! v43 keeps what the guards of a run measured of a planned outage, step 43
//! of `crate::migrate`: `experiments.planned_outages`, a JSON list, NULL for
//! a run without one and on the rows stored before v43.
//!
//! v44 keeps where the checks of a run looked from, step 44 of
//! `crate::migrate`: `experiments.looks`, a JSON list, NULL on the rows
//! stored before v44 and for a run of an older Tumult.
//!
//! The DDL is split by feature area: [`telemetry`] (v1), [`manual`] (v2/v8
//! shape), [`analytics`] (v3), [`runs`] (v4–v7), [`auth`] (v6/v9),
//! [`table_stakes`] (v10–v13), [`migrations`] (the versioned rebuilds).

use tumult_core::types::ExperimentStatus;

mod analytics;
mod auth;
mod dr;
mod entities;
mod forecast;
mod ict;
mod incidents;
mod manual;
mod migrations;
mod objectives;
mod perf;
mod risk;
mod runs;
mod table_stakes;
mod telemetry;

pub(crate) use dr::{dr_register_sql, dr_tests_sql};
pub(crate) use manual::V22_COLUMNS as MANUAL_V22_COLUMNS;
pub(crate) use manual::V26_COLUMNS as MANUAL_V26_COLUMNS;
pub use migrations::{MIGRATE_V5_RUN_TABLES_INDEX_FREE, MIGRATE_V8_MANUAL_EXPERIMENTS_INDEX_FREE};
pub(crate) use table_stakes::DDL as TABLE_STAKES_DDL;

/// The schema version of this build: the number of the last step of
/// `crate::migrate`.
pub const CURRENT_SCHEMA_VERSION: i64 = 44;

/// The full DDL, one batch per feature area, executed in order. All DDL is
/// `IF NOT EXISTS`. Step 26 of `crate::migrate` runs it on a new lake and
/// on every lake made before the ledger.
pub const CREATE_TABLES: &[&str] = &[
    telemetry::DDL,
    manual::DDL,
    analytics::DDL,
    runs::DDL,
    auth::DDL,
    table_stakes::DDL,
    objectives::DDL,
    objectives::READING_COLUMN,
    risk::DDL,
    perf::DDL,
    objectives::DR_FACTS_COLUMNS,
    objectives::SCENARIOS_COLUMN,
    forecast::DDL,
    ict::DDL,
    entities::DDL,
];

/// The views, in the order they are created: the root of every run, the
/// completion log of every run, the rollup of every run, the current
/// state of every entity, the DR tests and the newest version of every
/// incident. CREATE OR REPLACE so existing databases pick up view changes
/// on startup.
#[must_use]
pub fn create_views() -> [String; 6] {
    let dr_types = crate::dr::DEFAULT_DR_EXERCISE_TYPES.map(crate::ExerciseType::as_str);
    [
        run_roots_view(),
        run_completions_view(),
        experiment_runs_view(),
        entities::VIEW.to_string(),
        dr::dr_tests_view(&dr_types),
        incidents::latest_view(),
    ]
}

/// Additive changes to tables of this version that an earlier build of the
/// same version may have created without them. Run after
/// [`CREATE_TABLES`] and before [`create_views`].
pub const AMEND_TABLES: &[&str] = &[entities::ADD_RECEIPT_COLUMN];

/// The SQL expression for the status a run ended with, in the spelling of
/// the journal: `completed`, `deviated`, `failed`, `aborted`, `interrupted`
/// or `halted`. NULL for a run that has not ended.
///
/// `span` is the alias of the root span of the run and `log` the alias of
/// its row of `run_completions`, the last `experiment.completed` log record
/// of the run. The root span carries the status since 3.0.2. The log is
/// read for runs stored before that, which spelled it with a capital, so
/// the result is in lower case.
#[must_use]
pub fn run_outcome_sql(span: &str, log: &str) -> String {
    format!("lower(coalesce({span}.outcome_status, {log}.log_attrs['status']))")
}

/// The SQL aggregate for the mean time to recover, in seconds: the mean
/// recovery time of the runs that report one. NULL when no run reports
/// one, never 0.
///
/// `root` is the alias of a row of `run_roots`, one row a run. A traced run
/// reports the recovery time on its root span; a run stored only as a
/// journal reports the time to recovery its journal measured. A span that
/// is no root of a run is not read.
#[must_use]
pub fn mean_recovery_time_sql(root: &str) -> String {
    format!("avg({root}.recovery_time_s)")
}

/// The metric of the time to recovery. The verdict on an RTO reads it.
const TIME_TO_RECOVERY: &str = "recovery.mttr_s";

/// A recovery time a run stored, as a measure: the SQL value `seconds`, or
/// NULL when it is 0.
///
/// This is the one rule for a recovery time that measured nothing. A run
/// measures the time from the outage its probes saw to the sample where
/// they were back, so a time it measured is never 0. Since 3.0.4 a run
/// that saw no outage stores no time. Tumult 3.0.3 and older stored 0 for
/// it: as `mttr_s` and the measured RTO of the journal, on the root span,
/// and as the observed value of the verdict on the RTO, which it judged
/// met. The lake keeps the journal as it is, and every reader of the
/// recovery time of a run reads it through this rule. A manual record is
/// no run: it says what a person measured, and it is read as it is.
#[must_use]
pub fn measured_recovery_sql(seconds: &str) -> String {
    format!("nullif({seconds}, 0)")
}

/// The observed value, the state and the margin of the objective verdict
/// `verdict`, a row of `nfr_verdicts`: the columns `observed`, `state` and
/// `margin`. A verdict on the time to recovery whose value measured
/// nothing by [`measured_recovery_sql`] is `inconclusive`, with no value
/// and no margin, as a run of this version judges it. Any other verdict is
/// read as it is stored.
#[must_use]
pub fn measured_verdict_sql(verdict: &str) -> String {
    let unmeasured = format!(
        "({verdict}.metric = '{TIME_TO_RECOVERY}' AND {verdict}.observed IS NOT NULL \
         AND {} IS NULL)",
        measured_recovery_sql(&format!("{verdict}.observed"))
    );
    format!(
        "CASE WHEN {unmeasured} THEN NULL ELSE {verdict}.observed END AS observed, \
         CASE WHEN {unmeasured} THEN 'inconclusive' ELSE {verdict}.state END AS state, \
         CASE WHEN {unmeasured} THEN NULL ELSE {verdict}.margin END AS margin"
    )
}

/// The SQL expression for whether the hypothesis of a run stored as a
/// journal was met, by the rule of `Journal::hypothesis_met`: the verdict
/// after the method when the run got that far, FALSE when the hypothesis
/// failed before the method, and NULL when the run judged none.
///
/// `run` is the alias of a row of `experiments`.
#[must_use]
pub fn hypothesis_met_sql(run: &str) -> String {
    // Laid out as the column of `run_roots` it renders, in lines short
    // enough for the SQL standard of the views.
    format!(
        "coalesce(
        {run}.hypothesis_after_met,
        CASE WHEN NOT {run}.hypothesis_before_met THEN FALSE END
    )"
    )
}

/// What the way a run ended says about the system it tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunVerdict {
    /// The run completed: the hypothesis held.
    Pass,
    /// The run deviated, failed or was halted.
    Fail,
    /// The run was aborted before its method or interrupted: it proves
    /// nothing either way, so it is neither a pass nor a failure and is
    /// left out of counts and rates.
    NoEvidence,
}

impl RunVerdict {
    /// The verdict as [`run_verdict_sql`] spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::NoEvidence => "no_evidence",
        }
    }
}

/// The verdict of each status a run can end with. [`run_verdict`] and
/// [`run_verdict_sql`] both read it.
const RUN_VERDICTS: [(ExperimentStatus, RunVerdict); 6] = [
    (ExperimentStatus::Completed, RunVerdict::Pass),
    (ExperimentStatus::Deviated, RunVerdict::Fail),
    (ExperimentStatus::Failed, RunVerdict::Fail),
    (ExperimentStatus::Halted, RunVerdict::Fail),
    (ExperimentStatus::Aborted, RunVerdict::NoEvidence),
    (ExperimentStatus::Interrupted, RunVerdict::NoEvidence),
];

/// The verdict of a run that ended with `status`, in either spelling.
/// `None` for any other text, as for a run that has not ended: what that
/// counts as is the caller's to say.
#[must_use]
pub fn run_verdict(status: &str) -> Option<RunVerdict> {
    RUN_VERDICTS
        .iter()
        .find(|(ending, _)| ending.to_string().eq_ignore_ascii_case(status))
        .map(|(_, verdict)| *verdict)
}

/// The SQL expression for the [`run_verdict`] of the status `status`, in
/// the spelling of [`RunVerdict::as_str`]. NULL where `run_verdict` gives
/// `None`.
#[must_use]
pub fn run_verdict_sql(status: &str) -> String {
    // Laid out as a column of a SELECT, one arm a line, in lines short
    // enough for the SQL standard of the views.
    let arms: Vec<String> = RUN_VERDICTS
        .iter()
        .map(|(ending, verdict)| format!("\n        WHEN '{ending}' THEN '{}'", verdict.as_str()))
        .collect();
    format!("CASE lower({status}){}\n    END", arms.concat())
}

/// The SQL aggregate for the pass rate of runs: the share of the runs that
/// passed among the runs that passed or failed. `verdict` is the verdict of
/// each run in the spelling of [`RunVerdict::as_str`], as
/// [`run_verdict_sql`] gives it. A run that proves nothing and a run that
/// has not ended are in neither part. NULL when no run passed or failed.
/// The web, `tumult analyze`, the report and the MCP tools all read this.
#[must_use]
pub fn run_pass_rate_sql(verdict: &str) -> String {
    format!(
        "count(*) FILTER (WHERE {verdict} = '{pass}') \
         / nullif(count(*) FILTER (WHERE {verdict} IN ('{pass}', '{fail}')), 0)",
        pass = RunVerdict::Pass.as_str(),
        fail = RunVerdict::Fail.as_str(),
    )
}

/// The name of the root span of a run: the span the runner opens over the
/// whole run, which carries its id and how it ended.
const RUN_ROOT_SPAN: &str = "resilience.experiment";

/// The SQL predicate for whether `span`, the alias of a row of `spans` or
/// the name of the table, is the root span of a run.
///
/// Only a run that sent its trace has a root span. A reader of runs reads
/// the view `run_roots`, which also holds a root built from the journal of
/// a run that sent none; every row there is a root. A reader of `spans`
/// uses this predicate when it needs the trace of a run: its steps, a
/// counter only a trace brings, or the root span as a backup keeps it.
#[must_use]
pub fn run_root_sql(span: &str) -> String {
    format!("{span}.span_name = '{RUN_ROOT_SPAN}'")
}

/// The join that gives `root`, the alias of the root of a run, its
/// completion log as `log`, the `log` of [`run_outcome_sql`]. Without
/// `since_ns` it joins the view `run_completions`. With `since_ns` it joins
/// the logs from that time on, as [`run_completions_sql`] reads them, for a
/// reader that asks about the runs since that time. A root with no
/// completion log keeps its row, with a NULL log.
#[must_use]
pub fn run_completion_join_sql(root: &str, log: &str, since_ns: Option<i64>) -> String {
    let completions = since_ns.map_or_else(
        || RUN_COMPLETIONS.to_string(),
        |ns| format!("({})", run_completions_sql(Some(ns))),
    );
    format!(
        "LEFT JOIN {completions} AS {log} ON {}",
        run_completion_on_sql(root, log)
    )
}

/// The view of the last completion log of each run, that
/// [`run_completion_join_sql`] joins when it reads no window. A statement
/// built at run time joins it by name, on [`run_completion_on_sql`].
pub const RUN_COMPLETIONS: &str = "run_completions";

/// The condition of [`run_completion_join_sql`]: `log` is the completion
/// log of the run whose root is `root`.
#[must_use]
pub fn run_completion_on_sql(root: &str, log: &str) -> String {
    format!("{root}.experiment_id = {log}.experiment_id")
}

/// The SQL expression for the environment a run of the daemon ran in: the
/// first of these that names one. Its approval request, then the first
/// `requested_context` event of its audit trail, then the parameters of a
/// GameDay, then the telemetry of the run. What the request said comes
/// before what a client sent. A run that names none, as a run stored before
/// its request context was kept, has NULL, and no environment scope holds
/// it.
///
/// `run` is the alias of a row of `runs`, and `telemetry` the alias that
/// [`run_telemetry_join_sql`] gives the environment its spans name.
#[must_use]
pub fn run_environment_sql(run: &str, telemetry: &str) -> String {
    format!("COALESCE({}, {telemetry}.env)", asked_environments_sql(run))
}

/// Where the request of `run`, the alias of a row of `runs`, names its
/// environment, the one that counts first: the sources of
/// [`run_environment_sql`] before the telemetry.
fn asked_environments_sql(run: &str) -> String {
    format!(
        "(SELECT ar.env FROM approval_requests ar WHERE ar.run_id = {run}.id), \
        (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra \
         WHERE ra.run_id = {run}.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), \
        (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = {run}.registry_id AND rg.kind = 'gameday') \
         THEN json_extract_string({run}.params_json, '$.env') END)"
    )
}

/// The join that gives `run`, the alias of a row of `runs`, the
/// environment its telemetry names, as `env` of the alias `telemetry`: the
/// `target_environment` of the spans that carry its experiment id. The last
/// source of [`run_environment_sql`].
#[must_use]
pub fn run_telemetry_join_sql(run: &str, telemetry: &str) -> String {
    format!(
        "LEFT JOIN ({RUN_TELEMETRY_SQL}) {telemetry} ON {}",
        run_telemetry_on_sql(run, telemetry)
    )
}

/// The environment the telemetry of each run names, as `env` by
/// `experiment_id`: the table that [`run_telemetry_join_sql`] joins. A
/// statement built at run time joins it as a table, on
/// [`run_telemetry_on_sql`].
pub const RUN_TELEMETRY_SQL: &str =
    "SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1";

/// The condition of [`run_telemetry_join_sql`]: `telemetry` is the
/// telemetry of the run `run`.
#[must_use]
pub fn run_telemetry_on_sql(run: &str, telemetry: &str) -> String {
    format!("{telemetry}.experiment_id = {run}.experiment_id")
}

/// The root of every run, in the columns of `spans`, with `journal_only`.
///
/// A run that sent its trace has its `resilience.experiment` span here as it
/// is. A run stored only as a journal (a plain `tumult run`, a journal
/// import) left no span: its row is built from the journal, says
/// `journal_only`, has no trace id, and takes its target from the run node
/// of the graph, which holds what the definition declared. Does that name no
/// environment, a run of the daemon has the one it was asked for in, by the
/// rule of [`run_environment_sql`], and none when two runs of two
/// environments name the same evidence. The hypothesis verdict follows
/// `Journal::hypothesis_met`, by [`hypothesis_met_sql`]. Its recovery time
/// is the time to recovery of the journal (`mttr_s`), also for a run that
/// declares no objective; a row stored before v24 has the measured RTO.
/// Both branches read the recovery time by [`measured_recovery_sql`].
/// Every column of `spans` is named, so a new one has to be added here.
fn run_roots_view() -> String {
    format!(
        "
CREATE OR REPLACE VIEW run_roots AS
SELECT
    s.ts_ns,
    s.trace_id,
    s.span_id,
    s.parent_span_id,
    s.span_name,
    s.span_kind,
    s.duration_ns,
    s.status_code,
    s.status_message,
    s.service_name,
    s.service_version,
    s.experiment_id,
    s.experiment_name,
    s.outcome_status,
    s.fault_type,
    s.fault_subtype,
    s.fault_severity,
    s.blast_radius,
    s.target_system,
    s.target_technology,
    s.target_environment,
    s.plugin_name,
    s.hypothesis_met,
    {span_recovery} AS recovery_time_s,
    s.span_attrs,
    s.resource_attrs,
    s.events,
    FALSE AS journal_only
FROM spans AS s
WHERE {span_is_root}
UNION ALL
SELECT
    e.started_at_ns AS ts_ns,
    NULL AS trace_id,
    NULL AS span_id,
    NULL AS parent_span_id,
    '{RUN_ROOT_SPAN}' AS span_name,
    'Internal' AS span_kind,
    e.ended_at_ns - e.started_at_ns AS duration_ns,
    CASE WHEN lower(e.status) = 'completed' THEN 'Ok' ELSE 'Error' END AS status_code,
    '' AS status_message,
    'tumult' AS service_name,
    NULL AS service_version,
    e.experiment_id,
    e.title AS experiment_name,
    lower(e.status) AS outcome_status,
    NULL AS fault_type,
    NULL AS fault_subtype,
    NULL AS fault_severity,
    NULL AS blast_radius,
    json_extract_string(g.attrs, '$.target_system') AS target_system,
    json_extract_string(g.attrs, '$.target_technology') AS target_technology,
    COALESCE(json_extract_string(g.attrs, '$.target_environment'), a.env) AS target_environment,
    NULL AS plugin_name,
    {hypothesis_met} AS hypothesis_met,
    {journal_recovery} AS recovery_time_s,
    NULL AS span_attrs,
    NULL AS resource_attrs,
    NULL AS events,
    TRUE AS journal_only
FROM experiments AS e
LEFT JOIN graph_nodes AS g ON g.id = 'run:' || e.experiment_id
LEFT JOIN (
    SELECT
        q.experiment_id,
        CASE WHEN count(DISTINCT COALESCE(q.env, '')) = 1 THEN any_value(q.env) END AS env
    FROM (
        SELECT
            r.experiment_id,
            COALESCE({asked}) AS env
        FROM runs AS r
        WHERE r.experiment_id IS NOT NULL
    ) AS q
    GROUP BY q.experiment_id
) AS a ON e.experiment_id = a.experiment_id
WHERE NOT EXISTS (
    SELECT 1 FROM spans AS r
    WHERE
        {other_is_root}
        AND r.experiment_id = e.experiment_id
);
",
        asked = asked_environments_sql("r"),
        hypothesis_met = hypothesis_met_sql("e"),
        span_recovery = measured_recovery_sql("s.recovery_time_s"),
        journal_recovery = measured_recovery_sql("coalesce(e.mttr_s, e.rto_measured_s)"),
        span_is_root = run_root_sql("s"),
        other_is_root = run_root_sql("r"),
    )
}

/// The completion log of every run: the last `experiment.completed` record
/// stored for its id, so a run that logged its end twice is still one row.
/// A root joins it by `experiment_id` as the `log` of [`run_outcome_sql`].
fn run_completions_view() -> String {
    format!(
        "\nCREATE OR REPLACE VIEW run_completions AS\n{};\n",
        run_completions_sql(None)
    )
}

/// The rows of the view `run_completions`, as a query. With `since_ns` it
/// reads only the records from that time on. A reader that asks about the
/// runs since a time joins this in place of the view: a run completes
/// after it starts, and a filter on the view does not reach below its
/// window, so the view reads every log record there is.
#[must_use]
pub fn run_completions_sql(since_ns: Option<i64>) -> String {
    let Some(ns) = since_ns else {
        return completions_where("WHERE body = 'experiment.completed'");
    };
    run_completions_since_sql(&ns.to_string())
}

/// The rows of the view `run_completions` from the time `since` on, as
/// [`run_completions_sql`] reads them. `since` is SQL, such as `$1` for a
/// bound time in a statement built at run time.
#[must_use]
pub fn run_completions_since_sql(since: &str) -> String {
    // A condition of two parts is laid out one part a line, as in the views.
    completions_where(&format!(
        "WHERE\n    body = 'experiment.completed'\n    AND ts_ns >= {since}"
    ))
}

/// The last completion log of each run among the logs `filter` keeps.
fn completions_where(filter: &str) -> String {
    format!(
        "SELECT
    ts_ns,
    log_attrs,
    log_attrs['experiment_id'] AS experiment_id
FROM logs
{filter}
QUALIFY
    row_number() OVER (
        PARTITION BY log_attrs['experiment_id']
        ORDER BY ts_ns DESC
    ) = 1"
    )
}

/// Rollup view: one row per experiment run, over the roots of the runs.
/// The outcome is read by the rule of [`run_outcome_sql`].
fn experiment_runs_view() -> String {
    format!(
        "
CREATE OR REPLACE VIEW experiment_runs AS
SELECT
    s.experiment_id,
    any_value(s.experiment_name) AS experiment_name,
    min(s.ts_ns) AS started_at_ns,
    max(s.ts_ns + s.duration_ns) AS ended_at_ns,
    max(s.duration_ns) AS duration_ns,
    any_value({outcome}) AS outcome_status,
    any_value(s.hypothesis_met) AS hypothesis_met
FROM run_roots AS s
{completions}
GROUP BY s.experiment_id;",
        outcome = run_outcome_sql("s", "l"),
        completions = run_completion_join_sql("s", "l", None),
    )
}

/// The statements of the schema, in the order step 26 of `crate::migrate`
/// and the refresh after the steps run them, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use tumult_test_utils::{sql_fragment, sql_statement, sql_statements};
    let tables = sql_statements![
        telemetry::DDL,
        manual::DDL,
        analytics::DDL,
        runs::DDL,
        auth::DDL,
        table_stakes::DDL,
        objectives::DDL,
        objectives::READING_COLUMN,
        risk::DDL,
        perf::DDL,
        objectives::DR_FACTS_COLUMNS,
        objectives::SCENARIOS_COLUMN,
        forecast::DDL,
        ict::DDL,
        entities::DDL,
    ];
    let listed: Vec<&str> = tables.iter().map(|table| table.sql.as_str()).collect();
    assert_eq!(listed, CREATE_TABLES, "the corpus lists every table");
    let dr_types = crate::dr::DEFAULT_DR_EXERCISE_TYPES.map(crate::ExerciseType::as_str);
    let views = sql_statements![
        run_roots_view(),
        run_completions_view(),
        experiment_runs_view(),
        entities::VIEW,
        dr::dr_tests_view(&dr_types),
        incidents::latest_view(),
    ];
    let listed: Vec<&str> = views.iter().map(|view| view.sql.as_str()).collect();
    assert_eq!(listed, create_views(), "the corpus lists every view");
    let rebuild_v8 = sql_statement!(MIGRATE_V8_MANUAL_EXPERIMENTS_INDEX_FREE)
        .unprepared("it copies by position from manual_experiments as v2 to v7 left it");
    [
        tables,
        vec![sql_statement!(MIGRATE_V5_RUN_TABLES_INDEX_FREE), rebuild_v8],
        sql_statements![manual::V22_COLUMNS, manual::V26_COLUMNS],
        sql_statements![entities::ADD_RECEIPT_COLUMN],
        views,
        sql_statements![
            run_completions_sql(Some(1_774_980_000_000_000_000)),
            dr::dr_tests_sql("list_value('backup', 'restore')"),
            dr::dr_register_sql("list_value('backup', 'restore')", "1774980000000000000"),
        ],
        vec![
            sql_fragment!(
                "SELECT {} AS outcome FROM run_roots AS s \
                 LEFT JOIN run_completions AS l ON s.experiment_id = l.experiment_id",
                run_outcome_sql("s", "l")
            ),
            sql_fragment!(
                "SELECT {} AS verdict FROM run_roots AS s",
                run_verdict_sql("s.outcome_status")
            ),
            sql_fragment!(
                "SELECT {} AS mean_recovery_time_s FROM run_roots AS s",
                mean_recovery_time_sql("s")
            ),
            sql_fragment!(
                "SELECT {} AS mttr_s FROM experiments AS e",
                measured_recovery_sql("e.mttr_s")
            ),
            sql_fragment!(
                "SELECT {} FROM nfr_verdicts AS v",
                measured_verdict_sql("v")
            ),
            sql_fragment!(
                "SELECT {} AS hypothesis_met FROM experiments AS e",
                hypothesis_met_sql("e")
            ),
            sql_fragment!(
                "SELECT s.span_id FROM spans AS s WHERE {}",
                run_root_sql("s")
            ),
            sql_fragment!(
                "SELECT s.experiment_id, l.ts_ns FROM run_roots AS s {}",
                run_completion_join_sql("s", "l", Some(1_774_980_000_000_000_000))
            ),
            tumult_test_utils::sql_corpus::Statement::new(
                concat!(
                    file!(),
                    ":run_environment_sql(\"r\", \"e\") over run_telemetry_join_sql(\"r\", \"e\")"
                ),
                format!(
                    "SELECT r.id, {} AS env FROM runs AS r {}",
                    run_environment_sql("r", "e"),
                    run_telemetry_join_sql("r", "e")
                ),
            ),
        ],
    ]
    .concat()
}
