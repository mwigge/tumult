//! Properties of the evaluation, checked on many generated SLOs and counts.
//!
//! The workspace has no property-test crate, so a small seeded generator
//! makes the inputs, as in the tests of the SLO rules. A failure names the
//! round, so it can be replayed.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use tumult_core::slo::{evaluate, Burn, CountSeries, EventCounts, Slice};

use super::common::{availability, DAY, DAY_NS, MINUTE_NS};

const ROUNDS: usize = 500;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1_u64 << 53) as f64)
    }

    fn below(&mut self, n: u64) -> u64 {
        ((self.next() * n as f64) as u64).min(n.saturating_sub(1))
    }

    fn target(&mut self) -> f64 {
        match self.below(3) {
            0 => [0.5, 0.9, 0.99, 0.995, 0.999, 0.9999][self.below(6) as usize],
            1 => 0.9 + 0.0999 * self.next(),
            _ => 0.001 + 0.998 * self.next(),
        }
    }

    /// Counts of any size: small, large, all good, all bad or none.
    fn counts(&mut self) -> EventCounts {
        let valid = match self.below(4) {
            0 => 0,
            1 => self.below(10),
            2 => self.below(1_000_000),
            _ => u64::MAX - self.below(1_000),
        };
        let good = match self.below(4) {
            0 => valid,
            1 => 0,
            _ => (valid as f64 * self.next()) as u64,
        };
        EventCounts::new(good.min(valid), valid).expect("good is at most valid")
    }

    /// An alert that keeps the rules of the SLO file for `target` over a
    /// window of `window_days`: its long window fits in it.
    fn alert(
        &mut self,
        index: u64,
        target: f64,
        window_days: u32,
    ) -> (String, String, String, f64) {
        let most = (u64::from(window_days) * 1_440).min(7 * 1_440);
        let long = 2 + self.below(most - 1);
        let short = 1 + self.below(long - 1);
        let highest = 1.0 / (1.0 - target);
        (
            format!("alert-{index}"),
            format!("{long}m"),
            format!("{short}m"),
            highest * (0.001 + 0.998 * self.next()),
        )
    }
}

fn in_unit_range(value: Option<f64>) -> bool {
    value.is_none_or(|v| (0.0..=1.0).contains(&v))
}

#[test]
fn attainment_stays_between_0_and_1_and_the_budget_left_never_exceeds_the_budget() {
    let mut lcg = Lcg(7);
    for round in 0..ROUNDS {
        let target = lcg.target();
        let window_days = 1 + lcg.below(90) as u32;
        let alerts: Vec<(String, String, String, f64)> = (0..lcg.below(3))
            .map(|i| lcg.alert(i, target, window_days))
            .collect();
        let named: Vec<(&str, &str, &str, f64)> = alerts
            .iter()
            .map(|(name, long, short, rate)| (name.as_str(), long.as_str(), short.as_str(), *rate))
            .collect();
        let slo = availability(target, window_days, &named);
        let daily = lcg.below(2) == 0;
        let length = lcg.below(60) as i64;
        let slices: Vec<Slice> = (0..length)
            .map(|i| Slice {
                start_ns: if daily {
                    (DAY - i) * DAY_NS
                } else {
                    DAY * DAY_NS + i * MINUTE_NS
                },
                counts: lcg.counts(),
            })
            .collect();
        let series = if daily {
            CountSeries::daily(slices.iter().map(|s| (s.start_ns / DAY_NS, s.counts)))
        } else {
            CountSeries::events(slices)
        };
        let end = DAY * DAY_NS + lcg.below(3 * 1_440) as i64 * MINUTE_NS;

        let found = evaluate(&slo, &series, end);

        let what = format!("round {round}: target {target}, {found:?}");
        assert!(in_unit_range(found.attainment), "{what}");
        assert!(in_unit_range(found.budget_left), "{what}");
        assert!(found.counts.good() <= found.counts.valid(), "{what}");
        let judged = found.counts.valid() > 0;
        assert_eq!(found.attainment.is_some(), judged, "{what}");
        assert_eq!(found.budget_left.is_some(), judged, "{what}");
        assert_eq!(
            found.met,
            found.attainment.map(|attained| attained >= target),
            "{what}"
        );
        if found.counts.bad() == 0 && judged {
            assert_eq!(found.budget_left, Some(1.0), "{what}");
        }
        for reading in found
            .alerts
            .iter()
            .flat_map(|alert| [&alert.long, &alert.short])
            .chain([&found.burn])
        {
            if let Burn::Rate(rate) = reading {
                assert!(rate.is_finite() && *rate >= 0.0, "{what}");
            }
        }
    }
}
