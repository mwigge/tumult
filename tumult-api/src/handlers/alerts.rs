//! The alerts of other tools.
//!
//! * `POST /api/alerts/alertmanager` takes the webhook message of Prometheus
//!   Alertmanager (version 4) and of Grafana (version 1). Only a token for
//!   alerts opens it, and every alert goes to the one environment of that
//!   token. One alert is one row from its start to its end. A message is at
//!   most 4 MiB, and 1000 of its alerts are kept. The answer says how many
//!   were stored, how many not and why, and how many the sender cut out
//!   itself. When Tumult can not keep a message now it answers 503 with
//!   `Retry-After`, never 429: Alertmanager sends again after a 5xx only.
//! * `GET /api/alerts?state=&environment=&service=&source=&range=&run=&limit=`
//!   (Viewer) lists the alerts in the environments of the caller, the one
//!   that started last first, each with the run of Tumult it was noticed in
//!   and the time to detect. `state` is `open` or `past`, which is every
//!   alert that is not open. `range` keeps the alerts that started in it, and
//!   every open one. What the source sent is for Operator and up
//!   (`"view": "full"`). `receiver` says how the receiver is. `test` of an
//!   alert that came during no run says whether Tumult can make a test of it,
//!   and else why not ([`suggestions`]).
//!
//! An alert that a connector found in its tool is in the same list: it has
//! the source of the tool, such as `signoz`, and the name of the connector.
//! When no connector reads it any more, and no message told of it, its `state`
//! is `unknown`: it was open at `confirmed_ns`, and nobody can tell if it ended.
//! It is not open then, and leads to no test. This is worked out from the
//! connectors of this daemon, and not stored: with the connector back it is
//! open again, or ends. A connectors file that was refused changes no alert.
//!
//! A link in an alert is never followed, and an alert is never answered and
//! never a finding: the text of it is data of others.

use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue};
use axum::response::IntoResponse;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_ingest::daemon_metrics::{self, AlertMessage};
use tumult_lake::{
    AlertFilter, AlertNotice, AlertReader, AlertSource, AlertsKept, Reader, StoredAlert, Writer,
};

use crate::auth::{AlertSender, Principal};
use crate::error::{bad_request, forbidden, unavailable, ApiError};
use crate::handlers::entities::page::row_limit;
use crate::handlers::risks::envs_for;
use crate::sql_util::{internal, invalid_range, now_ns, parse_range, with_reader};
use crate::ApiState;

pub(crate) mod gate;
mod message;
mod settings;
pub(crate) mod suggestions;

pub use message::{found_alerts, FoundAlert, MAX_ALERTS};
use message::{Message, Skipped};
pub use settings::AlertLabels;

/// The largest message, in bytes.
pub(crate) const MESSAGE_MAX_BYTES: usize = 4 * 1024 * 1024;

/// How long a message waits for the store.
const STORE_WAIT: Duration = Duration::from_secs(10);

/// The seconds in `Retry-After` when a message can not be kept now.
const RETRY_AFTER_S: u64 = 30;

/// What a sender reads when the daemon has no users.
const NO_USERS: &str = "this Tumult has no users yet, so there is no token that says who sends \
     alerts and for which environment. Make the first admin with `tumultd create-admin`, then a \
     token for alerts on the page Users";

/// 503 with the time to wait: the sender keeps the message and sends it
/// again.
fn try_again(reason: &str) -> ApiError {
    let mut response =
        unavailable(format!("{reason}. Send the message again later")).into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(RETRY_AFTER_S));
    response.into()
}

/// The refusal of a message of which no alert can be kept.
fn refused(why: &Skipped) -> ApiError {
    match why {
        Skipped::OtherEnvironment(reason) => forbidden(reason),
        Skipped::Unreadable(reason) => bad_request(reason),
    }
}

/// `POST /api/alerts/alertmanager`: see the module docs.
pub(crate) async fn receive(
    State(state): State<ApiState>,
    sender: Option<Extension<AlertSender>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let Some(Extension(sender)) = sender else {
        return Err(crate::auth::unauthorized(NO_USERS));
    };
    let message = read(&state, &sender, &body).inspect_err(|_| {
        daemon_metrics::alert_message(AlertMessage::Refused);
    })?;
    daemon_metrics::alerts_not_kept(
        u64::try_from(message.skipped)
            .unwrap_or(u64::MAX)
            .saturating_add(message.truncated),
    );
    let alerts = message.notices.len();
    let kept = keep(&state, sender, message.notices).await;
    state.alert_gate.note(kept.is_ok());
    let kept = kept?;
    daemon_metrics::alert_message(AlertMessage::Stored);
    Ok(Json(json!({
        "stored": alerts,
        "new": kept.new,
        "skipped": message.skipped,
        "why": message.why.as_ref().map(Skipped::reason),
        "truncated": message.truncated,
    })))
}

/// The alerts of `body`, or the refusal when none of them can be kept.
fn read(state: &ApiState, sender: &AlertSender, body: &[u8]) -> Result<Message, ApiError> {
    let message = message::read(body, &sender.environment, &state.alert_labels, now_ns())
        .map_err(bad_request)?;
    if let Some(why) = &message.why {
        tracing::warn!(
            name: "api.alerts.not_kept",
            { alerts = message.skipped, reason = why.reason() },
            "some alerts of a message are not kept"
        );
        if message.notices.is_empty() {
            return Err(refused(why));
        }
    }
    Ok(message)
}

/// Keep `notices` on the single writer, and note the use of the token. The
/// message waits [`STORE_WAIT`] at most.
async fn keep(
    state: &ApiState,
    sender: AlertSender,
    notices: Vec<AlertNotice>,
) -> Result<AlertsKept, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(try_again("this Tumult can not store alerts now"));
    };
    let Some(_permit) = state.alert_gate.enter(notices.len(), Instant::now()) else {
        daemon_metrics::alert_message(AlertMessage::Busy);
        return Err(try_again("Tumult takes no more alerts at the moment"));
    };
    let (kept, answer) = tokio::sync::oneshot::channel();
    let now = now_ns();
    let write = ingest.write(tumult_ingest::Batch::Store(Box::new(
        move |writer: &Writer| {
            let done = writer.keep_alerts(&notices, now)?;
            writer.touch_token_last_used(&sender.token_hash, now)?;
            // The sender that stopped waiting is told to send again.
            let _ = kept.send(done);
            Ok(())
        },
    )));
    match tokio::time::timeout(STORE_WAIT, write).await {
        Err(_) => {
            daemon_metrics::alert_message(AlertMessage::Busy);
            Err(try_again("the store of Tumult is busy"))
        }
        Ok(Err(error)) => {
            daemon_metrics::alert_message(AlertMessage::Failed);
            tracing::error!(
                name: "api.alerts.store_failed",
                { error.message = %error },
                "the alerts of a message could not be stored"
            );
            Err(try_again("Tumult could not store the alerts"))
        }
        Ok(Ok(())) => answer.await.map_err(|e| internal(e.to_string())),
    }
}

/// The query of `GET /api/alerts`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AlertsQuery {
    state: Option<String>,
    environment: Option<String>,
    service: Option<String>,
    source: Option<String>,
    range: Option<String>,
    run: Option<String>,
    limit: Option<u32>,
}

impl AlertsQuery {
    /// Which alerts to list for `principal` at `now_ns`.
    /// `readers` are the connectors that read alerts now.
    fn filter(
        self,
        principal: &Principal,
        now_ns: i64,
        readers: Option<Vec<AlertReader>>,
    ) -> Result<AlertFilter, ApiError> {
        let open = match self.state.as_deref() {
            None => None,
            Some("open") => Some(true),
            Some("past") => Some(false),
            Some(_) => return Err(bad_request("state must be 'open' or 'past'")),
        };
        let source = match self.source.as_deref() {
            None => None,
            Some("alertmanager") => Some(AlertSource::Alertmanager),
            Some("grafana") => Some(AlertSource::Grafana),
            Some("signoz") => Some(AlertSource::Signoz),
            Some("dynatrace") => Some(AlertSource::Dynatrace),
            Some(_) => {
                return Err(bad_request(
                    "source must be 'alertmanager', 'grafana', 'signoz' or 'dynatrace'",
                ))
            }
        };
        let from_ns = match self.range.as_deref() {
            None => None,
            Some(range) => {
                let seconds =
                    parse_range(range).ok_or_else(|| bad_request(invalid_range(range)))?;
                Some(now_ns - seconds * 1_000_000_000)
            }
        };
        Ok(AlertFilter {
            envs: envs_for(principal, self.environment)?,
            open,
            source,
            service: self.service,
            from_ns,
            run: self.run,
            readers,
        })
    }
}

/// `alert` as the API shows it: with what the source sent when `full`, and
/// the `test` it leads to.
fn shown(alert: StoredAlert, full: bool, test: &Value) -> Value {
    let sent = if full {
        serde_json::from_str(&alert.sent_json).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    json!({
        "id": alert.id,
        "source": alert.source,
        "environment": alert.environment,
        "fingerprint": alert.fingerprint,
        "name": alert.name,
        "service": alert.service,
        "severity": alert.severity,
        "summary": alert.summary,
        "started_at_ns": alert.started_at_ns,
        "resolved_at_ns": alert.resolved_at_ns,
        "state": alert.state,
        "first_seen_ns": alert.first_seen_ns,
        "last_seen_ns": alert.last_seen_ns,
        "notices": alert.notices,
        "connector": alert.connector,
        "confirmed_ns": alert.confirmed_ns,
        "run": alert.run,
        "test": test,
        "sent": sent,
    })
}

/// How the receiver is for the environments `envs`: `off` with no live token
/// for them, `unknown` before the first notice, `degraded` when the last
/// message could not be kept, else `up`.
fn receiver(reader: &Reader, envs: &[String], failing: bool, now_ns: i64) -> Result<Value, String> {
    let tokens = reader
        .live_alert_tokens(envs, now_ns)
        .map_err(|e| e.to_string())?;
    let last = reader.last_alert_notice(envs).map_err(|e| e.to_string())?;
    let state = match (tokens, last) {
        (0, _) => "off",
        _ if failing => "degraded",
        (_, None) => "unknown",
        _ => "up",
    };
    Ok(json!({"state": state, "last_notice_ns": last}))
}

/// `GET /api/alerts`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<AlertsQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let Query(query) = query.map_err(|e| bad_request(format!("invalid query: {e}")))?;
    let now = now_ns();
    let limit = row_limit(query.limit);
    let filter = query.filter(&principal, now, state.connectors.alert_readers())?;
    let envs = filter.envs.clone();
    let failing = state.alert_gate.is_failing();
    let (mut alerts, receiver) = with_reader(&state.db_path, move |reader| {
        let alerts = reader
            .alerts(&filter, limit + 1)
            .map_err(|e| e.to_string())?;
        Ok((alerts, receiver(reader, &filter.envs, failing, now)?))
    })
    .await?;
    let page = usize::try_from(limit).map_err(|e| internal(e.to_string()))?;
    let truncated = alerts.len() > page;
    alerts.truncate(page);
    let full = principal.role >= Role::Operator;
    let tests = if alerts.iter().any(|alert| alert.run.is_none()) {
        Some(suggestions::alert_tests(&state, envs).await?)
    } else {
        None
    };
    let alerts: Vec<Value> = alerts
        .into_iter()
        .map(|alert| {
            // An alert during a run shows that the monitoring saw the fault.
            let tests = tests.as_ref().filter(|_| alert.run.is_none());
            let test = tests.map_or(Value::Null, |tests| tests.of(&alert));
            shown(alert, full, &test)
        })
        .collect();
    Ok(Json(json!({
        "count": alerts.len(),
        "alerts": alerts,
        "truncated": truncated,
        "view": if full { "full" } else { "outline" },
        "receiver": receiver,
    })))
}
