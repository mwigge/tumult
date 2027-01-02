//! Whose a container, a host or an address is. A definition can act on
//! another system than its own: the database of an application, the client of
//! a database. The generator takes from a definition only the one server that
//! its system is known to be, and none that another system works in. What it
//! takes to connect there comes from one step, never from two.

use std::collections::{BTreeMap, BTreeSet};

use super::draft::names_this_machine;
use super::fit::{ArgumentSource, FitTable, Property, TargetClass};
use super::refusal::Refusal;
use super::secret::{Given, Sent};
use super::target::{address_host, server_of, Known, Secret, Target, Tie};
use crate::sanitise::lake_value;

/// The properties that name a server, and those that only mean something
/// with it: a port or a database of one server says nothing of another.
const OF_A_SERVER: [Property; 5] = [
    Property::Container,
    Property::Host,
    Property::HostPort,
    Property::Port,
    Property::Database,
];

/// The properties that name something and no server.
pub(super) const OF_NO_SERVER: [Property; 5] = [
    Property::Address,
    Property::AddressList,
    Property::Namespace,
    Property::Name,
    Property::Selector,
];

/// The properties that name a server.
const SERVERS: [Property; 3] = [Property::Container, Property::Host, Property::HostPort];

/// The machine that runs Tumult, where a step acts that names no server.
const HERE: &str = "localhost";

/// A server as a step names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Server {
    name: String,
    at: Port,
}

/// Where on its host a server answers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Port {
    /// It is a container.
    Container,
    /// The default port of the tool, which a step reaches that names none.
    Usual(Option<String>),
    /// Another one, that the step names.
    Named(String),
}

impl Port {
    fn number(&self) -> Option<&str> {
        match self {
            Self::Container | Self::Usual(None) => None,
            Self::Usual(Some(port)) | Self::Named(port) => Some(port),
        }
    }
}

impl Server {
    fn here() -> Self {
        Self::host(HERE, Port::Usual(None))
    }

    fn host(name: &str, at: Port) -> Self {
        let name = if names_this_machine(name) { HERE } else { name };
        Self {
            name: name.to_string(),
            at,
        }
    }

    fn container(name: &str) -> Self {
        Self {
            name: name.to_string(),
            at: Port::Container,
        }
    }

    fn is_container(&self) -> bool {
        self.at == Port::Container
    }

    fn is_here(&self) -> bool {
        !self.is_container() && self.name == HERE
    }

    /// Whether `other` is this server. A container and a host are one when
    /// they have the same name, and never by a part of it, and the step
    /// reaches the usual port of the tool there.
    fn is(&self, other: &Self) -> bool {
        self.name.eq_ignore_ascii_case(&other.name)
            && match (&self.at, &other.at) {
                (Port::Container, Port::Named(_)) | (Port::Named(_), Port::Container) => false,
                (Port::Container, _) | (_, Port::Container) => true,
                (own, theirs) => own.number() == theirs.number(),
            }
    }

    /// Whether `other` can be this server: a container answers on every port.
    fn can_be(&self, other: &Self) -> bool {
        self.name.eq_ignore_ascii_case(&other.name)
            && (self.is_container()
                || other.is_container()
                || self.at.number() == other.at.number())
    }

    /// Whether both are containers of one service, by all but their number.
    fn is_a_replica_of(&self, other: &Self) -> bool {
        self.is_container()
            && other.is_container()
            && without_replica(&self.name).eq_ignore_ascii_case(without_replica(&other.name))
    }

    /// The server as a reason shows it.
    fn shown(&self) -> String {
        match &self.at {
            Port::Named(port) => lake_value(&format!("{}:{port}", self.name)),
            Port::Container | Port::Usual(_) => lake_value(&self.name),
        }
    }

    /// How much the name says that this is the system `label`: see [`named_as`].
    fn tie_to(&self, label: &str) -> Option<Tie> {
        named_as(&self.name, self.is_container(), label)
    }
}

/// How much the name `server` says that it is the system `label`.
///
/// It is the system by the same name, also with the number of a replica
/// behind: `app`, `app-1` and `app_1` are `app`. The name of a host ends at its
/// first dot: `app.lab` is `app`. A name in front, as Docker Compose puts the
/// one of the project there, says less: `shop-app-1` is `app` when nothing says
/// otherwise. Compose gives a number too, so `payments-app` without one is
/// another service, and so is a name with anything else: `app-db-1` and
/// `app-replica` are not `app`.
fn named_as(server: &str, is_container: bool, label: &str) -> Option<Tie> {
    let (server, label) = (server.to_lowercase(), label.to_lowercase());
    if label.is_empty() {
        return None;
    }
    if server == label {
        return Some(Tie::Is);
    }
    let is_an_address = server.parse::<std::net::IpAddr>().is_ok();
    let name = match server.split_once('.') {
        Some((host, _)) if !is_container && !is_an_address => host,
        _ => &server,
    };
    let service = without_replica(name);
    if service == label || name == label {
        return Some(Tie::Is);
    }
    let project = service.strip_suffix(label.as_str())?;
    let is_a_project = project.len() > 1 && project.ends_with(['-', '_']);
    let has_a_number = service != name;
    (is_a_project && has_a_number).then_some(Tie::Named)
}

/// `name` without the number of a replica at its end.
fn without_replica(name: &str) -> &str {
    match name.rsplit_once(['-', '_']) {
        Some((service, number))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            service
        }
        _ => name,
    }
}

/// One value that it takes to connect to a server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    /// The server itself, its port or its database.
    Of(Property),
    /// An argument that reaches it, such as a user.
    Argument(String),
}

/// What one step gives to connect to its server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Connection {
    parts: BTreeMap<Part, String>,
    /// The definition it comes from.
    source: String,
    /// The secrets that the step sends there, when it names one server.
    sent: Option<Sent>,
}

impl Connection {
    /// Whether `other` gives every value of this one too. The server is known
    /// to be the same, so a default port in words is no other value.
    fn is_in(&self, other: &Self) -> bool {
        self.parts
            .iter()
            .filter(|(part, _)| **part != Part::Of(Property::Port))
            .all(|(part, value)| other.parts.get(part) == Some(value))
    }
}

/// The server of a target, and what the steps on it give to connect to it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Reached {
    server: Server,
    /// That of the step the target was found by comes first.
    connections: Vec<Connection>,
}

/// One step of a definition, as the generator reads it.
pub(super) struct StepRead {
    pub(super) plugin: String,
    /// Whether the step acts, and does not only look.
    pub(super) acts: bool,
    pub(super) declared: BTreeMap<String, ArgumentSource>,
    /// The arguments it gives, without the secrets.
    pub(super) arguments: BTreeMap<String, String>,
    /// How it gives each of its secrets.
    pub(super) secrets: BTreeMap<String, Given>,
}

impl StepRead {
    /// The value the step gives for each argument that takes one of `of`.
    pub(super) fn given<'s>(
        &'s self,
        of: &'s [Property],
    ) -> impl Iterator<Item = (Property, &'s str)> {
        self.declared.values().filter_map(move |argument| {
            let property = argument.from.filter(|property| of.contains(property))?;
            let value = self.arguments.get(&argument.name)?;
            Some((property, value.as_str()))
        })
    }

    /// The server that `argument` names with `value`.
    fn server_in(&self, argument: &ArgumentSource, value: &str) -> Server {
        if argument.from == Some(Property::Container) {
            return Server::container(value);
        }
        if argument.from == Some(Property::HostPort) {
            let port = |value: &str| {
                let port = value.strip_prefix(server_of(value))?.strip_prefix(':')?;
                Some(port.to_string())
            };
            let usual = argument.default.as_deref().and_then(port);
            return Server::host(server_of(value), port_of(port(value), usual));
        }
        let is_its_port = |other: &&ArgumentSource| {
            let declared = other.declared.as_ref();
            declared.is_some_and(|d| d.port_of.as_ref() == Some(&argument.name))
        };
        let port = self.declared.values().find(is_its_port);
        let given = port.and_then(|port| self.arguments.get(&port.name).cloned());
        let usual = port.and_then(|port| port.default.clone());
        Server::host(value, port_of(given, usual))
    }

    /// The servers the step reaches: those it names, else this machine for a
    /// step that takes one. None for a step that takes no server.
    fn servers(&self) -> BTreeSet<Server> {
        let takes_one =
            |argument: &&ArgumentSource| argument.from.is_some_and(|from| SERVERS.contains(&from));
        let named: BTreeSet<Server> = self
            .declared
            .values()
            .filter(takes_one)
            .filter_map(|a| Some(self.server_in(a, self.arguments.get(&a.name)?)))
            .collect();
        if named.is_empty() && self.declared.values().any(|a| takes_one(&a)) {
            return BTreeSet::from([Server::here()]);
        }
        named
    }

    fn is_on(&self, server: &Server) -> bool {
        self.servers().iter().any(|own| own.is(server))
    }

    /// Whether the step works inside a container.
    fn is_in_a_container(&self) -> bool {
        self.given(&[Property::Container]).next().is_some()
    }

    fn connection(&self, source: &str) -> Connection {
        let of_the_server = self
            .given(&OF_A_SERVER)
            .map(|(property, value)| (Part::Of(property), value.to_string()));
        let reaching = self
            .declared
            .values()
            .filter(|argument| argument.reaches && !argument.secret)
            .filter_map(|argument| {
                let value = self.arguments.get(&argument.name)?;
                Some((Part::Argument(argument.name.clone()), value.clone()))
            });
        let sent = Sent {
            in_the_container: self.is_in_a_container(),
            given: self.secrets.clone(),
            source: source.to_string(),
        };
        Connection {
            parts: of_the_server.chain(reaching).collect(),
            source: source.to_string(),
            // Of two servers, nothing says which one a secret is for.
            sent: (self.servers().len() == 1).then_some(sent),
        }
    }
}

/// The port that a step reaches: the one it gives, else the `usual` one.
fn port_of(given: Option<String>, usual: Option<String>) -> Port {
    match given {
        Some(given) if Some(&given) != usual.as_ref() => Port::Named(given),
        _ => Port::Usual(usual),
    }
}

/// Whether a function of `plugin` is made for a class of `technology`: a step
/// of it works in the target itself, as a query does in a database.
fn is_made_for(table: &FitTable, plugin: &str, technology: &BTreeSet<TargetClass>) -> bool {
    table
        .entries
        .iter()
        .any(|entry| entry.plugin == plugin && !entry.fits.is_disjoint(technology))
}

/// Take from `steps` the server that `target` is, with what one step gives to
/// connect to it, and keep how the definition is tied to every server it
/// names.
///
/// The server is the one with the strongest tie, the first of them. A server
/// that the definition only acts on or looks at, with a name that says nothing
/// of the system, is not known to be the target: it is left out, with the
/// reason.
pub(super) fn take_its_server(
    target: &mut Target,
    steps: &[StepRead],
    table: &FitTable,
    source: &str,
) {
    let technology = target.technology_classes();
    let label = target.label.clone();
    let mut ties: BTreeMap<Server, Tie> = BTreeMap::new();
    for step in steps {
        let by_tool = is_made_for(table, &step.plugin, &technology).then_some(Tie::Works);
        let by_use = if step.acts { Tie::Acts } else { Tie::Looks };
        for server in step.servers() {
            let tie = server.tie_to(&label).max(by_tool).unwrap_or(by_use);
            let known = ties.entry(server).or_insert(tie);
            *known = tie.max(*known);
        }
    }
    let named = steps.iter().flat_map(StepRead::servers);
    let elsewhere: Vec<Server> = named.filter(|server| !server.is_here()).collect();
    // The last of the equal ones of a reversed list is the first.
    let strongest = elsewhere.iter().rev().max_by_key(|server| ties[*server]);
    let here = || {
        steps
            .iter()
            .flat_map(StepRead::servers)
            .find(Server::is_here)
    };
    let Some(server) = strongest.cloned().or_else(here) else {
        return;
    };
    let on_it: Vec<&StepRead> = steps.iter().filter(|step| step.is_on(&server)).collect();
    let mut connections: Vec<Connection> =
        on_it.iter().map(|step| step.connection(source)).collect();
    share_the_container(&mut connections);
    for step in &on_it {
        let in_the_container = step.is_in_a_container();
        for argument in step.declared.values().filter(|argument| argument.secret) {
            target.secrets.insert(Secret {
                argument: argument.name.clone(),
                in_the_container,
                given: step.secrets.contains_key(&argument.name),
            });
        }
    }
    let tie = ties[&server];
    target.works_in = ties;
    target.reached = Some(Reached {
        server: server.clone(),
        connections,
    });
    connect(target, &[]);
    if !server.is_here() && tie < Tie::Named {
        let reason = not_known_to_be(&server, &label, tie);
        leave_out_its_server(target, &reason);
    }
    leave_out_the_second(target, &server, &elsewhere);
}

/// Say of the servers `named` beside `server` why no draft is aimed at them.
fn leave_out_the_second(target: &mut Target, server: &Server, named: &[Server]) {
    let label = target.label.clone();
    for (property, is_container) in [
        (Property::Container, true),
        (Property::Host, false),
        (Property::HostPort, false),
    ] {
        let mut others = named.iter().filter(|other| !other.is(server));
        let Some(other) = others.find(|other| other.is_container() == is_container) else {
            continue;
        };
        if target.properties.contains_key(&property) {
            continue;
        }
        let tie = target.works_in[other];
        let reason = if tie < Tie::Named {
            not_known_to_be(other, &label, tie)
        } else {
            Refusal::new(
                format!(
                    "the experiment of {} names two servers, {} and {}, and a draft keeps to one",
                    lake_value(&label),
                    server.shown(),
                    other.shown()
                ),
                format!("Register an experiment for {} alone", other.shown()),
            )
        };
        target.left_out.entry(property).or_insert(reason);
    }
}

/// Give each of `connections`, which are to one server, the container that one
/// of them names: a host with the name of the container is that container.
fn share_the_container(connections: &mut [Connection]) {
    let container = Part::Of(Property::Container);
    let known = connections.iter().find_map(|c| c.parts.get(&container));
    let Some(name) = known.cloned() else {
        return;
    };
    for connection in connections {
        let known = connection.parts.entry(container.clone());
        known.or_insert_with(|| name.clone());
    }
}

/// The word that says that a value is one of two.
const ANOTHER: &str = "and another";

/// Set what `target` takes to connect to its server: the values of its first
/// step, or all those of one step that gives the same ones and more, of its own
/// definition or of `others`. Where such steps disagree, the value is withheld:
/// the generator does not pick one.
///
/// A definition whose own steps refer to a secret keeps to its own steps, and
/// no definition takes a secret of another one. So a secret only ever goes with
/// the address, the port, the user and the database of the step that sends it.
fn connect(target: &mut Target, others: &[&Connection]) {
    let Some(reached) = target.reached.clone() else {
        return;
    };
    let refers = |own: &Connection| own.sent.as_ref().is_some_and(Sent::has_a_reference);
    let others = if reached.connections.iter().any(refers) {
        &[]
    } else {
        others
    };
    let Some((first, own)) = reached.connections.split_first() else {
        return;
    };
    let more: Vec<&Connection> = own
        .iter()
        .chain(others.iter().copied())
        .filter(|other| first.is_in(other))
        .collect();
    let mut told: BTreeMap<&Part, BTreeMap<&String, &String>> = BTreeMap::new();
    for connection in &more {
        for (part, value) in &connection.parts {
            if !first.parts.contains_key(part) {
                let values = told.entry(part).or_default();
                values.entry(value).or_insert(&connection.source);
            }
        }
    }
    let apart: Vec<(&Part, Vec<&str>)> = told
        .iter()
        .filter(|(part, values)| values.len() > 1 && **part != &Part::Of(Property::Port))
        .map(|(part, values)| {
            (
                *part,
                values.values().map(|source| source.as_str()).collect(),
            )
        })
        .collect();
    // The last of the equal ones of a reversed list is the first. Of two that
    // say as much, the one that refers to a secret says how to get in.
    let says = |c: &&&Connection| (c.parts.len(), refers(c));
    let fullest = more.iter().rev().max_by_key(says);
    let taken = match fullest {
        Some(fullest) if apart.is_empty() => *fullest,
        _ => first,
    };
    for property in OF_A_SERVER {
        target.properties.remove(&property);
    }
    target.reached_with.clear();
    target.withheld.clear();
    let is_taken = |own: &Connection| std::ptr::eq(own, taken);
    let is_its_own = reached.connections.iter().any(is_taken);
    target.sent = taken.sent.clone().filter(|_| is_its_own);
    for (part, value) in &taken.parts {
        let is_own = first.parts.contains_key(part);
        let mut source = if is_own { first } else { taken }.source.clone();
        match part {
            Part::Of(property) => target.set(*property, value, &source),
            Part::Argument(name) if value.contains("${") => {
                let reason = "the registered steps take it from the configuration or a secret, \
                              and a draft holds no value of these";
                target.withheld.insert(name.clone(), reason.into());
            }
            Part::Argument(name) => {
                let names_another =
                    |c: &&Connection| c.parts.get(part).is_some_and(|other| other != value);
                if own.iter().any(|c| names_another(&c)) {
                    source = format!("{source}, {ANOTHER} step of it names another");
                } else if let Some(other) = others.iter().find(|c| names_another(c)) {
                    source = format!("{source}, {ANOTHER} is named by {}", other.source);
                }
                let known = Known {
                    value: value.clone(),
                    source,
                };
                target.reached_with.insert(name.clone(), known);
            }
        }
    }
    for (part, sources) in apart {
        if let Part::Argument(name) = part {
            let reason = Refusal::new(
                format!(
                    "the registered definitions disagree on it: {}",
                    sources.join(" and ")
                ),
                format!("Give {name} the same value in each of them"),
            );
            target.withheld.insert(name.clone(), reason);
        }
    }
}

/// Tell each of `targets` what the other definitions of the same server in the
/// same environment know of how it is reached: see [`connect`].
pub(super) fn share_how_they_are_reached(targets: &mut [Target]) {
    let all = targets.to_vec();
    for target in targets.iter_mut().filter(|t| t.environment.is_some()) {
        let Some(reached) = target.reached.clone() else {
            continue;
        };
        let others: Vec<&Target> = all
            .iter()
            .filter(|other| {
                let same = |theirs: &Reached| theirs.server.is(&reached.server);
                other.id != target.id
                    && other.environment == target.environment
                    && other.reached.as_ref().is_some_and(same)
            })
            .collect();
        let secrets = others.iter().flat_map(|other| other.secrets.clone());
        target.secrets.extend(secrets);
        let connections: Vec<&Connection> = others
            .iter()
            .filter_map(|other| other.reached.as_ref())
            .flat_map(|theirs| &theirs.connections)
            .collect();
        connect(target, &connections);
    }
}

/// Why `server` is no target of a draft for `label`.
fn not_known_to_be(server: &Server, label: &str, tie: Tie) -> Refusal {
    let (server, label) = (server.shown(), lake_value(label));
    let does = if tie == Tie::Acts {
        "acts on"
    } else {
        "looks at"
    };
    Refusal::new(
        format!(
            "the experiment of {label} {does} {server}, and nothing says that {server} is {label}"
        ),
        format!("Register an experiment whose target is {server}"),
    )
}

/// Take the server and all that belongs to it out of `target`, for `reason`.
fn leave_out_its_server(target: &mut Target, reason: &Refusal) {
    for property in OF_A_SERVER {
        if target.properties.remove(&property).is_some() {
            target.left_out.insert(property, reason.clone());
        }
    }
    // What the steps said is of that server.
    target.reached = None;
    target.reached_with.clear();
    target.withheld.clear();
    target.secrets.clear();
    target.sent = None;
}

/// Take from each of `targets` the server and the address that another system
/// of the same environment works in, or can as well be. A definition with no
/// environment can be of this one.
pub(super) fn leave_out_other_systems(targets: &mut [Target]) {
    let all = targets.to_vec();
    for target in targets {
        let near: Vec<&Target> = all
            .iter()
            .filter(|other| other.environment == target.environment || other.environment.is_none())
            .collect();
        let others: Vec<&Target> = near
            .iter()
            .copied()
            .filter(|other| !other.label.eq_ignore_ascii_case(&target.label))
            .collect();
        let server = target
            .reached
            .as_ref()
            .map(|reached| reached.server.clone());
        if let Some(server) = server.filter(|server| !server.is_here()) {
            let taken = whose(target, &server, &others);
            let reason = taken.or_else(|| which_of_two(target, &server, &near));
            if let Some(reason) = reason {
                leave_out_its_server(target, &reason);
            }
        }
        let url = target.properties.get(&Property::Url);
        let url = url.map(|known| known.value.clone());
        if let Some(reason) = url.and_then(|url| whose_address(target, &url, &others)) {
            target.properties.remove(&Property::Url);
            target.left_out.insert(Property::Url, reason);
        }
        let check = target.check.as_ref().map(|check| check.url.clone());
        if check.is_some_and(|url| whose_address(target, &url, &others).is_some()) {
            target.check = None;
        }
    }
}

/// How `other` is tied to `server`: by its own steps, or by its name.
fn tie_of(other: &Target, server: &Server) -> Option<Tie> {
    let by_a_step = other.works_in.iter().filter(|(own, _)| own.can_be(server));
    let by_a_step = by_a_step.map(|(_, tie)| *tie).max();
    by_a_step.max(server.tie_to(&other.label))
}

/// Why `server` is not known to be `target` alone, by the other systems of
/// its environment. Two definitions of one technology that work in one server
/// are two names of one system, unless the server has the name of one of them.
fn whose(target: &Target, server: &Server, others: &[&Target]) -> Option<Refusal> {
    let own = tie_of(target, server);
    let technology = target.technology_classes();
    let other = others
        .iter()
        .filter(|other| {
            let tie = tie_of(other, server);
            let same = own >= Some(Tie::Works)
                && tie == own
                && !other.technology_classes().is_disjoint(&technology);
            tie >= Some(Tie::Named) && tie >= own && !same
        })
        .max_by_key(|other| tie_of(other, server))?;
    let name = server.shown();
    let [label, source] = [&target.label, &target.source].map(|text| lake_value(text));
    let [their_label, their_source] = [&other.label, &other.source].map(|text| lake_value(text));
    if tie_of(other, server) == own {
        let why = format!(
            "it is not clear whose {name} is: {source} works in it, and {their_source} too"
        );
        return Some(why.into());
    }
    Some(Refusal::new(
        format!("{name} is not {label}: it is where {their_label} works, by {their_source}"),
        format!("Ask for a draft for {their_label} instead"),
    ))
}

/// Why it is not clear that `server` is `target`: it is by a name in front
/// only, and the definitions `near` name another server with the same end. Two
/// replicas of one service are no two servers here.
fn which_of_two(target: &Target, server: &Server, near: &[&Target]) -> Option<Refusal> {
    if tie_of(target, server) != Some(Tie::Named) {
        return None;
    }
    let label = &target.label;
    let named = near.iter().flat_map(|other| other.works_in.keys());
    let another = named
        .filter(|other| !other.can_be(server) && !other.is_a_replica_of(server))
        .find(|other| other.tie_to(label).is_some())?;
    Some(Refusal::new(
        format!(
            "it is not clear which one is {}: {} or {}",
            lake_value(label),
            server.shown(),
            another.shown()
        ),
        format!("Register an experiment whose target is {}", server.shown()),
    ))
}

/// Whether the host of the address `url` is `target`: by its whole name, or as
/// the server that the target is.
pub(super) fn is_its_address(target: &Target, url: &str) -> bool {
    let host = Server::host(address_host(url), Port::Usual(None));
    let own = target.reached.as_ref();
    let is_its_server = |own: &Reached| own.server.name.eq_ignore_ascii_case(&host.name);
    !host.is_here()
        && (host.tie_to(&target.label) == Some(Tie::Is) || own.is_some_and(is_its_server))
}

/// Why the address `url` is not of `target`: its host is another system.
fn whose_address(target: &Target, url: &str, others: &[&Target]) -> Option<Refusal> {
    let host = Server::host(address_host(url), Port::Usual(None));
    let name_is = |label: &str| host.tie_to(label);
    // By the name of the host, or by a step that works there on any port.
    let tie = |of: &Target| {
        let there = of.works_in.iter().filter(|(server, tie)| {
            server.name.eq_ignore_ascii_case(&host.name) && **tie >= Tie::Named
        });
        let works = there.map(|(_, tie)| *tie).max();
        works.max(name_is(&of.label))
    };
    let own = tie(target);
    let other = others.iter().find(|other| tie(other) > own)?;
    let label = lake_value(&target.label);
    Some(Refusal::new(
        format!(
            "its address is one of {}, by {}: a draft for {label} would act on another system",
            lake_value(&other.label),
            lake_value(&other.source)
        ),
        format!("Name the address of {label} in a step of its experiment"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_on_this_machine_is_of_no_system_also_not_of_one_with_its_name() {
        let target = |label: &str| Target::new("ext:a", label, "ext");
        for url in [
            "http://localhost:8080/",
            "http://127.0.0.1/",
            "http://[::1]:80/",
        ] {
            assert!(!is_its_address(&target("localhost"), url), "{url}");
        }
        assert!(is_its_address(&target("shop"), "http://shop.lab:8080/"));
    }

    #[test]
    fn a_host_ends_at_its_first_dot_and_a_container_does_not() {
        for (server, is_container, tie) in [
            ("app.lab", false, Some(Tie::Is)),
            ("app-1.lab", false, Some(Tie::Is)),
            ("shop-app-1.lab", false, Some(Tie::Named)),
            ("shop-app.lab", false, None),
            ("shop-app", true, None),
            ("app.lab", true, None),
            ("lab.app", false, None),
            ("app-db.lab", false, None),
            ("-app", true, None),
            ("-app-1", true, None),
            ("app-", true, None),
        ] {
            assert_eq!(named_as(server, is_container, "app"), tie, "{server}");
        }
        assert_eq!(named_as("10.0.0.7", false, "10"), None);
        assert_eq!(named_as("10.0.0.7", false, "10.0.0.7"), Some(Tie::Is));
        assert_eq!(named_as("app", true, ""), None);
        assert_eq!(named_as("app-1", true, "app-1"), Some(Tie::Is));
    }
}
