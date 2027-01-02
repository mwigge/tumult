//! A target of the generator: a node the lake knows, with the properties
//! a step can aim at, and where each came from.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use tumult_core::types::holds_a_key;

use super::fit::{Property, TargetClass};
use super::ownership::{Reached, Server};
use super::refusal::Refusal;
use super::secret::Sent;
use crate::sanitise::lake_value;

/// A value the node holds, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Known {
    pub value: String,
    /// Where the value came from, such as `Star Map detail endpoint`.
    pub source: String,
}

/// That a step takes a secret to reach the target, or gets in without it. It
/// never holds the secret.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Secret {
    /// The name of the argument.
    pub argument: String,
    /// Whether the step works inside the container of the target.
    pub in_the_container: bool,
    /// Whether the step gave it.
    pub given: bool,
}

/// One target: a node and what it knows of itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Target {
    /// The id of the node, such as `ext:orders-db`.
    pub id: String,
    /// The name of the system, as runs name it in their target.
    pub label: String,
    /// The kind of the node: `service`, `workload`, `host` or `ext`.
    pub kind: String,
    /// What the node is, such as `postgresql`.
    pub technology: Option<String>,
    /// The environment the node runs in.
    pub environment: Option<String>,
    /// The values a step can aim at.
    pub properties: BTreeMap<Property, Known>,
    /// How the target is reached beside its properties, by the name of the
    /// argument that takes it: the user of its database, the container
    /// runtime.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub reached_with: BTreeMap<String, Known>,
    /// The arguments that a draft can not take from the registered steps, and
    /// why: a value of the configuration, or one they disagree on.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub withheld: BTreeMap<String, Refusal>,
    /// The properties that the registered definition names and that are not
    /// known to be of this target, and why: no draft takes them. Each name in
    /// a reason is cleaned as lake text is.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub left_out: BTreeMap<Property, Refusal>,
    /// How the definition is tied to each server that its steps name.
    #[serde(skip)]
    pub(super) works_in: BTreeMap<Server, Tie>,
    /// The server it is, and what the steps on it give to connect to it.
    #[serde(skip)]
    pub(super) reached: Option<Reached>,
    /// The health check of the application that the definition has.
    #[serde(skip)]
    pub(super) check: Option<Check>,
    /// The table that a step of the definition names, with its database.
    #[serde(skip)]
    pub(super) table: Option<Table>,
    /// The secrets that the registered steps give to get in.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub secrets: BTreeSet<Secret>,
    /// The secrets that the step sends which the address, the port, the user
    /// and the database are of: a step of the definition itself.
    #[serde(skip)]
    pub(super) sent: Option<Sent>,
    /// Where the node and its environment came from, such as `the
    /// registered definition redis-chaos`.
    pub source: String,
    /// The fields whose text needed cleaning: `label`, `technology`,
    /// `environment` or the name of a property. A draft never carries
    /// one of them.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub unclean: BTreeSet<String>,
}

/// How a definition is tied to a server, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Tie {
    /// A probe reads it.
    Looks,
    /// A step acts on it.
    Acts,
    /// Its name is the one of the system with another in front and the number
    /// of a replica behind, as Docker Compose puts them there.
    Named,
    /// A tool made for the technology of the system works in it.
    Works,
    /// It has the name of the system.
    Is,
}

/// A `tumult-http::check` of a registered definition: its address and all its
/// arguments, as JSON.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Check {
    pub(super) url: String,
    pub(super) arguments: String,
    pub(super) source: String,
}

/// A table of a database, as one step names both.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Table {
    pub(super) database: String,
    pub(super) name: String,
    pub(super) source: String,
}

/// Why no draft holds the address `url` of `label`: a user, a query, a
/// fragment or a long part of letters and digits can be a secret. The reason does not repeat it.
pub(super) fn secret_in_address(url: &str, label: &str) -> Option<Refusal> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    url.contains(['?', '#'])
        .then_some("a query or a fragment")
        .or_else(|| rest.contains('@').then_some("a user"))
        .or_else(|| holds_a_key(rest).then_some("a part that looks like a key"))
        .map(|holds| {
            let label = lake_value(label);
            format!(
                "the address of {label} holds {holds}, which can be a secret, and a draft never \
                 holds one"
            )
            .into()
        })
}

/// The host of the address `url`, without its port.
pub(super) fn address_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    server_of(rest.split('/').next().unwrap_or(rest))
}

/// The server in `value`: a container, a host, or `host:port`.
pub(super) fn server_of(value: &str) -> &str {
    match value.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.parse::<u16>().is_ok() => host,
        _ => value,
    }
}

/// The technologies of each class, as a node or a run names them.
const TECHNOLOGIES: [(&str, TargetClass); 11] = [
    ("postgresql", TargetClass::Postgres),
    ("postgres", TargetClass::Postgres),
    ("mysql", TargetClass::Mysql),
    ("mariadb", TargetClass::Mysql),
    ("redis", TargetClass::Redis),
    ("kafka", TargetClass::KafkaBroker),
    ("kubernetes", TargetClass::K8sWorkload),
    ("http", TargetClass::HttpService),
    ("https", TargetClass::HttpService),
    ("linux", TargetClass::Host),
    ("host", TargetClass::Host),
];

/// The kinds of node of each class.
const KINDS: [(&str, TargetClass); 3] = [
    ("service", TargetClass::HttpService),
    ("workload", TargetClass::K8sWorkload),
    ("host", TargetClass::Host),
];

impl Target {
    /// A node with no technology, environment or property.
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: kind.into(),
            technology: None,
            environment: None,
            properties: BTreeMap::new(),
            reached_with: BTreeMap::new(),
            withheld: BTreeMap::new(),
            left_out: BTreeMap::new(),
            works_in: BTreeMap::new(),
            reached: None,
            check: None,
            table: None,
            secrets: BTreeSet::new(),
            sent: None,
            source: "the node".to_string(),
            unclean: BTreeSet::new(),
        }
    }

    /// The node with `property` set to `value`, from `source`.
    #[must_use]
    pub fn with(mut self, property: Property, value: &str, source: &str) -> Self {
        self.set(property, value, source);
        self
    }

    pub(super) fn set(&mut self, property: Property, value: &str, source: &str) {
        self.properties.insert(
            property,
            Known {
                value: value.to_string(),
                source: source.to_string(),
            },
        );
    }

    /// Aim at the table the definition names, while the node still has the
    /// database that the same step names with it.
    pub(super) fn keep_its_table(&mut self) {
        self.properties.remove(&Property::Table);
        let database = self.properties.get(&Property::Database);
        let its_own = self
            .table
            .clone()
            .filter(|table| database.is_some_and(|known| known.value == table.database));
        if let Some(table) = its_own {
            self.set(Property::Table, &table.name, &table.source);
        }
    }

    /// The node with each text cleaned as lake text is: control
    /// characters and escape sequences removed and cut to a bound. Each
    /// field that needed it is named in [`Self::unclean`].
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        self.leave_out_secret_addresses();
        let mut unclean = std::mem::take(&mut self.unclean);
        let mut clean = |field: &str, text: &mut String| {
            let (cleaned, changed) = crate::sanitise::lake_text(text);
            if changed {
                unclean.insert(field.to_string());
                *text = cleaned;
            }
        };
        clean("id", &mut self.id);
        clean("label", &mut self.label);
        clean("kind", &mut self.kind);
        clean("source", &mut self.source);
        if let Some(technology) = &mut self.technology {
            clean("technology", technology);
        }
        if let Some(environment) = &mut self.environment {
            clean("environment", environment);
        }
        for (property, known) in &mut self.properties {
            clean(property.as_str(), &mut known.value);
            clean("source", &mut known.source);
        }
        for (argument, known) in &mut self.reached_with {
            clean(argument, &mut known.value);
            clean("source", &mut known.source);
        }
        for reason in self.withheld.values_mut() {
            reason.why = lake_value(&reason.why);
        }
        self.unclean = unclean;
        self
    }

    /// Take out each address that can hold a secret, and keep why.
    pub(super) fn leave_out_secret_addresses(&mut self) {
        for property in [Property::Url, Property::HostPort, Property::Host] {
            let known = self.properties.get(&property);
            let reason = known.and_then(|known| secret_in_address(&known.value, &self.label));
            if let Some(reason) = reason {
                self.properties.remove(&property);
                self.left_out.insert(property, reason);
            }
        }
    }

    /// Why no draft carries the node: its name, technology or environment
    /// needed cleaning, or the engine would read a part of it as a value to
    /// fill in.
    #[must_use]
    pub fn uncarried(&self) -> Option<Refusal> {
        let names = ["id", "label", "kind", "technology", "environment", "source"];
        if names.iter().any(|n| self.unclean.contains(*n)) {
            return Some(Refusal::new(
                "its name holds characters that a draft does not carry",
                "Rename it in its experiment",
            ));
        }
        let texts = [&self.label, &self.source];
        let mut texts = texts
            .into_iter()
            .chain(&self.technology)
            .chain(&self.environment)
            .chain(self.properties.values().map(|known| &known.value));
        texts.any(|text| text.contains("${")).then(|| {
            Refusal::new(
                "a name in its experiment holds ${, which a run would fill in",
                "Write the whole name",
            )
        })
    }

    /// Whether a step gets in only with the secret `argument`, inside the
    /// container of the target or from outside: the registered steps give it,
    /// and none that goes the same way gets in without it.
    #[must_use]
    pub fn asks_for(&self, argument: &str, in_the_container: bool) -> bool {
        let of_it = || self.secrets.iter().filter(|s| s.argument == argument);
        let without = |s: &Secret| !s.given && s.in_the_container == in_the_container;
        of_it().any(|s| s.given) && !of_it().any(without)
    }

    /// The classes of target the node is: by its technology, its kind and
    /// whether it names a container.
    #[must_use]
    pub fn classes(&self) -> BTreeSet<TargetClass> {
        let mut classes = self.technology_classes();
        if self.properties.contains_key(&Property::Container) {
            classes.insert(TargetClass::Container);
        }
        classes
    }

    /// The classes that the technology and the kind of the node say.
    pub(super) fn technology_classes(&self) -> BTreeSet<TargetClass> {
        let mut classes = BTreeSet::new();
        let technology = self
            .technology
            .as_deref()
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        for (name, class) in TECHNOLOGIES {
            if technology == name {
                classes.insert(class);
            }
        }
        for (kind, class) in KINDS {
            if self.kind == kind {
                classes.insert(class);
            }
        }
        classes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_a_name_with_no_port() {
        for (value, server) in [
            ("db-1", "db-1"),
            ("db.shop:5432", "db.shop"),
            ("db.shop:main", "db.shop:main"),
            ("db.shop:99999", "db.shop:99999"),
            ("fe80::1", "fe80::1"),
        ] {
            assert_eq!(server_of(value), server);
        }
    }

    /// A kind, a technology, whether it names a container, and the
    /// classes the node is.
    type Case<'a> = (&'a str, Option<&'a str>, bool, &'a [TargetClass]);

    #[test]
    fn a_node_is_of_the_classes_of_its_technology_its_kind_and_its_container() {
        let cases: [Case<'_>; 7] = [
            ("ext", Some("PostgreSQL"), false, &[TargetClass::Postgres]),
            ("ext", Some("mariadb"), false, &[TargetClass::Mysql]),
            (
                "ext",
                Some("redis"),
                true,
                &[TargetClass::Redis, TargetClass::Container],
            ),
            ("service", None, false, &[TargetClass::HttpService]),
            ("workload", None, false, &[TargetClass::K8sWorkload]),
            ("host", Some("linux"), false, &[TargetClass::Host]),
            ("ext", Some("oracle"), false, &[]),
        ];
        for (kind, technology, container, classes) in cases {
            let mut target = Target::new("ext:x", "x", kind);
            target.technology = technology.map(String::from);
            if container {
                target = target.with(Property::Container, "x-1", "a test");
            }
            let expected: BTreeSet<TargetClass> = classes.iter().copied().collect();
            assert_eq!(target.classes(), expected, "{kind} {technology:?}");
        }
    }
}
