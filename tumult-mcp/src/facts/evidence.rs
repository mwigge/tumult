//! The evidence for a DORA article: the runs and the records the lake holds
//! for it, a digest of each run, and what is missing. Facts only: no text
//! of this module says what they mean.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use tumult_api::mcp_reads::{MAX_PROBE_SAMPLES, MAX_RUN_ROWS, MAX_WINDOW_VALUES};

use super::answer::{first_of, Answer, Empty};
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// The most runs whose digest is made for one answer: each is a question to
/// the source.
const MAX_DIGESTS: usize = 20;

/// What the digest of a run is over, what it leaves out, and why it is not
/// the hash of the journal.
const ABOUT_THE_DIGEST: &str = "facts_sha256 is the SHA-256 of a run as the lake holds it: \
     {\"evidence\": .., \"experiment\": ..} of GET /api/experiments/{id}, as JSON with the keys of \
     every object in order and no spaces. evidence is the whole block. experiment is id, name, \
     status, target_system, target_technology and target_environment. It leaves out the spans, \
     logs and metrics of the run, and what a journal holds that the lake does not keep. The same \
     facts give the same digest.";
const JOURNAL_HASH: &str = "not kept in the lake: tumult run prints it when it writes the journal";

/// The fields of `experiment` that a digest is over.
const DIGESTED: [&str; 6] = [
    "id",
    "name",
    "status",
    "target_system",
    "target_technology",
    "target_environment",
];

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
    let digested = add_digests(facts, &mut runs).await?;
    let cut = first_of("runs with facts_sha256", digested, runs.len());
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
    let judged = judged(&article);
    let known = judged.state == "judged";
    answer["judged"] = json!({ "state": judged.state, "reason": judged.reason });
    answer["runs"] = runs.into();
    answer["records"] = records.into();
    // Nothing is missing only where something was judged.
    answer["missing"] = json!(known.then(|| missing(&article)));
    answer["about_facts_sha256"] = ABOUT_THE_DIGEST.into();
    answer["journal_sha256"] = JOURNAL_HASH.into();
    let none = |what: &str| {
        if known {
            return Empty::None(what.to_string());
        }
        Empty::NotKnown("nothing was judged for the article, see judged".to_string())
    };
    Ok(Answer::new(answer)
        .with_links(links)
        .with_cut(cut)
        .with_empty("runs", || {
            none("no run that you may see counts for the article")
        })
        .with_empty("records", || {
            none("no other record that you may see counts for the article")
        })
        .with_empty("missing", || {
            none("every row that was judged meets what it expects")
        }))
}

/// Whether an article was judged at all, and why not.
struct Judged {
    state: &'static str,
    reason: String,
}

/// How sure the answer for `article` is. An article is judged row by row,
/// for each function of the register: without a row that applies, or
/// without a function, nothing was judged, and nothing can be missing.
fn judged(article: &Value) -> Judged {
    let requirements = rows(article, "requirements");
    let cells: Vec<&Value> = requirements
        .iter()
        .flat_map(|requirement| rows(requirement, "entities"))
        .collect();
    let other = article["na_rows"].as_u64().unwrap_or_default();
    let profile = text(article, "profile").unwrap_or("unknown");
    let not_judged = |reason: String| Judged {
        state: "not_judged",
        reason,
    };
    if requirements.is_empty() && other > 0 {
        return Judged {
            state: "not_applicable",
            reason: format!(
                "none of the {other} rows of the article applies to the profile {profile} of the \
                 legal entity"
            ),
        };
    }
    if requirements.is_empty() {
        return not_judged("the registry of Tumult has no row for the article".to_string());
    }
    if cells.is_empty() {
        let register = text(article, "register_state").unwrap_or("none");
        return not_judged(format!(
            "there is no function to judge the article for that you may see: an article is \
             judged for the functions of the org file (register: {register}). Runs may be there \
             all the same: tumult_run_findings lists them"
        ));
    }
    if cells
        .iter()
        .all(|cell| text(cell, "status") == Some("no_events"))
    {
        return not_judged(
            "each row of the article asks about an event, such as an incident, and there is none \
             that you may see"
                .to_string(),
        );
    }
    let rest = if other > 0 {
        format!("; {other} more rows do not apply to the profile {profile}")
    } else {
        String::new()
    };
    Judged {
        state: "judged",
        reason: format!(
            "{} rows, for {} functions in all{rest}",
            requirements.len(),
            functions(&cells)
        ),
    }
}

/// How many functions `cells` are of.
fn functions(cells: &[&Value]) -> usize {
    cells
        .iter()
        .filter_map(|cell| text(cell, "entity_id"))
        .collect::<BTreeSet<_>>()
        .len()
}

/// Why a run gets no digest, for the runs after the first [`MAX_DIGESTS`].
fn past_the_most() -> String {
    format!("only the newest {MAX_DIGESTS} runs get one")
}

/// Add `facts_sha256` to each of the first [`MAX_DIGESTS`] of `runs`, or
/// why it has none in `no_sha256`. How many runs were read.
async fn add_digests(facts: &Facts<'_>, runs: &mut [Value]) -> Result<usize, Refused> {
    let mut read = 0;
    let mut late = false;
    for (at, run) in runs.iter_mut().enumerate() {
        let id = text(run, "run_id").unwrap_or_default().to_string();
        let digest = if late {
            Err(Refused::Late.told())
        } else if at >= MAX_DIGESTS {
            Err(past_the_most())
        } else {
            match facts.get_as_stored(&["experiments", &id], &[]).await {
                Ok(stored) => digest_of(&stored),
                Err(Refused::Late) => {
                    late = true;
                    Err(Refused::Late.told())
                }
                Err(refused @ (Refused::TooLarge | Refused::Request(_))) => Err(refused.told()),
                Err(refused @ Refused::Source(_)) => return Err(refused),
            }
        };
        read += usize::from(!late && at < MAX_DIGESTS);
        run["facts_sha256"] = json!(digest.as_ref().ok());
        run["no_sha256"] = json!(digest.err());
    }
    Ok(read)
}

/// The SHA-256 of `stored`, a run as the source holds it, or why it gets
/// none: a list that was cut would give two runs one digest.
fn digest_of(stored: &Value) -> Result<String, String> {
    let evidence = &stored["evidence"];
    if evidence.is_null() {
        return Err("the lake has no journal of the run".to_string());
    }
    if let Some(list) = at_its_limit(evidence) {
        return Err(format!("not all of the run was read: {list}"));
    }
    let mut digested = json!({
        "evidence": evidence,
        "experiment": fields(&stored["experiment"], &DIGESTED),
    });
    digested.sort_all_objects();
    Ok(tumult_auth::sha256_hex(&digested.to_string()))
}

/// The list of `evidence` that stops at the limit of the source.
fn at_its_limit(evidence: &Value) -> Option<String> {
    for list in ["steps", "objectives", "slos"] {
        if rows(evidence, list).len() >= MAX_RUN_ROWS {
            return Some(format!("the {list} stop at {MAX_RUN_ROWS}"));
        }
    }
    if rows(evidence, "probe_samples").len() >= MAX_PROBE_SAMPLES {
        return Some(format!("the probe samples stop at {MAX_PROBE_SAMPLES}"));
    }
    // A window is an object of its start and the values of its series.
    let values: usize = rows(&evidence["load"], "windows")
        .iter()
        .filter_map(Value::as_object)
        .map(|window| window.len().saturating_sub(1))
        .sum();
    (values >= MAX_WINDOW_VALUES)
        .then(|| format!("the values of the load windows stop at {MAX_WINDOW_VALUES}"))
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
        let digest = |text: &str| digest_of(&serde_json::from_str(text).unwrap()).unwrap();
        let one = r#"{"evidence":{"b":[{"d":1,"c":2}],"a":0},"experiment":{"name":"n","id":"i"}}"#;
        let two = r#"{"experiment":{"id":"i","name":"n"},"evidence":{"a":0,"b":[{"c":2,"d":1}]}}"#;
        assert_eq!(digest(one), digest(two));
        let digested = r#"{"evidence":{"a":0,"b":[{"c":2,"d":1}]},"experiment":{"id":"i","name":"n","status":null,"target_environment":null,"target_system":null,"target_technology":null}}"#;
        assert_eq!(digest(one), tumult_auth::sha256_hex(digested));
    }

    #[test]
    fn a_run_whose_lists_stop_at_a_limit_gets_no_digest_and_the_reason() {
        let stored = |evidence: Value| json!({ "experiment": { "id": "r" }, "evidence": evidence });
        let list = |count: usize| vec![json!({}); count];
        let window = json!({ "ts_ns": 1, "a": 1.0, "b": 2.0 });
        let windows = |count: usize| json!({ "load": { "windows": vec![window.clone(); count] } });
        for (evidence, said) in [
            (
                json!({ "steps": list(MAX_RUN_ROWS) }),
                "the steps stop at 2000",
            ),
            (
                json!({ "slos": list(MAX_RUN_ROWS) }),
                "the slos stop at 2000",
            ),
            (
                json!({ "probe_samples": list(MAX_PROBE_SAMPLES) }),
                "the probe samples stop at 5000",
            ),
            (
                windows(MAX_WINDOW_VALUES / 2),
                "the values of the load windows stop at 20000",
            ),
            (Value::Null, "the lake has no journal of the run"),
        ] {
            let refused = digest_of(&stored(evidence)).expect_err(said);
            assert!(refused.contains(said), "{refused}");
        }
        for whole in [
            json!({ "steps": list(MAX_RUN_ROWS - 1) }),
            json!({ "probe_samples": list(MAX_PROBE_SAMPLES - 1) }),
            windows(MAX_WINDOW_VALUES / 2 - 1),
        ] {
            assert!(digest_of(&stored(whole)).is_ok());
        }
    }

    #[test]
    fn an_article_says_whether_it_was_judged() {
        let state = |article: &Value| {
            let judged = judged(article);
            (judged.state, judged.reason)
        };
        let row = |cells: Value| json!({ "id": "a", "entities": cells });
        let (told, why) = state(&an_article());
        assert_eq!(
            (told, why.as_str()),
            ("judged", "2 rows, for 4 functions in all")
        );
        let cell = |status: &str| json!({ "entity_id": "pay", "status": status });
        for (article, expected, said) in [
            (
                json!({ "requirements": [], "na_rows": 3, "profile": "full" }),
                "not_applicable",
                "none of the 3 rows of the article applies to the profile full",
            ),
            (
                json!({ "requirements": [] }),
                "not_judged",
                "no row for the article",
            ),
            (
                json!({ "requirements": [row(json!([]))], "register_state": "invalid" }),
                "not_judged",
                "(register: invalid)",
            ),
            (
                json!({ "requirements": [row(json!([cell("no_events")]))] }),
                "not_judged",
                "such as an incident",
            ),
            (
                json!({
                    "requirements": [row(json!([cell("no_events"), cell("none")]))],
                    "na_rows": 2, "profile": "simplified",
                }),
                "judged",
                "2 more rows do not apply to the profile simplified",
            ),
        ] {
            let (told, why) = state(&article);
            assert_eq!(told, expected, "{why}");
            assert!(why.contains(said), "{why}");
        }
    }
}
