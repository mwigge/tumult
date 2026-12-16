//! Test advice: how hard to test an SLO now, read from its error budget.
//!
//! The budget left and the burn rate of the window of an SLO tell whether
//! a test that may spend more of the budget fits now. [`test_advice`] puts
//! them in one of four bands, with a plain reason:
//!
//! | Band | Default rule | Advice |
//! |---|---|---|
//! | room | budget left 50 % or more, and burn rate 1 or less | Chaos and load tests on this SLI are affordable |
//! | care | budget left under 50 %, or burn rate over 1 | Test with care: a small blast radius, off peak |
//! | protect | budget left under 20 % | Run only safe tests; fix reliability first |
//! | freeze | budget spent, or burn rate 14.4 or more | Inject no fault in this environment; only verify fixes |
//!
//! Freeze wins over protect, and protect over care. An SLO file may set
//! its own thresholds under `policy:` ([`TestPolicy`]). A window with no
//! event has no budget to read, so it gives no advice ([`window_advice`]).

use serde::{Deserialize, Serialize};

use super::evaluate::{Burn, SloEvaluation};

/// How hard an SLO may be tested now. In JSON it is a lower-case word,
/// such as `"freeze"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestBand {
    /// Chaos and load tests on the SLI are affordable.
    Room,
    /// Test with care: a small blast radius, off peak.
    Care,
    /// Run only safe tests; fix reliability first.
    Protect,
    /// Inject no fault in this environment; only verify fixes.
    Freeze,
}

impl TestBand {
    /// The band as a word, as JSON writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Room => "room",
            Self::Care => "care",
            Self::Protect => "protect",
            Self::Freeze => "freeze",
        }
    }
}

/// The `policy` block of an SLO file: where the bands of its advice start.
/// Each key may be left out, and takes its default.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TestPolicy {
    /// Room from this share of the budget left, with a burn rate of at
    /// most `care_burn_rate`. Default 0.5.
    pub room_budget_left: f64,
    /// Protect under this share of the budget left. Default 0.2.
    pub protect_budget_left: f64,
    /// Care over this burn rate. Default 1.
    pub care_burn_rate: f64,
    /// Freeze from this burn rate. Default 14.4.
    pub freeze_burn_rate: f64,
    /// Whether the daemon holds a scheduled run of the SLO in freeze.
    /// Default false. A run a person starts is never held.
    pub freeze_holds: bool,
}

impl Default for TestPolicy {
    fn default() -> Self {
        Self {
            room_budget_left: 0.5,
            protect_budget_left: 0.2,
            care_burn_rate: 1.0,
            freeze_burn_rate: 14.4,
            freeze_holds: false,
        }
    }
}

/// The advice for testing an SLO now, and the numbers it was read from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestAdvice {
    pub band: TestBand,
    /// Why, in one plain sentence with the numbers that chose the band.
    pub reason: String,
    /// The share of the error budget left, from 0 to 1.
    pub budget_left: f64,
    /// How many times as fast as the target allows the budget burns.
    pub burn_rate: f64,
}

/// Room for float error at the edge of a band: a budget of exactly half
/// can read as 0.4999999999999999, and it is still half.
const EDGE_TOLERANCE: f64 = 1e-9;

/// What each band advises, after the numbers that chose it.
const ROOM: &str = "chaos and load tests on this SLI are affordable.";
const CARE: &str = "test with care, with a small blast radius and off peak.";
const PROTECT: &str = "run only safe tests and fix reliability first.";
const FREEZE: &str = "inject no fault in this environment and only verify fixes.";

/// The advice of `budget_left` and `burn_rate` under `policy`. Freeze
/// wins over protect, and protect over care.
#[must_use]
pub fn test_advice(budget_left: f64, burn_rate: f64, policy: &TestPolicy) -> TestAdvice {
    let (band, reason) = band_and_reason(budget_left, burn_rate, policy);
    TestAdvice {
        band,
        reason,
        budget_left,
        burn_rate,
    }
}

fn band_and_reason(budget_left: f64, burn_rate: f64, policy: &TestPolicy) -> (TestBand, String) {
    let left = percent(budget_left);
    let rate = number(burn_rate);
    if budget_left <= EDGE_TOLERANCE {
        return (
            TestBand::Freeze,
            format!("The error budget is spent: {FREEZE}"),
        );
    }
    if burn_rate >= policy.freeze_burn_rate - EDGE_TOLERANCE {
        let limit = number(policy.freeze_burn_rate);
        return (
            TestBand::Freeze,
            format!("The burn rate is {rate}, at least {limit}: {FREEZE}"),
        );
    }
    if budget_left < policy.protect_budget_left - EDGE_TOLERANCE {
        let limit = percent(policy.protect_budget_left);
        return (
            TestBand::Protect,
            format!("{left} of the error budget is left, under {limit}: {PROTECT}"),
        );
    }
    if budget_left < policy.room_budget_left - EDGE_TOLERANCE {
        let limit = percent(policy.room_budget_left);
        return (
            TestBand::Care,
            format!("{left} of the error budget is left, under {limit}: {CARE}"),
        );
    }
    if burn_rate > policy.care_burn_rate + EDGE_TOLERANCE {
        let limit = number(policy.care_burn_rate);
        return (
            TestBand::Care,
            format!("The burn rate is {rate}, over {limit}: {CARE}"),
        );
    }
    (
        TestBand::Room,
        format!("{left} of the error budget is left and the burn rate is {rate}: {ROOM}"),
    )
}

/// A number of at least 0, with at most two decimals and no trailing
/// zeros.
fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A share from 0 to 1 as a percentage.
fn percent(share: f64) -> String {
    format!("{} %", number(share * 100.0))
}

/// The advice of the window `found` under `policy`; `None` when the window
/// holds no event, so its budget cannot be read.
#[must_use]
pub fn window_advice(found: &SloEvaluation, policy: &TestPolicy) -> Option<TestAdvice> {
    let budget_left = found.budget_left?;
    let Burn::Rate(burn_rate) = found.burn else {
        return None;
    };
    Some(test_advice(budget_left, burn_rate, policy))
}

/// Why a window gives no advice.
pub const NO_ADVICE: &str = "The window holds no event yet, so its error budget cannot be read.";

/// The advice as JSON, as the SLO API and `tumult slo check --json` give
/// it: the band, the reason, the budget left and the burn rate. Without
/// advice, the band and the numbers are null and the reason says why.
#[must_use]
pub fn advice_json(advice: Option<&TestAdvice>) -> serde_json::Value {
    let Some(advice) = advice else {
        return serde_json::json!({
            "band": null,
            "reason": NO_ADVICE,
            "budget_left": null,
            "burn_rate": null,
        });
    };
    serde_json::json!({
        "band": advice.band.as_str(),
        "reason": advice.reason,
        "budget_left": advice.budget_left,
        "burn_rate": advice.burn_rate,
    })
}
