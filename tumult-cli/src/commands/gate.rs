//! `tumult gate <target>` — ask the daemon's CI gate and turn its verdict
//! into an exit code a pipeline can act on.
//!
//! The answer prints as text, as the daemon's JSON or as markdown for the
//! summary of a CI job. Beside the verdict it names the functions behind
//! the target, the re-tests after a change that are still open, and the
//! DORA rows of those functions below their expected status.

use std::fmt::Write as _;

use anyhow::{bail, Context, Result};
use serde_json::Value;

/// Env var naming the daemon base URL (shared with auto-ingest).
const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";
/// Env var with the daemon API token (`kro_...`).
const DAEMON_TOKEN_ENV: &str = "TUMULT_DAEMON_TOKEN";

/// The evidence statuses of the DORA rows, in the order they are counted.
const STATUSES: [&str; 7] = [
    "operating",
    "existing",
    "designed",
    "none",
    "unknown",
    "no_events",
    "na",
];

/// Which verdicts make the command exit non-zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailOn {
    /// Exit non-zero on `fail` only (default).
    Fail,
    /// Exit non-zero on `warn` or `fail`.
    Warn,
    /// Always exit zero; print the verdict only.
    Never,
}

/// What an open re-test after a change does to the verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retest {
    /// The verdict is left alone.
    Off,
    /// An open re-test makes the verdict at least `warn`.
    Warn,
    /// An open re-test makes the verdict `fail`.
    Fail,
}

impl Retest {
    /// The value of the daemon's `retest` parameter.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// How the answer is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    /// The daemon's JSON answer as it came.
    Json,
    /// Markdown for the summary of a CI job.
    Markdown,
}

/// Arguments of `tumult gate`.
#[derive(Debug, Clone)]
pub struct GateArgs {
    pub target: String,
    pub min_score: Option<f64>,
    pub max_age_days: Option<u32>,
    pub env: Option<String>,
    pub daemon_url: Option<String>,
    pub fail_on: FailOn,
    /// `None` keeps the daemon's default, `warn`.
    pub retest: Option<Retest>,
    /// A new `service.version` of the target: the answer says whether it
    /// would ask for a re-test.
    pub service_version: Option<String>,
    pub format: Format,
}

/// The daemon's answer (`GET /api/gate/{target}`), only the fields the CLI
/// prints; unknown fields are ignored so the daemon can grow the payload.
#[derive(Debug, Clone)]
pub struct GateResponse {
    pub target: String,
    pub score: f64,
    pub band: String,
    pub verdict: String,
    pub reasons: Vec<String>,
    pub evidence: GateEvidence,
    /// The functions behind the target, as (id, tier).
    pub functions: Vec<(String, String)>,
    pub retest: RetestBlock,
    pub dora: DoraBlock,
}

#[derive(Debug, Clone, Default)]
pub struct GateEvidence {
    pub runs: u64,
    pub last_run_id: Option<String>,
    pub last_run_at_ns: Option<i64>,
}

/// The re-tests after a change of the answer. Empty from a daemon that
/// does not send them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RetestBlock {
    /// `off`, `warn` or `fail`.
    pub setting: Option<String>,
    /// `none`, `asked`, `overdue` or `unknown`.
    pub state: Option<String>,
    pub open: Vec<OpenRetest>,
    pub preview: Option<Preview>,
}

/// One re-test after a change that no test answered yet.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenRetest {
    pub function: String,
    pub cite: String,
    pub environment: Option<String>,
    /// `asked` or `overdue`.
    pub state: String,
    /// Each change, such as `payments-api 1.4.2 to 1.5.0`.
    pub changes: Vec<String>,
    pub due_at_ns: Option<i64>,
    /// The finding of the re-test is accepted.
    pub accepted: bool,
    /// When the acceptance ends; `None` when it has no end.
    pub accepted_until_ns: Option<i64>,
}

/// Whether a new version of the target would ask for a re-test.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub version: String,
    pub previous: Option<String>,
    pub environment: Option<String>,
    pub substantive: bool,
    /// The rows that would ask for a re-test.
    pub rows: Vec<String>,
}

/// The DORA rows of the functions behind the target.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DoraBlock {
    /// How many rows hold each status, in the order of `STATUSES`.
    pub counts: Vec<(String, u64)>,
    /// The rows below their expected status.
    pub short: Vec<DoraRow>,
}

/// One DORA row of one function below its expected status.
#[derive(Debug, Clone, PartialEq)]
pub struct DoraRow {
    pub cite: String,
    pub function: String,
    pub status_text: String,
    pub expected: String,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn list<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn texts(v: &Value, key: &str) -> Vec<String> {
    list(v, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// A change in words: the service, the version before and the new one.
fn change_words(change: &Value) -> String {
    let service = text(change, "service").unwrap_or_default();
    let version = text(change, "version").unwrap_or_default();
    match text(change, "previous") {
        Some(previous) => format!("{service} {previous} to {version}"),
        None => format!("{service} {version}"),
    }
}

impl OpenRetest {
    fn from_value(v: &Value) -> Self {
        let suppression = v.get("suppression").filter(|s| s.is_object());
        Self {
            function: text(v, "function").unwrap_or_default(),
            cite: text(v, "cite").unwrap_or_default(),
            environment: text(v, "environment"),
            state: text(v, "state").unwrap_or_default(),
            changes: list(v, "changes").iter().map(change_words).collect(),
            due_at_ns: v.get("due_at_ns").and_then(Value::as_i64),
            accepted: suppression.is_some(),
            accepted_until_ns: suppression
                .and_then(|s| s.get("expires_at_ns"))
                .and_then(Value::as_i64),
        }
    }
}

impl Preview {
    fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            version: text(v, "version")?,
            previous: text(v, "previous"),
            environment: text(v, "environment"),
            substantive: v.get("substantive").and_then(Value::as_bool)?,
            rows: texts(v, "rows"),
        })
    }
}

impl RetestBlock {
    fn from_value(v: &Value) -> Self {
        Self {
            setting: text(v, "setting"),
            state: text(v, "state"),
            open: list(v, "open").iter().map(OpenRetest::from_value).collect(),
            preview: v.get("preview").and_then(Preview::from_value),
        }
    }
}

impl DoraBlock {
    fn from_value(v: &Value) -> Self {
        let counts = v.get("counts");
        Self {
            counts: STATUSES
                .iter()
                .filter_map(|status| {
                    let n = counts?.get(*status)?.as_u64()?;
                    Some(((*status).to_owned(), n))
                })
                .collect(),
            short: list(v, "rows")
                .iter()
                .filter(|row| row.get("gap").and_then(Value::as_u64).unwrap_or(0) > 0)
                .map(|row| DoraRow {
                    cite: text(row, "cite").unwrap_or_default(),
                    function: text(row, "function").unwrap_or_default(),
                    status_text: text(row, "status_text").unwrap_or_default(),
                    expected: text(row, "expected").unwrap_or_default(),
                })
                .collect(),
        }
    }
}

impl GateResponse {
    /// Read the fields the CLI needs out of the daemon's JSON.
    ///
    /// # Errors
    ///
    /// Returns an error when a required field is missing or mistyped.
    pub fn from_value(v: &Value) -> Result<Self> {
        let str_field = |k: &str| -> Result<String> {
            text(v, k).with_context(|| format!("gate answer is missing `{k}`"))
        };
        let evidence = v.get("evidence").cloned().unwrap_or(Value::Null);
        Ok(Self {
            target: str_field("target")?,
            score: v
                .get("score")
                .and_then(Value::as_f64)
                .context("gate answer is missing `score`")?,
            band: str_field("band")?,
            verdict: str_field("verdict")?,
            reasons: texts(v, "reasons"),
            evidence: GateEvidence {
                runs: evidence
                    .get("runs")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                last_run_id: text(&evidence, "last_run_id"),
                last_run_at_ns: evidence.get("last_run_at_ns").and_then(Value::as_i64),
            },
            functions: list(v, "functions")
                .iter()
                .filter_map(|f| Some((text(f, "id")?, text(f, "tier").unwrap_or_default())))
                .collect(),
            retest: v
                .get("retest")
                .map(RetestBlock::from_value)
                .unwrap_or_default(),
            dora: v.get("dora").map(DoraBlock::from_value).unwrap_or_default(),
        })
    }
}

/// Percent-encode one URL path segment (everything outside the unreserved
/// set), so a target name like `payments api` or `a/b` cannot escape the
/// gate route.
#[must_use]
pub fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Whether a verdict passes under the `fail_on` policy. Pure.
#[must_use]
pub fn passes(verdict: &str, fail_on: FailOn) -> bool {
    matches!(
        (verdict, fail_on),
        (_, FailOn::Never) | ("pass", _) | ("warn", FailOn::Fail)
    )
}

/// The UTC time of `ns` to the second.
fn moment(ns: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(ns).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The UTC day of `ns`.
fn day(ns: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(ns)
        .format("%Y-%m-%d")
        .to_string()
}

/// What a new version would ask for, in one line.
fn preview_words(p: &Preview) -> String {
    let after = match (&p.previous, &p.environment) {
        (Some(previous), Some(env)) => format!(" after {previous} in {env}"),
        (Some(previous), None) => format!(" after {previous}"),
        (None, Some(env)) => format!(" in {env}"),
        (None, None) => String::new(),
    };
    let kind = if p.substantive {
        "substantive"
    } else {
        "not substantive"
    };
    let asks = if p.rows.is_empty() {
        "asks for no re-test".to_owned()
    } else {
        format!("asks for a re-test ({})", p.rows.join(", "))
    };
    format!("version {}{after}: {kind}, {asks}", p.version)
}

/// Human-readable rendering of the gate answer.
#[must_use]
pub fn render(resp: &GateResponse) -> String {
    let mut out = format!(
        "gate {}: {} (score {:.1}, band {}, runs {})\n",
        resp.target,
        resp.verdict.to_uppercase(),
        resp.score,
        resp.band,
        resp.evidence.runs
    );
    if let Some(id) = &resp.evidence.last_run_id {
        let when = resp
            .evidence
            .last_run_at_ns
            .map(|ns| format!(" at {}", moment(ns)))
            .unwrap_or_default();
        let _ = writeln!(out, "  latest evidence: {id}{when}");
    }
    if !resp.functions.is_empty() {
        let named: Vec<String> = resp
            .functions
            .iter()
            .map(|(id, tier)| format!("{id} ({tier})"))
            .collect();
        let _ = writeln!(out, "  functions: {}", named.join(", "));
    }
    if let (Some(state), Some(setting)) = (&resp.retest.state, &resp.retest.setting) {
        let _ = writeln!(out, "  re-test: {state} (retest={setting})");
    }
    for open in resp.retest.open.iter().filter(|o| o.accepted) {
        let _ = writeln!(out, "  {}", accepted_words(open));
    }
    if let Some(preview) = &resp.retest.preview {
        let _ = writeln!(out, "  {}", preview_words(preview));
    }
    for reason in &resp.reasons {
        let _ = writeln!(out, "  - {reason}");
    }
    out
}

/// An open re-test whose finding is accepted, in one line that says why it
/// holds nothing.
fn accepted_words(open: &OpenRetest) -> String {
    let place = open.environment.as_deref().map_or_else(
        || "with no environment named".to_owned(),
        |e| format!("in {e}"),
    );
    format!(
        "re-test for {} {place}: {}, so it holds nothing",
        open.function,
        open_state(open)
    )
}

/// `text` as one cell of a markdown table: a `|` is escaped and a line
/// break is a space.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// What the setting of the gate does to an open re-test, in one sentence.
fn setting_words(setting: &str) -> String {
    let does = match setting {
        "off" => "leaves the verdict alone",
        "fail" => "makes the verdict `fail`",
        _ => "makes the verdict at least `warn`",
    };
    format!("Setting `{}`: an open re-test {does}.", cell(setting))
}

/// The state of an open re-test, and whether its finding is accepted.
fn open_state(open: &OpenRetest) -> String {
    if !open.accepted {
        return open.state.clone();
    }
    match open.accepted_until_ns {
        None => format!("{}, accepted", open.state),
        Some(until) => format!("{}, accepted until {}", open.state, day(until)),
    }
}

/// The re-test section of the markdown, when the answer has one.
fn retest_markdown(retest: &RetestBlock) -> Option<String> {
    let state = retest.state.as_deref()?;
    let setting = retest.setting.as_deref().unwrap_or("warn");
    let mut out = format!(
        "### Re-test after a change\n\n{} State: {}.",
        setting_words(setting),
        cell(state)
    );
    if !retest.open.is_empty() {
        out.push_str(
            "\n\n| Function | Row | Environment | Changes | State | Due |\n\
             |---|---|---|---|---|---|",
        );
        for open in &retest.open {
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} | {} | {} |",
                cell(&open.function),
                cell(&open.cite),
                cell(open.environment.as_deref().unwrap_or("none named")),
                cell(&open.changes.join(", ")),
                cell(&open_state(open)),
                open.due_at_ns.map(day).unwrap_or_default()
            );
        }
    }
    if let Some(preview) = &retest.preview {
        let words = preview_words(preview);
        let mut chars = words.chars();
        let first = chars.next().map(|c| c.to_uppercase().to_string());
        let _ = write!(out, "\n\n{}{}.", first.unwrap_or_default(), chars.as_str());
    }
    Some(out)
}

/// The DORA section of the markdown, when the answer counts rows.
fn dora_markdown(dora: &DoraBlock) -> Option<String> {
    if dora.counts.is_empty() {
        return None;
    }
    let counts: Vec<String> = dora
        .counts
        .iter()
        .map(|(status, n)| format!("{} {n}", status.replace('_', " ")))
        .collect();
    let mut out = format!("### DORA rows\n\n{}.", counts.join(", "));
    if !dora.short.is_empty() {
        out.push_str(
            "\n\nBelow their expected status:\n\n\
             | Row | Function | Status | Expected |\n|---|---|---|---|",
        );
        for row in &dora.short {
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} |",
                cell(&row.cite),
                cell(&row.function),
                cell(&row.status_text),
                cell(&row.expected)
            );
        }
    }
    Some(out)
}

/// Markdown rendering of the gate answer, for the summary of a CI job.
#[must_use]
pub fn render_markdown(resp: &GateResponse) -> String {
    let mut blocks = vec![
        format!("## Tumult gate: {}", cell(&resp.target)),
        format!(
            "**{}**: score {:.1}, band {}, {} run(s)",
            resp.verdict.to_uppercase(),
            resp.score,
            resp.band,
            resp.evidence.runs
        ),
    ];
    if !resp.reasons.is_empty() {
        let reasons: Vec<String> = resp
            .reasons
            .iter()
            .map(|r| format!("- {}", r.replace(['\n', '\r'], " ")))
            .collect();
        blocks.push(reasons.join("\n"));
    }
    if let Some(id) = &resp.evidence.last_run_id {
        let when = resp
            .evidence
            .last_run_at_ns
            .map(|ns| format!(" at {}", moment(ns)))
            .unwrap_or_default();
        blocks.push(format!("Latest evidence: `{}`{when}.", cell(id)));
    }
    if !resp.functions.is_empty() {
        let mut table = String::from("### Functions\n\n| Function | Tier |\n|---|---|");
        for (id, tier) in &resp.functions {
            let _ = write!(table, "\n| {} | {} |", cell(id), cell(tier));
        }
        blocks.push(table);
    }
    blocks.extend(retest_markdown(&resp.retest));
    blocks.extend(dora_markdown(&resp.dora));
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

/// Query the gate and print the verdict. Returns `Ok(true)` when the gate
/// passes under `fail_on`; the caller turns `false` into a non-zero exit.
///
/// # Errors
///
/// Returns an error when no daemon URL is configured, the daemon is
/// unreachable, or it answers with an error status.
pub async fn cmd_gate(args: &GateArgs) -> Result<bool> {
    let base = args
        .daemon_url
        .clone()
        .or_else(|| std::env::var(DAEMON_URL_ENV).ok())
        .filter(|s| !s.is_empty())
        .with_context(|| format!("no daemon URL: pass --daemon-url or set {DAEMON_URL_ENV}"))?;
    let url = format!(
        "{}/api/gate/{}",
        base.trim_end_matches('/'),
        encode_segment(&args.target)
    );
    let client = super::daemon_client::client(std::time::Duration::from_secs(10))?;
    let mut request = client.get(&url).query(&query(args));
    if let Ok(token) = std::env::var(DAEMON_TOKEN_ENV) {
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
    }
    let resp = request
        .send()
        .await
        .map_err(|e| anyhow::Error::msg(super::daemon_client::transport_error(e)))
        .with_context(|| format!("gate request to {url} failed"))?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .await
        .with_context(|| format!("gate answered HTTP {status} with an unreadable body"))?;
    if !status.is_success() {
        let msg = body
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        bail!("gate answered HTTP {status}: {msg}");
    }
    let parsed = GateResponse::from_value(&body)?;
    match args.format {
        Format::Json => crate::outln!("{}", serde_json::to_string_pretty(&body)?),
        Format::Text => crate::out!("{}", render(&parsed)),
        Format::Markdown => crate::out!("{}", render_markdown(&parsed)),
    }
    Ok(passes(&parsed.verdict, args.fail_on))
}

/// The query of the gate request: the thresholds, the environment, the
/// re-test setting and the version to preview that were given.
fn query(args: &GateArgs) -> Vec<(&'static str, String)> {
    let mut query: Vec<(&str, String)> = Vec::new();
    if let Some(m) = args.min_score {
        query.push(("min_score", m.to_string()));
    }
    if let Some(d) = args.max_age_days {
        query.push(("max_age_days", d.to_string()));
    }
    if let Some(env) = &args.env {
        query.push(("env", env.clone()));
    }
    if let Some(retest) = args.retest {
        query.push(("retest", retest.as_str().to_owned()));
    }
    if let Some(version) = &args.service_version {
        query.push(("version", version.clone()));
    }
    query
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn fail_on_policy_maps_verdicts_to_exit_outcomes() {
        assert!(passes("pass", FailOn::Fail));
        assert!(passes("warn", FailOn::Fail));
        assert!(!passes("fail", FailOn::Fail));
        assert!(passes("pass", FailOn::Warn));
        assert!(!passes("warn", FailOn::Warn));
        assert!(!passes("fail", FailOn::Warn));
        assert!(passes("fail", FailOn::Never));
        assert!(!passes("bogus", FailOn::Fail));
    }

    #[test]
    fn encode_segment_escapes_reserved_bytes() {
        assert_eq!(encode_segment("payments-api"), "payments-api");
        assert_eq!(encode_segment("a b/c?d"), "a%20b%2Fc%3Fd");
        assert_eq!(encode_segment("ö"), "%C3%B6");
    }

    #[test]
    fn render_lists_verdict_evidence_and_reasons() {
        let resp = GateResponse::from_value(&serde_json::json!({
            "target": "database",
            "score": 75.0,
            "band": "good",
            "verdict": "warn",
            "reasons": ["1 experiment(s) failed on the latest run: cache-stampede"],
            "evidence": {
                "runs": 2,
                "last_run_id": "exp-fail",
                "last_run_at_ns": 1_796_401_033_246_193_194_i64
            },
            "thresholds": {"min_score": 70.0, "max_age_days": 30}
        }))
        .unwrap();
        assert_eq!(
            resp.evidence.last_run_at_ns,
            Some(1_796_401_033_246_193_194)
        );
        let text = render(&resp);
        assert!(text.contains("gate database: WARN (score 75.0, band good, runs 2)"));
        assert!(
            text.contains("latest evidence: exp-fail at 2026-12-04T16:17:13Z\n"),
            "{text}"
        );
        assert!(text.contains("- 1 experiment(s) failed"));
    }

    /// 2026-12-04T16:17:13Z.
    const AT: i64 = 1_796_401_033_246_193_194;
    const DAY_NS: i64 = 86_400_000_000_000;

    /// An answer of the daemon for a target with an open re-test, an
    /// accepted one, a preview and DORA rows short of their status.
    fn answer() -> Value {
        serde_json::json!({
            "target": "payments-api",
            "score": 100.0,
            "band": "excellent",
            "verdict": "warn",
            "reasons": [
                "re-test asked for cif-0001 after payments-api 1.5.0 in prod on 2026-12-04, \
                 due by 2027-01-03 (Art. 11(6)(a), substantive changes)"
            ],
            "evidence": {"runs": 3, "last_run_id": "run-7", "last_run_at_ns": AT},
            "functions": [
                {"id": "cif-0001", "name": "Payments", "tier": "critical"},
                {"id": "cif-0002", "name": "Cards", "tier": "important"}
            ],
            "retest": {
                "setting": "warn",
                "state": "asked",
                "open": [
                    {
                        "function": "cif-0001",
                        "tier": "critical",
                        "requirement": "dora.art11.6.a.change",
                        "cite": "Art. 11(6)(a), substantive changes",
                        "environment": "prod",
                        "kinds": ["dr", "chaos"],
                        "changes": [
                            {"id": "c-1", "service": "payments-api", "version": "1.5.0",
                             "previous": "1.4.2", "at_ns": AT, "origin": "observed",
                             "reference": null},
                            {"id": "c-2", "service": "ledger|v2", "version": "7",
                             "previous": null, "at_ns": AT, "origin": "declared",
                             "reference": "abc123"}
                        ],
                        "asked_at_ns": AT,
                        "due_at_ns": AT + 30 * DAY_NS,
                        "state": "asked",
                        "finding_id": "r_0123456789abcdef",
                        "suppression": null
                    },
                    {
                        "function": "cif-0002",
                        "tier": "important",
                        "requirement": "dora.art11.6.a.change",
                        "cite": "Art. 11(6)(a), substantive changes",
                        "environment": "staging",
                        "kinds": ["dr", "chaos"],
                        "changes": [
                            {"id": "c-3", "service": "payments-api", "version": "1.5.0",
                             "previous": "1.4.2", "at_ns": AT - 40 * DAY_NS,
                             "origin": "observed", "reference": null}
                        ],
                        "asked_at_ns": AT - 40 * DAY_NS,
                        "due_at_ns": AT - 10 * DAY_NS,
                        "state": "overdue",
                        "finding_id": "r_fedcba9876543210",
                        "suppression": {"risk_id": "r_fedcba9876543210", "reason": "booked",
                                        "actor": "ops", "at_ns": AT,
                                        "expires_at_ns": AT + 7 * DAY_NS}
                    }
                ],
                "unknown": [],
                "preview": {"version": "1.6.0", "previous": "1.5.0", "environment": "prod",
                            "substantive": true, "rows": ["dora.art11.6.a.change"]}
            },
            "dora": {
                "lei": "529900T8BM49AURSDO55",
                "profile": "full",
                "registry_version": "2026.12.3",
                "rows": [
                    {"id": "dora.art11.6.a.change", "cite": "Art. 11(6)(a), substantive changes",
                     "function": "cif-0001", "status": "no_events", "status_text": "no events",
                     "expected": "existing", "gap": null, "reason": "re-test asked"},
                    {"id": "dora.art11.6.a", "cite": "Art. 11(6)(a)", "function": "cif-0001",
                     "status": "none", "status_text": "insufficient", "expected": "operating",
                     "gap": 3, "reason": null},
                    {"id": "dora.art24.6", "cite": "Art. 24(6)", "function": "cif-0002",
                     "status": "operating", "status_text": "operating", "expected": "operating",
                     "gap": 0, "reason": null}
                ],
                "counts": {"operating": 1, "none": 1, "no_events": 1}
            }
        })
    }

    #[test]
    fn the_markdown_names_the_verdict_the_functions_the_open_retests_and_the_short_rows() {
        let resp = GateResponse::from_value(&answer()).unwrap();

        let markdown = render_markdown(&resp);

        let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/gate.md");
        tumult_test_utils::assert_kept(&kept, &markdown);
    }

    #[test]
    fn the_text_names_the_functions_the_retest_state_and_the_preview() {
        let resp = GateResponse::from_value(&answer()).unwrap();

        let text = render(&resp);

        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[2..6],
            [
                "  functions: cif-0001 (critical), cif-0002 (important)",
                "  re-test: asked (retest=warn)",
                "  re-test for cif-0002 in staging: overdue, accepted until 2026-12-11, \
                 so it holds nothing",
                "  version 1.6.0 after 1.5.0 in prod: substantive, \
                 asks for a re-test (dora.art11.6.a.change)",
            ],
            "{text}"
        );
    }

    #[test]
    fn the_text_says_why_an_accepted_retest_holds_nothing() {
        let mut v = answer();
        v["retest"]["open"][1]["environment"] = Value::Null;
        v["retest"]["open"][1]["suppression"]["expires_at_ns"] = Value::Null;

        let text = render(&GateResponse::from_value(&v).unwrap());

        let accepted: Vec<&str> = text.lines().filter(|l| l.contains("accepted")).collect();
        assert_eq!(
            accepted,
            [
                "  re-test for cif-0002 with no environment named: overdue, accepted, \
                 so it holds nothing"
            ],
            "only the accepted one: {text}"
        );
    }

    #[test]
    fn the_markdown_says_what_each_setting_does_to_an_open_retest() {
        let said = |setting: &str| {
            let mut v = answer();
            v["retest"]["setting"] = serde_json::json!(setting);
            let markdown = render_markdown(&GateResponse::from_value(&v).unwrap());
            markdown
                .lines()
                .find(|line| line.starts_with("Setting "))
                .unwrap_or_default()
                .to_owned()
        };
        assert_eq!(
            said("off"),
            "Setting `off`: an open re-test leaves the verdict alone. State: asked."
        );
        assert_eq!(
            said("warn"),
            "Setting `warn`: an open re-test makes the verdict at least `warn`. State: asked."
        );
        assert_eq!(
            said("fail"),
            "Setting `fail`: an open re-test makes the verdict `fail`. State: asked."
        );
    }

    #[test]
    fn an_answer_without_the_retest_and_dora_blocks_prints_none_of_them() {
        let resp = GateResponse::from_value(&serde_json::json!({
            "target": "database", "score": 87.5, "band": "good", "verdict": "pass",
            "reasons": [], "evidence": {"runs": 2}
        }))
        .unwrap();
        assert_eq!(resp.functions, []);
        assert_eq!(resp.retest, RetestBlock::default());
        assert_eq!(resp.dora, DoraBlock::default());

        let markdown = render_markdown(&resp);

        assert_eq!(
            markdown,
            "## Tumult gate: database\n\n**PASS**: score 87.5, band good, 2 run(s)\n"
        );
        assert_eq!(render(&resp).lines().count(), 1);
    }

    #[test]
    fn the_query_carries_the_retest_setting_and_the_version_to_preview() {
        let args = GateArgs {
            target: "payments-api".into(),
            min_score: None,
            max_age_days: None,
            env: Some("prod".into()),
            daemon_url: None,
            fail_on: FailOn::Fail,
            retest: Some(Retest::Fail),
            service_version: Some("1.6.0".into()),
            format: Format::Markdown,
        };
        assert_eq!(
            query(&args),
            [
                ("env", "prod".to_owned()),
                ("retest", "fail".to_owned()),
                ("version", "1.6.0".to_owned()),
            ]
        );
        let plain = GateArgs {
            retest: None,
            service_version: None,
            env: None,
            ..args
        };
        assert_eq!(query(&plain), []);
    }

    #[tokio::test]
    async fn cmd_gate_requires_a_daemon_url() {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove("TUMULT_DAEMON_URL");
        let args = GateArgs {
            target: "db".into(),
            min_score: None,
            max_age_days: None,
            env: None,
            daemon_url: None,
            fail_on: FailOn::Fail,
            retest: None,
            service_version: None,
            format: Format::Text,
        };
        let err = cmd_gate(&args).await.unwrap_err();
        assert!(err.to_string().contains("no daemon URL"), "{err}");
    }
}
