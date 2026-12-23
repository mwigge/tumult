//! What is due: DR tests, tests of the SLOs, and evidence that is too old
//! or was asked for and never came.

use serde_json::{json, Value};
use tumult_risk::model::{DAY_NS, STALE_AFTER_NS};

use super::answer::{first_of, Answer, Empty};
use super::places::Place;
use super::risks::{judged_targets, links_of, no_risk};
use super::source::CALL_TIME;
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

/// How many of the newest runs that name an SLO are looked through for the
/// last one that tested it.
const RUNS_BACK: usize = 50;

/// The verdict of a run that proves nothing: it was aborted or interrupted.
const NO_EVIDENCE: &str = "no_evidence";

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

/// What it means that no DR test of `dr`, read for `environment`, is late.
fn no_dr_test(facts: &Facts<'_>, environment: Option<&str>, dr: &DrDue) -> Empty {
    match rows(&dr.body, "targets").len() {
        0 => facts.shows_no("a DR test or a plan for one", environment, || {
            Empty::NotKnown("no target has a DR test or a plan for one".to_string())
        }),
        targets => Empty::None(format!(
            "the DR tests of all {targets} targets are in order"
        )),
    }
}

/// The DR due list.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn dr_due(facts: &Facts<'_>) -> Result<Answer, Refused> {
    let dr = dr_view(facts, None).await?;
    let links: Vec<Place> = last_runs(&dr.late).collect();
    let means = no_dr_test(facts, None, &dr);
    Ok(Answer::new(json!({
        "as_of_ns": field(&dr.body, "as_of_ns"),
        "states": dr.body["summary"]["states"],
        "dr_tests": dr.late,
    }))
    .with_links(links)
    .with_empty("dr_tests", || means))
}

/// How an SLO stands with its tests at `now_ns`.
fn slo_state(last: &LastTest, now_ns: i64) -> &'static str {
    match last {
        LastTest::Never => "never_tested",
        LastTest::NotKnown => "not_known",
        LastTest::Run(run) if now_ns.saturating_sub(started(run)) > STALE_AFTER_NS => "stale",
        LastTest::Run(_) => "ok",
    }
}

/// The start of `run`.
fn started(run: &Value) -> i64 {
    run["started_at_ns"].as_i64().unwrap_or_default()
}

/// The newest run that tested an SLO.
#[derive(Debug, PartialEq)]
enum LastTest {
    /// This one.
    Run(Value),
    /// No run did.
    Never,
    /// The newest [`RUNS_BACK`] runs that name it prove nothing, and the
    /// older ones were not read.
    NotKnown,
}

/// The newest of `runs`, the newest first, that came to a verdict. A run
/// that was aborted or interrupted names the SLO and tests nothing.
fn last_test(runs: &[Value]) -> LastTest {
    let tested = runs
        .iter()
        .find(|run| text(run, "verdict") != Some(NO_EVIDENCE));
    match tested {
        Some(run) => LastTest::Run(run.clone()),
        None if runs.len() < RUNS_BACK => LastTest::Never,
        None => LastTest::NotKnown,
    }
}

/// The tests of the active SLOs.
struct SloTests {
    /// The SLOs with no test, or a stale one.
    late: Vec<Value>,
    /// How many are active.
    active: usize,
    /// Of how many the tests were read.
    read: usize,
}

impl SloTests {
    /// What was not read.
    fn cut(&self) -> Option<String> {
        let why = if self.read < self.active.min(MAX_SLOS) {
            format!(" were read within {} s", CALL_TIME.as_secs())
        } else {
            String::new()
        };
        first_of("SLOs read for slo_tests", self.read, self.active).map(|cut| cut + &why)
    }

    /// What it means that none is late, for the call that asked for
    /// `environment`.
    fn none(&self, facts: &Facts<'_>, environment: Option<&str>) -> Empty {
        if self.active == 0 {
            return facts.shows_no("an active SLO", environment, || {
                Empty::NotKnown("there is no active SLO".to_string())
            });
        }
        if self.read < self.active {
            return Empty::NotKnown(format!(
                "the tests of {} of {} active SLOs were read, and those are in order",
                self.read, self.active
            ));
        }
        Empty::None(format!(
            "each of the {} active SLOs has a recent test",
            self.active
        ))
    }
}

/// The active SLOs whose last test is missing or stale. When the time of
/// the call is over, what was read so far.
async fn slo_tests(
    facts: &Facts<'_>,
    environment: Option<&str>,
    now_ns: i64,
) -> Result<SloTests, Refused> {
    let body = facts.get(&["slos"], &[]).await?;
    let active: Vec<&Value> = rows(&body, "slos")
        .iter()
        .filter(|slo| text(slo, "status") == Some("active"))
        .filter(|slo| environment.is_none_or(|env| text(slo, "environment") == Some(env)))
        .collect();
    let mut tests = SloTests {
        late: Vec::new(),
        active: active.len(),
        read: 0,
    };
    let limit = RUNS_BACK.to_string();
    for slo in active.into_iter().take(MAX_SLOS) {
        let id = text(slo, "id").unwrap_or_default();
        let runs = match facts
            .get(&["slos", id, "runs"], &[("limit", Some(&limit))])
            .await
        {
            Ok(runs) => runs,
            Err(Refused::Late) => break,
            Err(refused) => return Err(refused),
        };
        tests.read += 1;
        let last = last_test(rows(&runs, "runs"));
        let state = slo_state(&last, now_ns);
        if state == "ok" {
            continue;
        }
        let mut row = fields(
            slo,
            &["id", "name", "service", "environment", "criticality"],
        );
        row["state"] = state.into();
        let run = match last {
            LastTest::Run(run) => run,
            LastTest::Never | LastTest::NotKnown => Value::Null,
        };
        row["age_days"] = json!((!run.is_null()).then(|| (now_ns - started(&run)) / DAY_NS));
        row["last_test"] = run;
        tests.late.push(row);
    }
    Ok(tests)
}

/// Everything that is due now.
///
/// # Errors
///
/// Returns [`Refused`] when the source gives no answer.
pub(crate) async fn due(facts: &Facts<'_>, environment: Option<&str>) -> Result<Answer, Refused> {
    let dr = dr_view(facts, environment).await?;
    let now_ns = dr.body["as_of_ns"].as_i64().unwrap_or_default();
    // The many reads of the SLOs come last: a slow source leaves them out
    // and not the rest.
    let risks = facts.get(&["risks"], &[("env", environment)]).await?;
    let slos = slo_tests(facts, environment, now_ns).await?;
    let evidence: Vec<Value> = rows(&risks, "risks")
        .iter()
        .filter(|risk| text(risk, "rule").is_some_and(|rule| LATE_EVIDENCE.contains(&rule)))
        .cloned()
        .collect();
    let of_slos = slos
        .late
        .iter()
        .filter_map(|slo| text(slo.get("last_test")?, "run_id"))
        .map(|id| Place::Run(id.to_string()));
    let links: Vec<Place> = [Place::DrDue]
        .into_iter()
        .chain(last_runs(&dr.late))
        .chain(of_slos)
        .chain(links_of(&evidence))
        .collect();
    let no_dr = no_dr_test(facts, environment, &dr);
    let no_slo = slos.none(facts, environment);
    let no_evidence = no_risk(facts, environment, judged_targets(&risks));
    let cut = slos.cut();
    Ok(Answer::new(json!({
        "as_of_ns": now_ns,
        "dr_states": dr.body["summary"]["states"],
        "dr_tests": dr.late,
        "slo_tests": slos.late,
        "slo_rule": format!(
            "an SLO is stale when its last test is over {} days old, as evidence is in the risk \
             scan. A run that was aborted or interrupted is no test",
            STALE_AFTER_NS / DAY_NS
        ),
        "evidence": evidence,
    }))
    .with_links(links)
    .with_cut(cut)
    .with_empty("dr_tests", || no_dr)
    .with_empty("slo_tests", || no_slo)
    .with_empty("evidence", || no_evidence))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_of_an_slo_is_stale_after_the_days_of_the_risk_scan() {
        let now = 100 * DAY_NS;
        let state = |at_ns: i64| slo_state(&LastTest::Run(json!({ "started_at_ns": at_ns })), now);
        assert_eq!(state(now - STALE_AFTER_NS), "ok");
        assert_eq!(state(now - STALE_AFTER_NS - 1), "stale");
        assert_eq!(state(now + 1), "ok");
        assert_eq!(slo_state(&LastTest::Never, now), "never_tested");
        assert_eq!(slo_state(&LastTest::NotKnown, now), "not_known");
    }

    #[test]
    fn the_last_test_is_the_newest_run_with_a_verdict() {
        let run = |id: &str, verdict: &str| json!({ "run_id": id, "verdict": verdict });
        let runs = [run("c", NO_EVIDENCE), run("b", "fail"), run("a", "pass")];
        assert_eq!(last_test(&runs), LastTest::Run(runs[1].clone()));
        assert_eq!(last_test(&[]), LastTest::Never);
        let nothing = vec![run("x", NO_EVIDENCE); RUNS_BACK];
        assert_eq!(last_test(&nothing[1..]), LastTest::Never);
        assert_eq!(last_test(&nothing), LastTest::NotKnown);
    }

    #[test]
    fn what_was_not_read_of_the_slos_is_told_with_its_reason() {
        let told = |active: usize, read: usize| {
            let tests = SloTests {
                late: Vec::new(),
                active,
                read,
            };
            let lake = Facts::of_the_lake(tokio::time::Instant::now());
            let none = match tests.none(&lake, None) {
                Empty::None(_) => "none",
                Empty::NotKnown(_) => "not known",
            };
            (tests.cut(), none)
        };
        assert_eq!(told(0, 0), (None, "not known"));
        assert_eq!(told(3, 3), (None, "none"));
        let list = "SLOs read for slo_tests";
        assert_eq!(
            told(3, 2),
            (
                Some(format!("{list}: the first 2 of 3 were read within 30 s")),
                "not known"
            )
        );
        assert_eq!(
            told(30, MAX_SLOS),
            (Some(format!("{list}: the first 25 of 30")), "not known")
        );
    }
}
