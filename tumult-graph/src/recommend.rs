//! Deterministic, explainable injection recommendations.
//!
//! Given the lineage matrix, the declared dependency topology, and the plugin
//! action catalog, rank the next most valuable fault injections. Every score
//! is a product of transparent factors and every factor appends a
//! human-readable reason, because a recommendation an operator cannot audit
//! is a recommendation they will not run. Pure and deterministic — same
//! inputs, same output, byte for byte — so it is safe to expose over MCP
//! without a "why did it change?" support burden.
//!
//! # Scoring
//!
//! For each `(service, article)` from a Broken or Untested lineage cell,
//! paired with one catalog action:
//!
//! `score = state × strength × centrality × proximity × novelty`
//!
//! * **state** — broken 1.0, untested 0.6: fixing a demonstrated break
//!   outranks probing an untested control.
//! * **strength** — citation strength of the article (direct 1.0,
//!   supporting 0.7, indirect 0.4; unknown defaults to indirect).
//! * **centrality** — `1 + in_degree / max_in_degree`: services more
//!   depended-upon are worth testing first.
//! * **proximity** — `1 / (1 + d)` where `d` is the shortest undirected
//!   `depends_on` distance to the nearest broken service (0 when the service
//!   itself is broken; 0 for everyone when nothing is broken; 5 when
//!   unreachable): blast-radius neighbours of a known break come first.
//! * **novelty** — 1.25 when no stored run injected the action (see
//!   [`TestedFaults`]).
//!
//! # The fault of a service
//!
//! Each service gets one fault that fits it, by the rules of the `fit`
//! module: a plugin a stored run used on it, a plugin its name names, the
//! family its tier calls for, or a network plugin for a `depends_on` link.
//! A service that no plugin fits gets no recommendation; it is listed in
//! [`RecommendationReport::no_fit`] instead.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::coverage::{AvailableAction, TestedFaults};
use crate::lineage::{ControlServiceStatus, LineageCell};

mod fit;

pub use fit::{service_facts, ServiceFacts};

/// Undirected `depends_on` distance assigned when no broken service is
/// reachable from a candidate — far, but not a total veto.
const UNREACHABLE_DISTANCE: usize = 5;

/// Everything [`recommend`] needs; the caller reads it from storage/catalog.
pub struct RecommendationInput<'a> {
    /// The lineage matrix from [`crate::lineage::compute_lineage`].
    pub lineage: &'a [LineageCell],
    /// Declared `(src service id, dst service id)` dependency edges.
    pub depends_on: &'a [(String, String)],
    /// The plugin action catalog.
    pub available_actions: &'a [AvailableAction],
    /// The faults the stored runs injected.
    pub tested_faults: &'a TestedFaults,
    /// Article id → citation strength (`direct`/`supporting`/`indirect`).
    pub article_strength: &'a HashMap<String, String>,
    /// Observed traffic criticality per service id (e.g. `OTel` span rate).
    /// Empty map = factor neutral. Values are relative; only the ratio to
    /// the maximum matters.
    pub criticality: &'a HashMap<String, f64>,
    /// What the graph knows about each service id, for the fault that fits
    /// it (see [`service_facts`]). A service with no entry has no tier and
    /// no plugin used on it.
    pub service_facts: &'a HashMap<String, ServiceFacts>,
}

/// A service that no fault of the catalog fits, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoFit {
    /// The service that gets no recommendation.
    pub service_id: String,
    /// What was checked and did not match.
    pub reason: String,
}

/// The ranked recommendations, and the services that no fault fits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecommendationReport {
    /// Ranked, explained recommendations, at most the limit asked for.
    pub recommendations: Vec<Recommendation>,
    /// Every service with a candidate cell that no fault fits, by id.
    pub no_fit: Vec<NoFit>,
}

/// One ranked, explained injection recommendation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    /// The service to inject on.
    pub service_id: String,
    /// The plugin owning the recommended action.
    pub plugin: String,
    /// The recommended fault action.
    pub action: String,
    /// The compliance article the injection would inform.
    pub article_id: String,
    /// Citation strength used in scoring.
    pub strength: String,
    /// The composite score (product of the documented factors).
    pub score: f64,
    /// One human-readable reason per scoring factor.
    pub reasons: Vec<String>,
}

/// Rank injection candidates; deterministic, truncated to `limit`. The
/// recommendations of [`recommend_report`].
#[must_use]
pub fn recommend(input: &RecommendationInput<'_>, limit: usize) -> Vec<Recommendation> {
    recommend_report(input, limit).recommendations
}

/// Rank injection candidates, and name the services that no fault fits.
///
/// One candidate per `(service, article)`, with the one fault that fits the
/// service: of the plugins that fit it, the first action no stored run
/// injected, in the order the plugin lists its actions. All non-novelty
/// factors are the same across the actions of a pair, so that action is the
/// highest scorer. When every fitting action was injected, the first is used.
/// Final order is `(score desc, service_id, plugin::action, article_id)`.
#[must_use]
pub fn recommend_report(input: &RecommendationInput<'_>, limit: usize) -> RecommendationReport {
    // A stable sort by plugin keeps each plugin's own order of actions.
    let mut actions: Vec<&AvailableAction> = input.available_actions.iter().collect();
    actions.sort_by(|a, b| a.plugin.cmp(&b.plugin));
    let mut plugins: Vec<&str> = actions.iter().map(|a| a.plugin.as_str()).collect();
    plugins.dedup();

    let (in_degree, max_in_degree) = in_degrees(input.depends_on);
    let broken_services: HashSet<&str> = input
        .lineage
        .iter()
        .filter(|cell| cell.status == ControlServiceStatus::Broken)
        .map(|cell| cell.service_id.as_str())
        .collect();
    let distances = broken_distances(input.depends_on, &broken_services);

    // BTreeMap dedupes (service, article) pairs and fixes iteration order.
    let mut candidates: BTreeMap<(&str, &str), ControlServiceStatus> = BTreeMap::new();
    for cell in input.lineage {
        if matches!(
            cell.status,
            ControlServiceStatus::Broken | ControlServiceStatus::Untested
        ) {
            candidates.insert(
                (cell.service_id.as_str(), cell.article_id.as_str()),
                cell.status,
            );
        }
    }

    // The fault of each service, picked once for all its articles.
    let mut picks: BTreeMap<&str, Result<(&AvailableAction, String), &str>> = BTreeMap::new();
    let mut out: Vec<Recommendation> = Vec::new();
    for ((service, article), status) in candidates {
        let pick = picks
            .entry(service)
            .or_insert_with(|| pick_fault(input, &actions, &plugins, service));
        let Ok((action, fit_reason)) = pick else {
            continue;
        };
        let action = *action;

        let mut score = 1.0;
        let mut reasons = Vec::new();

        let (state_weight, state_word) = match status {
            ControlServiceStatus::Broken => (1.0, "broken"),
            _ => (0.6, "untested"),
        };
        score *= state_weight;
        reasons.push(format!("{article} is {state_word} on {service}"));

        let strength = input
            .article_strength
            .get(article)
            .map_or("indirect", String::as_str);
        score *= strength_weight(strength);
        reasons.push(format!("citation strength for {article} is {strength}"));

        let degree = in_degree.get(service).copied().unwrap_or(0);
        if max_in_degree > 0 {
            #[allow(clippy::cast_precision_loss)]
            {
                score *= 1.0 + degree as f64 / max_in_degree as f64;
            }
        }
        reasons.push(format!(
            "{degree} {} on {service}",
            if degree == 1 {
                "service depends"
            } else {
                "services depend"
            }
        ));

        let d = if broken_services.is_empty() {
            0
        } else {
            distances
                .get(service)
                .copied()
                .unwrap_or(UNREACHABLE_DISTANCE)
        };
        #[allow(clippy::cast_precision_loss)]
        {
            score *= 1.0 / (1.0 + d as f64);
        }
        reasons.push(match d {
            0 if broken_services.contains(service) => {
                format!("{service} itself has a broken control")
            }
            0 => "no broken services anywhere — proximity neutral".to_string(),
            _ => format!("{d} hop(s) from the nearest broken service"),
        });

        if !input.tested_faults.contains(action) {
            score *= 1.25;
            reasons.push(format!(
                "action {}::{} never tested",
                action.plugin, action.action
            ));
        }

        // Observed-traffic criticality (OTel-derived): services carrying
        // more real traffic score higher, up to 2x for the busiest. Absent
        // data is neutral — silence must not look like importance.
        let max_criticality = input
            .criticality
            .values()
            .fold(0.0_f64, |acc, v| acc.max(*v));
        if max_criticality > 0.0 {
            if let Some(rate) = input.criticality.get(service) {
                if *rate > 0.0 {
                    score *= 1.0 + rate / max_criticality;
                    reasons.push(format!(
                        "observed traffic rate {rate:.0} ({:.0}% of busiest service)",
                        100.0 * rate / max_criticality
                    ));
                }
            }
        }
        reasons.push(fit_reason.clone());

        out.push(Recommendation {
            service_id: service.to_string(),
            plugin: action.plugin.clone(),
            action: action.action.clone(),
            article_id: article.to_string(),
            strength: strength.to_string(),
            score,
            reasons,
        });
    }

    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.service_id.cmp(&b.service_id))
            .then_with(|| (&a.plugin, &a.action).cmp(&(&b.plugin, &b.action)))
            .then_with(|| a.article_id.cmp(&b.article_id))
    });
    out.truncate(limit);
    let no_fit = picks
        .into_iter()
        .filter_map(|(service, pick)| pick.err().map(|reason| (service, reason)))
        .map(|(service, reason)| NoFit {
            service_id: service.to_string(),
            reason: reason.to_string(),
        })
        .collect();
    RecommendationReport {
        recommendations: out,
        no_fit,
    }
}

/// The fault that fits `service`, with the reason that says why; else why
/// none fits. `actions` are sorted by plugin and `plugins` are their names.
fn pick_fault<'a>(
    input: &RecommendationInput<'_>,
    actions: &[&'a AvailableAction],
    plugins: &[&str],
    service: &str,
) -> Result<(&'a AvailableAction, String), &'static str> {
    if actions.is_empty() {
        return Err(fit::EMPTY_CATALOG);
    }
    let links = input
        .depends_on
        .iter()
        .filter(|(src, dst)| src == service || dst == service)
        .count();
    let facts = input.service_facts.get(service);
    let (rule, fitting) = fit::fitting(service, facts, links, plugins).ok_or(fit::NO_FIT)?;
    let mut candidates = actions
        .iter()
        .copied()
        .filter(|action| fitting.contains(&action.plugin.as_str()));
    let action = candidates
        .clone()
        .find(|action| !input.tested_faults.contains(action))
        .or_else(|| candidates.next())
        .ok_or(fit::NO_FIT)?;
    Ok((action, rule.reason(&action.plugin, service)))
}

/// Citation-strength factor; unknown labels degrade to the indirect weight
/// rather than failing, because scoring must be total.
fn strength_weight(strength: &str) -> f64 {
    match strength {
        "direct" => 1.0,
        "supporting" => 0.7,
        _ => 0.4,
    }
}

/// In-degree per service — how many *distinct* services depend on it — plus
/// the maximum across all services.
fn in_degrees(depends_on: &[(String, String)]) -> (HashMap<&str, usize>, usize) {
    let mut dependents: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (src, dst) in depends_on {
        dependents
            .entry(dst.as_str())
            .or_default()
            .insert(src.as_str());
    }
    let degrees: HashMap<&str, usize> = dependents
        .into_iter()
        .map(|(dst, srcs)| (dst, srcs.len()))
        .collect();
    let max = degrees.values().copied().max().unwrap_or(0);
    (degrees, max)
}

/// Multi-source BFS over the *undirected* `depends_on` graph from every
/// broken service: blast radius flows both ways (a broken dependency hurts
/// its dependents, and a broken dependent implicates what it leans on).
fn broken_distances<'a>(
    depends_on: &'a [(String, String)],
    broken: &HashSet<&'a str>,
) -> HashMap<&'a str, usize> {
    let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
    for (src, dst) in depends_on {
        adjacency
            .entry(src.as_str())
            .or_default()
            .push(dst.as_str());
        adjacency
            .entry(dst.as_str())
            .or_default()
            .push(src.as_str());
    }
    let mut dist: HashMap<&str, usize> = HashMap::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    let mut sources: Vec<&str> = broken.iter().copied().collect();
    sources.sort_unstable();
    for service in sources {
        dist.insert(service, 0);
        queue.push_back(service);
    }
    while let Some(current) = queue.pop_front() {
        let next_dist = dist.get(current).copied().unwrap_or(0) + 1;
        if let Some(neighbours) = adjacency.get(current) {
            for &neighbour in neighbours {
                if !dist.contains_key(neighbour) {
                    dist.insert(neighbour, next_dist);
                    queue.push_back(neighbour);
                }
            }
        }
    }
    dist
}

// Behaviour tests live in `tests/recommend.rs` (the fixture-heavy suite kept
// this module over the size budget); only pure helpers are tested here.
#[cfg(test)]
mod tests {
    use super::strength_weight;

    #[test]
    fn strength_weights_match_the_documented_table() {
        assert!((strength_weight("direct") - 1.0).abs() < 1e-12);
        assert!((strength_weight("supporting") - 0.7).abs() < 1e-12);
        assert!((strength_weight("indirect") - 0.4).abs() < 1e-12);
        assert!((strength_weight("banana") - 0.4).abs() < 1e-12); // total
    }
}
