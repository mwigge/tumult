// Imported from kronika (Apache-2.0, same author). Pedantic lints are
// scoped to tumult-native crates: this crate predates the pedantic gate and
// carries intentional patterns it flags (timestamp/score casts, f64
// comparisons). CI still applies -D warnings to it.
#![allow(clippy::pedantic)]

//! `tumult-api` — the control-plane API backing the kronika UI: reads
//! (overview, series, experiments, logs, traces, scores, reports) plus the
//! write paths for runs, schedules, webhooks, gamedays, users and tokens.
//!
//! Routes (all under `/api`; reads run against a fresh read-only
//! connection, mutations ride the daemon's single-writer channel). Every
//! `range` is one of `15m|1h|6h|24h|7d|14d|30d`, from one table; a
//! bucketed read takes an `interval` of `15s|1m|5m|1h|1d`, and without one
//! the bucket of its range (15 s for `15m` up to a day for `7d` and more):
//!
//! * `GET /api/overview?range=` — KPI cards (value, delta vs the
//!   previous equal window, sparkline), runs per day, target-system
//!   leaderboard, fault injection steps.
//! * `GET /api/timeseries?metric=<name>&interval=&range=` — any
//!   semantic metric from the metrics directory as a bucketed series.
//! * `GET /api/experiments?range=&outcome=&target=&fault=&q=&env=` — experiment
//!   list, newest first. The outcome is one of completed, deviated, failed,
//!   aborted, interrupted and halted, read by `tumult_lake::run_outcome_sql`;
//!   `outcome=incomplete` is a run that has not ended.
//! * `GET /api/experiments/{id}` — spans (waterfall), correlated logs,
//!   metric points and the `evidence` of its journal (`null` for a run
//!   without one) for one experiment.
//! * `GET /api/dimensions` — distinct filter values (outcomes, targets,
//!   faults, experiment names).
//! * `GET /api/metrics` — semantic metrics available for `/api/timeseries`.
//! * `GET /api/logs?range=&severity=&service=&q=&limit=` — raw log rows,
//!   newest first (severity is a case-insensitive exact match, `q` a
//!   contains-match on the body).
//! * `GET /api/logs/volume?range=&interval=&severity=&service=&q=` — log
//!   volume bucketed per severity for the explorer's stacked bar.
//! * `GET /api/entities?type=&liveness=&range=&sort=&limit=&cursor=` —
//!   the current row of every entity that entity events reported
//!   (`KRONIKA_ENTITY_EVENTS`), by key and environment, with its
//!   `liveness` (`live`, `expired`, `gone`). `range` keeps the entities
//!   last received inside it; left out, all are listed. One page of at
//!   most 1000 rows (`limit`, default 100) and about 4 MiB, with `total`,
//!   `truncated` and `next_cursor`; a walk with the cursor returns every
//!   entity once. `sort=recent` lists the entity received last first,
//!   without that promise.
//! * `GET /api/entities/{key}/history?environment=&limit=&cursor=` — the
//!   stored versions of one entity, newest first and paged the same way,
//!   each with its environment; `404` for a key that has none in the
//!   caller's environments. The key is percent-encoded as one path
//!   segment.
//! * `DELETE /api/entities?environment=&type=` — remove the entities of
//!   one environment (required; empty for the entities that name none),
//!   of one type or of all, with their history (Admin, confined to the
//!   caller's environment scopes). Runs on the single writer and is
//!   written to the log, as is a request that was refused or failed;
//!   answers `entities` and `versions` removed.
//! * `GET /api/traces?range=&service=&min_duration_ms=&outcome=` — traces
//!   grouped from spans (root name/service, span/error counts, experiment
//!   outcome where the trace is an experiment run).
//! * `GET /api/traces/durations?range=` — root-span durations as scatter
//!   points plus p50/p95/p99 percentiles.
//! * `GET /api/traces/{id}` — every span and log of one trace.
//! * `GET /api/metrics/catalog` — every raw metric name across sums/gauges/
//!   histograms in the caller's scope, with the attribute keys of all its
//!   points.
//! * `GET /api/metrics/query?name=&group_by=&range=&interval=` — bucketed
//!   series for one raw metric (sums → SUM, gauges → AVG, histograms →
//!   avg plus an interpolated p95), optionally split by an attribute key.
//! * `GET /api/metrics/services?range=` — the services that answered
//!   requests, each with its environments and routes, in the caller's scope.
//! * `GET /api/topology?range=` — service/target call graph, kept as a
//!   compatibility view of the Star Map: nodes from `service_name` and the
//!   target system of the naming contract (ids as on the Star Map),
//!   edges from parent→child span joins and service→target calls.
//! * `POST /api/topology?source=` (Admin, unscoped): a topology TOML in the
//!   body replaces what the source declared, `file` when none is named, as
//!   `tumult topology import` does while the daemon is stopped. `400` names
//!   what the parser refused.
//! * `GET /api/topology/sources` (Viewer, unscoped): who declared what.
//!   `DELETE /api/topology/sources/{source}` (Admin, unscoped) takes away
//!   what one source declared.
//! * `GET /api/topology/suggest?range=&source=` (Operator, unscoped): what
//!   one source declares with the calls between services that no source
//!   declares, as a topology TOML to review before `tumult topology
//!   import`. Nothing is stored.
//! * `GET /api/slo/suggest?service=&range=`: the SLIs the entry spans or
//!   the request histogram of each service propose, each as an SLO to
//!   review, in the environments of the principal. Nothing is stored.
//! * `GET /api/slos`, `GET /api/slos/{id}`: the SLOs of the lake with how
//!   each stands over its window. `GET /api/slos/{id}/runs`: the runs that
//!   named one SLO, newest first. `POST /api/slo/check` (Viewer) checks an
//!   SLO, `POST /api/slos` (Operator) saves it as a draft, and
//!   `POST /api/slos/{id}/activate` and `/retire` (Approver) decide on it.
//! * `GET /api/starmap?range=&env=&focus=&depth=&kinds=&budget=&include=` —
//!   the Star Map: organisation, ICT entities, systems, components,
//!   services, workloads and the evidence against them as one graph,
//!   assembled per request by `tumult_graph::starmap`.
//! * `GET /api/starmap/dependants?target=&env=&range=`: the nodes of that
//!   map with the name of each `target`, and what depends on them.
//! * `POST /api/ask` — natural-language → SQL → rows, guarded by
//!   `tumult_intelligence::sql_guard`; degrades to `{configured:false}` when no LLM
//!   is reachable.
//! * `GET /api/reports` / `GET /api/reports/{name}` — HTML digests written
//!   by the daemon's report scheduler; `POST /api/reports/generate` renders
//!   one metric digest on demand into the same directory. A scoped
//!   principal's digest is confined to its environments; a `<name>.meta.json`
//!   sidecar records that coverage, and global/legacy digests fail closed
//!   for scoped principals (hidden, 404).
//! * `POST /api/import/journal {journal, experiment?}` — daemon-first
//!   journal ingest for the CLI (`TUMULT_DAEMON_URL`): rides the
//!   single-writer channel into the analytics tables, idempotent on
//!   `experiment_id`.
//! * `POST /api/import/gameday {toon, experiments, campaign}` — a GameDay
//!   that `tumult gameday run` ran, after the journals of its runs: it
//!   joins the registered GameDay of the same text, or registers it, and
//!   becomes a campaign of it. Idempotent on the campaign id.
//! * `POST /api/runs/validate {toon, vars?}` — the CLI's full
//!   parse/resolve/validate pipeline as a service; registers the definition
//!   (content-hash dedup) and returns its `registry_id`.
//! * `POST /api/runs/dry-run {registry_id, vars?}` — the resolved execution
//!   plan (hypothesis probes, method steps in order, guards, rollbacks)
//!   with nothing executed. The plan carries substituted `${secrets.*}`
//!   values, so it is gated at Operator, not Viewer.
//! * `POST /api/runs {registry_id, vars?, env?, target?}` — classify the
//!   definition into a risk tier (T0–T3, ADR-013) at request time: T0
//!   enqueues onto the daemon's bounded run queue (202 + `run_id`, 429 on
//!   overload, never silently queued); T1–T3 park in `pending_approval`
//!   with a canonical pin. `POST /api/runs/{id}/stop` e-stops a run
//!   (mid-method cancel with rollbacks, or cancel-before-start when still
//!   queued).
//! * `GET /api/runs?state=&limit=&gameday_id=&registry_id=` /
//!   `GET /api/runs/{id}` — run list (`gameday_id`: the children of one
//!   campaign; `registry_id`: the runs of one definition, for a GameDay its
//!   campaigns) and one run with its audit trail and approval chain
//!   (request + decisions).
//! * `GET /api/gamedays/{id}/scoreboard` / `GET /api/gamedays/board` — the
//!   score, medal, change and achievements of the campaigns of one GameDay,
//!   and every GameDay with the team board (see `gameday_score`). Computed
//!   from the runs of each campaign; nothing is stored.
//! * `GET /api/approvals` — the pending approval queue;
//!   `POST /api/runs/{id}/approve` / `POST /api/runs/{id}/reject` record an
//!   decision (one approval starts the run; Approver role, Admin for T3,
//!   another person than the requester in production, and no rule of the autopilot gate may hold a T3
//!   run); `POST /api/runs/{id}/break-glass`
//!   (Admin) overrides with a mandatory justification and opens a
//!   retrospective manual-evidence draft as compliance debt.
//! * `GET /api/bindings` — the tests an admin allowed, for the environments
//!   of the caller; `POST /api/bindings` allows one after a dry run, and
//!   `POST /api/bindings/{id}/delete` takes it back (a person who is an
//!   admin of every environment).
//! * `GET /api/scores?range=` — Gremlin-style compliance scorecard
//!   (freshness-decayed per-experiment scores, target and portfolio rollup).
//! * `GET /api/gate/{target}?min_score=&max_age_days=&env=` — CI gate: the
//!   target's score as a `pass|warn|fail` verdict with reasons and evidence.
//! * `GET /api/risks?env=` — the passive risk scan: ranked findings
//!   (discipline gaps, stale evidence, breached objectives, untested
//!   dependencies, workload manifests) with the coverage matrix;
//!   `POST /api/risks/{id}/suppress {reason, expires_in_days?}` accepts a
//!   finding for a while (hash-chained, Operator);
//!   `POST /api/risks/{id}/recommend` turns a finding into a draft that
//!   fits its target (or the experiment the finding is about) and an
//!   autopilot candidate with a `risk` trigger, gated and recorded when a
//!   policy is loaded; a 422 when nothing fits (Operator);
//!   `GET /api/posture?env=` — the continuous posture score next to the
//!   risk summary and the top findings.
//! * `GET /api/coverage/layers?env=` — how each tested service was seen in
//!   the last 30 days: from outside, told by it, inside it, and the gaps.
//! * `GET /api/dr?target=&environment=&from=&to=&limit=&cursor=`: the DR
//!   view. Per target of the DR test register: its state (`ok`, `due`,
//!   `overdue`, `never_tested`), last DR test, next due date and interval,
//!   covering plan, and RTO and RPO. Then the DR tests of the period (by
//!   default the last 365 days), newest first and paged as the entity list
//!   is, and the counts per state, origin and verdict. A run that did not
//!   recover says the least its RTO was. A query field it does not know is
//!   refused.
//! * `POST /api/changes` (Operator): record a change of a service, such as
//!   a new version deployed, from a person or a CI job; `GET
//!   /api/changes?service=&environment=&from=&to=&limit=` lists them,
//!   newest first. See `handlers::changes`.
//! * `POST /api/alerts/alertmanager` (a token for alerts, and nothing
//!   else): the alerts of Prometheus Alertmanager or Grafana, for the
//!   environment of the token. `GET /api/alerts` (Viewer) lists them with
//!   the run each was noticed in. See `handlers::alerts`.
//! * `GET /api/connectors` (Viewer): how far each connector is with the tool
//!   it reads, such as `SigNoz`. See `handlers::connectors`.
//! * `GET /api/odd-behaviour?environment=` (Viewer): the services that are
//!   not as usual or on their way to a limit. See `odd`.
//! * `GET /api/alerts/expected?environment=&service=` (Viewer): the services
//!   that are expected to pass their limit in seven days, each with the test
//!   to run before that. See `odd::expected`.
//! * `GET /api/dora?lei=&profile=&by=entity|org&env=` — DORA coverage per
//!   article and function of one legal entity, each number with its
//!   unknown share, the expectation table (expected against actual
//!   evidence status) and the reporting-readiness facts;
//!   `GET /api/dora/{article}?entity=` lists every evidence row behind
//!   the cells of one article.
//! * `POST /api/org`: the body is an org file. It is checked with the
//!   parsers the daemon reads the file with (400 with the parser's
//!   message), put in place of the daemon's org file in one step and read
//!   again at once, so the next request sees the new units and owners;
//!   answers `units`, `assignments`, `functions` and the `warnings` of
//!   the check. A read-only org file, or none at the path the daemon
//!   reads, is 409 with the reason, and nothing changes. Admin, with no
//!   environment scopes.
//! * `POST /api/incidents/import?format=&lei=&reference=&submitted_at=&link=`:
//!   the body is a file of incident reports (`tumult.incidents/v1`, FI
//!   Sweden v2 or CSSF DICTIR v1), at most 4 MiB, kept on the single
//!   writer; answers per incident `created`, `updated` or `duplicate`
//!   (Operator). `GET /api/incidents?lei=` and
//!   `GET /api/incidents/{lei}/{ref}` read them back: the text for
//!   Operator and up, the ids, stages, dates and links for a Viewer.
//!   `POST` and `DELETE /api/incidents/{lei}/{ref}/links` add and remove a
//!   link (Operator). No environment scopes
//!   ([`handlers::incidents`]).
//! * `GET /api/maturity?lei=&profile=&by=node|entity|org&env=` — the
//!   internal maturity level (1–5, a house scale) with its pillars, gates
//!   and history, and the per-node roll-up naming the nodes that cap it.
//! * `GET /api/roi/b_06.01.csv?lei=`: the functions of the org file as
//!   template `B_06.01` of the register of information, a CSV file in the
//!   EBA format. A register the authority would reject is 409 with the
//!   list of `faults` to fix. Viewer, with no environment scopes.
//! * `POST /api/roi/imports?name=&lei=`: the register of information an
//!   entity files, as an EBA report package (zip) or one table file, at
//!   most 64 MiB, read with guards and kept on the single writer; the same
//!   file again is a `duplicate`, and the answer names the register in
//!   force (Operator). `GET /api/roi/imports?lei=` lists the imports with
//!   their ids, dates and counts (Viewer). `DELETE /api/roi/imports/{id}`
//!   removes an import (Operator). `GET /api/roi/reconciliation?lei=` sets
//!   the register in force of each legal entity against the external
//!   peers its functions reach, with the cover of each peer (Viewer). No
//!   environment scopes (the `handlers::roi` module).
//! * `GET /api/dora/export/catalog`, `/oscal?profile=core|full`,
//!   `/results?lei=&profile=&env=&year=` and `/roi?lei=`: every DORA
//!   export as a file to save. The Tumult JSON catalogue, the OSCAL
//!   catalog or one of its profiles, the DORA view of one legal entity as
//!   OSCAL assessment results (scoped as `/api/dora`), and the `B_06.01`
//!   file of `/api/roi/b_06.01.csv` (with no environment scopes). Viewer.
//! * `GET /api/otel/conformance?range=&env=` — per service, which naming
//!   contract attributes every span in the window carried (target columns,
//!   ICT spine), the resulting level (`none|target|spine`) and what is
//!   missing: the first stop when a target is absent from the posture page.
//! * `GET /api/perf/{target}?probe=&quantile=&env=&baseline=&candidate=&range=&include=`
//!   — performance regression verdict
//!   (`improved|unchanged|regressed|inconclusive`) between two versions of
//!   the target inside one environment (by default the two deployed last),
//!   with a bootstrap interval, the evidence quality of each side and the
//!   stored history; a pure read.
//!   `POST /api/perf/{target}/verdicts` computes the same verdict and
//!   appends it to `perf_verdicts` (Operator).
//!   `GET /api/perf?range=` lists the targets with runs in the lookback;
//!   `GET /api/perf/{target}/version?env=&from_ns=&to_ns=` is the version
//!   that served a window.
//! * `GET /api/forecast?metric=&target=&env=&range=&horizon=` — a semantic
//!   metric's series resampled onto a regular step and forecast `horizon`
//!   steps ahead with a 10–90 band; the Timestral sidecar
//!   (`TUMULTD_FORECAST_URL`) when it answers, the built-in Holt-Winters
//!   provider otherwise (`fallback_reason` is a coarse code), with the
//!   model's provenance in the body and the result cached in the lake's
//!   `forecasts` table per series, model, step, horizon and context window.
//!   `degenerate_band` marks a band that had no width and was floored.
//!   With `service=` (and `route=`) it is a number of one service, in steps
//!   that a chart can show, and `horizon=0` gives its readings alone.
//! * `GET /api/forecast/runs?metric=&service=&route=&env=&range=` — the
//!   newest runs in that time, each with the band expected from the readings
//!   before it and what the readings in its time did.
//! * `GET /api/runs/{id}/impact` — the run's counterfactual: each probe's
//!   samples against what the metric would have done without the fault
//!   (forecast forward from pre-fault samples, or backcast from the post
//!   phase), the per-sample impact, and the measured recovery time; 404
//!   when the run has no probe samples.
//! * `GET /api/authoring/catalog` — the live fault catalog (domains →
//!   actions → the args each script reads) from plugin discovery;
//!   `POST /api/authoring/scaffold {plugin?, action, args, target, …}` —
//!   generate experiment TOON from a catalog action plus whether it
//!   validates. The same code paths as the MCP authoring tools; both are
//!   Viewer-level and persist nothing (registration stays behind
//!   `POST /api/runs/validate`).
//! * `POST /api/reports/v2/generate {type,period?,experiment_id?,framework?,
//!   target?,environment?,from?,to?,record_id?}`
//!   — build a compliance-grade report (R1 executive digest, R3 game-day,
//!   R2 evidence pack, R4 DR test report of a `target` from `from` to `to`,
//!   R5 DR exercise report of the manual record `record_id`) as PDF +
//!   print-HTML + JSON meta under
//!   `reports/v2/`; `GET /api/reports/v2` lists metas and
//!   `GET /api/reports/v2/{id}/pdf|html` serves the artifacts. A scoped
//!   principal's build is confined to its environments; the meta records
//!   that coverage (`env_scopes`), and list/pdf/html fail closed on
//!   global or legacy artifacts for scoped principals.
//!
//! * `POST /api/auth/login` / `POST /api/auth/logout` /
//!   `POST /api/auth/change-password` / `GET /api/me` — session auth. Once
//!   the store has any real user (the v6 `legacy` backfill identity does not
//!   count), every route requires a session cookie or a `kro_` bearer
//!   token; `tumult_api::auth::ROUTE_TABLE` maps
//!   `(method, path)` to a minimum RBAC role, and per-user environment
//!   scopes filter the experiment, run and telemetry reads (logs, traces,
//!   metrics, scores) — a scoped principal sees only its own environments.
//!   `GET|POST /api/users*` and `POST /api/tokens*` are the admin endpoints.
//!
//! Every error is `{"error": "<reason>"}`, a few with a field beside it.
//! A path under `/api` that no route takes is a 404, and so is a path
//! below `/report`, `/healthz`, `/readyz` and `/metrics` that the daemon
//! has no route for. A method that a path does not take is a 405 with
//! `Allow`. A body, a query or a path that an extractor refuses keeps the
//! status of axum (400, 413, 415 or 422) and its words, which name the
//! field. With users, the auth check comes first: a caller without a
//! token gets 401 on any path, so it learns nothing about which exist.
//!
//! Every query runs on a fresh read-only connection inside `spawn_blocking`,
//! so the API coexists with the daemon's single writer and never touches the
//! write lock.

pub mod approvals;
mod ask;
mod asked_env;
pub mod auth;
pub mod authoring;
mod backlog;
pub mod bindings;
mod drafts;
pub mod error;
pub use error::ApiError;
pub mod events;
pub mod forecast;
mod gameday_score;
pub mod gamedays;
pub mod handlers;
pub mod import;
pub mod lake;
pub mod manual;
pub mod manual_files;
pub mod manual_plans;
pub mod mcp_reads;
mod odd;
pub mod registry;
mod release;
pub mod runs;
pub mod schedules;
pub mod score;
mod sql;
#[cfg(test)]
mod sql_corpus_tests;
pub mod sql_util;
pub mod webhooks;

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post};
use axum::Router;

pub use handlers::alerts::{found_alerts, AlertLabels, FoundAlert, MAX_ALERTS};
pub use handlers::connectors::{ConnectorsFile, KnownConnector};
use handlers::entities::{entities, entity_history, purge_entities};
use handlers::experiments::{dimensions, experiment_detail, experiment_windows, experiments};
use handlers::logs::{logs, logs_volume};
use handlers::metrics::{list_metrics, metrics_catalog, metrics_query, timeseries};
use handlers::overview::overview;
use handlers::reports::{
    generate_report, generate_report_v2, get_report, get_report_v2_html, get_report_v2_pdf,
    list_reports, list_reports_v2, scores, scores_tree,
};
pub use handlers::starmap::RUNNER_SERVICES;
use handlers::topology::topology;
use handlers::traces::{trace_detail, trace_durations, traces};
pub use odd::made_up::{made_up_hours, MADE_UP_SOURCE};

/// Shared handler state: where the store, metric definitions and rendered
/// reports live, plus the LLM client for `/api/ask`, the org tree for
/// `/api/scores/tree` and R1's "By domain", the ingest handle that
/// carries manual-evidence mutations onto the daemon's single writer, and
/// the bounded run queue behind `/api/runs*`.
#[derive(Clone)]
pub struct ApiState {
    db_path: Arc<PathBuf>,
    metrics_dir: Arc<PathBuf>,
    reports_dir: Arc<PathBuf>,
    llm: Arc<dyn tumult_intelligence::llm::Llm>,
    org: Arc<tumult_compliance::OrgTree>,
    ingest: Option<tumult_ingest::IngestWriter>,
    runs: Option<tumult_ingest::RunQueue>,
    /// The autopilot policy whose limits hold T3 approvals (ADR-013);
    /// `None` on a daemon without one.
    autopilot_policy: Option<Arc<tumult_autopilot::LoadedPolicy>>,
    /// The daemon is told to use a policy, and it did not load. Its limits
    /// are not known, so T3 approvals are refused (422).
    autopilot_policy_broken: bool,
    /// Where the operator says that this daemon runs (`TUMULT_ENVIRONMENT`).
    own_environment: Option<String>,
    /// Whether the API is served over TLS: session cookies get `; Secure`.
    secure_cookies: bool,
    /// What the daemon asks of the password of a person.
    sign_in_rules: tumult_auth::SignInRules,
    /// Whether admin still has the known password of a demo.
    known_password: Arc<auth::KnownPassword>,
    /// Kubernetes manifests the passive risk scanner reads (`KRONIKA_MANIFESTS_DIR`).
    manifests_dir: Option<Arc<PathBuf>>,
    /// House parameters, register state, workloads and response cache of
    /// the DORA coverage and maturity scores.
    score: Arc<score::ScoreRuntime>,
    /// The Timestral forecasting sidecar (`TUMULTD_FORECAST_URL`); `None`
    /// means the built-in Holt-Winters provider.
    forecast_client: Option<Arc<forecast::client::TimestralClient>>,
    /// Skips a failing sidecar for a cool-down (`TUMULTD_FORECAST_COOLDOWN_S`).
    forecast_breaker: Arc<forecast::breaker::Breaker>,
    /// One permit per call to the sidecar that may be under way.
    forecast_slots: Arc<tokio::sync::Semaphore>,
    /// Star Map responses of the last 30 s, by parameters and scopes.
    starmap_cache: Arc<handlers::starmap_cache::StarMapCache>,
    /// Entity events are on (`KRONIKA_ENTITY_EVENTS`): the Star Map reads
    /// the deployments and hosts they reported. Stored entities outlive the
    /// flag, so the map asks the flag, not the store.
    entity_events: bool,
    /// The tokens for MCP made in the last minute, by user.
    mcp_creations: Arc<auth::McpCreations>,
    /// Which labels of an alert name its service and its environment.
    alert_labels: Arc<AlertLabels>,
    /// How many alerts the receiver takes at once.
    alert_gate: Arc<handlers::alerts::gate::Gate>,
    /// The tools of others that this daemon reads.
    connectors: Arc<ConnectorsFile>,
}

impl ApiState {
    /// Full constructor (tests inject a stub LLM and a scratch reports dir).
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db_path: PathBuf,
        metrics_dir: PathBuf,
        reports_dir: PathBuf,
        llm: Arc<dyn tumult_intelligence::llm::Llm>,
        org: tumult_compliance::OrgTree,
        ingest: Option<tumult_ingest::IngestWriter>,
        runs: Option<tumult_ingest::RunQueue>,
        autopilot_policy: Option<Arc<tumult_autopilot::LoadedPolicy>>,
        secure_cookies: bool,
    ) -> Self {
        // The run queue can not know it by itself: it judges with this which
        // allowed test starts alone.
        if let Some(runs) = &runs {
            let sources = runs.sources();
            runs.knows_effects(Arc::new(move |plan| {
                // A policy that is not taken refuses the plan by its own rule.
                let policy = sources().ok();
                tumult_intelligence::agent_policy::effects_of(plan, policy.as_deref())
            }));
        }
        Self {
            db_path: Arc::new(db_path),
            metrics_dir: Arc::new(metrics_dir),
            reports_dir: Arc::new(reports_dir),
            llm,
            org: Arc::new(org),
            ingest,
            runs,
            autopilot_policy,
            autopilot_policy_broken: false,
            own_environment: tumult_core::environment::of_this_process(),
            secure_cookies,
            sign_in_rules: tumult_auth::SignInRules::default(),
            known_password: Arc::default(),
            manifests_dir: None,
            // No org file, default parameters, no response cache: the
            // daemon passes its own runtime.
            score: Arc::new(score::ScoreRuntime::default().with_ttl(std::time::Duration::ZERO)),
            forecast_client: None,
            forecast_breaker: Arc::default(),
            forecast_slots: Arc::new(tokio::sync::Semaphore::new(forecast::SIDECAR_SLOTS)),
            starmap_cache: Arc::default(),
            entity_events: false,
            mcp_creations: Arc::default(),
            alert_labels: Arc::default(),
            alert_gate: Arc::default(),
            connectors: Arc::default(),
        }
    }

    /// Say how the connectors of `connectors` are on `GET /api/connectors`.
    #[must_use]
    pub fn with_connectors(mut self, connectors: ConnectorsFile) -> Self {
        self.connectors = Arc::new(connectors);
        self
    }

    /// Score with this runtime (org file, manifests, response cache).
    /// When it reads an org file, the org tree is the runtime's too.
    #[must_use]
    pub fn with_score_runtime(mut self, runtime: Arc<score::ScoreRuntime>) -> Self {
        self.score = runtime;
        self
    }

    /// What the runs of this daemon may read of its host: the tool policy
    /// of its run queue, or nothing without one.
    #[must_use]
    pub fn server_sources(&self) -> tumult_ingest::runs::ServerSources {
        self.runs.as_ref().map_or_else(
            tumult_ingest::runs::no_server_sources,
            tumult_ingest::RunQueue::sources,
        )
    }

    /// The shared state of the DORA score endpoints.
    #[must_use]
    pub fn score_runtime(&self) -> &Arc<score::ScoreRuntime> {
        &self.score
    }

    /// The org tree in force. With an org file it is the score runtime's,
    /// read at start and on each reload, so an edit to the units and
    /// assignments shows without a restart. Without one, it is the tree
    /// this state was built with. Take it once per request.
    pub(crate) fn org(&self) -> Arc<tumult_compliance::OrgTree> {
        self.score
            .org_tree()
            .unwrap_or_else(|| Arc::clone(&self.org))
    }

    /// How long a failing forecasting sidecar is skipped before it is
    /// tried again; zero disables the circuit breaker.
    #[must_use]
    pub fn with_forecast_cooldown(mut self, cooldown: std::time::Duration) -> Self {
        self.forecast_breaker = Arc::new(forecast::breaker::Breaker::new(cooldown));
        self
    }

    /// Replace the forecasting sidecar's circuit breaker. For tests, which
    /// give it a clock they move rather than sleep.
    #[doc(hidden)]
    #[must_use]
    pub fn with_forecast_breaker(mut self, breaker: forecast::breaker::Breaker) -> Self {
        self.forecast_breaker = Arc::new(breaker);
        self
    }

    /// The forecasting sidecar's circuit breaker.
    #[must_use]
    pub fn forecast_breaker(&self) -> &forecast::breaker::Breaker {
        &self.forecast_breaker
    }

    /// Point the forecasting endpoints at a `tumult-forecastd` sidecar;
    /// `None` or a blank URL means the built-in provider. The HTTP client
    /// is built here, once, and shared by every request.
    ///
    /// # Errors
    /// A message naming the problem when the URL is not `http(s)://host…`
    /// or the HTTP client cannot be built.
    pub fn with_forecast_url(mut self, url: Option<String>) -> Result<Self, String> {
        let Some(url) = url.filter(|u| !u.trim().is_empty()) else {
            self.forecast_client = None;
            return Ok(self);
        };
        let client = forecast::client::TimestralClient::new(&url)?;
        self.forecast_client = Some(Arc::new(client));
        Ok(self)
    }

    /// The forecasting sidecar's base URL, when configured.
    #[must_use]
    pub fn forecast_url(&self) -> Option<&str> {
        self.forecast_client.as_deref().map(|c| c.base())
    }

    /// The slots for calls to the forecasting sidecar.
    pub(crate) fn forecast_slots(&self) -> &tokio::sync::Semaphore {
        &self.forecast_slots
    }

    /// The forecasting sidecar's client, when configured.
    pub(crate) fn forecast_client(&self) -> Option<&forecast::client::TimestralClient> {
        self.forecast_client.as_deref()
    }

    /// Configure forecasting from the environment: the sidecar from
    /// `TUMULTD_FORECAST_URL` and the circuit breaker's cool-down from
    /// `TUMULTD_FORECAST_COOLDOWN_S` (an invalid cool-down logs a warning
    /// and keeps the default).
    ///
    /// # Errors
    /// A message naming `TUMULTD_FORECAST_URL` when it is set to something
    /// other than an `http(s)` URL, or the HTTP client cannot be built: a
    /// daemon told to use a sidecar it can never reach should not start.
    pub fn forecast_from_env(self) -> Result<Self, String> {
        let url = std::env::var("TUMULTD_FORECAST_URL").ok();
        let cooldown_raw = std::env::var("TUMULTD_FORECAST_COOLDOWN_S").ok();
        let cooldown =
            forecast::breaker::parse_cooldown(cooldown_raw.as_deref()).unwrap_or_else(|e| {
                tracing::warn!(
                    error.type = "invalid_config",
                    error.message = %e,
                    "invalid TUMULTD_FORECAST_COOLDOWN_S; using the default"
                );
                forecast::breaker::DEFAULT_COOLDOWN
            });
        self.with_forecast_cooldown(cooldown)
            .with_forecast_url(url)
            .map_err(|e| format!("TUMULTD_FORECAST_URL: {e}"))
    }

    /// Check `TUMULTD_FORECAST_URL` as [`ApiState::forecast_from_env`]
    /// does, before there is a state: the daemon calls it before it binds
    /// an address, so a URL it can never use stops the start first.
    ///
    /// # Errors
    /// The message [`ApiState::forecast_from_env`] gives for the same URL.
    pub fn check_forecast_env() -> Result<(), String> {
        let Some(url) = std::env::var("TUMULTD_FORECAST_URL")
            .ok()
            .filter(|u| !u.trim().is_empty())
        else {
            return Ok(());
        };
        forecast::client::TimestralClient::new(&url)
            .map(drop)
            .map_err(|e| format!("TUMULTD_FORECAST_URL: {e}"))
    }

    /// Read the Star Map cache's time from `clock` instead of the
    /// system's. For tests, which move the clock rather than sleep.
    #[doc(hidden)]
    #[must_use]
    pub fn with_starmap_clock(
        mut self,
        clock: Arc<dyn Fn() -> std::time::Instant + Send + Sync>,
    ) -> Self {
        let cache = handlers::starmap_cache::StarMapCache::with_clock(clock);
        self.starmap_cache = Arc::new(cache);
        self
    }

    /// Show the Kubernetes deployments and the hosts that entity events
    /// reported on the Star Map, each with its liveness. The daemon passes whether
    /// `KRONIKA_ENTITY_EVENTS` is on; off, the default, leaves the map as
    /// it is without them.
    #[must_use]
    pub fn with_entity_events(mut self, on: bool) -> Self {
        self.entity_events = on;
        self
    }

    /// Hold tier T3 approvals to the limits of the autopilot policy
    /// `policy`. `None` leaves the daemon without one.
    #[must_use]
    pub fn with_autopilot_policy(
        mut self,
        policy: Option<Arc<tumult_autopilot::LoadedPolicy>>,
    ) -> Self {
        self.autopilot_policy = policy;
        self
    }

    /// Refuse every tier T3 approval: the daemon is told to use an autopilot
    /// policy that did not load, so its limits are not known.
    #[must_use]
    pub fn with_broken_autopilot_policy(mut self) -> Self {
        self.autopilot_policy_broken = true;
        self
    }

    /// The operator says that this daemon runs in `environment`, or says
    /// nothing. [`Self::new`] reads it from `TUMULT_ENVIRONMENT`.
    #[must_use]
    pub fn with_own_environment(mut self, environment: Option<String>) -> Self {
        // The run queue judges a run once more when it starts.
        if let Some(runs) = &self.runs {
            runs.runs_in(environment.clone());
        }
        self.own_environment = environment;
        self
    }

    /// Judge the passwords of people by `rules`. Without this call they are
    /// the strict ones.
    #[must_use]
    pub fn with_sign_in_rules(mut self, rules: tumult_auth::SignInRules) -> Self {
        self.sign_in_rules = rules;
        self
    }

    /// What the rule on approvals reads of this daemon.
    pub(crate) fn daemon(&self) -> release::Daemon {
        release::Daemon {
            db_path: Arc::clone(&self.db_path),
            sources: self.server_sources(),
            environment: self.own_environment.clone(),
            broken_policy: self.autopilot_policy_broken,
        }
    }

    /// Read the service and the environment of an alert from these labels.
    #[must_use]
    pub fn with_alert_labels(mut self, labels: AlertLabels) -> Self {
        self.alert_labels = Arc::new(labels);
        self
    }

    /// Point the passive risk scanner at a directory of Kubernetes manifests.
    #[must_use]
    pub fn with_manifests_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.manifests_dir = dir.map(Arc::new);
        self
    }

    /// The manifests directory the risk scanner reads, when configured.
    #[must_use]
    pub fn manifests_dir(&self) -> Option<&PathBuf> {
        self.manifests_dir.as_deref()
    }

    /// Daemon constructor: reports live in `<db dir>/reports`, LLM configured
    /// from `KRONIKA_LLM_*` env vars. The org tree is the score runtime's,
    /// read from `KRONIKA_ORG_FILE`, defaulting to `<db dir>/org.yaml`, at
    /// start and on each reload; a missing file means an empty tree
    /// (everything rolls up under `(unassigned)`), and a refused file keeps
    /// the last valid tree (see [`score::ScoreRuntime::org_tree`]). The autopilot
    /// policy whose limits hold T3 approvals loads from
    /// `KRONIKA_AUTOPILOT_POLICY` (path to a policy TOML); unset or empty
    /// means none, and unreadable or invalid refuses every T3 approval.
    #[must_use]
    pub fn from_env_parts(
        db_path: PathBuf,
        metrics_dir: PathBuf,
        ingest: Option<tumult_ingest::IngestWriter>,
        runs: Option<tumult_ingest::RunQueue>,
        secure_cookies: bool,
    ) -> Self {
        let reports_dir = db_path
            .parent()
            .map_or_else(|| PathBuf::from("reports"), |d| d.join("reports"));
        let score_org_file = org_file_path(&db_path);
        let policy_path = std::env::var_os("KRONIKA_AUTOPILOT_POLICY")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let autopilot_policy = policy_path.as_deref().and_then(load_autopilot_policy);
        let broken_policy = policy_path.is_some() && autopilot_policy.is_none();
        let manifests_dir = std::env::var_os("KRONIKA_MANIFESTS_DIR").map(PathBuf::from);
        let state = Self::new(
            db_path,
            metrics_dir,
            reports_dir,
            Arc::new(tumult_intelligence::llm::OpenAiCompatClient::from_env()),
            // Unused while the score runtime reads an org file.
            tumult_compliance::OrgTree::empty(),
            ingest,
            runs,
            autopilot_policy,
            secure_cookies,
        )
        .with_manifests_dir(manifests_dir.clone())
        .with_alert_labels(AlertLabels::from_env())
        .with_score_runtime(Arc::new(
            score::ScoreRuntime::open(
                score_org_file,
                manifests_dir,
                score::cache_ttl_from_env(),
                sql_util::now_ns(),
            )
            .with_proof_days(score::proof_days_from_env()),
        ));
        if broken_policy {
            return state.with_broken_autopilot_policy();
        }
        state
    }

    /// Directory the report scheduler writes into and `/api/reports` reads.
    #[must_use]
    pub fn reports_dir(&self) -> &PathBuf {
        &self.reports_dir
    }

    /// The ingest handle carrying manual-evidence writes (daemon only).
    #[must_use]
    pub fn ingest_handle(&self) -> Option<&tumult_ingest::IngestWriter> {
        self.ingest.as_ref()
    }

    /// The bounded run queue behind `/api/runs*` (daemon only).
    #[must_use]
    pub fn runs_handle(&self) -> Option<&tumult_ingest::RunQueue> {
        self.runs.as_ref()
    }

    /// The autopilot policy whose limits hold T3 approvals (`None` without
    /// one).
    #[must_use]
    pub fn autopilot_policy(&self) -> Option<Arc<tumult_autopilot::LoadedPolicy>> {
        self.autopilot_policy.clone()
    }

    /// Whether the daemon is told to use an autopilot policy that did not
    /// load. It refuses every T3 approval then.
    #[must_use]
    pub fn autopilot_policy_broken(&self) -> bool {
        self.autopilot_policy_broken
    }

    /// Whether session cookies are marked `Secure` (TLS deployments).
    #[must_use]
    pub fn secure_cookies(&self) -> bool {
        self.secure_cookies
    }
}

/// The autopilot policy in the file `path`, or `None` when it does not load;
/// the failure is logged.
fn load_autopilot_policy(path: &std::path::Path) -> Option<Arc<tumult_autopilot::LoadedPolicy>> {
    let loaded = std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|text| tumult_autopilot::LoadedPolicy::parse(&text).map_err(|e| e.to_string()));
    match loaded {
        Ok(policy) => Some(Arc::new(policy)),
        Err(e) => {
            tracing::error!(path = %path.display(), error = %e, "autopilot policy failed to load; T3 approvals are refused");
            None
        }
    }
}

/// Where the org file (org tree, function register, score parameters)
/// is read from: `KRONIKA_ORG_FILE`, else `<db dir>/org.yaml`.
#[must_use]
pub fn org_file_path(db_path: &std::path::Path) -> Option<PathBuf> {
    std::env::var_os("KRONIKA_ORG_FILE")
        .map(PathBuf::from)
        .or_else(|| db_path.parent().map(|d| d.join("org.yaml")))
}

/// Build the API router. Merge into the daemon's HTTP server.
pub fn router(state: ApiState) -> Router {
    // The routes sit behind the auth layer, the ones that no route takes
    // too, so a caller without a token learns nothing about which paths
    // exist.
    routes()
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::auth_middleware,
        ))
        .with_state(state)
}

/// Every route of the API, without the check of who asks.
fn routes() -> Router<ApiState> {
    let routes = Router::new()
        .route("/api/overview", get(overview))
        .route("/api/timeseries", get(timeseries))
        .route("/api/experiments", get(experiments))
        .route("/api/experiments/windows", get(experiment_windows))
        .route("/api/experiments/{id}", get(experiment_detail))
        .route("/api/dimensions", get(dimensions))
        .route("/api/metrics", get(list_metrics))
        .route("/api/logs", get(logs))
        .route("/api/logs/volume", get(logs_volume))
        .route("/api/entities", get(entities).delete(purge_entities))
        .route("/api/entities/{key}/history", get(entity_history))
        .route("/api/traces", get(traces))
        .route("/api/traces/durations", get(trace_durations))
        .route("/api/traces/{id}", get(trace_detail))
        .route("/api/metrics/catalog", get(metrics_catalog))
        .route("/api/metrics/query", get(metrics_query))
        .route("/api/metrics/services", get(forecast::services))
        .route(
            "/api/topology",
            get(topology)
                .post(handlers::topology::import)
                .layer(DefaultBodyLimit::max(
                    tumult_graph::topology::MAX_TOPOLOGY_BYTES,
                )),
        )
        .route("/api/topology/suggest", get(handlers::topology::suggest))
        .route("/api/topology/sources", get(handlers::topology::sources))
        .route(
            "/api/topology/sources/{source}",
            delete(handlers::topology::remove),
        )
        .route("/api/slo/suggest", get(handlers::slo::suggest))
        .route(
            "/api/slos",
            get(handlers::slos::list).post(handlers::slos::save),
        )
        .route("/api/slo/check", post(handlers::slos::check))
        .route("/api/slos/{id}", get(handlers::slos::detail))
        .route("/api/slos/{id}/runs", get(handlers::slo_runs::runs))
        .route("/api/slos/{id}/activate", post(handlers::slos::activate))
        .route("/api/slos/{id}/retire", post(handlers::slos::retire))
        .route("/api/starmap", get(handlers::starmap::starmap))
        .route(
            "/api/starmap/dependants",
            get(handlers::starmap_dependants::of_targets),
        )
        .route("/api/ask", post(ask::ask))
        .route("/api/scores/tree", get(scores_tree))
        .route("/api/org", post(handlers::org::load))
        .route("/api/gate/{target}", get(handlers::gate::gate))
        .route("/api/risks", get(handlers::risks::risks))
        .route("/api/risks/{id}/suppress", post(handlers::risks::suppress))
        .route(
            "/api/risks/{id}/recommend",
            post(handlers::recommend::recommend),
        )
        .route("/api/posture", get(handlers::risks::posture))
        .route("/api/coverage/layers", get(handlers::layers::coverage))
        .route("/api/dr", get(handlers::dr::view))
        .route(
            "/api/changes",
            get(handlers::changes::list).post(handlers::changes::record),
        )
        .route("/api/alerts", get(handlers::alerts::list))
        .route("/api/connectors", get(handlers::connectors::list))
        .route("/api/odd-behaviour", get(odd::behaviour))
        .route("/api/alerts/expected", get(odd::expected::expected))
        .route(
            "/api/alerts/alertmanager",
            post(handlers::alerts::receive)
                .layer(DefaultBodyLimit::max(handlers::alerts::MESSAGE_MAX_BYTES)),
        )
        .route(
            "/api/alerts/suggestions",
            get(handlers::alerts::suggestions::list),
        )
        .route(
            "/api/alerts/suggestions/{id}/put-away",
            post(handlers::alerts::suggestions::put_away),
        )
        .route("/api/forecast", get(forecast::forecast))
        .route("/api/forecast/runs", get(forecast::forecast_runs))
        .route("/api/runs/{id}/impact", get(forecast::run_impact))
        .route(
            "/api/otel/conformance",
            get(handlers::conformance::conformance),
        )
        .route("/api/perf", get(handlers::perf::targets))
        .route("/api/dora", get(handlers::dora::dora))
        .route("/api/dora/{article}", get(handlers::dora::article))
        .route("/api/maturity", get(handlers::dora::maturity))
        .route("/api/roi/b_06.01.csv", get(handlers::roi::b_06_01))
        .route(
            "/api/roi/imports",
            get(handlers::roi::imports)
                .post(handlers::roi::import)
                .layer(DefaultBodyLimit::max(handlers::roi::IMPORT_MAX_BYTES)),
        )
        .route("/api/roi/imports/{id}", delete(handlers::roi::remove))
        .route(
            "/api/roi/reconciliation",
            get(handlers::roi::reconciliation),
        )
        .route(
            "/api/dora/export/catalog",
            get(handlers::dora::export_catalog),
        )
        .route("/api/dora/export/oscal", get(handlers::dora::export_oscal))
        .route(
            "/api/dora/export/results",
            get(handlers::dora::export_results),
        )
        .route("/api/dora/export/roi", get(handlers::roi::b_06_01))
        .route(
            "/api/incidents/import",
            post(handlers::incidents::import)
                .layer(DefaultBodyLimit::max(handlers::incidents::IMPORT_MAX_BYTES)),
        )
        .route("/api/incidents", get(handlers::incidents::list))
        .route(
            "/api/incidents/{lei}/{reference}",
            get(handlers::incidents::detail),
        )
        .route(
            "/api/incidents/{lei}/{reference}/links",
            post(handlers::incidents::add_link).delete(handlers::incidents::remove_link),
        )
        .route(
            "/api/incidents/{lei}/{reference}/causes",
            get(handlers::incidents::causes::list)
                .post(handlers::incidents::causes::confirm)
                .delete(handlers::incidents::causes::withdraw),
        )
        .route(
            "/api/incidents/{lei}/{reference}/causes/read",
            post(handlers::incidents::causes::read).layer(DefaultBodyLimit::max(
                handlers::incidents::causes::READ_MAX_BYTES,
            )),
        )
        .route("/api/perf/{target}", get(handlers::perf::perf))
        .route("/api/perf/{target}/version", get(handlers::perf::version))
        .route("/api/perf/{target}/verdicts", post(handlers::perf::store))
        .route(
            "/api/manual/experiments",
            get(manual::list).post(manual::create),
        )
        .route(
            "/api/manual/experiments/{id}",
            get(manual::detail).put(manual::update),
        )
        .route("/api/manual/experiments/{id}/submit", post(manual::submit))
        .route("/api/manual/experiments/{id}/verify", post(manual::verify))
        .route("/api/manual/experiments/{id}/reject", post(manual::reject))
        .route(
            "/api/manual/experiments/{id}/audit/verify",
            get(manual::audit_verify),
        )
        .route(
            "/api/manual/experiments/{id}/attachments",
            post(manual::attach),
        )
        .route(
            "/api/manual/experiments/{id}/attachments/{attachment_id}/file",
            get(manual_files::download),
        )
        .route("/api/manual/import", post(manual::import))
        .route(
            "/api/manual/plans",
            get(manual_plans::list).post(manual_plans::create),
        )
        .route(
            "/api/manual/plans/{id}",
            get(manual_plans::detail).patch(manual_plans::edit),
        )
        .route("/api/manual/plans/{id}/cancel", post(manual_plans::cancel))
        .route(
            "/api/manual/plans/{id}/audit/verify",
            get(manual_plans::audit_verify),
        )
        .route("/api/import/journal", post(import::import_journal))
        .route("/api/import/gameday", post(gamedays::import))
        .route("/api/authoring/catalog", get(authoring::catalog))
        .route("/api/authoring/scaffold", post(authoring::scaffold))
        .route("/api/backlog", get(backlog::backlog))
        .route("/api/candidates", get(drafts::candidates))
        .route("/api/candidates/{id}", get(drafts::candidate))
        .route("/api/drafts", post(drafts::create))
        .route("/api/drafts/{id}", get(drafts::detail))
        .route("/api/registry", get(runs::registry_list))
        .route("/api/registry/{id}", get(runs::registry_detail))
        .route("/api/runs/validate", post(runs::validate))
        .route("/api/runs/dry-run", post(runs::dry_run))
        .route("/api/runs", get(runs::list).post(runs::create))
        .route("/api/runs/stop-all", post(runs::stop_all))
        .route(
            "/api/schedules",
            get(schedules::list).post(schedules::create),
        )
        .route("/api/schedules/{id}/enable", post(schedules::set_enabled))
        .route("/api/schedules/{id}/delete", post(schedules::delete))
        .route("/api/bindings", get(bindings::list).post(bindings::create))
        .route("/api/bindings/{id}/delete", post(bindings::delete))
        .route("/api/events", get(events::list))
        .route("/api/gamedays", get(gamedays::list))
        .route("/api/gamedays/validate", post(gamedays::validate))
        .route("/api/gamedays/board", get(gamedays::board))
        .route("/api/gamedays/{id}", get(gamedays::detail))
        .route("/api/gamedays/{id}/scoreboard", get(gamedays::scoreboard))
        .route("/api/gamedays/{id}/runs", post(gamedays::start_campaign))
        .route("/api/webhooks", get(webhooks::list).post(webhooks::create))
        .route("/api/webhooks/{id}/enable", post(webhooks::set_enabled))
        .route("/api/webhooks/{id}/delete", post(webhooks::delete))
        .route("/api/runs/{id}", get(runs::detail))
        .route("/api/runs/{id}/audit/verify", get(runs::audit_verify))
        .route("/api/runs/{id}/stop", post(runs::stop))
        .route("/api/runs/{id}/retry-rollback", post(runs::retry_rollback))
        .route("/api/approvals", get(approvals::queue))
        .route("/api/runs/{id}/approve", post(approvals::approve))
        .route("/api/runs/{id}/reject", post(approvals::reject))
        .route("/api/runs/{id}/break-glass", post(approvals::break_glass))
        .route("/api/lake/status", get(lake::status))
        .route("/api/lake/export", post(lake::export_now))
        .route("/api/reports", get(list_reports))
        .route("/api/reports/generate", post(generate_report))
        .route("/api/reports/v2", get(list_reports_v2))
        .route("/api/reports/v2/generate", post(generate_report_v2))
        .route("/api/reports/v2/{id}/pdf", get(get_report_v2_pdf))
        .route("/api/reports/v2/{id}/html", get(get_report_v2_html))
        .route("/api/scores", get(scores))
        .route("/api/reports/{name}", get(get_report))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/change-password", post(auth::change_password))
        .route("/api/me", get(auth::me))
        .route("/api/users", get(auth::list_users).post(auth::create_user))
        .route("/api/users/{id}/role", post(auth::set_role))
        .route("/api/users/{id}/password", post(auth::reset_password))
        .route("/api/users/{id}/disable", post(auth::set_disabled))
        .route("/api/users/{id}/scopes", post(auth::set_scopes))
        .route(
            "/api/tokens",
            get(auth::list_tokens).post(auth::create_token),
        )
        .route("/api/tokens/mine", get(auth::my_tokens))
        .route("/api/tokens/{id}/revoke", post(auth::revoke_token))
        .route("/api/mcp/principal", get(auth::mcp_principal));
    // A path or a method that no route takes, and a request that an
    // extractor refuses, are answered in the JSON error shape too.
    error::with_unrouted(routes)
        .method_not_allowed_fallback(error::method_not_allowed)
        .layer(axum::middleware::from_fn(error::json_refusals))
}
