//! The risks: `GET /api/risks`, in the words of the daemon.

use serde_json::Value;

use super::answer::Answer;
use super::places::{checked_name, Place};
use super::{field, rows, text, Facts, Refused};

/// The open risks with their evidence, the ones that matter most first.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn risks(
    facts: &Facts<'_>,
    environment: Option<&str>,
    limit: usize,
) -> Result<Answer, Refused> {
    let mut body = facts.get(&["risks"], &[("env", environment)]).await?;
    let mut cut = None;
    if let Some(Value::Array(risks)) = body.get_mut("risks") {
        if risks.len() > limit {
            cut = Some(format!("risks: the first {limit} of {}", risks.len()));
            risks.truncate(limit);
        }
    }
    let links = links_of(rows(&body, "risks"));
    Ok(Answer::new(body).with_links(links).with_cut(cut))
}

/// A link to each of `risks`, and then to each run they rest on.
pub(super) fn links_of(risks: &[Value]) -> Vec<Place> {
    let ids = risks.iter().filter_map(|risk| text(risk, "id"));
    ids.map(|id| Place::Risk(id.to_string()))
        .chain(risks.iter().flat_map(runs_of))
        .collect()
}

/// The runs in the evidence of `risk`. A row with no name is the id of a
/// run; of the others only the last DR test names one, as `automated:<id>`.
fn runs_of(risk: &Value) -> Vec<Place> {
    rows(risk, "evidence")
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|row| match row.split_once('=') {
            None => Some(row),
            Some(("last_test", test)) => test.strip_prefix("automated:"),
            Some(_) => None,
        })
        .filter(|id| checked_name(id).is_ok())
        .map(|id| Place::Run(id.to_string()))
        .collect()
}

/// The risk `id`, open or accepted.
///
/// # Errors
///
/// Returns [`Refused`] when the caller sees no such risk, or the source
/// gives no answer.
pub(crate) async fn risk(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    let body = facts.get(&["risks"], &[]).await?;
    let risk = ["risks", "suppressed"]
        .iter()
        .flat_map(|list| rows(&body, list))
        .find(|risk| text(risk, "id") == Some(id))
        .ok_or_else(|| Refused::Request("no risk with this id".to_string()))?;
    let facts = serde_json::json!({ "as_of_ns": field(&body, "as_of_ns"), "risk": risk });
    Ok(Answer::new(facts).with_links(runs_of(risk)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runs_a_risk_rests_on_are_linked_and_its_other_evidence_is_not() {
        let risk = serde_json::json!({
            "id": "r_1",
            "evidence": [
                "run-1", "last_test=automated:run-2", "last_test=manual:rec-1", "calls=4", "", "..",
            ],
        });
        assert_eq!(
            links_of(&[risk]),
            [
                Place::Risk("r_1".into()),
                Place::Run("run-1".into()),
                Place::Run("run-2".into())
            ]
        );
    }
}
