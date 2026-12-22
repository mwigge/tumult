//! What is due: DR tests, tests of the SLOs, and evidence that is too old
//! or was asked for and never came.

use serde_json::{json, Value};
use tumult_risk::model::{DAY_NS, STALE_AFTER_NS};

use super::answer::Answer;
use super::places::Place;
use super::risks::links_of;
use super::{field, fields, rows, text, Facts, Refused};

/// The rules of the risk scan that say that a proof is late.
const LATE_EVIDENCE: [&str; 3] = [
    "stale_evidence",
    "manual_exercise_overdue",
    "retest_after_change",
];

/// The most SLOs whose last test is read for one answer: each is a
/// question to the source.
const MAX_SLOS: usize = 25;

/// The targets whose DR test is not in order: due, overdue or never done.
struct DrDue {
    body: Value,
    late: Vec<Value>,
}

async fn dr_view(facts: &Facts<'_>, environment: Option<&str>) -> Result<DrDue, Refused> {
    // The page of the tests is not read here: the shortest will do.
    let query = [("environment", environment), ("limit", Some("1"))];
    let body = facts.get(&["dr"], &query).await?;
    let late = rows(&body, "targets")
        .iter()
        .filter(|target| text(target, "state") != Some("ok"))
        .cloned()
        .collect();
    Ok(DrDue { body, late })
}

/// A link to the last test of each of `targets` that was a run.
fn last_runs(targets: &[Value]) -> impl Iterator<Item = Place> + '_ {
    targets
        .iter()
        .filter_map(|target| text(target.get("last_test")?, "id"))
        .filter_map(|id| id.strip_prefix("automated:"))
        .map(|id| Place::Run(id.to_string()))
}

/// The DR due list.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn dr_due(facts: &Facts<'_>) -> Result<Answer, Refused> {
    let dr = dr_view(facts, None).await?;
    let links: Vec<Place> = last_runs(&dr.late).collect();
    Ok(Answer::new(json!({
        "as_of_ns": field(&dr.body, "as_of_ns"),
        "states": dr.body["summary"]["states"],
        "dr_tests": dr.late,
    }))
    .with_links(links))
}

/// How an SLO stands with its tests at `now_ns`, given the start of the
/// newest run that named it.
fn slo_state(last_ns: Option<i64>, now_ns: i64) -> &'static str {
    match last_ns {
        None => "never_tested",
        Some(last) if now_ns.saturating_sub(last) > STALE_AFTER_NS => "stale",
        Some(_) => "ok",
    }
}

/// The active SLOs whose last test is missing or stale, and what was not
/// read.
async fn slo_tests(
    facts: &Facts<'_>,
    environment: Option<&str>,
    now_ns: i64,
) -> Result<(Vec<Value>, Option<String>), Refused> {
    let body = facts.get(&["slos"], &[]).await?;
    let active: Vec<&Value> = rows(&body, "slos")
        .iter()
        .filter(|slo| text(slo, "status") == Some("active"))
        .filter(|slo| environment.is_none_or(|env| text(slo, "environment") == Some(env)))
        .collect();
    let cut = (active.len() > MAX_SLOS)
        .then(|| format!("slo_tests: {MAX_SLOS} of {} SLOs were read", active.len()));
    let mut late = Vec::new();
    for slo in active.into_iter().take(MAX_SLOS) {
        let Some(id) = text(slo, "id") else { continue };
        let runs = facts
            .get(&["slos", id, "runs"], &[("limit", Some("1"))])
            .await?;
        let last = rows(&runs, "runs").first();
        let last_ns = last.and_then(|run| run["started_at_ns"].as_i64());
        let state = slo_state(last_ns, now_ns);
        if state == "ok" {
            continue;
        }
        let mut row = fields(
            slo,
            &["id", "name", "service", "environment", "criticality"],
        );
        row["state"] = state.into();
        row["age_days"] = json!(last_ns.map(|last| (now_ns - last) / DAY_NS));
        row["last_test"] = json!(last);
        late.push(row);
    }
    Ok((late, cut))
}

/// Everything that is due now.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn due(facts: &Facts<'_>, environment: Option<&str>) -> Result<Answer, Refused> {
    let dr = dr_view(facts, environment).await?;
    let now_ns = dr.body["as_of_ns"].as_i64().unwrap_or_default();
    let (slos, cut) = slo_tests(facts, environment, now_ns).await?;
    let risks = facts.get(&["risks"], &[("env", environment)]).await?;
    let evidence: Vec<Value> = rows(&risks, "risks")
        .iter()
        .filter(|risk| text(risk, "rule").is_some_and(|rule| LATE_EVIDENCE.contains(&rule)))
        .cloned()
        .collect();
    let of_slos = slos
        .iter()
        .filter_map(|slo| text(slo.get("last_test")?, "run_id"))
        .map(|id| Place::Run(id.to_string()));
    let links: Vec<Place> = [Place::DrDue]
        .into_iter()
        .chain(last_runs(&dr.late))
        .chain(of_slos)
        .chain(links_of(&evidence))
        .collect();
    Ok(Answer::new(json!({
        "as_of_ns": now_ns,
        "dr_states": dr.body["summary"]["states"],
        "dr_tests": dr.late,
        "slo_tests": slos,
        "slo_rule": format!(
            "an SLO is stale when its last test is over {} days old, as evidence is in the risk \
             scan",
            STALE_AFTER_NS / DAY_NS
        ),
        "evidence": evidence,
    }))
    .with_links(links)
    .with_cut(cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_of_an_slo_is_stale_after_the_days_of_the_risk_scan() {
        let now = 100 * DAY_NS;
        assert_eq!(slo_state(None, now), "never_tested");
        assert_eq!(slo_state(Some(now - STALE_AFTER_NS), now), "ok");
        assert_eq!(slo_state(Some(now - STALE_AFTER_NS - 1), now), "stale");
        assert_eq!(slo_state(Some(now + 1), now), "ok");
    }
}
