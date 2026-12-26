//! The section of the HTML report on the SLOs a run named: what the run
//! cost each one, and how its outage reads against the RTS 2024/1772
//! preset.
//!
//! The journal is the fixture of a run whose orders database stopped for
//! almost two hours, with what that run did to the SLO of its orders. The
//! report is read from the file the binary wrote.
#![cfg(unix)]

mod lab;
mod report_page;

use std::path::{Path, PathBuf};

use lab::Lab;
use report_page::{
    chart_script, chart_script_source, columns, has_section, report, section, words,
};
use tumult_core::journal::{read_journal, write_journal};
use tumult_core::slo::{run_impacts, SloDefinition};
use tumult_core::types::{NfrCriticality, NfrKind, NfrObjective, NfrOperator};
use tumult_test_utils::assert_kept;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace")
        .to_path_buf()
}

fn fixture(name: &str) -> PathBuf {
    workspace()
        .join("tumult-core/tests/fixtures/slo")
        .join(name)
}

/// A lab whose journal is the fixture run, with what it did to the SLO of
/// its orders as its objective `orders-up` names it.
fn lab_with_the_two_hour_outage() -> Lab {
    let mut journal =
        read_journal(&fixture("orders-down-two-hours.journal.toon")).expect("the fixture");
    let text = std::fs::read_to_string(fixture("orders-availability.slo.yaml")).expect("the SLO");
    let slo = SloDefinition::from_yaml(&text).expect("a valid SLO");
    let objective = NfrObjective {
        id: "orders-up".into(),
        kind: NfrKind::ErrorRate,
        metric: "probe.orders.error_rate".into(),
        operator: NfrOperator::Lte,
        threshold: 0.001,
        window_s: None,
        criticality: NfrCriticality::Blocking,
        description: None,
        slo: Some(slo.id().into()),
    };
    journal.slo_impacts = run_impacts(&journal, &[objective], &[slo]);
    let lab = Lab::with_state("ok");
    write_journal(&journal, &lab.path("journal.toon")).expect("the journal");
    lab
}

#[test]
fn the_report_of_a_run_that_cost_an_slo_is_the_one_kept_with_the_tests() {
    let lab = lab_with_the_two_hour_outage();
    let kept_at = workspace().join("tumult-cli/tests/golden/orders-down-two-hours.report.html");
    let version = concat!("<strong>Tumult</strong> v", env!("CARGO_PKG_VERSION"));

    let html = report(&lab)
        .replace(&chart_script_source(), "'{sha256 of the script}'")
        .replace(&chart_script(), "{report-charts.js}")
        .replace(version, "<strong>Tumult</strong> v{version}");

    assert_kept(&kept_at, &html);
}

#[test]
fn the_report_says_what_the_run_cost_each_slo() {
    let html = report(&lab_with_the_two_hour_outage());

    assert!(has_section(&html, "slos"), "{html}");
    let slos = section(&html, "slos");
    assert_eq!(
        columns(slos, &[0, 1, 2, 3, 4, 5])[..2],
        [
            vec![
                "SLO",
                "Objectives",
                "Bad events",
                "Burn rate",
                "Budget burned",
                "Downtime seen"
            ],
            vec![
                "orders-availability 99.9 % over 28 days",
                "orders-up",
                "11 of 14",
                "785.714",
                "235.79 %",
                "1 h 50 min"
            ],
        ]
    );
}

#[test]
fn the_report_reads_an_outage_of_almost_two_hours_against_rts_2024_1772() {
    let html = report(&lab_with_the_two_hour_outage());

    let reading = words(section(&html, "slos"));

    assert!(
        reading.contains(
            "Handled as fast as in this run, this outage would meet the duration and \
             downtime criterion of Art. 9(3) of RTS 2024/1772: 1 of the 2 criteria \
             Art. 8(1)(b) needs for a major incident."
        ),
        "{reading}"
    );
    for fact in [
        "Supports critical or important functions yes",
        "Time to detect 51.8 s, by the alert page",
        "Time to act 15 min 0 s, as the reading takes it",
        "Time to recover 1 h 50 min",
        "Projected downtime 2 h 6 min",
    ] {
        assert!(reading.contains(fact), "no {fact}: {reading}");
    }
    // The reading holds a table of its times, then the table of the limbs.
    let (_, limbs) = section(&html, "slos")
        .split_once("<h3>")
        .and_then(|(_, reading)| reading.split_once("</table>"))
        .expect("the reading");
    assert_eq!(
        columns(limbs, &[0, 1, 2, 3, 4])[1..],
        [
            vec![
                "Art. 9(3)(a): the incident lasts longer than 24 hours.",
                "24 h",
                "yes",
                "22 h 9 min",
                "no"
            ],
            vec![
                "Art. 9(3)(b): the service is down longer than 2 hours, for an ICT service \
                 that supports critical or important functions.",
                "2 h",
                "yes",
                "9 min 8 s",
                "yes"
            ],
        ]
    );
}

/// A time to detect of an hour or more reads in hours and minutes, as on
/// the page of the run, and not as a count of minutes.
#[test]
fn a_time_to_detect_of_hours_is_written_in_hours_and_minutes() {
    let lab = lab_with_the_two_hour_outage();
    let path = lab.path("journal.toon");
    let mut journal = read_journal(&path).expect("the journal of the lab");
    let reading = journal.slo_impacts[0].rts.as_mut().expect("the reading");
    reading.time_to_detect_s = Some(77_760.0);
    reading.detected_by = Some("slow".into());
    write_journal(&journal, &path).expect("the journal");

    let reading = words(section(&report(&lab), "slos"));

    assert!(
        reading.contains("Time to detect 21 h 36 min, by the alert slow"),
        "{reading}"
    );
}
