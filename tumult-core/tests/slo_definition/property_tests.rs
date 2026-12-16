//! Properties of the SLO rules, checked on many generated SLOs.
//!
//! The workspace has no property-test crate, so a small seeded generator
//! (as in the DORA roll-up tests) makes the SLOs. A failure names the seed
//! round, so it can be replayed.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use tumult_core::slo::{
    AlertSpec, GoodEvents, GoodSpec, ObjectiveSpec, SliKind, SliSource, SliSpec, SloDefinition,
    SloSpec,
};
use tumult_core::types::NfrCriticality;

const ROUNDS: usize = 400;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1_u64 << 53) as f64)
    }

    fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }

    fn chance(&mut self) -> bool {
        self.next() < 0.5
    }

    fn word(&mut self) -> String {
        (0..=self.pick(8))
            .map(|_| char::from(b'a' + self.pick(26) as u8))
            .collect()
    }

    fn target(&mut self) -> f64 {
        match self.pick(3) {
            0 => [0.9, 0.99, 0.995, 0.999, 0.9999][self.pick(5)],
            1 => 0.9 + 0.0999 * self.next(),
            _ => 0.01 + 0.98 * self.next(),
        }
    }

    fn sli(&mut self) -> SliSpec {
        let metric = self.chance();
        let latency = self.chance();
        let operations = (0..self.pick(4))
            .map(|i| format!("GET /r{i}/{}", self.word()))
            .collect();
        let good = if latency {
            GoodSpec {
                threshold_ms: Some(1 + self.pick(5000) as u32),
                http_status_below: None,
            }
        } else {
            GoodSpec {
                threshold_ms: None,
                http_status_below: (metric || self.chance()).then(|| 101 + self.pick(499) as u16),
            }
        };
        SliSpec {
            kind: if latency {
                SliKind::Latency
            } else {
                SliKind::Availability
            },
            source: if metric {
                SliSource::Metric
            } else {
                SliSource::Spans
            },
            metric: metric.then(|| format!("http.{}.duration", self.word())),
            operations,
            good,
        }
    }

    fn alert(&mut self, index: usize, window_days: u32, target: f64) -> AlertSpec {
        let window_minutes = u64::from(window_days) * 1440;
        let long = 2 + self.pick((window_minutes - 1) as usize) as u64;
        let short = 1 + self.pick((long - 1) as usize) as u64;
        let highest = 1.0 / (1.0 - target);
        AlertSpec {
            name: format!("alert-{index}"),
            long: minutes(long),
            short: minutes(short),
            burn_rate: highest * (0.001 + 0.999 * self.next()),
        }
    }

    /// A random SLO that keeps every rule.
    fn slo(&mut self) -> SloSpec {
        let window_days = 1 + self.pick(90) as u32;
        let target = self.target();
        let alerting = (0..self.pick(4))
            .map(|i| self.alert(i, window_days, target))
            .collect();
        SloSpec {
            id: format!("{}-{}", self.word(), self.pick(1000)),
            name: format!("SLO {}", self.word()),
            service: format!("svc.{}", self.word()),
            environment: self.chance().then(|| self.word()),
            function: self
                .chance()
                .then(|| format!("cif-{:04}", self.pick(10_000))),
            journey: self.chance().then(|| format!("{} an order", self.word())),
            sli: self.sli(),
            objective: ObjectiveSpec {
                target,
                window_days,
            },
            criticality: [
                NfrCriticality::Blocking,
                NfrCriticality::Major,
                NfrCriticality::Minor,
            ][self.pick(3)],
            alerting,
            policy: None,
        }
    }
}

/// A window in the largest whole unit, so every unit is read.
fn minutes(total: u64) -> String {
    if total.is_multiple_of(1440) {
        return format!("{}d", total / 1440);
    }
    if total.is_multiple_of(60) {
        return format!("{}h", total / 60);
    }
    format!("{total}m")
}

fn accepted(spec: SloSpec) -> bool {
    SloDefinition::try_from(spec).is_ok()
}

#[test]
fn property_a_valid_slo_keeps_its_rules_and_round_trips_through_every_form() {
    let mut rng = Lcg(3);
    let mut latency = 0;
    for round in 0..ROUNDS {
        let spec = rng.slo();
        let slo = SloDefinition::try_from(spec.clone())
            .unwrap_or_else(|e| panic!("round {round}: {e}\n{spec:#?}"));

        assert!(slo.target() > 0.0 && slo.target() < 1.0, "round {round}");
        assert!((1..=90).contains(&slo.window_days()), "round {round}");
        let window = u64::from(slo.window_days()) * 86_400;
        for alert in slo.alerting() {
            assert!(alert.short() < alert.long(), "round {round}");
            assert!(alert.long().as_secs() <= window, "round {round}");
            assert!(alert.burn_rate() > 0.0, "round {round}");
            assert!(
                alert.burn_rate() * (1.0 - slo.target()) <= 1.0 + 1e-9,
                "round {round}"
            );
        }
        match slo.sli().good() {
            GoodEvents::FastEnough { .. } => latency += 1,
            GoodEvents::Available { http_status_below } => {
                assert!(http_status_below.is_none_or(|s| (101..=599).contains(&s)));
            }
        }
        let yaml = slo.to_yaml().unwrap();
        assert_eq!(
            SloDefinition::from_yaml(&yaml).unwrap(),
            slo,
            "round {round}\n{yaml}"
        );
        let openslo = slo.to_openslo().unwrap();
        assert_eq!(
            SloDefinition::from_openslo(&openslo).unwrap(),
            slo,
            "round {round}\n{openslo}"
        );
        let json = serde_json::to_string(&slo).unwrap();
        assert_eq!(
            serde_json::from_str::<SloDefinition>(&json).unwrap(),
            slo,
            "round {round}"
        );
        assert_eq!(
            SloSpec::from(&slo),
            spec,
            "round {round}: the spec is kept as written"
        );
    }
    assert!(latency > ROUNDS / 4, "the generator must make both kinds");
}

#[test]
fn property_a_target_is_accepted_only_strictly_between_0_and_1() {
    let mut rng = Lcg(5);
    let specials = [
        0.0,
        -0.0,
        1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e-300,
        1.0 - 1e-15,
    ];
    for round in 0..ROUNDS {
        let mut spec = rng.slo();
        spec.alerting.clear();
        let target = if round < specials.len() {
            specials[round]
        } else {
            -0.5 + 2.0 * rng.next()
        };
        spec.objective.target = target;

        assert_eq!(
            accepted(spec),
            target > 0.0 && target < 1.0,
            "target {target}"
        );
    }
}

#[test]
fn property_a_window_is_accepted_only_from_1_to_90_days() {
    let mut rng = Lcg(7);
    for round in 0..ROUNDS {
        let mut spec = rng.slo();
        spec.alerting.clear();
        let days = if round == 0 {
            u32::MAX
        } else {
            rng.pick(200) as u32
        };
        spec.objective.window_days = days;

        assert_eq!(accepted(spec), (1..=90).contains(&days), "window {days}");
    }
}

#[test]
fn property_an_alert_is_accepted_only_when_short_is_below_long_within_the_window() {
    let mut rng = Lcg(11);
    for _ in 0..ROUNDS {
        let mut spec = rng.slo();
        let target = spec.objective.target;
        let window = u64::from(spec.objective.window_days) * 1440;
        let mut alert = rng.alert(0, spec.objective.window_days, target);
        let long = rng.pick(2 * window as usize) as u64;
        let short = rng.pick(2 * window as usize) as u64;
        alert.long = format!("{long}m");
        alert.short = format!("{short}m");
        spec.alerting = vec![alert];

        let rule = short > 0 && short < long && long <= window;
        assert_eq!(
            accepted(spec),
            rule,
            "long {long}m, short {short}m, window {window}m"
        );
    }
}

#[test]
fn property_a_burn_rate_is_accepted_only_up_to_the_highest_it_can_reach() {
    let mut rng = Lcg(13);
    for round in 0..ROUNDS {
        let mut spec = rng.slo();
        let target = spec.objective.target;
        let mut alert = rng.alert(0, spec.objective.window_days, target);
        let highest = 1.0 / (1.0 - target);
        // The rule allows a relative float error of 1e-9 above the highest.
        let share = match round % 6 {
            0 => 1.0,
            1 => 1.0 + 1e-9,
            2 => 1.0 + 1e-8,
            3 => 0.001 + 0.998 * rng.next(),
            4 => 1.001 + rng.next(),
            _ => -rng.next(),
        };
        alert.burn_rate = highest * share;
        spec.alerting = vec![alert];

        assert_eq!(
            accepted(spec),
            share > 0.0 && share <= 1.0 + 1e-9,
            "share {share} of {highest} at {target}"
        );
    }
}
