//! The incidents a legal entity imported (DORA gap G8), as the score reads
//! them.
//!
//! [`from_lake`] makes each incident the lake keeps into an [`Incident`]:
//! its time, when it was over, its linked tests, and one [`Obligation`]
//! for each fact an incident row asks ([`IncidentFact`]). It reads only
//! the reports submitted and the links added by the as-of time. A field is
//! named by its number in the template of ITS (EU) 2025/302.
//!
//! | Fact | Met when | Due |
//! |---|---|---|
//! | records | a report holds a record of activities, or the temporary actions (3.34) | at once |
//! | lessons | a report holds the resolution (4.6), and a test is linked | at once |
//! | classified | the reports hold the time of classification (2.3) and the criteria (2.5), or a reclassification as non-major | at once |
//! | initial notification | it is submitted | 4 hours after classification, 24 hours after detection at the latest |
//! | intermediate report | it is submitted | 72 hours after the initial notification |
//! | final report | it is submitted | one month after the last intermediate report |
//!
//! The three reports are asked of a major incident only, so an incident
//! reclassified as non-major has no obligation for them. A report counts
//! once it is submitted, late or not: [`late`] says how late, as text.
//! Lateness rests only on times the files give. A report whose file gives
//! only a time it was sent by, such as the day of a report to
//! Finansinspektionen, and that time is past its deadline, is not late:
//! [`time_not_given`] says so instead.
//!
//! Pillar L reads [`closed`] and [`previously_tested`]. An incident closes
//! when every test linked to it has a passing run after the incident was
//! over. One with no linked test never closes.

use std::collections::BTreeMap;

use chrono::{DateTime, Months};
use tumult_core::compliance::incidents::{FieldValue, LinkKind, Report, Stage};
use tumult_core::compliance::IncidentFact;
use tumult_lake::{IncidentLink, IncidentVersion};

use super::model::{Evidence, Incident, Obligation, Outcome};

/// Nanoseconds in one minute.
const MINUTE_NS: i64 = 60_000_000_000;
/// Nanoseconds in one hour.
const HOUR_NS: i64 = 60 * MINUTE_NS;
/// The initial notification is due this long after the incident was
/// classified as major (RTS 2025/301 Art. 5(1)(a)).
pub const INITIAL_AFTER_CLASSIFICATION_NS: i64 = 4 * HOUR_NS;
/// The initial notification is due this long after the entity detected
/// the incident at the latest (RTS 2025/301 Art. 5(1)(a)).
pub const INITIAL_AFTER_DETECTION_NS: i64 = 24 * HOUR_NS;
/// The intermediate report is due this long after the initial
/// notification (RTS 2025/301 Art. 5(1)(b)).
pub const INTERMEDIATE_AFTER_INITIAL_NS: i64 = 72 * HOUR_NS;
/// The final report is due this many months after the last intermediate
/// report (RTS 2025/301 Art. 5(1)(c)).
pub const FINAL_AFTER_INTERMEDIATE_MONTHS: u32 = 1;

/// The incidents of the reports and links the lake keeps of one legal
/// entity, as they stood at `as_of_ns`, by reference. An incident with no
/// report submitted by then is left out.
#[must_use]
pub fn from_lake(
    versions: &[IncidentVersion],
    links: &[IncidentLink],
    as_of_ns: i64,
) -> Vec<Incident> {
    let mut reports: BTreeMap<&str, Vec<&IncidentVersion>> = BTreeMap::new();
    for version in versions
        .iter()
        .filter(|v| v.report.submitted_at_ns <= as_of_ns)
    {
        reports.entry(&version.reference).or_default().push(version);
    }
    reports
        .into_iter()
        .map(|(reference, mut kept)| {
            // Newest last: the higher stage, then the later submission,
            // then the later import. The sort is stable, so the order of
            // the lake decides a tie, as in the view `incident_latest`.
            kept.sort_by_key(|v| {
                (
                    v.report.stage.rank(),
                    v.report.submitted_at_ns,
                    v.recorded_at_ns,
                )
            });
            let reports: Vec<&Report> = kept.iter().map(|v| &v.report).collect();
            let linked: Vec<&IncidentLink> = links
                .iter()
                .filter(|l| l.reference == reference && l.added_at_ns <= as_of_ns)
                .collect();
            incident(reference, &reports, &linked)
        })
        .collect()
}

/// One incident of its reports, newest last, and its links.
fn incident(reference: &str, reports: &[&Report], links: &[&IncidentLink]) -> Incident {
    let newest = |id: &str| newest_time(reports, id);
    let first = |shows: &dyn Fn(&Report) -> bool| first_submitted(reports, shows);
    let at_ns = newest("3.2")
        .or_else(|| newest("2.2"))
        .or_else(|| newest("2.3"))
        .or_else(|| first(&|_| true))
        .unwrap_or_default();
    let ended_ns = ["3.3", "4.7", "4.8"]
        .into_iter()
        .filter_map(newest)
        .fold(at_ns, i64::max);
    let targets = |kind: LinkKind| -> Vec<String> {
        links
            .iter()
            .filter(|l| l.kind == kind)
            .map(|l| l.target.clone())
            .collect()
    };
    let first_test = links
        .iter()
        .filter(|l| l.kind == LinkKind::Test)
        .map(|l| l.added_at_ns)
        .min();
    let has = |id: &'static str| move |report: &Report| report.fields.get(id).is_some();
    let records = first(&|r| !r.records.is_empty() || has("3.34")(r));
    let lessons = both(first(&has("4.6")), first_test);
    let reclassified = first(&|r| r.stage == Stage::Reclassified);
    let classified = either(reclassified, both(first(&has("2.3")), first(&has("2.5"))));
    let mut obligations = vec![
        asked_at_once(IncidentFact::Records, records),
        asked_at_once(IncidentFact::Lessons, lessons),
        asked_at_once(IncidentFact::Classified, classified),
    ];
    let major = reports
        .last()
        .is_some_and(|r| r.stage != Stage::Reclassified);
    if major {
        obligations.extend(report_obligations(reports, at_ns));
    }
    Incident {
        id: reference.to_string(),
        functions: targets(LinkKind::Function),
        at_ns,
        ended_ns,
        tests: targets(LinkKind::Test),
        obligations,
    }
}

/// The obligations of the three reports of Art. 19(4), each due by RTS
/// 2025/301 Art. 5(1). A report not submitted takes the deadline of the
/// report before it as its start. A deadline that counts from a report
/// whose file gives no time of its own is not given either.
fn report_obligations(reports: &[&Report], at_ns: i64) -> [Obligation; 3] {
    let newest = |id: &str| newest_time(reports, id);
    let sent = |stage: Stage| first_sent(reports, &|r| r.stage == stage);
    let initial_due = [
        newest("2.3").map(|t| t + INITIAL_AFTER_CLASSIFICATION_NS),
        newest("2.2").map(|t| t + INITIAL_AFTER_DETECTION_NS),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(at_ns + INITIAL_AFTER_DETECTION_NS);
    let initial = sent(Stage::Initial);
    let (initial_at, initial_given) = initial.unwrap_or((initial_due, true));
    let intermediate_due = initial_at + INTERMEDIATE_AFTER_INITIAL_NS;
    let last_intermediate = reports
        .iter()
        .filter(|r| r.stage == Stage::Intermediate)
        .map(|r| (r.submitted_at_ns, r.time_given))
        .max();
    let (intermediate_at, intermediate_given) =
        last_intermediate.unwrap_or((intermediate_due, initial_given));
    let final_due = months_after(intermediate_at, FINAL_AFTER_INTERMEDIATE_MONTHS);
    [
        report_obligation(
            IncidentFact::InitialNotification,
            initial_due,
            true,
            initial,
        ),
        report_obligation(
            IncidentFact::IntermediateReport,
            intermediate_due,
            initial_given,
            sent(Stage::Intermediate),
        ),
        report_obligation(
            IncidentFact::FinalReport,
            final_due,
            intermediate_given,
            sent(Stage::Final),
        ),
    ]
}

/// The obligation of a report due at `due_ns`, and sent as `sent` says.
/// `due_given` says whether the files give the time its deadline counts
/// from.
fn report_obligation(
    fact: IncidentFact,
    due_ns: i64,
    due_given: bool,
    sent: Option<Sent>,
) -> Obligation {
    Obligation {
        fact,
        due_ns: Some(due_ns),
        met_ns: sent.map(|(at, _)| at),
        times_given: due_given && sent.is_none_or(|(_, given)| given),
    }
}

fn asked_at_once(fact: IncidentFact, met_ns: Option<i64>) -> Obligation {
    Obligation {
        fact,
        due_ns: None,
        met_ns,
        times_given: true,
    }
}

/// The time of the field `id` in the newest report that holds it.
fn newest_time(reports: &[&Report], id: &str) -> Option<i64> {
    reports.iter().rev().find_map(|r| match r.fields.get(id) {
        Some(FieldValue::Time(at)) => Some(*at),
        _ => None,
    })
}

/// When a report was sent, and whether its file gives that time: when it
/// does not, the time is the latest the report was sent by.
type Sent = (i64, bool);

/// When the first report that `shows` was sent. Of two reports sent at
/// one time, the one whose file gives the time comes first.
fn first_sent(reports: &[&Report], shows: &dyn Fn(&Report) -> bool) -> Option<Sent> {
    reports
        .iter()
        .filter(|r| shows(r))
        .map(|r| (r.submitted_at_ns, !r.time_given))
        .min()
        .map(|(at, untimed)| (at, !untimed))
}

/// When the first report that `shows` was submitted.
fn first_submitted(reports: &[&Report], shows: &dyn Fn(&Report) -> bool) -> Option<i64> {
    first_sent(reports, shows).map(|(at, _)| at)
}

/// When both facts were shown: the later of the two times.
fn both(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    Some(a?.max(b?))
}

/// When either fact was shown first.
fn either(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    [a, b].into_iter().flatten().min()
}

/// The same time of day `months` calendar months after `at_ns`, on the
/// last day of the month when the month is shorter.
fn months_after(at_ns: i64, months: u32) -> i64 {
    DateTime::from_timestamp_nanos(at_ns)
        .checked_add_months(Months::new(months))
        .and_then(|t| t.timestamp_nanos_opt())
        .unwrap_or(i64::MAX)
}

/// How late a report of `incident` was, or is, at `as_of_ns`, as text:
/// `None` when it was on time, is not due yet, has no deadline, or was
/// sent after it by a time the files do not give ([`time_not_given`]).
#[must_use]
pub fn late(incident: &Incident, obligation: &Obligation, as_of_ns: i64) -> Option<String> {
    let due = obligation.due_ns?;
    let report = report_name(obligation.fact);
    let id = &incident.id;
    if obligation.met(as_of_ns) {
        let met = obligation.met_ns?;
        return (met > due && obligation.times_given).then(|| {
            format!(
                "{id}: {report} sent {} after its deadline ({})",
                span_text(met - due),
                time_text(due)
            )
        });
    }
    (due < as_of_ns).then(|| format!("{id}: {report} not submitted, due {}", time_text(due)))
}

/// What a report of `incident` sent by `as_of_ns` says when it counts as
/// sent after its deadline by a time the files do not give: the time it
/// was sent by, or the time its deadline counts from, is not given, so
/// whether it was late is not known. `None` for any other report.
#[must_use]
pub fn time_not_given(
    incident: &Incident,
    obligation: &Obligation,
    as_of_ns: i64,
) -> Option<String> {
    let due = obligation.due_ns?;
    if obligation.times_given || !obligation.met(as_of_ns) {
        return None;
    }
    let met = obligation.met_ns?;
    (met > due).then(|| {
        format!(
            "{}: {} sent by {}, time not given (deadline {})",
            incident.id,
            report_name(obligation.fact),
            time_text(met),
            time_text(due)
        )
    })
}

/// The name of a fact in a sentence.
fn report_name(fact: IncidentFact) -> &'static str {
    match fact {
        IncidentFact::Records => "records of activities",
        IncidentFact::Lessons => "lessons",
        IncidentFact::Classified => "classification",
        IncidentFact::InitialNotification => "initial notification",
        IncidentFact::IntermediateReport => "intermediate report",
        IncidentFact::FinalReport => "final report",
    }
}

/// A length of time, rounded up to the minute: `1 d 2 h 5 min`.
fn span_text(ns: i64) -> String {
    let minutes = (ns + MINUTE_NS - 1) / MINUTE_NS;
    let parts = [
        (minutes / (24 * 60), "d"),
        (minutes % (24 * 60) / 60, "h"),
        (minutes % 60, "min"),
    ];
    let words: Vec<String> = parts
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect();
    words.join(" ")
}

/// A UTC time to the minute: `2026-03-02 13:00 UTC`.
fn time_text(ns: i64) -> String {
    DateTime::from_timestamp_nanos(ns)
        .format("%Y-%m-%d %H:%M UTC")
        .to_string()
}

/// Whether `incident` is closed at `as_of_ns`: it has a linked test, and
/// every linked test passed after the incident was over and by then.
#[must_use]
pub fn closed(incident: &Incident, evidence: &[Evidence], as_of_ns: i64) -> bool {
    let passed = |test: &String| {
        evidence.iter().any(|e| {
            is_test_of(e, test)
                && e.outcome == Outcome::Passed
                && e.at_ns > incident.ended_ns
                && e.at_ns <= as_of_ns
        })
    };
    !incident.tests.is_empty() && incident.tests.iter().all(passed)
}

/// Whether the failure mode of `incident` was tested before it occurred:
/// a test linked to it ran before, whatever its outcome.
#[must_use]
pub fn previously_tested(incident: &Incident, evidence: &[Evidence]) -> bool {
    incident.tests.iter().any(|test| {
        evidence
            .iter()
            .any(|e| is_test_of(e, test) && e.at_ns < incident.at_ns)
    })
}

/// Whether any of `evidence` is a test that a link to `test` names: a run
/// of the experiment of that title, or a manual record of a test
/// discipline of that name. A link that names none closes no incident
/// until one comes.
#[must_use]
pub fn test_known(evidence: &[Evidence], test: &str) -> bool {
    evidence.iter().any(|e| is_test_of(e, test))
}

/// Whether `evidence` is a test of the experiment `test`: a run, or a
/// manual record of a test discipline.
fn is_test_of(evidence: &Evidence, test: &str) -> bool {
    evidence.kind.is_some() && evidence.experiment == test
}

#[cfg(test)]
mod tests {
    use tumult_core::compliance::incidents::Fields;
    use tumult_core::compliance::{requirement, EntityProfile};

    use super::super::coverage::{CellState, Ctx, Matrix};
    use super::super::maturity::{self, Pillar, Scope};
    use super::super::model::{Function, IncidentFeed, Inputs, Tier, DAY_NS};
    use super::super::params::HouseParams;
    use super::*;

    /// 2027-01-15 08:00 UTC.
    const AS_OF: i64 = 1_800_000_000 * 1_000_000_000;
    const H: i64 = HOUR_NS;

    /// The rows of the three reports, with the name a reason gives each.
    const REPORTS: [(&str, IncidentFact, &str); 3] = [
        (
            "dora.art19.4.a",
            IncidentFact::InitialNotification,
            "initial notification",
        ),
        (
            "dora.art19.4.b",
            IncidentFact::IntermediateReport,
            "intermediate report",
        ),
        ("dora.art19.4.c", IncidentFact::FinalReport, "final report"),
    ];

    /// The rows of the facts asked from the time of the incident.
    const AT_ONCE: [(&str, IncidentFact); 3] = [
        ("dora.art11.8", IncidentFact::Records),
        ("dora.art13.3", IncidentFact::Lessons),
        ("dora.art18.1", IncidentFact::Classified),
    ];

    /// What a cell shows: its state, its value and its reason.
    type Shown = (CellState, f64, Option<String>);

    /// An incident of the whole legal entity a day before [`AS_OF`], with
    /// these obligations.
    fn incident(id: &str, obligations: Vec<Obligation>) -> Incident {
        Incident {
            id: id.to_string(),
            functions: Vec::new(),
            at_ns: AS_OF - DAY_NS,
            ended_ns: AS_OF - DAY_NS,
            tests: Vec::new(),
            obligations,
        }
    }

    /// The obligation of `fact`, due and met at these offsets from
    /// [`AS_OF`].
    fn owed(fact: IncidentFact, due: Option<i64>, met: Option<i64>) -> Obligation {
        Obligation {
            fact,
            due_ns: due.map(|d| AS_OF + d),
            met_ns: met.map(|m| AS_OF + m),
            times_given: true,
        }
    }

    /// [`owed`], with the time it was sent, or the time its deadline counts
    /// from, not given.
    fn owed_untimed(fact: IncidentFact, due: Option<i64>, met: Option<i64>) -> Obligation {
        Obligation {
            times_given: false,
            ..owed(fact, due, met)
        }
    }

    /// A full-framework entity of two functions with these incidents.
    fn inputs(incidents: Vec<Incident>) -> Inputs {
        let mut inputs = Inputs::empty(AS_OF, EntityProfile::full());
        inputs.functions = vec![
            Function::new("cif-0001", Tier::Critical),
            Function::new("cif-0002", Tier::Important),
        ];
        inputs.incidents = IncidentFeed::Connected(incidents);
        inputs
    }

    /// What the row `id` shows for the first function.
    fn cell(inputs: &Inputs, id: &str) -> Shown {
        let params = HouseParams::default();
        let req = requirement(id).unwrap_or_else(|| panic!("no row {id}"));
        let cell = Ctx::new(inputs, &params).evaluate(req, &inputs.functions[0], AS_OF);
        (cell.state, cell.v, cell.reason)
    }

    /// What a case wants of a cell: a value and a reason, or no events.
    fn want(value: Option<(f64, Option<&str>)>) -> Shown {
        match value {
            Some((v, reason)) => (CellState::Scored, v, reason.map(str::to_owned)),
            None => (CellState::NoEvents, 0.0, None),
        }
    }

    #[test]
    fn each_incident_row_is_unknown_without_the_feed_and_no_events_with_no_incident() {
        let mut blind = inputs(Vec::new());
        blind.incidents = IncidentFeed::NotConnected;
        let empty = inputs(Vec::new());
        let rows = AT_ONCE.map(|(id, _)| id).into_iter();
        for id in rows.chain(REPORTS.map(|(id, ..)| id)) {
            let unknown = Some("incident feed not connected".to_owned());
            assert_eq!(cell(&blind, id), (CellState::Unknown, 0.0, unknown), "{id}");
            assert_eq!(cell(&empty, id), want(None), "{id}");
        }
    }

    #[test]
    fn a_report_counts_once_submitted_and_its_lateness_is_only_text() {
        for (id, fact, name) in REPORTS {
            let late =
                format!("inc-1: {name} sent 2 h 30 min after its deadline (2027-01-14 22:00 UTC)");
            let overdue = format!("inc-1: {name} not submitted, due 2027-01-15 07:00 UTC");
            let cases = [
                ("on time", -10 * H, Some(-12 * H), Some((1.0, None))),
                (
                    "late",
                    -10 * H,
                    Some(-15 * H / 2),
                    Some((1.0, Some(late.as_str()))),
                ),
                ("at its deadline", -10 * H, Some(-10 * H), Some((1.0, None))),
                ("overdue", -H, None, Some((0.0, Some(overdue.as_str())))),
                ("due now", 0, None, Some((0.0, None))),
                ("not due yet", H, None, None),
                ("sent before it is due", H, Some(-H), Some((1.0, None))),
                ("sent at the as-of time", H, Some(0), Some((1.0, None))),
                (
                    "sent after the as-of time",
                    -H,
                    Some(H),
                    Some((0.0, Some(overdue.as_str()))),
                ),
            ];
            for (what, due, met, wanted) in cases {
                let incidents = vec![incident("inc-1", vec![owed(fact, Some(due), met)])];
                assert_eq!(cell(&inputs(incidents), id), want(wanted), "{id}: {what}");
            }
            let not_asked = vec![incident("inc-1", Vec::new())];
            assert_eq!(cell(&inputs(not_asked), id), want(None), "{id}: not asked");
        }
    }

    #[test]
    fn a_fact_asked_at_once_counts_from_the_time_of_the_incident() {
        for (id, fact) in AT_ONCE {
            let cases = [
                ("shown", Some(-H), 1.0),
                ("shown at the as-of time", Some(0), 1.0),
                ("not shown", None, 0.0),
                ("shown after the as-of time", Some(H), 0.0),
            ];
            for (what, met, v) in cases {
                let incidents = vec![incident("inc-1", vec![owed(fact, None, met)])];
                assert_eq!(
                    cell(&inputs(incidents), id),
                    want(Some((v, None))),
                    "{id}: {what}"
                );
            }
            let not_asked = vec![incident("inc-1", Vec::new())];
            assert_eq!(cell(&inputs(not_asked), id), want(None), "{id}: not asked");
        }
    }

    #[test]
    fn an_incident_counts_for_its_functions_and_inside_the_window() {
        let at = |days_ago: i64, functions: &[&str]| Incident {
            functions: functions.iter().map(|f| (*f).to_string()).collect(),
            at_ns: AS_OF - days_ago * DAY_NS,
            ..incident(
                "inc-1",
                vec![owed(IncidentFact::Classified, None, Some(-DAY_NS))],
            )
        };
        let cases = [
            ("of the whole entity", at(1, &[]), CellState::Scored),
            ("of the function", at(1, &["cif-0001"]), CellState::Scored),
            (
                "of another function",
                at(1, &["cif-0002"]),
                CellState::NoEvents,
            ),
            ("365 days old", at(365, &[]), CellState::Scored),
            ("366 days old", at(366, &[]), CellState::NoEvents),
            ("after the as-of time", at(-1, &[]), CellState::NoEvents),
        ];
        for (what, incident, state) in cases {
            assert_eq!(
                cell(&inputs(vec![incident]), "dora.art18.1").0,
                state,
                "{what}"
            );
        }
    }

    #[test]
    fn the_share_counts_each_incident_asked_and_joins_the_reasons() {
        let fact = IncidentFact::InitialNotification;
        let incidents = vec![
            incident("inc-1", vec![owed(fact, Some(-H), None)]),
            incident("inc-2", vec![owed(fact, Some(-2 * H), Some(-H))]),
            incident("inc-3", vec![owed(fact, Some(H), None)]),
        ];
        let reason = "inc-1: initial notification not submitted, due 2027-01-15 07:00 UTC; \
                      inc-2: initial notification sent 1 h after its deadline \
                      (2027-01-15 06:00 UTC)";
        assert_eq!(
            cell(&inputs(incidents), "dora.art19.4.a"),
            want(Some((0.5, Some(reason))))
        );
    }

    #[test]
    fn a_report_past_its_deadline_by_a_time_not_given_is_not_called_late() {
        for (id, fact, name) in REPORTS {
            let not_given = format!(
                "inc-1: {name} sent by 2027-01-15 00:30 UTC, time not given (deadline \
                 2027-01-14 22:00 UTC)"
            );
            let overdue = format!("inc-1: {name} not submitted, due 2027-01-15 07:00 UTC");
            let cases = [
                (
                    "sent by a time past its deadline",
                    -10 * H,
                    Some(-15 * H / 2),
                    Some((1.0, Some(not_given.as_str()))),
                    None,
                ),
                (
                    "sent by its deadline",
                    -10 * H,
                    Some(-12 * H),
                    Some((1.0, None)),
                    None,
                ),
                (
                    "sent by the time of its deadline",
                    -10 * H,
                    Some(-10 * H),
                    Some((1.0, None)),
                    None,
                ),
                (
                    "overdue",
                    -H,
                    None,
                    Some((0.0, Some(overdue.as_str()))),
                    Some(overdue.as_str()),
                ),
                (
                    "sent by a time after the as-of time",
                    -H,
                    Some(H),
                    Some((0.0, Some(overdue.as_str()))),
                    Some(overdue.as_str()),
                ),
            ];
            for (what, due, met, wanted, is_late) in cases {
                let obligation = owed_untimed(fact, Some(due), met);
                let one = incident("inc-1", vec![obligation]);
                assert_eq!(
                    late(&one, &obligation, AS_OF).as_deref(),
                    is_late,
                    "{id}: {what}"
                );
                let incidents = vec![one];
                assert_eq!(cell(&inputs(incidents), id), want(wanted), "{id}: {what}");
            }
            let given = owed(fact, Some(-10 * H), Some(-15 * H / 2));
            let one = incident("inc-1", vec![given]);
            assert_eq!(time_not_given(&one, &given, AS_OF), None, "{id}: given");
        }
    }

    /// A version of `inc-1` of `stage`, sent at `at` with the fields of
    /// the JSON `fields`, whose file gives that time or not.
    fn version(stage: Stage, at: &str, time_given: bool, fields: &str) -> IncidentVersion {
        let at_ns = DateTime::parse_from_rfc3339(at)
            .unwrap_or_else(|e| panic!("{at}: {e}"))
            .timestamp_nanos_opt()
            .unwrap_or_else(|| panic!("{at} fits"));
        IncidentVersion {
            reference: "inc-1".into(),
            authority_reference: None,
            report: Report {
                stage,
                submitted_at_ns: at_ns,
                time_given,
                fields: Fields::from_json(fields).unwrap_or_else(|e| panic!("{e}")),
                records: Vec::new(),
            },
            content_sha256: String::new(),
            source: "dora-its".into(),
            import_id: "imp-1".into(),
            recorded_at_ns: at_ns,
        }
    }

    /// Whether the times of each report obligation of the first incident
    /// of `versions` are given.
    fn timed(versions: &[IncidentVersion]) -> Vec<(IncidentFact, bool)> {
        from_lake(versions, &[], AS_OF)[0]
            .obligations
            .iter()
            .filter(|o| o.due_ns.is_some())
            .map(|o| (o.fact, o.times_given))
            .collect()
    }

    #[test]
    fn with_no_time_of_detection_the_initial_notification_is_due_a_day_after_it_occurred() {
        let occurred = r#"{"3.2": "2027-01-01T08:00:00Z"}"#;
        let initial = version(Stage::Initial, "2027-01-02T14:00:00Z", true, occurred);

        let incident = &from_lake(&[initial], &[], AS_OF)[0];

        let owed = incident
            .obligation(IncidentFact::InitialNotification)
            .unwrap_or_else(|| panic!("no initial notification asked"));
        assert_eq!(
            late(incident, owed, AS_OF).as_deref(),
            Some("inc-1: initial notification sent 6 h after its deadline (2027-01-02 08:00 UTC)")
        );
    }

    #[test]
    fn a_deadline_that_counts_from_a_time_not_given_is_not_given_either() {
        use IncidentFact::{FinalReport, InitialNotification, IntermediateReport};
        let classified = r#"{"2.3": "2027-01-01T08:00:00Z"}"#;
        let initial_by = version(Stage::Initial, "2027-01-01T23:59:59Z", false, classified);
        let initial_at = version(Stage::Initial, "2027-01-01T23:59:59Z", true, classified);
        let intermediate = version(Stage::Intermediate, "2027-01-05T10:00:00Z", true, "{}");
        let intermediate_by = version(Stage::Intermediate, "2027-01-05T10:00:00Z", false, "{}");

        let both = [initial_by.clone(), intermediate.clone()];
        assert_eq!(
            timed(&both),
            [
                (InitialNotification, false),
                (IntermediateReport, false),
                (FinalReport, true),
            ],
            "the intermediate report counts from the initial notification"
        );
        assert_eq!(
            timed(std::slice::from_ref(&initial_by)),
            [
                (InitialNotification, false),
                (IntermediateReport, false),
                (FinalReport, false),
            ],
            "an unsent report counts from the deadline before it"
        );
        assert_eq!(
            timed(&[initial_at.clone(), intermediate_by.clone()]),
            [
                (InitialNotification, true),
                (IntermediateReport, false),
                (FinalReport, false),
            ],
        );
        assert_eq!(
            timed(&[
                initial_by.clone(),
                initial_at,
                intermediate,
                intermediate_by
            ]),
            [
                (InitialNotification, true),
                (IntermediateReport, true),
                (FinalReport, true),
            ],
            "of two reports sent at one time, the one whose file gives it counts"
        );

        let incident = &from_lake(&both, &[], AS_OF)[0];
        let said: Vec<Option<String>> = incident
            .obligations
            .iter()
            .filter(|o| o.due_ns.is_some())
            .map(|o| time_not_given(incident, o, AS_OF))
            .collect();
        assert_eq!(
            said,
            [
                Some(
                    "inc-1: initial notification sent by 2027-01-01 23:59 UTC, time not given \
                     (deadline 2027-01-01 12:00 UTC)"
                        .to_string()
                ),
                Some(
                    "inc-1: intermediate report sent by 2027-01-05 10:00 UTC, time not given \
                     (deadline 2027-01-04 23:59 UTC)"
                        .to_string()
                ),
                None,
            ]
        );
    }

    #[test]
    fn a_span_is_rounded_up_to_the_minute() {
        const MIN: i64 = MINUTE_NS;
        let cases = [
            (1, "1 min"),
            (MIN, "1 min"),
            (MIN + 1, "2 min"),
            (60 * MIN, "1 h"),
            (150 * MIN, "2 h 30 min"),
            (24 * 60 * MIN, "1 d"),
            (26 * 60 * MIN + 5 * MIN, "1 d 2 h 5 min"),
            (3 * 24 * 60 * MIN + 7 * MIN, "3 d 7 min"),
        ];
        for (ns, text) in cases {
            assert_eq!(span_text(ns), text, "{ns}");
        }
    }

    #[test]
    fn a_month_later_keeps_the_time_and_ends_on_the_last_day_of_a_short_month() {
        let at = |text: &str| {
            DateTime::parse_from_rfc3339(text)
                .unwrap_or_else(|e| panic!("{text}: {e}"))
                .timestamp_nanos_opt()
                .unwrap_or_else(|| panic!("{text} fits"))
        };
        let cases = [
            ("2026-03-15T10:30:00Z", 1, "2026-04-15T10:30:00Z"),
            ("2026-01-31T12:00:00Z", 1, "2026-02-28T12:00:00Z"),
            ("2026-12-20T00:00:00Z", 1, "2027-01-20T00:00:00Z"),
            ("2026-01-31T12:00:00Z", 2, "2026-03-31T12:00:00Z"),
        ];
        for (from, months, to) in cases {
            assert_eq!(months_after(at(from), months), at(to), "{from} + {months}");
        }
        assert_eq!(months_after(i64::MAX, 1), i64::MAX, "past the end of time");
    }

    /// A test run of `experiment` with this outcome, `at` from [`AS_OF`].
    fn run(experiment: &str, outcome: Outcome, at: i64) -> Evidence {
        Evidence {
            experiment: experiment.to_string(),
            outcome,
            ..Evidence::run(&format!("{experiment}-{at}"), "cif-0001", "dr", AS_OF + at)
        }
    }

    /// The same run as a manual record that is no test.
    fn no_test(experiment: &str, at: i64) -> Evidence {
        Evidence {
            kind: None,
            ..run(experiment, Outcome::Passed, at)
        }
    }

    /// An incident 10 days before [`AS_OF`], over 9 days before it, that
    /// links these tests.
    fn linked(tests: &[&str]) -> Incident {
        Incident {
            at_ns: AS_OF - 10 * DAY_NS,
            ended_ns: AS_OF - 9 * DAY_NS,
            tests: tests.iter().map(|t| (*t).to_string()).collect(),
            ..incident("inc-1", Vec::new())
        }
    }

    #[test]
    fn an_incident_closes_when_every_linked_test_passed_after_it_was_over() {
        let ended = -9 * DAY_NS;
        let pass = |test: &str, at: i64| run(test, Outcome::Passed, at);
        let one = ["db-failover"];
        let two = ["db-failover", "restore"];
        let cases: [(&str, &[&str], Vec<Evidence>, bool); 12] = [
            (
                "no linked test",
                &[],
                vec![pass("db-failover", -DAY_NS)],
                false,
            ),
            (
                "a pass after",
                &one,
                vec![pass("db-failover", -DAY_NS)],
                true,
            ),
            (
                "a pass at the as-of time",
                &one,
                vec![pass("db-failover", 0)],
                true,
            ),
            (
                "a pass after the as-of time",
                &one,
                vec![pass("db-failover", 1)],
                false,
            ),
            (
                "a pass at its end",
                &one,
                vec![pass("db-failover", ended)],
                false,
            ),
            (
                "a pass during it",
                &one,
                vec![pass("db-failover", ended - 1)],
                false,
            ),
            (
                "a failed run after",
                &one,
                vec![run("db-failover", Outcome::Failed, -DAY_NS)],
                false,
            ),
            (
                "a partial run after",
                &one,
                vec![run("db-failover", Outcome::Partial, -DAY_NS)],
                false,
            ),
            (
                "a pass of another test",
                &one,
                vec![pass("restore", -DAY_NS)],
                false,
            ),
            (
                "a record that is no test",
                &one,
                vec![no_test("db-failover", -DAY_NS)],
                false,
            ),
            (
                "one of two tests passed",
                &two,
                vec![pass("db-failover", -DAY_NS)],
                false,
            ),
            (
                "both tests passed",
                &two,
                vec![pass("db-failover", -DAY_NS), pass("restore", -DAY_NS)],
                true,
            ),
        ];
        for (what, tests, evidence, is_closed) in cases {
            assert_eq!(
                closed(&linked(tests), &evidence, AS_OF),
                is_closed,
                "{what}"
            );
        }
    }

    #[test]
    fn an_incident_was_tested_before_when_a_linked_test_ran_before_it_occurred() {
        let at = -10 * DAY_NS;
        let cases = [
            (
                "a pass before",
                run("db-failover", Outcome::Passed, at - 1),
                true,
            ),
            (
                "a failed run before",
                run("db-failover", Outcome::Failed, at - DAY_NS),
                true,
            ),
            (
                "a run at its time",
                run("db-failover", Outcome::Passed, at),
                false,
            ),
            (
                "a run after",
                run("db-failover", Outcome::Passed, -DAY_NS),
                false,
            ),
            (
                "another test before",
                run("restore", Outcome::Passed, at - DAY_NS),
                false,
            ),
            (
                "a record that is no test",
                no_test("db-failover", at - DAY_NS),
                false,
            ),
        ];
        for (what, evidence, tested) in cases {
            let incident = linked(&["db-failover"]);
            assert_eq!(previously_tested(&incident, &[evidence]), tested, "{what}");
        }
        let before = [run("db-failover", Outcome::Passed, at - DAY_NS)];
        assert!(!previously_tested(&linked(&[]), &before), "no linked test");
    }

    #[test]
    fn a_test_is_known_by_a_run_or_a_test_record_of_its_exact_name() {
        let cases = [
            (
                "a failed run",
                run("db-failover", Outcome::Failed, -DAY_NS),
                true,
            ),
            (
                "a run of another title",
                run("db-failover-2", Outcome::Passed, -DAY_NS),
                false,
            ),
            (
                "a record that is no test",
                no_test("db-failover", -DAY_NS),
                false,
            ),
        ];
        for (what, evidence, known) in cases {
            assert_eq!(test_known(&[evidence], "db-failover"), known, "{what}");
        }
        assert!(!test_known(&[], "db-failover"), "no evidence");
    }

    #[test]
    fn pillar_l_rises_as_the_linked_test_passes_after_the_incident() {
        let params = HouseParams::default();
        let loop_closure = |evidence: Vec<Evidence>| {
            let mut inputs = inputs(vec![linked(&["db-failover"])]);
            inputs.evidence = evidence;
            let matrix = Matrix::build(&inputs, &params);
            maturity::assess(&matrix, Scope::Entity).pillars.loop_
        };
        // Open and never tested: 0.75 of none closed, 0.25 of none tested.
        assert_eq!(loop_closure(Vec::new()), Pillar::Value(0.0));
        // Closed by a pass after it: 0.75 of all closed.
        let after = run("db-failover", Outcome::Passed, -DAY_NS);
        assert_eq!(loop_closure(vec![after.clone()]), Pillar::Value(75.0));
        // A pass before it too: tested before, and the test missed it.
        let before = run("db-failover", Outcome::Passed, -20 * DAY_NS);
        assert_eq!(loop_closure(vec![before, after]), Pillar::Value(100.0));
    }
}
