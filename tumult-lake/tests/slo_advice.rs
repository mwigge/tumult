//! The test advice of an SLO now: the lake reads the days of the window
//! of its newest version, as the SLO page does, and gives the band of its
//! budget left and burn rate. Each test runs on a real lake in a temp dir.

#![cfg(feature = "duckdb")]

use std::time::Duration;

use tumult_core::slo::{EventCounts, SloDefinition, TestBand};
use tumult_lake::{SloDay, SloDayKey, SloStatus, Store, DAY_SETTLE};

const DAY_NS: i64 = 86_400 * 1_000_000_000;
/// 2027-01-15, as days since the Unix epoch.
const DAY: i64 = 20_833;

/// A time on the day after `DAY`, once `DAY` is complete.
fn now_ns() -> i64 {
    let settle = i64::try_from((DAY_SETTLE + Duration::from_secs(60)).as_nanos()).unwrap();
    (DAY + 1) * DAY_NS + settle
}

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

/// The orders SLO at 99 % over 28 days, with `policy` lines at its end.
fn orders(policy: &str) -> SloDefinition {
    let yaml = format!(
        "id: orders-availability
name: Orders answer
service: demo-app
environment: demo
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
{policy}"
    );
    SloDefinition::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

/// Save `slo` as a draft and keep `days` for its version: (day, good,
/// valid).
fn save_with_days(store: &Store, slo: &SloDefinition, days: &[(i64, u64, u64)]) {
    save_as(store, slo, SloStatus::Draft, days);
}

/// Save `slo` with `status` and keep `days` for its version: (day, good,
/// valid).
fn save_as(store: &Store, slo: &SloDefinition, status: SloStatus, days: &[(i64, u64, u64)]) {
    let writer = store.writer().unwrap();
    let version = writer.save_slo(slo, status, "ada", now_ns()).unwrap();
    let key = SloDayKey {
        slo_id: slo.id().to_string(),
        version,
        environment: slo.environment().map(str::to_string),
    };
    let days: Vec<SloDay> = days
        .iter()
        .map(|&(day, good, valid)| SloDay {
            day,
            counts: EventCounts::new(good, valid).unwrap(),
        })
        .collect();
    writer.store_slo_days(&key, &days, now_ns()).unwrap();
}

#[test]
fn the_advice_now_reads_the_days_of_the_window_of_the_newest_version() {
    let (_dir, store) = fixture();
    // 8 bad of 1,000 over the window: 20 % of the budget left, burn 0.8.
    // The window is the 28 days up to DAY, so the day before it does not
    // count.
    save_with_days(
        &store,
        &orders(""),
        &[(DAY - 28, 0, 1_000), (DAY - 27, 496, 500), (DAY, 496, 500)],
    );

    let now = store
        .read_only()
        .unwrap()
        .slo_now("orders-availability", now_ns())
        .unwrap()
        .expect("the lake keeps the SLO");

    assert_eq!(now.stored.version, 1);
    let advice = now.advice.expect("events in the window");
    assert_eq!(advice.band, TestBand::Care);
    assert!((advice.budget_left - 0.2).abs() < 1e-9, "{advice:?}");
    assert!((advice.burn_rate - 0.8).abs() < 1e-9, "{advice:?}");
}

#[test]
fn a_bad_last_day_after_good_days_freezes_the_advice_now() {
    let (_dir, store) = fixture();
    // 28 good days of 10,000 events, then 200 bad of 1,000 on the last
    // day: a burn rate of 20 on that day, with 93 % of the budget left.
    let mut days: Vec<(i64, u64, u64)> = (DAY - 28..DAY).map(|day| (day, 10_000, 10_000)).collect();
    days.push((DAY, 800, 1_000));
    save_with_days(&store, &orders(""), &days);

    let now = store
        .read_only()
        .unwrap()
        .slo_now("orders-availability", now_ns())
        .unwrap()
        .expect("the lake keeps the SLO");

    let advice = now.advice.expect("events in the window");
    assert_eq!(advice.band, TestBand::Freeze, "{advice:?}");
    assert!((advice.burn_rate - 20.0).abs() < 1e-9, "{advice:?}");
    assert!(advice.budget_left > 0.9, "{advice:?}");
    assert!(
        advice
            .reason
            .starts_with("The burn rate of the last day is 20, at least 14.4"),
        "{advice:?}"
    );
}

#[test]
fn a_retired_slo_has_no_advice_now_and_the_start_of_a_run_says_it_is_retired() {
    let (_dir, store) = fixture();
    // The budget is spent, but the SLO is no longer in use.
    save_as(
        &store,
        &orders(""),
        SloStatus::Retired,
        &[(DAY, 900, 1_000)],
    );
    let reader = store.read_only().unwrap();

    let now = reader
        .slo_now("orders-availability", now_ns())
        .unwrap()
        .expect("the lake keeps the SLO");
    let found = reader.advice_at_start(["orders-availability"], now_ns());

    assert_eq!(now.advice, None);
    assert!(found.advice.is_empty(), "{found:?}");
    assert_eq!(
        found.missing,
        [(
            "orders-availability".to_string(),
            "the SLO is retired, so it gives no test advice".to_string()
        )]
    );
}

#[test]
fn the_advice_now_uses_the_policy_of_the_stored_slo() {
    let (_dir, store) = fixture();
    let slo = orders("policy:\n  freeze_burn_rate: 2\n  freeze_holds: true\n");
    // 30 bad of 1,000: a burn rate of 3, over the freeze rate of 2.
    save_with_days(&store, &slo, &[(DAY, 970, 1_000)]);

    let now = store
        .read_only()
        .unwrap()
        .slo_now("orders-availability", now_ns())
        .unwrap()
        .expect("the lake keeps the SLO");

    assert!(now.stored.definition.policy().freeze_holds);
    assert_eq!(now.advice.map(|advice| advice.band), Some(TestBand::Freeze));
}

#[test]
fn an_slo_with_no_event_in_its_window_has_no_advice_now() {
    let (_dir, store) = fixture();
    save_with_days(&store, &orders(""), &[(DAY - 40, 990, 1_000)]);

    let now = store
        .read_only()
        .unwrap()
        .slo_now("orders-availability", now_ns())
        .unwrap()
        .expect("the lake keeps the SLO");

    assert_eq!(now.advice, None);
}

#[test]
fn the_advice_at_the_start_of_a_run_says_why_an_slo_has_none() {
    let (_dir, store) = fixture();
    save_with_days(&store, &orders(""), &[(DAY, 1_000, 1_000)]);
    let quiet = SloDefinition::from_yaml(
        &orders("")
            .to_yaml()
            .unwrap()
            .replace("orders-availability", "orders-quiet"),
    )
    .unwrap();
    save_with_days(&store, &quiet, &[]);

    let found = store.read_only().unwrap().advice_at_start(
        [
            "orders-availability",
            "orders-quiet",
            "checkout-availability",
        ],
        now_ns(),
    );

    assert_eq!(found.advice.len(), 1, "{found:?}");
    assert_eq!(found.advice["orders-availability"].band, TestBand::Room);
    assert_eq!(
        found.missing,
        [
            (
                "orders-quiet".to_string(),
                "its window holds no event yet, so its error budget cannot be read".to_string()
            ),
            (
                "checkout-availability".to_string(),
                "the lake keeps no SLO of that id".to_string()
            ),
        ]
    );
}

#[test]
fn an_slo_the_lake_does_not_keep_has_no_standing_now() {
    let (_dir, store) = fixture();

    let now = store
        .read_only()
        .unwrap()
        .slo_now("orders-availability", now_ns())
        .unwrap();

    assert_eq!(now, None);
}
