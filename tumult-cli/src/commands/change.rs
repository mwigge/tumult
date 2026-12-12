//! `tumult change`: record and list the changes of a service in the
//! daemon (`/api/changes`), such as a new version deployed, so that a later
//! rule can ask for a test after a change. Every command is a request to
//! the daemon API, with the URL and the token of `tumult gate`; the CLI
//! never opens the lake. The daemon checks the role, the scopes and the
//! bounds of every field.
//!
//! While auth is open (no user in the daemon), `--by` names who records a
//! change. With auth on, the user of the token does.

use std::fmt::Write as _;

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, SecondsFormat};
use serde_json::{json, Value};
use tumult_mcp::tools::{window_end, window_start};

use super::manual::{who_acts, Daemon};

/// A change as `tumult change record` names it.
#[derive(Debug, Clone, Default)]
pub struct NewChange {
    pub service: String,
    pub service_version: String,
    pub previous_version: Option<String>,
    pub env: Option<String>,
    /// When it went live: a date (`YYYY-MM-DD`, UTC) or an RFC 3339 time.
    pub at: Option<String>,
    pub source: String,
    pub reference: Option<String>,
    pub substantive: Option<bool>,
    pub by: Option<String>,
}

/// Which changes `tumult change list` asks for. `from` and `to` are a date
/// (`YYYY-MM-DD`, UTC) or an RFC 3339 time; a date as `to` counts its
/// whole day.
#[derive(Debug, Clone, Default)]
pub struct ChangeQuery {
    pub service: Option<String>,
    pub env: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<u32>,
}

/// The last instant of a window, included: a date counts its whole day,
/// an RFC 3339 time is itself.
fn last_instant(text: &str) -> Result<i64> {
    let end = window_end(text).map_err(|e| anyhow!(e))?;
    // A date ends where the next day starts, a time where it is.
    if end == window_start(text).map_err(|e| anyhow!(e))? {
        return Ok(end);
    }
    Ok(end - 1)
}

/// The body of `POST /api/changes` for `change`. A field that is not set
/// is left out.
///
/// # Errors
///
/// Returns an error when `at` is neither a date nor an RFC 3339 time.
pub fn change_body(change: &NewChange) -> Result<Value> {
    let mut body = json!({
        "service": change.service,
        "version": change.service_version,
        "source": change.source,
    });
    let texts = [
        ("previous_version", &change.previous_version),
        ("environment", &change.env),
        ("reference", &change.reference),
        ("by", &change.by),
    ];
    for (field, value) in texts {
        if let Some(value) = value {
            body[field] = json!(value);
        }
    }
    if let Some(at) = &change.at {
        body["changed_at_ns"] = json!(window_start(at).map_err(|e| anyhow!(e))?);
    }
    if let Some(substantive) = change.substantive {
        body["substantive"] = json!(substantive);
    }
    Ok(body)
}

/// The query of `GET /api/changes` for `query`.
///
/// # Errors
///
/// Returns an error when `from` or `to` is neither a date nor an RFC 3339
/// time.
pub fn change_query(query: &ChangeQuery) -> Result<Vec<(&'static str, String)>> {
    let mut pairs = Vec::new();
    if let Some(service) = &query.service {
        pairs.push(("service", service.clone()));
    }
    if let Some(env) = &query.env {
        pairs.push(("environment", env.clone()));
    }
    if let Some(from) = &query.from {
        let from = window_start(from).map_err(|e| anyhow!(e))?;
        pairs.push(("from", from.to_string()));
    }
    if let Some(to) = &query.to {
        pairs.push(("to", last_instant(to)?.to_string()));
    }
    if let Some(limit) = query.limit {
        pairs.push(("limit", limit.to_string()));
    }
    Ok(pairs)
}

fn text<'a>(change: &'a Value, field: &str) -> &'a str {
    change[field].as_str().unwrap_or("-")
}

/// One change on one line: when, what, where, from whom.
fn change_line(change: &Value) -> String {
    let at = change["changed_at_ns"].as_i64().map_or_else(
        || "-".to_owned(),
        |ns| DateTime::from_timestamp_nanos(ns).to_rfc3339_opts(SecondsFormat::Secs, true),
    );
    let version = match change["previous_version"].as_str() {
        Some(previous) => format!("{previous} -> {}", text(change, "version")),
        None => text(change, "version").to_owned(),
    };
    let substantive = match change["substantive"].as_bool() {
        Some(true) => "yes",
        Some(false) => "no",
        None => "-",
    };
    format!(
        "{at}  {}  {version}  {}  {}  {}  substantive: {substantive}  by {}",
        text(change, "service"),
        text(change, "environment"),
        text(change, "source"),
        text(change, "reference"),
        text(change, "recorded_by"),
    )
}

/// The list of changes: a count, then one line per change, newest first.
fn changes_text(answer: &Value) -> String {
    let changes = answer["changes"].as_array().map_or(&[][..], Vec::as_slice);
    if changes.is_empty() {
        return "no recorded changes\n".into();
    }
    let mut out = match changes.len() {
        1 => "1 change\n".to_owned(),
        count => format!("{count} changes\n"),
    };
    for change in changes {
        let _ = writeln!(out, "{}", change_line(change));
    }
    if answer["truncated"].as_bool() == Some(true) {
        out.push_str("more changes match: narrow the filter or raise --limit\n");
    }
    out
}

/// `tumult change record`: record `change` in the daemon.
///
/// # Errors
///
/// Returns an error when `at` cannot be read or the daemon refuses the
/// change.
pub async fn cmd_change_record(daemon: &Daemon, change: &NewChange, json: bool) -> Result<()> {
    let body = change_body(change)?;
    let stored = who_acts(
        daemon.post("/api/changes", &body).await,
        change.by.as_deref(),
        "by",
    )?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&stored)?);
        return Ok(());
    }
    let id = stored["id"]
        .as_str()
        .context("the daemon answered without an id")?;
    let place = stored["environment"]
        .as_str()
        .map(|env| format!(" in {env}"))
        .unwrap_or_default();
    crate::outln!(
        "recorded change {id}: {} {}{place}",
        text(&stored, "service"),
        text(&stored, "version")
    );
    Ok(())
}

/// `tumult change list`: the recorded changes `query` asks for, newest
/// first.
///
/// # Errors
///
/// Returns an error when a time cannot be read or the daemon refuses the
/// request.
pub async fn cmd_change_list(daemon: &Daemon, query: &ChangeQuery, json: bool) -> Result<()> {
    let answer = daemon.get("/api/changes", &change_query(query)?).await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
        return Ok(());
    }
    crate::out!("{}", changes_text(&answer));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_as_the_end_of_a_list_counts_its_whole_day_and_a_time_is_itself() {
        let query = ChangeQuery {
            from: Some("2026-11-06".into()),
            to: Some("2026-11-06".into()),
            ..ChangeQuery::default()
        };
        assert_eq!(
            change_query(&query).unwrap(),
            [
                ("from", "1793923200000000000".to_string()),
                ("to", "1794009599999999999".to_string())
            ]
        );
        let at = ChangeQuery {
            to: Some("2026-11-06T12:00:00Z".into()),
            ..ChangeQuery::default()
        };
        assert_eq!(
            change_query(&at).unwrap(),
            [("to", "1793966400000000000".to_string())]
        );
        let refused = ChangeQuery {
            to: Some("soon".into()),
            ..ChangeQuery::default()
        };
        assert!(change_query(&refused)
            .unwrap_err()
            .to_string()
            .contains("'soon'"));
    }

    #[test]
    fn a_body_holds_the_fields_that_are_set() {
        let bare = NewChange {
            service: "ledger".into(),
            service_version: "7".into(),
            source: "manual".into(),
            ..NewChange::default()
        };
        assert_eq!(
            change_body(&bare).unwrap(),
            json!({"service": "ledger", "version": "7", "source": "manual"})
        );
        let full = NewChange {
            previous_version: Some("6".into()),
            env: Some("prod".into()),
            at: Some("2026-11-06".into()),
            reference: Some("abc".into()),
            substantive: Some(false),
            by: Some("alice".into()),
            ..bare
        };
        assert_eq!(
            change_body(&full).unwrap(),
            json!({
                "service": "ledger", "version": "7", "source": "manual",
                "previous_version": "6", "environment": "prod",
                "changed_at_ns": 1_793_923_200_000_000_000_i64, "reference": "abc",
                "substantive": false, "by": "alice",
            })
        );
    }

    #[test]
    fn a_list_names_each_change_on_a_line_and_says_when_more_match() {
        let change = json!({
            "service": "payments-api", "version": "1.5.0", "previous_version": "1.4.2",
            "environment": "prod", "changed_at_ns": 1_795_000_000_000_000_000_i64,
            "source": "ci", "reference": "abc123", "substantive": true,
            "recorded_by": "release-bot",
        });
        let line = "2026-11-18T11:06:40Z  payments-api  1.4.2 -> 1.5.0  prod  ci  abc123  \
                    substantive: yes  by release-bot";
        assert_eq!(
            changes_text(&json!({"changes": [change], "truncated": true})),
            format!("1 change\n{line}\nmore changes match: narrow the filter or raise --limit\n")
        );
        assert_eq!(
            changes_text(&json!({"changes": [change, change], "truncated": false})),
            format!("2 changes\n{line}\n{line}\n")
        );
        assert_eq!(
            changes_text(&json!({"changes": []})),
            "no recorded changes\n"
        );
    }
}
