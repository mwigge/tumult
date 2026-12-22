//! The evidence for a DORA article: the runs and the records the lake holds
//! for it, a digest of each run, and what is missing. Facts only: no text
//! of this module says what they mean.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::answer::Answer;
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// The most runs whose digest is made for one answer: each is a question to
/// the source.
const MAX_DIGESTS: usize = 20;

/// What the digest of a run is, and why it is not the hash of its journal.
const ABOUT_THE_DIGEST: &str = "facts_sha256 is the SHA-256 of what the lake holds of the run: \
     its evidence block in GET /api/experiments/{id}, as JSON with sorted keys and no spaces. \
     The same facts give the same digest.";
const JOURNAL_HASH: &str = "not kept in the lake: tumult run prints it when it writes the journal";

/// What the evidence is asked for.
#[derive(Default)]
pub(crate) struct Asked<'a> {
    pub(crate) article: &'a str,
    pub(crate) lei: Option<&'a str>,
    pub(crate) function: Option<&'a str>,
    pub(crate) environment: Option<&'a str>,
    pub(crate) year: Option<&'a str>,
}

/// The evidence of one article.
///
/// # Errors
///
/// Returns [`Refused`] when there is no such article, entity, function or
/// year, or the source gives no answer.
pub(crate) async fn evidence(facts: &Facts<'_>, asked: &Asked<'_>) -> Result<Answer, Refused> {
    let query = [
        ("lei", asked.lei),
        ("entity", asked.function),
        ("env", asked.environment),
        ("year", asked.year),
    ];
    let article = facts.get(&["dora", asked.article], &query).await?;
    let (mut runs, records) = held(&article);
    let cut = (runs.len() > MAX_DIGESTS).then(|| {
        format!(
            "facts_sha256: the first {MAX_DIGESTS} of {} runs",
            runs.len()
        )
    });
    for run in runs.iter_mut().take(MAX_DIGESTS) {
        if let Some(id) = text(run, "run_id").map(str::to_string) {
            run["facts_sha256"] = digest_of(facts, &id).await?.into();
        }
    }
    let links: Vec<Place> = runs
        .iter()
        .filter_map(|run| text(run, "run_id"))
        .map(|id| Place::Run(id.to_string()))
        .collect();
    let mut answer = fields(
        &article,
        &[
            "as_of_ns",
            "article",
            "title",
            "lei",
            "entity_name",
            "profile",
            "coverage",
            "unknown",
            "year",
            "scope_note",
            "disclaimer",
        ],
    );
    answer["runs"] = runs.into();
    answer["records"] = records.into();
    answer["missing"] = missing(&article).into();
    answer["about_facts_sha256"] = ABOUT_THE_DIGEST.into();
    answer["journal_sha256"] = JOURNAL_HASH.into();
    Ok(Answer::new(answer).with_links(links).with_cut(cut))
}

/// The SHA-256 of what the source holds of the run `id`, or `None` when it
/// has no journal of it, or does not show the run.
async fn digest_of(facts: &Facts<'_>, id: &str) -> Result<Option<String>, Refused> {
    let stored = match facts.get_as_stored(&["experiments", id], &[]).await {
        Ok(stored) => stored,
        Err(Refused::Request(_)) => return Ok(None),
        Err(refused) => return Err(refused),
    };
    let evidence = &stored["evidence"];
    Ok((!evidence.is_null()).then(|| tumult_auth::sha256_hex(&sorted(evidence).to_string())))
}

/// `value` with the keys of each object in order.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(sorted).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), sorted(value)))
            .collect::<BTreeMap<_, _>>()
            .into_iter()
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

/// The runs and the other records behind the cells of `article`, each once
/// with the rows it counts for, the newest first.
fn held(article: &Value) -> (Vec<Value>, Vec<Value>) {
    let mut found: Vec<Value> = Vec::new();
    for requirement in rows(article, "requirements") {
        for cell in rows(requirement, "entities") {
            for evidence in rows(cell, "evidence") {
                note(&mut found, evidence, &requirement["id"]);
            }
        }
    }
    found.sort_by_key(|row| std::cmp::Reverse(row["at_ns"].as_i64()));
    let (runs, mut records): (Vec<Value>, Vec<Value>) = found
        .into_iter()
        .partition(|row| text(row, "source") == Some("run"));
    for record in &mut records {
        if let Some(record) = record.as_object_mut() {
            let id = record.remove("run_id");
            record.insert("id".to_string(), id.unwrap_or_default());
        }
    }
    (runs, records)
}

/// Add `evidence`, which counts for the row `requirement`, to `found`.
fn note(found: &mut Vec<Value>, evidence: &Value, requirement: &Value) {
    let id = &evidence["evidence_id"];
    let known = found
        .iter_mut()
        .find(|row| row["run_id"] == *id && row["source"] == evidence["source"]);
    if let Some(row) = known {
        if let Some(rows) = row["counts_for"].as_array_mut() {
            if !rows.contains(requirement) {
                rows.push(requirement.clone());
            }
        }
        return;
    }
    let mut row = fields(
        evidence,
        &[
            "source",
            "experiment",
            "kind",
            "exercise_type",
            "outcome",
            "at_ns",
            "age_days",
        ],
    );
    row["run_id"] = id.clone();
    row["counts_for"] = json!([requirement]);
    found.push(row);
}

/// How far a status goes, or `None` for one that can not be told.
fn rank(status: Option<&str>) -> Option<usize> {
    ["none", "designed", "existing", "operating"]
        .iter()
        .position(|known| Some(*known) == status)
}

/// Each function that falls short of what a row of `article` expects, or
/// whose state is not known.
fn missing(article: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for requirement in rows(article, "requirements") {
        let expected = rank(text(requirement, "expected"));
        for cell in rows(requirement, "entities") {
            let status = text(cell, "status");
            let short = rank(status).is_some_and(|rank| Some(rank) < expected);
            if !short && status != Some("unknown") {
                continue;
            }
            let mut row = fields(
                requirement,
                &["id", "cite", "title", "expected", "window_days"],
            );
            row["function"] = field(cell, "entity_id");
            for key in ["status", "status_text", "days_until_operating", "reason"] {
                row[key] = field(cell, key);
            }
            out.push(row);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn an_article() -> Value {
        let ran =
            |id: &str, at_ns: i64| json!({ "evidence_id": id, "source": "run", "at_ns": at_ns });
        let record = json!({ "evidence_id": "rec", "source": "manual", "at_ns": 5 });
        let cell = |function: &str, status: &str, evidence: Value| json!({ "entity_id": function, "status": status, "evidence": evidence });
        json!({ "requirements": [
            { "id": "a", "expected": "existing", "entities": [
                cell("pay", "existing", json!([ran("old", 1), record])),
                cell("ship", "none", json!([])),
            ]},
            { "id": "b", "expected": "operating", "entities": [
                cell("pay", "existing", json!([ran("new", 9), ran("old", 1)])),
                cell("ship", "unknown", json!([])),
                cell("bill", "no_events", json!([])),
                cell("mail", "operating", json!([ran("old", 1)])),
            ]},
        ]})
    }

    #[test]
    fn each_run_is_told_once_with_every_row_it_counts_for_the_newest_first() {
        let (runs, records) = held(&an_article());
        let told: Vec<_> = runs
            .iter()
            .map(|run| (run["run_id"].clone(), run["counts_for"].clone()))
            .collect();
        assert_eq!(
            told,
            [
                (json!("new"), json!(["b"])),
                (json!("old"), json!(["a", "b"]))
            ]
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["id"], "rec");
        assert_eq!(records[0].get("run_id"), None);
    }

    #[test]
    fn what_falls_short_of_its_row_or_is_not_known_is_missing() {
        let told: Vec<_> = missing(&an_article())
            .iter()
            .map(|row| {
                ["id", "function", "status"].map(|key| row[key].as_str().unwrap().to_string())
            })
            .collect();
        assert_eq!(
            told,
            [
                ["a", "ship", "none"],
                ["b", "pay", "existing"],
                ["b", "ship", "unknown"]
            ]
        );
    }

    #[test]
    fn the_order_of_the_keys_does_not_change_a_digest() {
        let one: Value = serde_json::from_str(r#"{"b":[{"d":1,"c":2}],"a":0}"#).unwrap();
        assert_eq!(sorted(&one).to_string(), r#"{"a":0,"b":[{"c":2,"d":1}]}"#);
    }
}
