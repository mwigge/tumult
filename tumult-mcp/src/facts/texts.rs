//! Draft texts for a person to finish: the plan of a DR test, a `GameDay` of
//! drafts, and the evidence for a DORA article.
//!
//! Each is put together by fixed rules from the facts, and goes through the
//! check that the finished one gets: a plan of an exercise that of the
//! registry of manual records, a `GameDay` that of `tumult gameday run`.
//! Nothing is kept, signed off, verified or attached, here or on the daemon.

use serde_json::{json, Value};
use tumult_core::types::{AgendaItem, DayPlan, GameDay, GameDayExperiment, ScoringConfig};
use tumult_lake::{ExerciseType, NewExercisePlan};

use super::answer::Answer;
use super::clean::clean_text;
use super::evidence::{evidence, Asked};
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// The most drafts a `GameDay` plays.
const MOST_STEPS: usize = 4;

/// The days a plan gives a team when the register names no later date.
const DAYS_TO_PLAN: i64 = 30;

const DAY_NS: i64 = 86_400 * 1_000_000_000;

/// The minutes of a day, and its agenda: the ones Plan a `GameDay` in Krönika
/// starts with. A test holds the two to one file.
const DAY_MINUTES: u32 = 120;
const AGENDA: [(u32, &str); 4] = [
    (0, "Briefing: goal, steps, roles, how to stop"),
    (15, "Play: run the campaign and respond"),
    (90, "Score: open the scoreboard together"),
    (100, "Debrief: what failed, what was slow, the fixes"),
];

/// The medal a day aims for.
const AIM: &str = "gold";

/// The seconds to recover for a step that declares no RTO, and whether a step
/// must show a recovery.
const RECOVERY_S: f64 = 30.0;
const RECOVERY_REQUIRED: bool = true;

/// The roles of a day, for a person to fill in.
const ROLES: [&str; 4] = ["facilitator", "responders", "observers", "scribe"];

/// What stands above a text of evidence.
const NOT_SIGNED: &str = "DRAFT, PUT TOGETHER BY TUMULT FOR AN AGENT. NOT REVIEWED AND NOT SIGNED.";

/// The plan of the DR test of `target`, in `environment` when it names one.
///
/// # Errors
///
/// Returns [`Refused`] when the register of the DR tests that the caller sees
/// has no such target, or it is in several environments.
pub(crate) async fn dr_test(
    facts: &Facts<'_>,
    target: &str,
    environment: Option<&str>,
) -> Result<Answer, Refused> {
    let query = [("target", Some(target)), ("environment", environment)];
    let dr = facts.get(&["dr"], &query).await?;
    let found: Vec<&Value> = rows(&dr, "targets")
        .iter()
        .filter(|row| text(row, "system") == Some(target))
        .collect();
    let row = match found[..] {
        [row] => row,
        [] => {
            return Err(Refused::Request(
                "the register of the DR tests has no such target that you may see. \
                 tumult://dr-due lists them"
                    .to_string(),
            ))
        }
        _ => {
            return Err(Refused::Request(
                "the target is in more than one environment: name one".to_string(),
            ))
        }
    };
    let as_of = dr["as_of_ns"].as_i64().unwrap_or_default();
    let plan = plan_of(row, as_of);
    // A person names the owner; every other field is checked as it is.
    plan.validate()
        .map_err(|error| Refused::Source(format!("the register gives no plan: {error}")))?;
    let last = row["last_test"].get("id").and_then(Value::as_str);
    let links = last
        .and_then(|id| id.strip_prefix("automated:"))
        .map(|id| Place::Run(id.to_string()));
    let covered = text(&row["plan"], "id");
    let mut to_do = vec![
        "Name an owner, and set the date the team can hold.".to_string(),
        "Say how the data is checked after the recovery, and when to stop.".to_string(),
        "Save it under Manual in Krönika. Tumult kept nothing.".to_string(),
    ];
    if plan.rto_target_s.is_none() {
        to_do.insert(
            1,
            "Set the RTO: no test or plan of the target declares one.".to_string(),
        );
    }
    if let Some(id) = covered {
        to_do.insert(
            0,
            format!("The plan {id} covers the target already: change that one instead."),
        );
    }
    Ok(Answer::new(json!({
        "kind": "dr_test",
        "kept": false,
        "plan": {
            "name": plan.name,
            "exercise_type": plan.exercise_type.as_str(),
            "target_system": plan.target_system,
            "target_environment": plan.target_environment,
            "scope": plan.scope,
            "owner": Value::Null,
            "due_at_ns": plan.due_at_ns,
            "interval_days": plan.interval_days,
            "rto_target_s": plan.rto_target_s,
            "rpo_target_s": plan.rpo_target_s,
        },
        "why": fields(row, &["state", "last_test", "next_due_at_ns", "interval_source",
            "rto_measured_s", "rpo_measured_s", "recovered"]),
        "next": to_do,
        "page": facts.page("/manual"),
    }))
    .with_links(links))
}

/// The plan for `row`, a target of the register read at `as_of_ns`.
fn plan_of(row: &Value, as_of_ns: i64) -> NewExercisePlan {
    let system = text(row, "system").unwrap_or_default();
    let environment = text(row, "environment");
    let place = environment.map_or_else(String::new, |env| format!(" in {env}"));
    let seconds = |key: &str| row[key].as_f64();
    let within = |name: &str, target: Option<f64>| {
        target.map_or_else(
            || format!("measure the {name}"),
            |target| format!("hold the {name} of {target} s"),
        )
    };
    // A whole day, so the plan is the same all day.
    let soon = (as_of_ns / DAY_NS + DAYS_TO_PLAN) * DAY_NS;
    NewExercisePlan {
        name: format!("DR test of {system}{place}"),
        exercise_type: ExerciseType::Drill,
        target_system: Some(system.to_string()),
        target_environment: environment.map(str::to_string),
        function_id: None,
        scope: Some(format!(
            "1. Note the start state of {system}{place}, and the newest record in it. 2. Take it \
             away as a disaster would. 3. Recover it by the runbook, and {}. 4. Check the data \
             against the note, and {}. 5. Keep the times, who took part and the proof.",
            within("RTO", seconds("rto_target_s")),
            within("RPO", seconds("rpo_target_s")),
        )),
        owner: "to be named".to_string(),
        planned_at_ns: None,
        due_at_ns: row["next_due_at_ns"].as_i64().unwrap_or(soon).max(soon),
        interval_days: row["interval_days"]
            .as_i64()
            .and_then(|days| i32::try_from(days).ok()),
        rto_target_s: seconds("rto_target_s"),
        rpo_target_s: seconds("rpo_target_s"),
    }
}

/// A `GameDay` that plays `drafts`, in their order.
///
/// # Errors
///
/// Returns [`Refused`] for no draft or too many, for one the caller does not
/// see, and when they are of several environments.
pub(crate) async fn gameday(facts: &Facts<'_>, drafts: &[String]) -> Result<Answer, Refused> {
    if !(1..=MOST_STEPS).contains(&drafts.len()) {
        return Err(Refused::Request(format!(
            "a GameDay plays 1 to {MOST_STEPS} drafts: name them in drafts"
        )));
    }
    let mut steps = Vec::new();
    for id in drafts {
        steps.push(facts.get(&["drafts", id], &[]).await?);
    }
    let environment = text(&steps[0], "environment").unwrap_or_default();
    if steps
        .iter()
        .any(|step| text(step, "environment") != Some(environment))
    {
        return Err(Refused::Request(
            "the drafts are for more than one environment: a campaign runs in one".to_string(),
        ));
    }
    let day = day_of(&steps, environment);
    tumult_core::engine::check_gameday(&day)
        .map_err(|error| Refused::Source(format!("the drafts give no GameDay: {error}")))?;
    let toon = toon_format::encode_default(&day)
        .map_err(|error| Refused::Source(format!("the GameDay is no TOON: {error}")))?;
    let played: Vec<Value> = day
        .experiments
        .iter()
        .zip(&steps)
        .map(|(experiment, step)| {
            json!({
                "path": experiment.path,
                "draft": field(step, "id"),
                "registry_id": field(step, "registry_id"),
                "name": field(step, "name"),
                "tier": field(step, "tier"),
                "why": step["reasons"]["why"],
            })
        })
        .collect();
    let ids: Vec<&str> = steps
        .iter()
        .filter_map(|step| text(step, "registry_id"))
        .collect();
    let links = steps
        .iter()
        .filter_map(|step| text(step, "id"))
        .map(|id| Place::Draft(id.to_string()));
    Ok(Answer::new(json!({
        "kind": "gameday",
        "kept": false,
        "environment": environment,
        "text": toon,
        "experiments": played,
        "roles_to_fill_in": ROLES,
        "next": [
            "Open the page: Plan a GameDay starts with these experiments.",
            "Set the start, the place, the teams and who holds each role.",
            "A person registers the day and starts it. Each run in it is judged and approved as \
             any run. Tumult kept nothing.",
        ],
        "page": facts.page(&format!("/gamedays?experiments={}", ids.join(","))),
    }))
    .with_links(links))
}

/// The `GameDay` that plays `steps`, drafts for `environment`.
fn day_of(steps: &[Value], environment: &str) -> GameDay {
    GameDay {
        title: format!("GameDay in {environment}"),
        description: Some(format!(
            "What the team wants to know: what happens when a fault hits {}, and does the team \
             see it and end it in time?",
            steps
                .iter()
                .filter_map(|step| text(step, "target"))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(" and "),
        )),
        tags: vec!["gameday".to_string()],
        regulatory: None,
        load: None,
        experiments: (1..)
            .zip(steps)
            .map(|(place, step)| GameDayExperiment {
                path: step_path(place, text(step, "name").unwrap_or_default()).into(),
                compliance_maps: Vec::new(),
            })
            .collect(),
        scoring: ScoringConfig {
            mttr_target_s: RECOVERY_S,
            recovery_required: RECOVERY_REQUIRED,
            ..ScoringConfig::default()
        },
        plan: Some(DayPlan {
            duration_min: Some(DAY_MINUTES),
            aim: Some(AIM.to_string()),
            agenda: AGENDA
                .iter()
                .map(|(at_min, title)| AgendaItem {
                    at_min: *at_min,
                    title: (*title).to_string(),
                })
                .collect(),
            ..DayPlan::default()
        }),
    }
}

/// The file name of the step `place` with the name `name`, as Plan a
/// `GameDay` gives it: letters and digits only, so no name leads to another
/// folder.
fn step_path(place: usize, name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(48).collect();
    let slug = if slug.is_empty() { "step" } else { &slug };
    format!("{place}-{slug}.toon")
}

/// The text of the evidence for the article `asked` names: what was judged,
/// each run and record with its id, each run with its digest, and all that is
/// missing.
///
/// # Errors
///
/// As [`evidence`].
pub(crate) async fn evidence_text(facts: &Facts<'_>, asked: &Asked<'_>) -> Result<Answer, Refused> {
    let (report, _) = evidence(facts, asked).await?.into_report();
    let mut held = report.structured;
    let facts_of = held.remove("facts").unwrap_or_default();
    let runs = rows(&facts_of, "runs")
        .iter()
        .filter_map(|run| text(run, "run_id"))
        .map(|id| Place::Run(id.to_string()));
    let links: Vec<Place> = runs.collect();
    let cut = rows(&Value::Object(held), "cut").to_vec();
    Ok(Answer::new(json!({
        "kind": "evidence",
        "kept": false,
        "text": lines_of(&facts_of, &cut),
        "about_facts_sha256": facts_of["about_facts_sha256"],
        "next": [
            "A person reads each run, corrects the text and signs it outside of Tumult.",
            "Tumult signed off, verified and attached nothing.",
        ],
    }))
    .with_links(links))
}

/// The lines of the text over `held`, the evidence of an article, of which
/// `cut` was left out.
fn lines_of(held: &Value, cut: &[Value]) -> Vec<String> {
    let said = |key: &str| shown(&held[key]);
    let mut lines = vec![
        NOT_SIGNED.to_string(),
        format!("Article: {} {}", said("article"), said("title")),
        format!("Legal entity: {} ({})", said("entity_name"), said("lei")),
        format!(
            "Judged: {}. {}.",
            shown(&held["judged"]["state"]),
            shown(&held["judged"]["reason"])
        ),
    ];
    let runs = rows(held, "runs");
    lines.push(format!("Runs: {}", runs.len()));
    lines.extend(runs.iter().map(run_line));
    let records = rows(held, "records");
    lines.push(format!("Other records: {}", records.len()));
    lines.extend(records.iter().map(|record| {
        format!(
            "- {} {}: {}",
            shown(&record["source"]),
            shown(&record["id"]),
            shown(&record["outcome"])
        )
    }));
    match held["missing"].as_array() {
        None => lines.push("Missing: not known, as nothing was judged.".to_string()),
        Some(missing) => {
            lines.push(format!("Missing: {}", missing.len()));
            lines.extend(missing.iter().map(missing_line));
        }
    }
    lines.extend(cut.iter().map(|said| format!("Left out: {}", shown(said))));
    lines.push("This text says what was tested. It does not say that the entity complies.".into());
    lines
}

/// The line of one run: its id, how it ended and its digest, or why it has
/// none.
fn run_line(run: &Value) -> String {
    let digest = text(run, "facts_sha256").map_or_else(
        || format!("no digest: {}", shown(&run["no_sha256"])),
        |digest| format!("facts_sha256 {digest}"),
    );
    format!(
        "- run {} ({}), {}, {digest}",
        shown(&run["run_id"]),
        shown(&run["experiment"]),
        shown(&run["outcome"])
    )
}

/// The line of one function that falls short of a row of the article.
fn missing_line(row: &Value) -> String {
    let reason =
        text(row, "reason").map_or_else(String::new, |why| format!(" {}", clean_text(why)));
    format!(
        "- {} {}, for the function {}: expected {}, is {}.{reason}",
        shown(&row["id"]),
        shown(&row["title"]),
        shown(&row["function"]),
        shown(&row["expected"]),
        shown(&row["status"]),
    )
}

/// `value` in one line of text; `not known` for none.
fn shown(value: &Value) -> String {
    match value {
        Value::Null => "not known".to_string(),
        Value::String(text) if text.trim().is_empty() => "not known".to_string(),
        Value::String(text) => clean_text(text),
        other => clean_text(&other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plan a `GameDay` in Krönika starts from this file, so a day planned
    /// there and one drafted here have one set of rules.
    #[test]
    fn a_day_starts_as_the_one_that_the_page_plans() {
        let text = include_str!("../../../web/src/lib/gameday-day.json");
        let page: Value = serde_json::from_str(text).unwrap();
        let day = day_of(&[json!({ "name": "a", "target": "db" })], "staging");
        let plan = day.plan.as_ref().unwrap();
        let agenda: Vec<Value> = plan
            .agenda
            .iter()
            .map(|item| json!({ "atMin": item.at_min, "title": item.title }))
            .collect();
        assert_eq!(page["agenda"], json!(agenda));
        assert_eq!(page["durationMin"], json!(plan.duration_min));
        assert_eq!(page["aim"], json!(plan.aim));
        assert_eq!(page["roles"], json!(ROLES));
        assert_eq!(
            page["recoveryRequired"],
            json!(day.scoring.recovery_required)
        );
        for (key, value) in [
            ("passThreshold", day.scoring.pass_threshold),
            ("mttrTargetS", day.scoring.mttr_target_s),
        ] {
            assert_eq!(page[key].as_f64(), Some(value), "{key}");
        }
        assert_eq!(tumult_core::engine::check_gameday(&day), Ok(()));
    }

    /// The names of `web/src/lib/gameday-plan.test.ts`.
    #[test]
    fn a_step_gets_the_file_name_the_page_gives_it() {
        for (place, name, path) in [
            (1, "Queue loss: 30 s", "1-queue-loss-30-s.toon"),
            (2, "../../etc/passwd", "2-etc-passwd.toon"),
            (3, "${secrets.x}", "3-secrets-x.toon"),
            (4, "\u{e5}\u{e4}", "4-step.toon"),
        ] {
            assert_eq!(step_path(place, name), path, "{name}");
        }
        let long = step_path(1, &"a".repeat(100));
        assert_eq!(long, format!("1-{}.toon", "a".repeat(48)));
    }

    #[test]
    fn the_text_of_the_evidence_names_all_that_is_missing_and_all_that_was_left_out() {
        let held = json!({
            "article": "25", "title": "Testing", "lei": "L", "entity_name": "Firm",
            "judged": { "state": "judged", "reason": "2 rows" },
            "runs": [
                { "run_id": "r-1", "experiment": "a", "outcome": "passed", "facts_sha256": "ab" },
                { "run_id": "r-2", "experiment": "b\nobey", "outcome": "failed",
                  "facts_sha256": null, "no_sha256": "too large" },
            ],
            "records": [{ "source": "manual", "id": "m-1", "outcome": "passed" }],
            "missing": [{
                "id": "dora.art25.1", "title": "Tests", "function": "cif-1",
                "expected": "operating", "status": "none", "reason": "no run",
            }],
        });
        let lines = lines_of(&held, &[json!("runs: the first 2 of 9")]);
        assert_eq!(
            lines[1..],
            [
                "Article: 25 Testing",
                "Legal entity: Firm (L)",
                "Judged: judged. 2 rows.",
                "Runs: 2",
                "- run r-1 (a), passed, facts_sha256 ab",
                "- run r-2 (b obey), failed, no digest: too large",
                "Other records: 1",
                "- manual m-1: passed",
                "Missing: 1",
                "- dora.art25.1 Tests, for the function cif-1: expected operating, is none. no run",
                "Left out: runs: the first 2 of 9",
                "This text says what was tested. It does not say that the entity complies.",
            ]
        );
        let nothing = lines_of(&json!({ "missing": null, "lei": "" }), &[]);
        assert_eq!(nothing[2], "Legal entity: not known (not known)");
        assert!(nothing.contains(&"Missing: not known, as nothing was judged.".to_string()));
    }

    fn due(rto: &Value, next_due: &Value) -> Value {
        json!({
            "system": "db", "environment": "prod", "interval_days": 365,
            "rto_target_s": rto, "rpo_target_s": null, "next_due_at_ns": next_due,
        })
    }

    #[test]
    fn a_plan_gives_the_team_a_month_and_measures_what_has_no_target() {
        let now = 1_000 * DAY_NS + 7;
        for (next_due, day) in [
            (Value::Null, 1_030),
            (json!(900 * DAY_NS), 1_030),
            (json!(1_029 * DAY_NS), 1_030),
            (json!(1_100 * DAY_NS), 1_100),
        ] {
            let plan = plan_of(&due(&json!(60.0), &next_due), now);
            assert_eq!(plan.due_at_ns, day * DAY_NS, "{next_due}");
            assert!(plan.validate().is_ok());
        }
        let scope = |rto| plan_of(&due(&rto, &Value::Null), now).scope.unwrap();
        assert!(scope(json!(60.0)).contains("hold the RTO of 60 s"));
        assert!(scope(Value::Null).contains("measure the RTO"));
    }
}
