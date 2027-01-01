//! What to test and the draft of it: the candidates of the generator
//! (`GET /api/candidates`) and the drafts the daemon keeps (`/api/drafts`).
//!
//! The daemon makes the draft, checks it as it checks a file, and says who
//! has to read it. Nothing here starts, binds or approves a run.

use serde_json::{json, Value};

use super::answer::{first_of, Answer, Empty};
use super::clean::{clean, clean_text};
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// What an answer gives of a candidate. Its draft is a call of its own.
const OF_A_CANDIDATE: [&str; 17] = [
    "id",
    "summary",
    "kind",
    "function",
    "target",
    "fits",
    "environment",
    "why",
    "proves",
    "blast_radius",
    "fault",
    "probe",
    "may_set",
    "tier",
    "on_a_service",
    "reads",
    "drafts",
];

/// What an answer gives of the reasons of a draft.
const OF_THE_REASONS: [&str; 9] = [
    "summary",
    "function",
    "why",
    "proves",
    "blast_radius",
    "fault",
    "probe",
    "rollback",
    "may_set",
];

/// The faults worth a run in `environment`, or in every one the caller sees:
/// at most `limit`, the most urgent first.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn suggestions(
    facts: &Facts<'_>,
    environment: Option<&str>,
    limit: usize,
) -> Result<Answer, Refused> {
    let most = limit.to_string();
    let query = [("env", environment), ("limit", Some(most.as_str()))];
    let found = facts.get(&["candidates"], &query).await?;
    let candidates: Vec<Value> = rows(&found, "candidates")
        .iter()
        .map(|candidate| fields(candidate, &OF_A_CANDIDATE))
        .collect();
    let targets = found["targets"].as_u64().unwrap_or_default();
    let given = candidates.len();
    // Below the limit every other fault is in the list of those not offered.
    let total = found["candidates_total"].as_u64().unwrap_or_default();
    let total = usize::try_from(total).unwrap_or(usize::MAX);
    let cut = (given == limit)
        .then(|| first_of("candidates", given, total))
        .flatten();
    let told = json!({
        "candidates": candidates,
        "not_offered": field(&found, "not_offered"),
        "unreadable": field(&found, "unreadable"),
        "next": "Show the candidates to a person. tumult_draft_experiment makes a draft of the \
                 one they pick, by its id. It runs nothing.",
    });
    Ok(Answer::new(told)
        .with_cut(cut)
        .with_empty("candidates", || {
            if targets == 0 {
                return facts.shows_no(
                    "a registered experiment that names its target",
                    environment,
                    || {
                        Empty::NotKnown(
                            "no registered experiment names a target, so there was nothing to \
                             suggest a fault for"
                                .to_string(),
                        )
                    },
                );
            }
            Empty::None(format!(
                "no rule gives a fault for the {targets} targets that you may see; not_offered \
                 says why a fault that fits is left out"
            ))
        })
        .with_empty("not_offered", || {
            Empty::None("no fault that a rule names was left out".to_string())
        })
        .with_empty("unreadable", || {
            Empty::None("no definition that you may see could not be read".to_string())
        }))
}

/// Make the draft of `candidate` with `values`, or find the one there is.
///
/// # Errors
///
/// Returns [`Refused`] when there is no daemon, no such candidate that the
/// caller may see, or a value its fault does not take.
pub(crate) async fn draft(
    facts: &Facts<'_>,
    candidate: &str,
    values: &std::collections::BTreeMap<String, String>,
) -> Result<Answer, Refused> {
    let body = json!({ "candidate": candidate, "values": values });
    let said = with_its_lines(facts.post_as_stored(&["drafts"], &body).await?);
    if said["valid"] == false {
        let refusals = super::requests::refusals_in(&said);
        return Ok(Answer::new(json!({
            "kept": false,
            "refusals": refusals,
            "next": ["The daemon would not run this, so it kept no draft. An admin changes what \
                      a refusal names, or a person picks another candidate."],
        })));
    }
    let mut told = told_of(facts, &said);
    told["kept"] = json!(true);
    told["new_version"] = field(&said, "made");
    Ok(Answer::new(told).with_links(link_to(&said)))
}

/// The draft `id`: its text, why it was made, and what a person has to do.
///
/// # Errors
///
/// Returns [`Refused`] when the caller sees no such draft.
pub(crate) async fn stored_draft(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    let draft = with_its_lines(facts.get_as_stored(&["drafts", id], &[]).await?);
    Ok(Answer::new(told_of(facts, &draft)))
}

/// One version of a draft.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct OfADraft {
    id: String,
    version: i64,
}

/// What a run of a draft is asked for with.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DraftedRun {
    /// The draft, and the version of it that this is.
    pub(crate) draft: OfADraft,
    pub(crate) registry_id: String,
    pub(crate) environment: String,
    pub(crate) target: Option<String>,
}

/// What the version `version` of the draft `id` runs as, and without one the
/// version that was asked for last.
///
/// # Errors
///
/// Returns [`Refused`] when there is no daemon, or the caller sees no such
/// draft or version.
pub(crate) async fn run_of(
    facts: &Facts<'_>,
    id: &str,
    version: Option<i64>,
) -> Result<DraftedRun, Refused> {
    let version = version.map(|version| version.to_string());
    let draft = facts
        .get(&["drafts", id], &[("version", version.as_deref())])
        .await?;
    let named = |key: &str| {
        text(&draft, key)
            .map(str::to_string)
            .ok_or_else(|| Refused::Source(format!("the daemon gave a draft with no {key}")))
    };
    let version = draft["version"]
        .as_i64()
        .ok_or_else(|| Refused::Source("the daemon gave a draft with no version".to_string()))?;
    Ok(DraftedRun {
        draft: OfADraft {
            id: named("id")?,
            version,
        },
        registry_id: named("registry_id")?,
        environment: named("environment")?,
        target: text(&draft, "target").map(str::to_string),
    })
}

/// `draft` as the daemon gives it, with every text cleaned. The text of the
/// experiment keeps its lines: on one line it would be no experiment.
fn with_its_lines(draft: Value) -> Value {
    let lines = text(&draft, "definition_toon").map(|toon| {
        let lines: Vec<String> = toon.split('\n').map(clean_text).collect();
        lines.join("\n")
    });
    let mut draft = clean(draft);
    if let Some(lines) = lines {
        draft["definition_toon"] = json!(lines);
    }
    draft
}

/// A link to `draft`, an object with its `id`.
pub(super) fn link_to(draft: &Value) -> Option<Place> {
    text(draft, "id").map(|id| Place::Draft(id.to_string()))
}

/// What a caller has to know of `draft`, as the daemon gives it.
fn told_of(facts: &Facts<'_>, draft: &Value) -> Value {
    let mut told = fields(
        draft,
        &[
            "version",
            "kind",
            "name",
            "environment",
            "target",
            "registry_id",
            "content_hash",
            "drafted_by",
            "client",
            "candidate",
            "tier",
            "bound",
            "reads",
            "next",
            "versions",
            "newest_version",
            "came_of_it",
        ],
    );
    told["draft"] = field(draft, "id");
    told["text"] = field(draft, "definition_toon");
    told["reasons"] = fields(&draft["reasons"], &OF_THE_REASONS);
    let id = text(draft, "id").unwrap_or_default();
    let id = super::places::escaped(id);
    let version = &draft["version"];
    told["page"] = json!(facts.page(&format!("/drafts/{id}?version={version}")));
    told
}
