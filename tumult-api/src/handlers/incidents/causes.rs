//! What went wrong in an incident, and which test is missing.
//!
//! * `POST /api/incidents/{lei}/{ref}/causes/read {"text"}` (Operator): the
//!   symptoms that the text, such as a post-mortem, may speak of. The words
//!   of a fixed table propose them, and no model reads the text. Nothing is
//!   stored and nothing of the text is logged. The answer has the
//!   `proposals`, each with the sentence it comes from, and the
//!   `text_sha256` to confirm them with.
//! * `POST /api/incidents/{lei}/{ref}/causes {"symptom", "words",
//!   "text_sha256"}` (Operator): confirm one. Only a symptom and words of
//!   the table are taken, so no text from outside is stored. Without `words`
//!   and `text_sha256` the person names the symptom by hand.
//! * `DELETE /api/incidents/{lei}/{ref}/causes?symptom=` (Operator): take one
//!   back.
//! * `GET /api/incidents/{lei}/{ref}/causes` (Viewer): the confirmed
//!   `causes`, the `tests` of each on each service the incident is linked
//!   to, and the `symptoms` one can name by hand. A test was `tested` since
//!   the incident was over, or it is `missing`, with the `candidate` that
//!   `POST /api/drafts` makes a draft of for each environment. It is there to
//!   `run_again` when it ran before. Else there is `no_test`, with the same
//!   `why_not` and `what_to_do` as for an alert.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_compliance::dora::incident as derived;
use tumult_core::compliance::incidents::LinkKind;
use tumult_intelligence::generator::{Causes, NoTest, TestOfCause, TestState, ToMake};
use tumult_lake::{CauseChange, IncidentCause, Reader};

use super::{no_incident, on_writer, time};
use crate::auth::Principal;
use crate::error::{bad_request, store_error, ApiError};
use crate::handlers::alerts::suggestions::refused_of;
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// The longest text that is read, in characters: some 60 pages.
const TEXT_MAX_CHARS: usize = 200_000;

/// The largest body of a read, in bytes: the longest text in any script,
/// with its JSON.
pub const READ_MAX_BYTES: usize = 1024 * 1024;

/// The table of symptoms of this build.
fn table() -> Result<Causes, ApiError> {
    Causes::bundled().map_err(|e| internal(format!("the table of symptoms can not be read: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextToRead {
    text: String,
}

/// `POST /api/incidents/{lei}/{ref}/causes/read`: see the module docs.
pub(crate) async fn read(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path((lei, reference)): Path<(String, String)>,
    Json(TextToRead { text }): Json<TextToRead>,
) -> Result<Json<Value>, ApiError> {
    if text.trim().is_empty() {
        return Err(bad_request(
            "there is no text to read. Paste the post-mortem of the incident",
        ));
    }
    if text.chars().count() > TEXT_MAX_CHARS {
        return Err(bad_request(format!(
            "the text is longer than {TEXT_MAX_CHARS} characters. Paste only the part that says \
             what went wrong"
        )));
    }
    let (at, of) = (lei.clone(), reference.clone());
    let kept = with_reader(&state.db_path, move |reader| {
        Ok(ended_ns(reader, &at, &of)?.is_some())
    })
    .await?;
    if !kept {
        return Err(no_incident(&lei, &reference));
    }
    let causes = table()?;
    let answer = tokio::task::spawn_blocking(move || {
        json!({
            "text_sha256": tumult_auth::sha256_hex(&text),
            "proposals": causes.proposed_by(&text),
        })
    })
    .await
    .map_err(|e| internal(format!("the read of the text failed: {e}")))?;
    tracing::info!(
        name: "incidents.causes.read",
        {
            user.name = %principal.username,
            resilience.incident.reference = %reference,
            resilience.incident.proposals = answer["proposals"].as_array().map_or(0, Vec::len),
        },
        "a text about an incident was read"
    );
    Ok(Json(answer))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Confirmed {
    symptom: String,
    #[serde(default)]
    words: Vec<String>,
    text_sha256: Option<String>,
}

impl Confirmed {
    /// Refuse what is no symptom, word or digest of this build: these are
    /// kept and shown, so no other text may come in through them.
    fn checked(self, causes: &Causes) -> Result<Self, ApiError> {
        let Some(row) = causes.row(&self.symptom) else {
            let ids: Vec<&str> = causes.rows().iter().map(|row| row.id.as_str()).collect();
            return Err(bad_request(format!(
                "this symptom is not known. Name one of {}",
                ids.join(", ")
            )));
        };
        if !self.words.iter().all(|word| row.has_word(word)) {
            return Err(bad_request(format!(
                "words must come from the read of the text: one of them is no word of {}",
                row.id
            )));
        }
        let is_digest = |text: &String| {
            text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        };
        if !self.text_sha256.as_ref().is_none_or(is_digest) {
            return Err(bad_request(
                "text_sha256 is not the one that the read of the text gave",
            ));
        }
        Ok(self)
    }
}

/// Whether `change` changed a row; a 404 when the lake keeps no such
/// incident.
fn changed(change: CauseChange, lei: &str, reference: &str) -> Result<bool, ApiError> {
    match change {
        CauseChange::NoIncident => Err(no_incident(lei, reference)),
        CauseChange::Changed => Ok(true),
        CauseChange::Unchanged => Ok(false),
    }
}

/// `POST /api/incidents/{lei}/{ref}/causes`: see the module docs.
pub(crate) async fn confirm(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path((lei, reference)): Path<(String, String)>,
    Json(request): Json<Confirmed>,
) -> Result<Json<Value>, ApiError> {
    let Confirmed {
        symptom,
        words,
        text_sha256,
    } = request.checked(&table()?)?;
    let cause = IncidentCause {
        reference: reference.clone(),
        symptom: symptom.clone(),
        words,
        text_sha256,
        confirmed_by: principal.username.clone(),
        confirmed_at_ns: now_ns(),
    };
    let at = lei.clone();
    let change = on_writer(&state, move |writer| writer.confirm_cause(&at, &cause))
        .await?
        .map_err(store_error)?;
    let confirmed = changed(change, &lei, &reference)?;
    tracing::info!(
        name: "incidents.cause.confirmed",
        {
            user.name = %principal.username,
            resilience.incident.reference = %reference,
            resilience.incident.symptom = %symptom,
            resilience.incident.cause_confirmed = confirmed,
        },
        "cause of an incident confirmed"
    );
    Ok(Json(json!({ "confirmed": confirmed })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OneSymptom {
    symptom: String,
}

/// `DELETE /api/incidents/{lei}/{ref}/causes`: see the module docs.
pub(crate) async fn withdraw(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path((lei, reference)): Path<(String, String)>,
    Query(OneSymptom { symptom }): Query<OneSymptom>,
) -> Result<Json<Value>, ApiError> {
    let (at, of) = (lei.clone(), reference.clone());
    let change = on_writer(&state, move |writer| {
        writer.withdraw_cause(&at, &of, &symptom)
    })
    .await?
    .map_err(store_error)?;
    let withdrawn = changed(change, &lei, &reference)?;
    tracing::info!(
        name: "incidents.cause.withdrawn",
        {
            user.name = %principal.username,
            resilience.incident.reference = %reference,
            resilience.incident.cause_withdrawn = withdrawn,
        },
        "cause of an incident taken back"
    );
    Ok(Json(json!({ "withdrawn": withdrawn })))
}

/// When the incident `reference` of `lei` was over, as its reports tell, or
/// `None` when the lake keeps no such incident.
fn ended_ns(reader: &Reader, lei: &str, reference: &str) -> Result<Option<i64>, String> {
    let mut versions = reader.incident_versions(lei).map_err(|e| e.to_string())?;
    versions.retain(|version| version.reference == reference);
    let incidents = derived::from_lake(&versions, &[], i64::MAX);
    Ok(incidents.first().map(|incident| incident.ended_ns))
}

/// What the lake keeps of an incident for the tests of its causes.
struct Known {
    causes: Vec<IncidentCause>,
    services: Vec<String>,
    ended_ns: i64,
}

fn known(reader: &Reader, lei: &str, reference: &str) -> Result<Option<Known>, String> {
    let Some(ended_ns) = ended_ns(reader, lei, reference)? else {
        return Ok(None);
    };
    let links = reader.incident_links(lei).map_err(|e| e.to_string())?;
    let causes = reader.incident_causes(lei, reference);
    Ok(Some(Known {
        causes: causes.map_err(|e| e.to_string())?,
        services: links
            .into_iter()
            .filter(|link| link.reference == reference && link.kind == LinkKind::Service)
            .map(|link| link.target)
            .collect(),
        ended_ns,
    }))
}

/// `GET /api/incidents/{lei}/{ref}/causes`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Path((lei, reference)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let (at, of) = (lei.clone(), reference.clone());
    let known = with_reader(&state.db_path, move |reader| known(reader, &at, &of)).await?;
    let Some(known) = known else {
        return Err(no_incident(&lei, &reference));
    };
    let table = table()?;
    let says = |symptom: &str| table.row(symptom).map(|row| row.says.clone());
    let causes: Vec<Value> = known
        .causes
        .iter()
        .map(|cause| {
            json!({
                "symptom": cause.symptom,
                "says": says(&cause.symptom),
                "words": cause.words,
                "from_a_text": cause.text_sha256.is_some(),
                "confirmed_by": cause.confirmed_by,
                "confirmed_at": time(cause.confirmed_at_ns),
            })
        })
        .collect();
    let symptoms: Vec<Value> = table
        .rows()
        .iter()
        .map(|row| json!({ "symptom": row.id, "says": row.says }))
        .collect();
    let services = known.services.clone();
    let tests = tests_of(&state, known).await?;
    Ok(Json(json!({
        "causes": causes,
        "services": services,
        "tests": tests,
        "symptoms": symptoms,
    })))
}

/// The test of each cause on each service. The lake is asked only when there
/// is a cause.
async fn tests_of(state: &ApiState, known: Known) -> Result<Vec<Value>, ApiError> {
    if known.causes.is_empty() {
        return Ok(Vec::new());
    }
    let lake = crate::drafts::read_lake(state, Vec::new()).await?;
    let found = tokio::task::spawn_blocking(move || {
        let causes = known.causes.into_iter();
        let confirmed: Vec<String> = causes.map(|cause| cause.symptom).collect();
        lake.tests_for(&confirmed, &known.services, known.ended_ns)
    })
    .await
    .map_err(|e| internal(format!("the generator failed: {e}")))?;
    let to_make = found.iter().flat_map(|test| match &test.state {
        TestState::Missing(tests) => tests.as_slice(),
        _ => &[],
    });
    let refused = refused_of(state, to_make.map(|one| &one.candidate)).await?;
    Ok(found.iter().map(|test| shown(test, &refused)).collect())
}

/// `test` as the API shows it, without the ones of `refused`, which the daemon
/// would not run.
fn shown(test: &TestOfCause, refused: &BTreeMap<String, NoTest>) -> Value {
    let mut told = match &test.state {
        TestState::Tested { at_ns } => json!({ "state": "tested", "at_ns": at_ns }),
        TestState::RunAgain => json!({ "state": "run_again" }),
        TestState::NoTest(no) => no_test(no),
        TestState::Missing(tests) => missing(tests, refused),
    };
    told["service"] = json!(test.service);
    told["symptom"] = json!(test.symptom);
    told["says"] = json!(test.says);
    told
}

fn no_test(no: &NoTest) -> Value {
    json!({ "state": "no_test", "why_not": no.why_not, "what_to_do": no.what_to_do })
}

fn missing(tests: &[ToMake], refused: &BTreeMap<String, NoTest>) -> Value {
    let refusal = |one: &ToMake| refused.get(&one.candidate.id);
    let offered = tests
        .iter()
        .filter(|one| refusal(one).is_none())
        .map(|one| {
            json!({
                "candidate": one.candidate.id,
                "environment": one.candidate.environment.value,
                "does": one.does,
                "shows": one.candidate.proves.hypothesis,
            })
        })
        .collect();
    offered_or_why(offered, tests.iter().find_map(refusal))
}

/// The tests `offered`. When there is none, why the daemon refused them.
fn offered_or_why(offered: Vec<Value>, refusal: Option<&NoTest>) -> Value {
    match refusal {
        Some(no) if offered.is_empty() => no_test(no),
        _ => json!({ "state": "missing", "tests": offered }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_that_one_environment_refuses_is_offered_in_the_other() {
        let no = NoTest {
            why_not: "why".into(),
            what_to_do: "do".into(),
        };
        let state = |offered: &[&str], refusal| {
            let offered = offered.iter().map(|one| json!(one)).collect();
            offered_or_why(offered, refusal)["state"].clone()
        };
        assert_eq!(state(&["staging"], Some(&no)), "missing");
        assert_eq!(state(&["staging"], None), "missing");
        assert_eq!(state(&[], Some(&no)), "no_test");
    }
}
