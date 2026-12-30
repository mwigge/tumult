//! What a run says on stdout of the outage its guard waited for.

use tumult_core::types::PlannedOutage;

use super::helpers::journal_with_failure;
use crate::commands::summary::of_run;

#[test]
fn the_summary_says_how_long_the_target_took_of_the_time_its_guard_gave() {
    let outage = |guard: &str, back_after_s| PlannedOutage {
        guard: guard.into(),
        allowed_s: 10.0,
        down_after_s: 1.0,
        back_after_s,
    };
    let mut journal = journal_with_failure();
    assert!(!of_run(&journal).contains("Guard"));

    journal.planned_outages = vec![outage("db", Some(5.14)), outage("cache", None)];

    let said = of_run(&journal);
    let guards: Vec<&str> = said.lines().filter(|l| l.starts_with("Guard")).collect();
    assert_eq!(
        guards,
        [
            "Guard db: back after 5.1 s, of 10 s allowed",
            "Guard cache: not seen back in the 10 s it had",
        ]
    );
}
