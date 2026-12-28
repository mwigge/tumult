//! The tests that the alerts and the incidents of other tools lead to.
//!
//! * `GET /api/alerts/suggestions?environment=` (Viewer) lists them, the
//!   newest first: one for each kind of alert on each service, with how many
//!   alerts and incidents came, what the test does and what it shows, and the id of
//!   the candidate that `POST /api/drafts` makes a draft of. The ones that a
//!   person put away stand apart, each with the reason.
//! * `POST /api/alerts/suggestions/{id}/put-away` (Operator) puts one away
//!   with a reason. It comes back when an alert of its kind starts after that.
//!
//! Nothing is stored for a suggestion: each read works it out, by the table
//! of [`tumult_intelligence::generator`]. No suggestion starts a test, and
//! none says what caused an alert. The names of the alerts are text of others.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_intelligence::generator::{AlertSuggestion, AlertSuggestions, FromAlerts};
use tumult_lake::{AlertState, StoredAlert};

use crate::auth::Principal;
use crate::error::{not_found, unprocessable, ApiError};
use crate::handlers::risks::{envs_for, keep_suppression, reason_in, who_acts};
use crate::sql_util::internal;
use crate::ApiState;

/// The most suggestions of an answer. Each of them was checked as a file is.
const MAX_SUGGESTIONS: usize = 20;

/// The suggestions of the lake, and why the daemon would not run some.
pub(crate) struct AlertTests {
    found: AlertSuggestions,
    /// The reason of the daemon, by the id of the suggestion.
    refused: BTreeMap<String, String>,
}

/// What the alerts and the incidents in the environments `envs` lead to. The newest
/// [`MAX_SUGGESTIONS`] tests went through the checks of a file that someone
/// registers here.
pub(crate) async fn alert_tests(
    state: &ApiState,
    envs: Vec<String>,
) -> Result<AlertTests, ApiError> {
    let lake = crate::drafts::read_lake(state, envs).await?;
    let found = tokio::task::spawn_blocking(move || lake.from_alerts())
        .await
        .map_err(|e| internal(format!("the generator failed: {e}")))?;
    let mut refused = BTreeMap::new();
    let suggested = found.all.iter().filter_map(|one| match &one.came_of_it {
        FromAlerts::Suggested { candidate, .. } => Some((&one.id, &candidate.draft)),
        _ => None,
    });
    for (id, draft) in suggested.take(MAX_SUGGESTIONS) {
        if let Err(answer) = crate::runs::checked(state, draft, &HashMap::new()).await? {
            let why = answer["error"].as_str().unwrap_or_default().to_string();
            refused.insert(id.clone(), why);
        }
    }
    Ok(AlertTests { found, refused })
}

/// That there is no test, why, and what a person can do.
pub(crate) fn no_test(why_not: &str, what_to_do: &str) -> Value {
    json!({"can_make": false, "why_not": why_not, "what_to_do": what_to_do})
}

impl AlertTests {
    /// Whether Tumult can make a test of `alert`, and else why not.
    pub(super) fn of(&self, alert: &StoredAlert) -> Value {
        if alert.state == AlertState::Unknown {
            return no_test(
                "No connector reads this alert any more, so Tumult can not tell if this alert \
                 ended.",
                &format!(
                    "Look for it in its tool. To let Tumult read it again, put the connector \
                     \"{}\" back into the connectors file with alerts in its list read, and start \
                     tumultd again.",
                    alert.connector.as_deref().unwrap_or_default()
                ),
            );
        }
        let sent: Value = serde_json::from_str(&alert.sent_json).unwrap_or(Value::Null);
        let told = sent["labels"]["tumult_symptom"].as_str();
        let service = alert.service.as_deref();
        match self
            .found
            .of(&alert.name, told, service, &alert.environment)
        {
            Ok(suggestion) => self.told_of(suggestion),
            Err(no) => no_test(&no.why_not, &no.what_to_do),
        }
    }

    /// Whether Tumult can make a test of an incident with the title `title`
    /// that is linked to `service`, and else why not.
    pub(crate) fn of_incident(&self, title: &str, service: &str, environment: &str) -> Value {
        match self.found.of_incident(title, service, environment) {
            Ok(suggestion) => self.told_of(suggestion),
            Err(no) => no_test(&no.why_not, &no.what_to_do),
        }
    }

    fn told_of(&self, one: &AlertSuggestion) -> Value {
        if let Some(why) = self.refused.get(&one.id) {
            return no_test(
                &format!("The daemon would not run the test: {why}"),
                "An admin changes what the reason names.",
            );
        }
        match &one.came_of_it {
            FromAlerts::Suggested { candidate, does } => json!({
                "can_make": true,
                "suggestion": one.id,
                "candidate": candidate.id,
                "does": does,
            }),
            FromAlerts::PutAway => {
                let mut told = no_test(
                    "A person put the suggestion away.",
                    &format!("Nothing. It comes back when {}.", one.alerted.again()),
                );
                told["suggestion"] = json!(one.id);
                told["put_away"] = json!(one.put_away);
                told
            }
            FromAlerts::NoTest(no) => no_test(&no.why_not, &no.what_to_do),
        }
    }

    /// The ones with a test that the daemon would run.
    fn suggested(&self) -> impl Iterator<Item = &AlertSuggestion> {
        self.found.all.iter().filter(|one| {
            matches!(one.came_of_it, FromAlerts::Suggested { .. })
                && !self.refused.contains_key(&one.id)
        })
    }

    fn put_away(&self) -> impl Iterator<Item = &AlertSuggestion> {
        let all = self.found.all.iter();
        all.filter(|one| one.came_of_it == FromAlerts::PutAway)
    }
}

/// `one` as the API shows it.
fn shown(one: &AlertSuggestion) -> Value {
    let mut told = json!({
        "id": one.id,
        "service": one.service,
        "environment": one.environment,
        "symptom": one.symptom,
        "says": one.says,
        "alerts": one.alerted,
        "came_back": one.came_back(),
        "put_away": one.put_away,
    });
    if let FromAlerts::Suggested { candidate, does } = &one.came_of_it {
        told["test"] = json!({
            "candidate": candidate.id,
            "function": candidate.function,
            "does": does,
            "shows": candidate.proves.hypothesis,
            "blast_radius": candidate.blast_radius,
            "on_a_service": candidate.on_a_service,
        });
    }
    told
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SuggestionsQuery {
    environment: Option<String>,
}

/// `GET /api/alerts/suggestions`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<SuggestionsQuery>,
) -> Result<Json<Value>, ApiError> {
    let tests = alert_tests(&state, envs_for(&principal, query.environment)?).await?;
    let suggested: Vec<Value> = tests.suggested().map(shown).collect();
    let put_away: Vec<Value> = tests.put_away().take(MAX_SUGGESTIONS).map(shown).collect();
    let total = suggested.len();
    let with_a_test = total + tests.put_away().count();
    Ok(Json(json!({
        "suggestions": suggested.into_iter().take(MAX_SUGGESTIONS).collect::<Vec<_>>(),
        "total": total,
        "put_away": put_away,
        "without_a_test": tests.found.all.len() - with_a_test,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PutAwayRequest {
    reason: String,
    /// Required only while sign-in is off.
    actor: Option<String>,
}

/// `POST /api/alerts/suggestions/{id}/put-away`: see the module docs.
pub(crate) async fn put_away(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(request): Json<PutAwayRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let reason = reason_in(&request.reason)?;
    let actor = who_acts(&principal, request.actor.as_deref())?;
    let tests = alert_tests(&state, principal.env_scopes.clone()).await?;
    if tests.put_away().any(|one| one.id == id) {
        return Err(unprocessable(
            "this suggestion is put away already. It comes back when it happens again",
        ));
    }
    if !tests.suggested().any(|one| one.id == id) {
        return Err(not_found(
            "no suggestion with this id that you may see. Load the page again: a run since may \
             have answered it",
        ));
    }
    let row = keep_suppression(&state, id, reason, actor, None).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": row.risk_id,
            "reason": row.reason,
            "actor": row.actor,
            "at_ns": row.at_ns,
        })),
    ))
}
