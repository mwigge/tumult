//! Whose a container, a host or an address is. A definition can act on
//! another system than its own: the database of an application, the client of
//! a database. The generator takes from a definition only the one server that
//! its system is known to be, and none that another system works in.

use std::collections::{BTreeMap, BTreeSet};

use super::draft::names_this_machine;
use super::fit::{ArgumentSource, FitTable, Property, TargetClass};
use crate::sanitise::lake_value;

use super::target::{address_host, server_of, Target, Tie};

/// The properties that name a server, and those that only mean something
/// with it: a port or a database of one server says nothing of another.
pub(super) const OF_A_SERVER: [Property; 5] = [
    Property::Container,
    Property::Host,
    Property::HostPort,
    Property::Port,
    Property::Database,
];

/// The properties that name a server.
const SERVERS: [Property; 3] = [Property::Container, Property::Host, Property::HostPort];

/// The machine that runs Tumult, where a step acts that names no server.
const HERE: &str = "localhost";

/// `server`, or [`HERE`] for any name of the machine that runs Tumult.
fn or_here(server: &str) -> &str {
    if names_this_machine(server) {
        HERE
    } else {
        server
    }
}

/// One step of a definition, as the generator reads it.
pub(super) struct StepRead {
    pub(super) plugin: String,
    /// Whether the step acts, and does not only look.
    pub(super) acts: bool,
    pub(super) declared: BTreeMap<String, ArgumentSource>,
    pub(super) arguments: BTreeMap<String, String>,
}

impl StepRead {
    /// The value the step gives for each argument that takes one of `of`.
    fn given<'s>(&'s self, of: &'s [Property]) -> impl Iterator<Item = (Property, &'s str)> {
        self.declared.values().filter_map(move |argument| {
            let property = argument.from.filter(|property| of.contains(property))?;
            let value = self.arguments.get(&argument.name)?;
            Some((property, value.as_str()))
        })
    }

    /// The servers the step reaches: those it names, else this machine for a
    /// step that takes one. None for a step that takes no server.
    pub(super) fn servers(&self) -> BTreeSet<&str> {
        let mut named: BTreeSet<&str> = self
            .given(&SERVERS)
            .map(|(_, value)| or_here(server_of(value)))
            .collect();
        let takes_one = self
            .declared
            .values()
            .any(|a| a.from.is_some_and(|from| SERVERS.contains(&from)));
        if named.is_empty() && takes_one {
            return BTreeSet::from([HERE]);
        }
        // Inside a container this machine is the container.
        if named.len() > 1 {
            named.remove(HERE);
        }
        named
    }
}

/// How much the name `server` says that it is the system `label`: the same
/// name, or one that holds it as a whole part, as `shop-app-1` holds `app`.
fn named_as(server: &str, label: &str) -> Option<Tie> {
    let parts = |name: &str| -> Vec<String> {
        name.split(['-', '_', '.', '/'])
            .map(str::to_ascii_lowercase)
            .collect()
    };
    if server.eq_ignore_ascii_case(label) {
        return Some(Tie::Works);
    }
    let (server, label) = (parts(server), parts(label));
    server
        .windows(label.len())
        .any(|some| some == label)
        .then_some(Tie::Named)
}

/// Whether a function of `plugin` is made for a class of `technology`: a step
/// of it works in the target itself, as a query does in a database.
fn is_made_for(table: &FitTable, plugin: &str, technology: &BTreeSet<TargetClass>) -> bool {
    table
        .entries
        .iter()
        .any(|entry| entry.plugin == plugin && !entry.fits.is_disjoint(technology))
}

/// Take from `steps` the server that `target` is, with the values of the
/// steps on that server alone, and keep how the definition is tied to every
/// server it names. Gives the steps on that server.
///
/// The server is the one with the strongest tie, the first of them. A server
/// that the definition only acts on or looks at, with a name that says nothing
/// of the system, is not known to be the target: it is left out, with the
/// reason.
pub(super) fn take_its_server<'s>(
    target: &mut Target,
    steps: &'s [StepRead],
    table: &FitTable,
    source: &str,
) -> Vec<&'s StepRead> {
    let technology = target.classes();
    let tie_of = |step: &StepRead, server: &str| {
        let by_name = named_as(server, &target.label);
        let by_tool = is_made_for(table, &step.plugin, &technology).then_some(Tie::Works);
        let by_use = if step.acts { Tie::Acts } else { Tie::Looks };
        by_name.max(by_tool).unwrap_or(by_use)
    };
    let mut ties: BTreeMap<String, Tie> = BTreeMap::new();
    for step in steps {
        for server in step.servers() {
            let tie = tie_of(step, server);
            let known = ties.entry(server.to_string()).or_insert(tie);
            *known = tie.max(*known);
        }
    }
    let strongest = |step: &&StepRead| {
        let servers = step.servers();
        let named = servers.iter().filter(|server| **server != HERE);
        named.map(|server| ties[*server]).max()
    };
    // The last of the equal ones of a reversed list is the first.
    let main = steps
        .iter()
        .rev()
        .filter(|step| strongest(step).is_some())
        .max_by_key(strongest);
    let mut on_it: BTreeSet<&str> = main.map(StepRead::servers).unwrap_or_default();
    let mut chosen: BTreeMap<Property, &str> =
        main.iter().flat_map(|step| step.given(&SERVERS)).collect();
    let by_name = |servers: &BTreeSet<&str>| {
        servers
            .iter()
            .all(|server| named_as(server, &target.label).is_some())
    };
    // A step that names a container and a host says that they are one server.
    // So do a container and a host that both have the name of the system,
    // unless another step named a different one.
    while let Some(more) = steps.iter().find(|step| {
        let servers = step.servers();
        let is_one = !servers.is_disjoint(&on_it)
            || (by_name(&servers) && by_name(&on_it) && !on_it.is_empty());
        let agrees = step
            .given(&SERVERS)
            .all(|(property, value)| chosen.get(&property).is_none_or(|known| *known == value));
        !servers.is_subset(&on_it) && is_one && agrees
    }) {
        on_it.extend(more.servers());
        for (property, value) in more.given(&SERVERS) {
            chosen.entry(property).or_insert(value);
        }
    }
    let of_the_server: Vec<&StepRead> = steps
        .iter()
        .filter(|step| {
            let servers = step.servers();
            servers.is_empty() || !servers.is_disjoint(&on_it) || (on_it.is_empty())
        })
        .collect();
    for step in &of_the_server {
        for (property, value) in step.given(&OF_A_SERVER) {
            if !target.properties.contains_key(&property) {
                target.set(property, value, source);
            }
        }
    }
    let tie = on_it.iter().map(|server| ties[*server]).max();
    let label = target.label.clone();
    if let (Some(tie @ (Tie::Acts | Tie::Looks)), Some(server)) = (tie, on_it.first()) {
        let reason = not_known_to_be(server, &label, tie);
        leave_out_its_server(target, &reason);
    }
    let container = steps
        .iter()
        .flat_map(|step| step.given(&[Property::Container]).collect::<Vec<_>>())
        .map(|(_, container)| container)
        .find(|container| !on_it.contains(container));
    if let Some(container) =
        container.filter(|_| !target.properties.contains_key(&Property::Container))
    {
        let reason = match (ties[container], on_it.first()) {
            (Tie::Named | Tie::Works, Some(server)) => {
                let named = [&label, *server, container].map(lake_value);
                let [label, server, container] = named;
                format!(
                    "the experiment of {label} names two servers, {server} and {container}, and a \
                 draft keeps to {server}. Register an experiment for {container} alone"
                )
            }
            (tie, _) => not_known_to_be(container, &label, tie),
        };
        target.left_out.entry(Property::Container).or_insert(reason);
    }
    target.works_in = ties;
    of_the_server
}

/// Why `server` is no target of a draft for `label`.
fn not_known_to_be(server: &str, label: &str, tie: Tie) -> String {
    let (server, label) = (lake_value(server), lake_value(label));
    let does = if tie == Tie::Acts {
        "acts on"
    } else {
        "looks at"
    };
    format!(
        "the experiment of {label} {does} {server}, and nothing says that {server} is {label}. \
         Register an experiment whose target is {server}, or write this one yourself"
    )
}

/// Take the server and all that belongs to it out of `target`, for `reason`.
fn leave_out_its_server(target: &mut Target, reason: &str) {
    for property in OF_A_SERVER {
        if target.properties.remove(&property).is_some() {
            target.left_out.insert(property, reason.to_string());
        }
    }
    // What the steps said is of that server.
    target.reached_with.clear();
    target.withheld.clear();
    target.secrets.clear();
}

/// Take from each of `targets` the server and the address that another system
/// of `targets` in the same environment works in. When both do, it is not
/// clear whose it is, and neither gets it.
pub(super) fn leave_out_other_systems(targets: &mut [Target]) {
    let all = targets.to_vec();
    for target in targets {
        let others: Vec<&Target> = all
            .iter()
            .filter(|other| {
                other.environment == target.environment
                    && !other.label.eq_ignore_ascii_case(&target.label)
            })
            .collect();
        let servers = target.names().into_iter().filter(|s| or_here(s) != HERE);
        let servers: Vec<String> = servers.map(ToString::to_string).collect();
        let taken = servers
            .iter()
            .find_map(|server| whose(target, server, &others));
        if let Some(reason) = taken {
            leave_out_its_server(target, &reason);
        }
        let url = target
            .properties
            .get(&Property::Url)
            .map(|k| k.value.clone());
        if let Some(reason) = url.and_then(|url| whose_address(target, &url, &others)) {
            target.properties.remove(&Property::Url);
            target.left_out.insert(Property::Url, reason);
        }
        let looks_elsewhere = target
            .check
            .as_ref()
            .and_then(|check| whose_address(target, &check.url, &others))
            .is_some();
        if looks_elsewhere {
            target.check = None;
        }
    }
}

/// Why `server` is not known to be `target` alone, by the other systems of
/// its environment. Two definitions of one technology that work in one server
/// are two names of one system.
fn whose(target: &Target, at: &str, others: &[&Target]) -> Option<String> {
    let own = target.works_in.get(at).copied();
    let technology = target.technology_classes();
    let other = others
        .iter()
        .filter(|other| {
            let tie = other.works_in.get(at).copied();
            let same = own == Some(Tie::Works)
                && tie == own
                && !other.technology_classes().is_disjoint(&technology);
            tie >= Some(Tie::Named) && tie >= own && !same
        })
        .max_by_key(|other| other.works_in.get(at).copied())?;
    let [server, label, source] = [at, &target.label, &target.source].map(lake_value);
    let [their_label, their_source] = [&other.label, &other.source].map(|text| lake_value(text));
    if other.works_in.get(at).copied() == own {
        return Some(format!(
            "it is not clear whose {server} is: {source} works in it, and {their_source} too. Write \
             this experiment yourself"
        ));
    }
    Some(format!(
        "{server} is not {label}: it is where {their_label} works, by {their_source}. Ask for a \
         draft for {their_label} instead"
    ))
}

/// Why the address `url` is not of `target`: its host is another system.
fn whose_address(target: &Target, url: &str, others: &[&Target]) -> Option<String> {
    let host = address_host(url);
    let own = named_as(host, &target.label);
    let other = others.iter().find(|other| {
        let works = other.works_in.get(host).copied();
        named_as(host, &other.label).max(works.filter(|tie| *tie >= Tie::Named)) > own
    })?;
    Some(format!(
        "its address is one of {}, by {}: a draft for {} would act on another system",
        lake_value(&other.label),
        lake_value(&other.source),
        lake_value(&target.label)
    ))
}
