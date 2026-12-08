//! What a run cost each SLO its objectives name, and how its outage reads
//! against the RTS 2024/1772 preset.

use tumult_core::slo::{LimbReading, RtsReading, SloImpact, RTS_2024_1772};
use tumult_core::types::Journal;

use super::fmt::{fact, facts, number, percent, seconds, section, table, text, tr};

/// The section of the SLOs the run named. Nothing for a run that named
/// none.
pub(super) fn slos(journal: &Journal) -> String {
    if journal.slo_impacts.is_empty() {
        return String::new();
    }
    let rows: String = journal.slo_impacts.iter().map(budget_row).collect();
    let readings: String = journal.slo_impacts.iter().map(rts).collect();
    let body = [
        "<p>What this run cost each SLO its objectives name. A run is shorter than the \
         window of an SLO, so it shows the cost, not whether the SLO is met.</p>\n"
            .to_string(),
        table(
            &[
                "SLO",
                "Objectives",
                "Bad events",
                "Burn rate",
                "Budget burned",
                "Downtime seen",
            ],
            &rows,
        ),
        readings,
    ]
    .concat();
    section("slos", "SLO budget", &body)
}

/// A time in the largest units that read well: hours and minutes from an
/// hour on.
fn long_time(value: f64) -> String {
    if value < 3_600.0 {
        return seconds(value);
    }
    let minutes = (value / 60.0).round();
    let hours = (minutes / 60.0).floor();
    format!("{hours:.0} h {:.0} min", minutes - hours * 60.0)
}

fn budget_row(impact: &SloImpact) -> String {
    let none = || "no events".to_string();
    let downtime = match (impact.downtime_seen_s, impact.recovered) {
        (None, _) => none(),
        (Some(_), None) => "none".to_string(),
        (Some(seen), Some(true)) => long_time(seen),
        (Some(seen), Some(false)) => format!("at least {}, not recovered", long_time(seen)),
    };
    tr(
        false,
        &[
            format!(
                "<code>{}</code> {} % over {} days",
                text(&impact.slo_id),
                number(impact.target * 100.0),
                impact.window_days
            ),
            text(&impact.objectives.join(", ")),
            format!("{} of {}", impact.bad_events, impact.valid_events),
            impact.burn_rate.map_or_else(none, number),
            impact.budget_burned.map_or_else(none, percent),
            downtime,
        ],
    )
}

/// The outage of the run read against the RTS 2024/1772 preset. Nothing
/// when the run saw no outage.
fn rts(impact: &SloImpact) -> String {
    let Some(reading) = &impact.rts else {
        return String::new();
    };
    let rows: String = reading.limbs.iter().map(limb_row).collect();
    [
        format!(
            "<h3>RTS 2024/1772: <code>{}</code></h3>\n<p>{}</p>\n",
            text(&impact.slo_id),
            verdict(reading)
        ),
        facts(&times(reading)),
        table(
            &["Limb", "Limit", "Holds", "Time left to act", "Met"],
            &rows,
        ),
    ]
    .concat()
}

/// What the reading says of the criterion, in one sentence. It never says
/// an outage is major: the other criteria are not in a run.
fn verdict(reading: &RtsReading) -> &'static str {
    match reading.criterion_met {
        Some(true) => {
            "Handled as fast as in this run, this outage would meet the duration and \
             downtime criterion of Art. 9(3) of RTS 2024/1772: 1 of the 2 criteria \
             Art. 8(1)(b) needs for a major incident. This is a reading aid, not a \
             classification."
        }
        Some(false) => {
            "Handled as fast as in this run, this outage would not meet the duration \
             and downtime criterion of Art. 9(3) of RTS 2024/1772."
        }
        None if reading.time_to_detect_s.is_none() => {
            "No alert of the SLO would fire at the error share of this outage, so the \
             run cannot tell how long it would last."
        }
        None => {
            "The run does not say whether the service supports critical or important \
             functions: set target.criticality to read the downtime limb."
        }
    }
}

fn times(reading: &RtsReading) -> String {
    let detect = match (reading.time_to_detect_s, &reading.detected_by) {
        (Some(detect), Some(alert)) => {
            format!("{}, by the alert {}", long_time(detect), text(alert))
        }
        _ => "no alert would fire".to_string(),
    };
    let critical = match reading.critical_service {
        Some(true) => "yes",
        Some(false) => "no",
        None => "not said",
    };
    [
        fact("Supports critical or important functions", critical),
        fact("Time to detect", &detect),
        fact(
            "Time to act",
            &format!(
                "{}, as the reading takes it",
                seconds(reading.time_to_act_s)
            ),
        ),
        fact("Time to recover", &long_time(reading.time_to_recover_s)),
        fact(
            "Projected downtime",
            &reading
                .projected_downtime_s
                .map_or_else(|| "not known".to_string(), long_time),
        ),
    ]
    .concat()
}

fn yes_no_unknown(value: Option<bool>) -> String {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "not known",
    }
    .to_string()
}

fn limb_row(reading: &LimbReading) -> String {
    let limb = RTS_2024_1772
        .iter()
        .find(|limb| limb.id == reading.limb)
        .map_or_else(
            || text(&reading.limb),
            |limb| format!("{}: {}", limb.paragraph, lower_first(limb.says)),
        );
    let left = reading.time_left_to_act_s.map_or_else(
        || "not known".to_string(),
        |left| {
            if left > 0.0 {
                long_time(left)
            } else {
                "none".to_string()
            }
        },
    );
    tr(
        reading.met == Some(true),
        &[
            limb,
            format!("{} h", number(reading.over_s / 3_600.0)),
            yes_no_unknown(reading.applies),
            left,
            yes_no_unknown(reading.met),
        ],
    )
}

/// `sentence` with its first letter in lower case.
fn lower_first(sentence: &str) -> String {
    let mut chars = sentence.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use tumult_core::slo::{read_rts, Outage, TIME_TO_ACT_S};

    use super::{limb_row, long_time, verdict, RtsReading};

    /// The reading of an outage with `recover_s` of downtime. The alert
    /// `page` detects it after `detect_s`, when that is some.
    fn reading(
        critical_service: Option<bool>,
        detect_s: Option<f64>,
        recover_s: f64,
    ) -> RtsReading {
        read_rts(&Outage {
            critical_service,
            detected: detect_s.map(|detect| (detect, "page".to_string())),
            time_to_act_s: TIME_TO_ACT_S,
            time_to_recover_s: recover_s,
        })
    }

    #[test]
    fn a_time_from_one_hour_on_is_written_in_hours_and_minutes() {
        let written: Vec<String> = [3_599.0, 3_600.0, 6_600.0]
            .into_iter()
            .map(long_time)
            .collect();

        assert_eq!(written, ["59 min 59 s", "1 h 0 min", "1 h 50 min"]);
    }

    #[test]
    fn an_outage_no_alert_would_detect_reads_as_one_whose_length_is_not_known() {
        let undetected = reading(Some(true), None, 600.0);

        assert_eq!(undetected.criterion_met, None);
        assert_eq!(
            verdict(&undetected),
            "No alert of the SLO would fire at the error share of this outage, so the \
             run cannot tell how long it would last."
        );
    }

    #[test]
    fn a_detected_outage_of_a_service_of_unknown_criticality_asks_for_the_criticality() {
        let detected = reading(None, Some(120.0), 7_000.0);

        assert_eq!(detected.criterion_met, None);
        assert_eq!(
            verdict(&detected),
            "The run does not say whether the service supports critical or important \
             functions: set target.criticality to read the downtime limb."
        );
    }

    #[test]
    fn a_limb_with_no_time_left_to_act_says_none() {
        let limbs = reading(Some(true), Some(200.0), 7_000.0).limbs;

        assert_eq!(limbs[1].time_left_to_act_s, Some(0.0));
        assert_eq!(
            limbs.iter().map(limb_row).collect::<Vec<_>>(),
            [
                "<tr><td>Art. 9(3)(a): the incident lasts longer than 24 hours.</td>\
                 <td>24 h</td><td>yes</td><td>22 h 0 min</td><td>no</td></tr>\n",
                "<tr class=\"row-failed\"><td>Art. 9(3)(b): the service is down longer \
                 than 2 hours, for an ICT service that supports critical or important \
                 functions.</td><td>2 h</td><td>yes</td><td>none</td><td>yes</td></tr>\n",
            ]
        );
    }
}
