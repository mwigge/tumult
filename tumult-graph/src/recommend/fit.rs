//! Which plugins fit a service: what the graph knows about the service, held
//! against the name of each plugin of the catalog.
//!
//! A plugin fits a service by the first of these rules that any plugin of the
//! catalog meets:
//!
//! 1. **Used**: a stored run used the plugin on the service.
//! 2. **Name**: the service name and the plugin name share a word, such as
//!    `orders-postgres` and `tumult-db-postgres`. The plugins that share the
//!    most words win.
//! 3. **Tier**: the declared tier is one a fault family serves: `data` for
//!    the database plugins, `edge` for the network plugins.
//! 4. **Link**: the service has a `depends_on` link, so the network plugins
//!    fit: they delay or cut the calls on that link.
//!
//! No rule, no fit: the recommender then says so and picks nothing.

use std::collections::{BTreeSet, HashMap};

use crate::model::{EdgeRecord, NodeSummary};

/// The words in a plugin name that make it a database plugin.
const DATABASE_WORDS: &[&str] = &["db", "postgres", "mysql", "redis"];

/// The words in a plugin name that make it a network plugin.
const NETWORK_WORDS: &[&str] = &["net", "network"];

/// Each tier a fault family serves: the tier, the family, and the words in
/// a plugin name that put the plugin in that family.
const TIER_FAMILIES: &[(&str, &str, &[&str])] = &[
    ("data", "database", DATABASE_WORDS),
    ("edge", "network", NETWORK_WORDS),
];

/// The reason given for a service that no plugin of the catalog fits.
pub(super) const NO_FIT: &str = "no stored run used a plugin on it, its name and tier match \
     no plugin, and it has no depends_on link";

/// The reason given for every service when the catalog has no fault at all.
pub(super) const EMPTY_CATALOG: &str = "the fault catalog is empty";

/// What the graph knows about one service, for the fault fit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceFacts {
    /// The tier the topology file declares, such as `data` or `edge`.
    pub tier: Option<String>,
    /// The plugins that stored runs used on the service.
    pub used_plugins: BTreeSet<String>,
}

/// The facts of each service: the `tier` of its node, and the plugin of
/// each fault that an `observed_on` edge links to it. A process fault has no
/// plugin, and other edges are skipped.
#[must_use]
pub fn service_facts(
    services: &[(NodeSummary, serde_json::Value)],
    edges: &[EdgeRecord],
) -> HashMap<String, ServiceFacts> {
    let mut facts: HashMap<String, ServiceFacts> = services
        .iter()
        .map(|(node, attrs)| {
            let tier = attrs.get("tier").and_then(serde_json::Value::as_str);
            let known = ServiceFacts {
                tier: tier.map(String::from),
                used_plugins: BTreeSet::new(),
            };
            (node.id.clone(), known)
        })
        .collect();
    for edge in edges.iter().filter(|edge| edge.rel == "observed_on") {
        let Some(plugin) = fault_plugin(&edge.src) else {
            continue;
        };
        facts
            .entry(edge.dst.clone())
            .or_default()
            .used_plugins
            .insert(plugin.to_string());
    }
    facts
}

/// The plugin of the fault id `fault:<plugin>::<function>`.
fn fault_plugin(fault_id: &str) -> Option<&str> {
    let (plugin, _) = fault_id.strip_prefix("fault:")?.split_once("::")?;
    Some(plugin)
}

/// The rule by which the plugins fit a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Fit {
    Used,
    Name,
    Tier { tier: String, family: &'static str },
    Link(usize),
}

impl Fit {
    /// The reason that says why `plugin` fits `service`.
    pub(super) fn reason(&self, plugin: &str, service: &str) -> String {
        match self {
            Self::Used => format!("fits: a stored run used {plugin} on {service}"),
            Self::Name => {
                let shared = shared_words(service_name(service), plugin).join(" and ");
                format!("fits: the name of {service} says {shared}, and so does {plugin}")
            }
            Self::Tier { tier, family } => {
                format!("fits: {service} is in the {tier} tier, and {plugin} is a {family} plugin")
            }
            Self::Link(links) => {
                let s = if *links == 1 { "" } else { "s" };
                format!(
                    "fits: {service} has {links} depends_on link{s}, and {plugin} is a network plugin"
                )
            }
        }
    }
}

/// The plugins of `plugins` that fit `service`, by the strongest rule any of
/// them meets, with that rule. `None` when no plugin fits.
pub(super) fn fitting<'p>(
    service: &str,
    facts: Option<&ServiceFacts>,
    links: usize,
    plugins: &[&'p str],
) -> Option<(Fit, Vec<&'p str>)> {
    let used = |plugin: &&str| facts.is_some_and(|known| known.used_plugins.contains(*plugin));
    let found = plugins.iter().copied().filter(used).collect::<Vec<_>>();
    if !found.is_empty() {
        return Some((Fit::Used, found));
    }
    let named = most_shared(service_name(service), plugins);
    if !named.is_empty() {
        return Some((Fit::Name, named));
    }
    if let Some(found) = tier_fit(facts, plugins) {
        return Some(found);
    }
    let network = in_family(plugins, NETWORK_WORDS);
    if links > 0 && !network.is_empty() {
        return Some((Fit::Link(links), network));
    }
    None
}

/// The plugins of the family that the declared tier calls for.
fn tier_fit<'p>(facts: Option<&ServiceFacts>, plugins: &[&'p str]) -> Option<(Fit, Vec<&'p str>)> {
    let tier = facts?.tier.as_deref()?;
    let (_, family, words) = TIER_FAMILIES
        .iter()
        .find(|(served, _, _)| served.eq_ignore_ascii_case(tier))?;
    let members = in_family(plugins, words);
    if members.is_empty() {
        return None;
    }
    let fit = Fit::Tier {
        tier: tier.to_string(),
        family,
    };
    Some((fit, members))
}

/// The plugins whose name has one of `family` as a word.
fn in_family<'p>(plugins: &[&'p str], family: &[&str]) -> Vec<&'p str> {
    plugins
        .iter()
        .copied()
        .filter(|plugin| words(plugin).any(|word| family.contains(&word.as_str())))
        .collect()
}

/// The plugins that share the most words with `name`; none when no plugin
/// shares a word.
fn most_shared<'p>(name: &str, plugins: &[&'p str]) -> Vec<&'p str> {
    let counted: Vec<(usize, &str)> = plugins
        .iter()
        .map(|plugin| (shared_words(name, plugin).len(), *plugin))
        .collect();
    let most = counted.iter().map(|(count, _)| *count).max().unwrap_or(0);
    if most == 0 {
        return Vec::new();
    }
    counted
        .into_iter()
        .filter(|(count, _)| *count == most)
        .map(|(_, plugin)| plugin)
        .collect()
}

/// The words that `name` and `plugin` share, in the order of the plugin name.
fn shared_words(name: &str, plugin: &str) -> Vec<String> {
    let in_name: BTreeSet<String> = words(name).collect();
    words(plugin)
        .filter(|word| in_name.contains(word))
        .collect()
}

/// The lowercase words of a name, split at each sign that is not a letter
/// or a digit. `tumult`, which every plugin name starts with, is left out.
fn words(name: &str) -> impl Iterator<Item = String> + '_ {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .filter(|word| word != "tumult")
}

/// The name of a service id, without its `svc:` prefix.
fn service_name(service: &str) -> &str {
    service.strip_prefix("svc:").unwrap_or(service)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_lowercase_and_leave_out_tumult_and_empty_parts() {
        let found: Vec<String> = words("tumult-DB_postgres--v2").collect();
        assert_eq!(found, ["db", "postgres", "v2"]);
    }

    #[test]
    fn a_fault_id_names_its_plugin_only_with_a_function() {
        assert_eq!(
            fault_plugin("fault:tumult-net::inject_latency"),
            Some("tumult-net")
        );
        assert_eq!(fault_plugin("fault:pause-database"), None);
        assert_eq!(fault_plugin("gap:tumult-net::inject_latency"), None);
    }

    #[test]
    fn a_tier_with_no_family_or_no_member_in_the_catalog_fits_nothing() {
        let facts = |tier: &str| ServiceFacts {
            tier: Some(tier.into()),
            used_plugins: BTreeSet::new(),
        };
        assert_eq!(
            tier_fit(Some(&facts("batch")), &["tumult-db-postgres"]),
            None
        );
        assert_eq!(tier_fit(Some(&facts("data")), &["tumult-net"]), None);
        assert_eq!(tier_fit(None, &["tumult-db-postgres"]), None);
    }

    #[test]
    fn a_link_with_no_network_plugin_in_the_catalog_fits_nothing() {
        assert_eq!(fitting("svc:api", None, 2, &["tumult-containers"]), None);
        assert_eq!(fitting("svc:api", None, 0, &["tumult-net"]), None);
    }
}
