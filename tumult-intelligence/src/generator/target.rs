//! A target of the generator: a node the lake knows, with the properties
//! a step can aim at, and where each came from.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::fit::{Property, TargetClass};

/// A value the node holds, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Known {
    pub value: String,
    /// Where the value came from, such as `Star Map detail endpoint`.
    pub source: String,
}

/// One target: a node and what it knows of itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
    /// Where the node and its environment came from, such as `the
    /// registered definition redis-chaos`.
    pub source: String,
    /// The fields whose text needed cleaning: `label`, `technology`,
    /// `environment` or the name of a property. A draft never carries
    /// one of them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unclean: BTreeSet<String>,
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
            source: "the node".to_string(),
            unclean: BTreeSet::new(),
        }
    }

    /// The node with `property` set to `value`, from `source`.
    #[must_use]
    pub fn with(mut self, property: Property, value: &str, source: &str) -> Self {
        self.properties.insert(
            property,
            Known {
                value: value.to_string(),
                source: source.to_string(),
            },
        );
        self
    }

    /// The node with each text cleaned as lake text is: control
    /// characters and escape sequences removed and cut to a bound. Each
    /// field that needed it is named in [`Self::unclean`].
    #[must_use]
    pub fn cleaned(mut self) -> Self {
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
        self.unclean = unclean;
        self
    }

    /// Why no draft carries the node: its name, technology or environment
    /// needed cleaning, or the engine would read a part of it as a value to
    /// fill in.
    #[must_use]
    pub fn uncarried(&self) -> Option<String> {
        let names = ["id", "label", "kind", "technology", "environment", "source"];
        if names.iter().any(|n| self.unclean.contains(*n)) {
            return Some("the name holds characters a draft does not carry".to_string());
        }
        let texts = [&self.label, &self.source];
        let mut texts = texts
            .into_iter()
            .chain(&self.technology)
            .chain(&self.environment)
            .chain(self.properties.values().map(|known| &known.value));
        texts
            .any(|text| text.contains("${"))
            .then(|| "a name holds ${, which a run would fill in".to_string())
    }

    /// The classes of target the node is: by its technology, its kind and
    /// whether it names a container.
    #[must_use]
    pub fn classes(&self) -> BTreeSet<TargetClass> {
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
        if self.properties.contains_key(&Property::Container) {
            classes.insert(TargetClass::Container);
        }
        classes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
