//! The SLO feed of the score: the active SLOs of a legal entity, judged on
//! the days the daemon counted for them.
//!
//! The data:
//!
//! | Shape | What it holds |
//! |---|---|
//! | [`KeptSlo`] | One SLO as the lake keeps it: its active versions saved by the as-of time, each with its days, and the function it serves |
//! | [`Slo`] | The version in force, judged over its window at the as-of time |
//! | [`SloFeed`] | The SLOs of the entity and its days of SLO history |
//!
//! The rules:
//!
//! - The version in force is the newest saved by the as-of time. Only an
//!   active one counts: a draft is not approved, and a retired SLO is no
//!   longer in use. The loader leaves the others out.
//! - The window of the version in force adds up its own days only, so a
//!   new target is never judged on the days of the old one.
//! - A day with no valid event is kept as none of none. It is a counted
//!   day, so it connects the feed, but it holds no event.
//! - The feed is connected when an active SLO has a counted day in its
//!   window: the daemon counts it.
//! - The SLO history is the days before the as-of day on which an active
//!   version counted a valid event, each day once.
//! - A run that named an SLO kept what it cost it
//!   ([`super::model::SloCost`]). The testing rows of Art. 24 and Art. 25
//!   cite that cost with the run ([`cites_costs`]), for the active SLOs
//!   only ([`names`]). The cost is evidence: it changes no value of a row.

use std::collections::{BTreeMap, BTreeSet};

use tumult_core::compliance::Requirement;
use tumult_core::slo::{evaluate, window_advice, CountSeries};
use tumult_core::types::NfrCriticality;
use tumult_lake::{SloDay, StoredSlo};

use super::model::{day_of, Slo, SloCriticality, SloFeed};

/// One active SLO of the legal entity as the lake keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptSlo {
    /// The active versions saved by the as-of time, oldest first, each
    /// with the days the lake keeps of it. The last one is in force.
    pub versions: Vec<(StoredSlo, Vec<SloDay>)>,
    /// The function the SLO serves, as [`Slo::function`] says.
    pub function: Option<String>,
}

/// The function an SLO serves, of the functions `bound` that its name
/// and its service bind it to: the one it names, else the one function
/// its service supports. `None` when its service supports several or
/// none.
#[must_use]
pub fn served(named: Option<&str>, bound: &[String]) -> Option<String> {
    if let Some(named) = named.filter(|id| bound.iter().any(|f| f == id)) {
        return Some(named.to_string());
    }
    match bound {
        [only] => Some(only.clone()),
        _ => None,
    }
}

/// The name of each SLO of `kept` in its version in force, by id.
#[must_use]
pub fn names(kept: &[KeptSlo]) -> BTreeMap<&str, &str> {
    kept.iter()
        .filter_map(|slo| slo.versions.last())
        .map(|(in_force, _)| (in_force.definition.id(), in_force.definition.name()))
        .collect()
}

/// A share from 0 to 1 as a percentage with at most two decimals, as
/// `4 %` or `99.3 %`.
#[must_use]
pub fn percent(share: f64) -> String {
    let text = format!("{:.2}", share * 100.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} %")
}

/// Whether the row `req` cites what its runs cost the SLOs they named:
/// the testing rows of Art. 24 and Art. 25.
#[must_use]
pub fn cites_costs(req: &Requirement) -> bool {
    matches!(req.article, "24" | "25")
}

/// The SLO feed of `kept` at `as_of_ns`. Not connected unless an SLO has
/// a counted day in its window.
#[must_use]
pub fn feed(kept: &[KeptSlo], as_of_ns: i64) -> SloFeed {
    let mut counted = false;
    let mut slos = Vec::new();
    for slo in kept {
        let Some((in_force, days)) = slo.versions.last() else {
            continue;
        };
        let (judged, covered) = judge(in_force, days, slo.function.clone(), as_of_ns);
        counted |= covered;
        slos.push(judged);
    }
    if !counted {
        return SloFeed::NotConnected;
    }
    SloFeed::Connected {
        slos,
        history_days: history_days(kept, as_of_ns),
    }
}

/// The version `stored` judged on its `days` over its window at
/// `as_of_ns`, and whether the window holds a counted day.
fn judge(
    stored: &StoredSlo,
    days: &[SloDay],
    function: Option<String>,
    as_of_ns: i64,
) -> (Slo, bool) {
    let definition = &stored.definition;
    let series = CountSeries::daily(days.iter().map(|day| (day.day, day.counts)));
    let evaluation = evaluate(definition, &series, as_of_ns);
    let slo = Slo {
        id: definition.id().to_string(),
        name: definition.name().to_string(),
        function,
        service: Some(definition.service().to_string()),
        criticality: criticality(definition.criticality()),
        alerting: !definition.alerting().is_empty(),
        met: evaluation.met,
        remaining: evaluation.budget_left,
        attainment: evaluation.attainment,
        advice: window_advice(&evaluation, &definition.policy()),
    };
    (slo, !evaluation.covered.is_zero())
}

fn criticality(criticality: NfrCriticality) -> SloCriticality {
    match criticality {
        NfrCriticality::Blocking => SloCriticality::Blocking,
        NfrCriticality::Major => SloCriticality::Major,
        NfrCriticality::Minor => SloCriticality::Minor,
    }
}

/// The days before the day of `as_of_ns` on which a version of `kept`
/// counted a valid event, each day once.
fn history_days(kept: &[KeptSlo], as_of_ns: i64) -> u32 {
    let today = day_of(as_of_ns);
    let days: BTreeSet<i64> = kept
        .iter()
        .flat_map(|slo| &slo.versions)
        .flat_map(|(_, days)| days)
        .filter(|day| day.day < today && day.counts.valid() > 0)
        .map(|day| day.day)
        .collect();
    u32::try_from(days.len()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use tumult_core::compliance::requirement;

    use super::*;

    #[test]
    fn a_share_reads_as_a_percentage_with_at_most_two_decimals() {
        assert_eq!(percent(0.04), "4 %");
        assert_eq!(percent(0.993), "99.3 %");
        assert_eq!(percent(0.123_456), "12.35 %");
        assert_eq!(percent(0.0), "0 %");
        assert_eq!(percent(1.0), "100 %");
        assert_eq!(percent(1.5), "150 %");
    }

    #[test]
    fn only_the_testing_rows_of_art_24_and_25_cite_what_a_run_cost_an_slo() {
        let cites = |id: &str| cites_costs(requirement(id).unwrap_or_else(|| panic!("{id}")));

        assert!(cites("dora.art24.6"));
        assert!(cites("dora.art25.1"));
        assert!(!cites("dora.art26.1"));
        assert!(!cites("dora.art11.4"));
        assert!(!cites("rts1774.art26"));
    }
}
