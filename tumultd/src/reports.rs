use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use sha2::{Digest, Sha256};
use tumult_compliance::builders::{
    build_dr_exercise, build_dr_test, build_testing_year, DrTestRequest, House, TestingYearRequest,
};
use tumult_compliance::dora::model::{end_of_day, parse_day, DAY_NS};
use tumult_compliance::dora::year::Year;
use tumult_compliance::html::fmt_datetime;
use tumult_compliance::ReportDoc;
use tumult_ingest::Config;
use tumult_lake::Store;
use tumult_otel::logging::err;

#[allow(clippy::print_stdout)] // the rendered report is this subcommand's output, not a log event
pub(crate) fn report(metric: String, out: Option<PathBuf>) -> Result<()> {
    let config = Config::from_env().map_err(anyhow::Error::msg)?;
    match render_metric_report(&config.db_path, &config.metrics_dir, &metric)? {
        ReportLookup::Html(html) => match out {
            Some(path) => {
                std::fs::write(&path, &html)
                    .with_context(|| format!("write report to {}", path.display()))?;
                tracing::info!(
                    name: "report.file.written",
                    { file.path = %path.display() },
                    "report written"
                );
            }
            None => print!("{html}"),
        },
        ReportLookup::UnknownMetric(msg) => anyhow::bail!(msg),
    }
    Ok(())
}

/// A DR report of the lake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum DrTemplate {
    /// The DR tests of one target over a period (R4).
    DrTest,
    /// One manual DR exercise (R5).
    DrExercise,
    /// The testing year of one critical or important function (R6).
    TestingYear,
}

/// The file a DR report is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum DrFormat {
    Pdf,
    Html,
}

/// What `tumultd report --template` reads. The house parameters come from
/// the org file the daemon reads (`KRONIKA_ORG_FILE`, else `org.yaml`
/// next to the lake).
#[derive(Debug, clap::Args)]
pub(crate) struct DrReport {
    /// Write a DR report of the lake instead of a metric report:
    /// `dr-test` (the DR tests of --target), `dr-exercise` (the manual
    /// record --record) or `testing-year` (the year --year of the
    /// function --function).
    #[arg(long, value_enum)]
    template: Option<DrTemplate>,
    /// The target system of a DR test report.
    #[arg(long, required_if_eq("template", "dr-test"))]
    target: Option<String>,
    /// The id of the manual record of a DR exercise report.
    #[arg(long, required_if_eq("template", "dr-exercise"))]
    record: Option<String>,
    /// The id of the critical or important function of a testing year
    /// report.
    #[arg(long, required_if_eq("template", "testing-year"))]
    function: Option<String>,
    /// The calendar year of a testing year report, as 2026, in UTC
    /// (default: this year).
    #[arg(long, requires = "function")]
    year: Option<String>,
    /// Read this environment only.
    #[arg(long, requires = "template")]
    environment: Option<String>,
    /// The first day of the period of a DR test report, as YYYY-MM-DD
    /// (default: 365 days before --to).
    #[arg(long, requires = "target")]
    from: Option<String>,
    /// The last day of the period of a DR test report, as YYYY-MM-DD
    /// (default: now).
    #[arg(long, requires = "target")]
    to: Option<String>,
    /// The file format of a DR report.
    #[arg(long, value_enum, default_value_t = DrFormat::Pdf)]
    format: DrFormat,
}

/// The days of the period of a DR test report when `--from` is not given,
/// as `GET /api/dr` reads it.
const DR_PERIOD_DAYS: i64 = 365;

/// The period of a DR test report: from the start of the day `from` to the
/// end of the day `to`, both in. By default it ends `now_ns` and starts
/// [`DR_PERIOD_DAYS`] before its end.
fn dr_period(from: Option<&str>, to: Option<&str>, now_ns: i64) -> Result<(i64, i64)> {
    let day = |text: &str| {
        parse_day(text).with_context(|| format!("{text:?} is not a day: write it as YYYY-MM-DD"))
    };
    let to_ns = match to {
        Some(text) => end_of_day(day(text)?),
        None => now_ns,
    };
    let from_ns = match from {
        Some(text) => day(text)? * DAY_NS,
        None => to_ns.saturating_sub(DR_PERIOD_DAYS * DAY_NS),
    };
    if from_ns > to_ns {
        anyhow::bail!("--from must not be later than --to");
    }
    Ok((from_ns, to_ns))
}

/// The DR report `args` asks for, of the lake at `db_path`, as of `now_ns`.
fn build_dr_report(args: &DrReport, db_path: &Path, now_ns: i64) -> Result<ReportDoc> {
    let template = args.template.context("a DR report needs --template")?;
    let runtime = tumult_api::score::ScoreRuntime::open(
        tumult_api::org_file_path(db_path),
        None,
        std::time::Duration::ZERO,
        now_ns,
    );
    let params = runtime.params();
    let house = House::of(&params);
    let envs: Vec<String> = args.environment.iter().cloned().collect();
    let store = Store::at(db_path);
    let reader = store.read_only().context("open store read-only")?;
    match template {
        DrTemplate::DrTest => {
            let target = args.target.as_deref().context("dr-test needs --target")?;
            let (from_ns, to_ns) = dr_period(args.from.as_deref(), args.to.as_deref(), now_ns)?;
            let request = DrTestRequest {
                target,
                from_ns,
                to_ns,
            };
            build_dr_test(&reader, &house, &request, now_ns, &envs)
                .map_err(anyhow::Error::msg)?
                .with_context(|| {
                    format!("unknown target {target:?}: no run, manual record or plan names it")
                })
        }
        DrTemplate::DrExercise => {
            let record = args
                .record
                .as_deref()
                .context("dr-exercise needs --record")?;
            build_dr_exercise(&reader, &house, record, now_ns, &envs)
                .map_err(anyhow::Error::msg)?
                .with_context(|| {
                    format!("no submitted or verified DR exercise {record:?} in the lake")
                })
        }
        DrTemplate::TestingYear => {
            let function = args
                .function
                .as_deref()
                .context("testing-year needs --function")?;
            let year = match args.year.as_deref() {
                Some(text) => Year::parse(text, now_ns)?,
                None => Year::containing(now_ns),
            };
            let request = TestingYearRequest { function, year };
            build_testing_year(&reader, &house, &request, now_ns, &envs)
                .map_err(anyhow::Error::msg)?
                .with_context(|| {
                    format!("no critical or important function {function:?} in the register")
                })
        }
    }
}

/// Write the DR report `args` asks for to `out`, then print its document
/// id, the SHA-256 of the file and the time it was built. Opens the store
/// read-only, as the metric report does, so it works beside a running
/// daemon.
///
/// # Errors
/// Returns an error when the store cannot be read, the record is not
/// there, the report does not render or the file cannot be written.
#[allow(clippy::print_stdout)] // the id, the hash and the time are this subcommand's output, not log events
pub(crate) fn dr_report(args: &DrReport, out: &Path) -> Result<()> {
    let config = Config::from_env().map_err(anyhow::Error::msg)?;
    let doc = build_dr_report(args, &config.db_path, crate::score_jobs::now_ns())?;
    let bytes = match args.format {
        DrFormat::Pdf => tumult_compliance::typst_pdf::render_pdf(&doc)?,
        DrFormat::Html => tumult_compliance::html::render(&doc).into_bytes(),
    };
    std::fs::write(out, &bytes).with_context(|| format!("write report to {}", out.display()))?;
    let sha256: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    tracing::info!(
        name: "report.file.written",
        { file.path = %out.display(), report.id = %doc.meta.doc_id },
        "report written"
    );
    println!("Report {} written to {}", doc.meta.doc_id, out.display());
    println!("SHA-256: {sha256}");
    println!("Generated: {}", fmt_datetime(doc.meta.generated_at_ns));
    Ok(())
}

/// Outcome of looking up and rendering one metric report.
enum ReportLookup {
    Html(String),
    UnknownMetric(String),
}

/// Load metric definitions, find `metric`, and render its HTML report against
/// the store at `db_path` (opened read-only). Shared by the `report`
/// subcommand and the live `GET /report` endpoint.
fn render_metric_report(
    db_path: &std::path::Path,
    metrics_dir: &std::path::Path,
    metric: &str,
) -> Result<ReportLookup> {
    let defs = tumult_metrics::load_dir(metrics_dir)
        .with_context(|| format!("load metrics from {}", metrics_dir.display()))?;
    let Some(def) = defs.iter().find(|d| d.name == metric) else {
        return Ok(ReportLookup::UnknownMetric(format!(
            "metric {metric:?} not found; available: {}",
            defs.iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
    };

    // A read-only open works beside a running daemon: only a writer takes
    // the lake lock. Inside the daemon process (the /report endpoint) the
    // read-only connection shares the in-process instance and coexists
    // with the ingest writer.
    let store = Store::at(db_path);
    let reader = store.read_only().context("open store read-only")?;
    let report = tumult_report::build_report(
        &reader,
        std::slice::from_ref(def),
        &format!("Tumult — {metric}"),
        None,
    )?;
    Ok(ReportLookup::Html(tumult_report::render_html(&report)))
}

/// State for the live report endpoint: where the store and metric
/// definitions live.
#[derive(Clone)]
pub(crate) struct ReportState {
    pub(crate) db_path: PathBuf,
    pub(crate) metrics_dir: PathBuf,
}

/// `GET /report?metric=<name>` — render a metric report from the live store
/// while the daemon is running (used by the docker demo's report step).
pub(crate) fn report_router(state: ReportState) -> Router {
    Router::new()
        .route("/report", get(report_handler))
        .with_state(state)
}

async fn report_handler(
    State(state): State<ReportState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(metric) = params.get("metric").cloned() else {
        return (StatusCode::BAD_REQUEST, "missing query parameter: metric").into_response();
    };
    let result = tokio::task::spawn_blocking(move || {
        render_metric_report(&state.db_path, &state.metrics_dir, &metric)
    })
    .await;
    match result {
        Ok(Ok(ReportLookup::Html(html))) => Html(html).into_response(),
        Ok(Ok(ReportLookup::UnknownMetric(msg))) => (StatusCode::NOT_FOUND, msg).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("report task failed: {e}"),
        )
            .into_response(),
    }
}

// ---------------------------------------------------------------------------
// Automatic reporting (KRONIKA_REPORT_INTERVAL)

/// Parse an interval value (`45s`, `30m`, `1h`, `1d`, …).
pub(crate) fn parse_interval(raw: &str) -> Option<std::time::Duration> {
    let (num, unit) = raw.split_at(raw.len().checked_sub(1)?);
    let n: u64 = num.trim().parse().ok()?;
    if n == 0 {
        return None;
    }
    let secs = match unit {
        "s" => n,
        "m" => n.checked_mul(60)?,
        "h" => n.checked_mul(3_600)?,
        "d" => n.checked_mul(86_400)?,
        _ => return None,
    };
    Some(std::time::Duration::from_secs(secs))
}

/// `None` when the env var is unset, empty, `0` or `off`; invalid values are
/// warned about and treated as off.
pub(crate) fn report_interval_from_env() -> Option<std::time::Duration> {
    let raw = std::env::var("KRONIKA_REPORT_INTERVAL").ok()?;
    let raw = raw.trim();
    if raw.is_empty() || raw == "0" || raw.eq_ignore_ascii_case("off") {
        return None;
    }
    match parse_interval(raw) {
        Some(d) => {
            tracing::info!(
                name: "report.schedule.enabled",
                { interval_s = d.as_secs() },
                "automatic reporting enabled"
            );
            Some(d)
        }
        None => {
            tracing::warn!(
                name: "report.interval.invalid",
                { config.key = "KRONIKA_REPORT_INTERVAL", config.value = raw },
                "invalid KRONIKA_REPORT_INTERVAL (want e.g. 30m or 1h); automatic reporting disabled"
            );
            None
        }
    }
}

/// Render one digest for the trailing `interval` window and write it to
/// `reports_dir/report_<epoch>.html`. When the LLM is reachable, a grounded
/// narrative section is prepended (see `tumult_report::narrative`).
async fn write_digest(
    db_path: &std::path::Path,
    metrics_dir: &std::path::Path,
    reports_dir: &std::path::Path,
    interval: std::time::Duration,
    llm: std::sync::Arc<dyn tumult_intelligence::llm::Llm>,
) -> Result<PathBuf> {
    let (db, mdir) = (db_path.to_path_buf(), metrics_dir.to_path_buf());
    let report = tokio::task::spawn_blocking(move || -> Result<tumult_report::Report> {
        let defs = tumult_metrics::load_dir(&mdir)
            .with_context(|| format!("load metrics from {}", mdir.display()))?;
        let store = Store::at(&db);
        let reader = store.read_only().context("open store read-only")?;
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let from_ns = (now_s - interval.as_secs()) as i64 * 1_000_000_000;
        let to_ns = now_s as i64 * 1_000_000_000;
        Ok(tumult_report::build_report(
            &reader,
            &defs,
            &tumult_report::digest_title(interval),
            Some((from_ns, to_ns)),
        )?)
    })
    .await??;
    // Best-effort LLM narrative: unreachable LLM, timeout or a reply with no
    // grounded sentences leaves the digest unchanged.
    let report =
        tumult_report::narrative::narrate(&llm, report, std::time::Duration::from_secs(30)).await;
    let now_s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    std::fs::create_dir_all(reports_dir)?;
    let path = reports_dir.join(format!("report_{now_s}.html"));
    std::fs::write(&path, tumult_report::render_html(&report))
        .with_context(|| format!("write digest to {}", path.display()))?;
    Ok(path)
}

/// Spawn the report scheduler: one digest per interval, written into
/// `<db dir>/reports/` where `/api/reports` picks it up. Failures are logged
/// and the schedule continues.
pub(crate) fn spawn_report_scheduler(
    db_path: PathBuf,
    metrics_dir: PathBuf,
    reports_dir: PathBuf,
    interval: std::time::Duration,
    llm: std::sync::Arc<dyn tumult_intelligence::llm::Llm>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        // Skip the immediate first tick: produce the first digest after one
        // full interval, once ingest has had time to land data.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let (db, mdir, rdir, llm) = (
                db_path.clone(),
                metrics_dir.clone(),
                reports_dir.clone(),
                llm.clone(),
            );
            match write_digest(&db, &mdir, &rdir, interval, llm).await {
                Ok(path) => {
                    tracing::info!(
                        name: "report.digest.written",
                        { file.path = %path.display() },
                        "scheduled digest written"
                    )
                }
                Err(e) => tracing::warn!(
                    name: "report.digest.failed",
                    { error.message = %err(&e) },
                    "scheduled digest failed"
                ),
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tumult_test_utils::EnvGuard;

    use super::*;

    /// One metric definition over the `spans` table, mirroring
    /// `metrics/experiment_count.yaml`.
    const METRIC_YAML: &str = r#"
name: experiment_count
description: Count of experiment runs in the window, per experiment.
source_table: spans
time_col: ts_ns
measure:
  type: count
dimensions: [experiment_name]
condition: { column: span_name, equals: "resilience.experiment" }
"#;

    /// An initialised (empty) store and a metrics dir with one definition,
    /// both inside one tempdir.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lake.duckdb");
        Store::open(&db_path).unwrap();
        let metrics_dir = dir.path().join("metrics");
        std::fs::create_dir_all(&metrics_dir).unwrap();
        std::fs::write(metrics_dir.join("experiment_count.yaml"), METRIC_YAML).unwrap();
        (dir, db_path, metrics_dir)
    }

    async fn body_string(resp: Response) -> String {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    // -- parse_interval ------------------------------------------------------

    #[test]
    fn parse_interval_accepts_every_unit() {
        assert_eq!(parse_interval("45s"), Some(Duration::from_secs(45)));
        assert_eq!(parse_interval("30m"), Some(Duration::from_secs(30 * 60)));
        assert_eq!(parse_interval("1h"), Some(Duration::from_secs(3_600)));
        assert_eq!(parse_interval("2d"), Some(Duration::from_secs(2 * 86_400)));
        // Whitespace around the number is tolerated.
        assert_eq!(parse_interval(" 10m"), Some(Duration::from_secs(600)));
    }

    #[test]
    fn parse_interval_rejects_zero_garbage_and_overflow() {
        assert_eq!(parse_interval(""), None);
        assert_eq!(parse_interval("s"), None);
        assert_eq!(parse_interval("0s"), None);
        assert_eq!(parse_interval("0h"), None);
        assert_eq!(parse_interval("10x"), None);
        assert_eq!(parse_interval("abc"), None);
        assert_eq!(parse_interval("-5m"), None);
        // Seconds pass through unscaled; scaling u64::MAX must not wrap.
        assert_eq!(
            parse_interval(&format!("{}s", u64::MAX)),
            Some(Duration::from_secs(u64::MAX))
        );
        assert_eq!(parse_interval(&format!("{}m", u64::MAX)), None);
        assert_eq!(parse_interval(&format!("{}h", u64::MAX)), None);
        assert_eq!(parse_interval(&format!("{}d", u64::MAX)), None);
    }

    // -- report_interval_from_env --------------------------------------------

    #[test]
    fn report_interval_from_env_off_unless_set_to_a_valid_interval() {
        let mut env = EnvGuard::lock();
        env.remove("KRONIKA_REPORT_INTERVAL");
        assert_eq!(report_interval_from_env(), None);
        for off in ["", "0", "off", "OFF", "Off"] {
            env.set("KRONIKA_REPORT_INTERVAL", off);
            assert_eq!(report_interval_from_env(), None, "{off:?} must disable");
        }
        env.set("KRONIKA_REPORT_INTERVAL", "30m");
        assert_eq!(report_interval_from_env(), Some(Duration::from_secs(1_800)));
        // Invalid values disable reporting rather than guessing.
        env.set("KRONIKA_REPORT_INTERVAL", "bogus");
        assert_eq!(report_interval_from_env(), None);
    }

    // -- render_metric_report -------------------------------------------------

    #[test]
    fn render_metric_report_unknown_metric_lists_available_names() {
        let (_dir, db, mdir) = fixture();
        match render_metric_report(&db, &mdir, "nope").unwrap() {
            ReportLookup::UnknownMetric(msg) => {
                assert!(msg.contains("\"nope\" not found"), "{msg}");
                assert!(msg.contains("experiment_count"), "{msg}");
            }
            ReportLookup::Html(_) => panic!("expected UnknownMetric for an unknown name"),
        }
    }

    #[test]
    fn render_metric_report_renders_html_for_a_known_metric() {
        let (_dir, db, mdir) = fixture();
        match render_metric_report(&db, &mdir, "experiment_count").unwrap() {
            ReportLookup::Html(html) => {
                assert!(html.contains("Tumult — experiment_count"), "title missing");
                assert!(html.contains("kpi"), "headline section missing");
            }
            ReportLookup::UnknownMetric(msg) => panic!("unexpected unknown metric: {msg}"),
        }
    }

    #[test]
    fn render_metric_report_fails_when_the_metrics_dir_is_unreadable() {
        let (_dir, db, _mdir) = fixture();
        let result = render_metric_report(
            &db,
            std::path::Path::new("/nonexistent/metrics"),
            "experiment_count",
        );
        let Err(err) = result else {
            panic!("an unreadable metrics dir must fail");
        };
        assert!(format!("{err:#}").contains("load metrics"), "{err:#}");
    }

    // -- report_handler --------------------------------------------------------

    /// Minimal HTTP/1.0 GET against a loopback server, with an optional
    /// bearer token; returns the raw response (status line, headers, body).
    async fn http_get(port: u16, path: &str, bearer: Option<&str>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let auth = bearer.map_or_else(String::new, |t| format!("Authorization: Bearer {t}\r\n"));
        stream
            .write_all(format!("GET {path} HTTP/1.0\r\nHost: localhost\r\n{auth}\r\n").as_bytes())
            .await
            .unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).into_owned()
    }

    /// The live endpoint rides the API's auth middleware: once the store has
    /// a real user, an unauthenticated request is a 401 and a viewer token
    /// passes (zero users keeps the open-auth behaviour).
    #[tokio::test]
    async fn report_endpoint_requires_auth_once_users_exist() {
        let (dir, db_path, metrics_dir) = fixture();
        let store = Store::open(&db_path).unwrap();
        let writer = store.writer().unwrap();
        writer
            .create_user(&tumult_lake::UserRow {
                id: "u-rep".into(),
                username: "rep".into(),
                password_hash: tumult_auth::hash_password("rep-password").unwrap(),
                role: "viewer".into(),
                must_change: false,
                disabled: false,
                created_at_ns: 1,
            })
            .unwrap();
        let token = tumult_auth::new_token();
        writer
            .create_token(&tumult_lake::TokenRow {
                id: "t-rep".into(),
                user_id: "u-rep".into(),
                name: "rep".into(),
                token_hash: tumult_auth::sha256_hex(&token),
                created_at_ns: 1,
                last_used_at_ns: None,
                revoked: false,
                expires_at_ns: None,
                kind: tumult_lake::TOKEN_FOR_API.into(),
                environment: None,
            })
            .unwrap();

        let api_state = tumult_api::ApiState::new(
            db_path.clone(),
            metrics_dir.clone(),
            dir.path().join("reports"),
            Arc::new(OfflineLlm),
            tumult_compliance::OrgTree::empty(),
            None,
            None,
            None,
            false,
        );
        let app = report_router(ReportState {
            db_path,
            metrics_dir,
        })
        .layer(axum::middleware::from_fn_with_state(
            api_state,
            tumult_api::auth::auth_middleware,
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let resp = http_get(port, "/report?metric=experiment_count", None).await;
        assert!(resp.contains(" 401 "), "{resp}");
        let resp = http_get(port, "/report?metric=experiment_count", Some(&token)).await;
        assert!(resp.contains(" 200 OK"), "{resp}");
        assert!(resp.contains("Tumult — experiment_count"), "{resp}");

        writer
            .set_user_env_scopes("u-rep", &["staging".into()])
            .unwrap();
        let resp = http_get(port, "/report?metric=experiment_count", Some(&token)).await;
        assert!(
            resp.contains(" 403 "),
            "scoped viewer must not read global report: {resp}"
        );
        assert!(!resp.contains("Tumult — experiment_count"));
    }

    #[tokio::test]
    async fn report_handler_rejects_a_missing_metric_parameter() {
        let (_dir, db_path, metrics_dir) = fixture();
        let resp = report_handler(
            State(ReportState {
                db_path,
                metrics_dir,
            }),
            Query(HashMap::new()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert!(body_string(resp).await.contains("missing query parameter"));
    }

    #[tokio::test]
    async fn report_handler_unknown_metric_is_not_found() {
        let (_dir, db_path, metrics_dir) = fixture();
        let params = HashMap::from([("metric".to_string(), "nope".to_string())]);
        let resp = report_handler(
            State(ReportState {
                db_path,
                metrics_dir,
            }),
            Query(params),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert!(body_string(resp).await.contains("not found"));
    }

    #[tokio::test]
    async fn report_handler_serves_html_for_a_known_metric() {
        let (_dir, db_path, metrics_dir) = fixture();
        let params = HashMap::from([("metric".to_string(), "experiment_count".to_string())]);
        let resp = report_handler(
            State(ReportState {
                db_path,
                metrics_dir,
            }),
            Query(params),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let content_type = resp
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(content_type.starts_with("text/html"), "{content_type}");
        assert!(body_string(resp)
            .await
            .contains("Tumult — experiment_count"));
    }

    // -- dr_period ---------------------------------------------------------------

    #[test]
    fn a_dr_period_is_from_the_start_of_its_first_day_to_the_end_of_its_last() {
        let day = parse_day("2026-01-01").unwrap();
        let now = (day + 40) * DAY_NS + 5;

        assert_eq!(
            dr_period(Some("2026-01-01"), Some("2026-01-31"), now).unwrap(),
            (day * DAY_NS, end_of_day(day + 30))
        );
        assert_eq!(
            dr_period(None, None, now).unwrap(),
            (now - 365 * DAY_NS, now),
            "by default the 365 days up to now"
        );
        assert_eq!(
            dr_period(None, Some("2026-01-31"), now).unwrap(),
            (end_of_day(day + 30) - 365 * DAY_NS, end_of_day(day + 30))
        );
        // A period of one instant is a period.
        assert_eq!(
            dr_period(Some("2026-01-01"), None, day * DAY_NS).unwrap(),
            (day * DAY_NS, day * DAY_NS)
        );
    }

    #[test]
    fn a_dr_period_that_ends_before_it_starts_or_names_no_day_is_refused() {
        let now = 20_000 * DAY_NS;
        let err = dr_period(Some("2026-02-01"), Some("2026-01-31"), now).unwrap_err();
        assert_eq!(err.to_string(), "--from must not be later than --to");
        let err = dr_period(Some("2026-02-30"), None, now).unwrap_err();
        assert_eq!(
            err.to_string(),
            "\"2026-02-30\" is not a day: write it as YYYY-MM-DD"
        );
    }

    // -- report subcommand -----------------------------------------------------

    #[test]
    fn report_subcommand_writes_out_file_and_rejects_unknown_metrics() {
        let mut env = EnvGuard::lock();
        let (dir, db_path, metrics_dir) = fixture();
        env.set("TUMULT_LAKE_PATH", &db_path)
            .set("KRONIKA_METRICS_DIR", &metrics_dir);

        let out = dir.path().join("report.html");
        report("experiment_count".to_string(), Some(out.clone())).unwrap();
        let html = std::fs::read_to_string(&out).unwrap();
        assert!(html.contains("Tumult — experiment_count"));

        // Without --out the report goes to stdout; it must still succeed.
        report("experiment_count".to_string(), None).unwrap();

        let err = report("nope".to_string(), None).unwrap_err();
        assert!(format!("{err:#}").contains("not found"), "{err:#}");
    }

    // -- scheduled digests -----------------------------------------------------

    /// An LLM that is never reachable: the digest must fall back to the
    /// deterministic report rather than fail.
    struct OfflineLlm;

    #[async_trait::async_trait]
    impl tumult_intelligence::llm::Llm for OfflineLlm {
        async fn chat(
            &self,
            _messages: &[tumult_intelligence::llm::Message],
        ) -> std::result::Result<String, tumult_intelligence::llm::AiError> {
            Err(tumult_intelligence::llm::AiError::EmptyResponse)
        }
    }

    #[tokio::test]
    async fn write_digest_writes_the_report_when_the_llm_is_unreachable() {
        let (dir, db_path, metrics_dir) = fixture();
        let reports_dir = dir.path().join("reports");
        let path = write_digest(
            &db_path,
            &metrics_dir,
            &reports_dir,
            Duration::from_secs(3_600),
            Arc::new(OfflineLlm),
        )
        .await
        .unwrap();
        assert!(path.starts_with(&reports_dir));
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("report_") && name.ends_with(".html"),
            "{name}"
        );
        let html = std::fs::read_to_string(&path).unwrap();
        assert!(
            html.contains("Tumult digest — last hour"),
            "digest title missing"
        );
    }

    #[tokio::test]
    async fn report_scheduler_writes_a_digest_after_one_interval() {
        let (dir, db_path, metrics_dir) = fixture();
        let reports_dir = dir.path().join("reports");
        spawn_report_scheduler(
            db_path,
            metrics_dir,
            reports_dir.clone(),
            Duration::from_millis(50),
            Arc::new(OfflineLlm),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let written = std::fs::read_dir(&reports_dir).map_or(0, |rd| rd.count());
            if written > 0 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no digest appeared in {} within 30s",
                reports_dir.display()
            );
            // sleep: poll interval, bounded by the deadline above
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
