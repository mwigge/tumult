//! A target of the generator: a node of the Star Map, with the properties
//! a step can aim at, and where each came from.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use tumult_graph::starmap::{DetailKey, StarKind, StarNode};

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
    /// `primary` or `replica`, when the node says so.
    pub role: Option<String>,
    /// The environment the node runs in.
    pub environment: Option<String>,
    /// The values a step can aim at.
    pub properties: BTreeMap<Property, Known>,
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
    /// A node with no technology, role, environment or property.
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: kind.into(),
            technology: None,
            role: None,
            environment: None,
            properties: BTreeMap::new(),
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
        if classes.contains(&TargetClass::Postgres) && self.role.as_deref() == Some("replica") {
            classes.insert(TargetClass::PostgresReplica);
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

    /// The target of the Star Map node `node`: its id, label, kind,
    /// technology and environment, and the properties its details hold.
    #[must_use]
    pub fn from_star_node(node: &StarNode) -> Self {
        let mut target = Self::new(&node.id, &node.label, node.kind.as_str());
        target.technology.clone_from(&node.technology);
        target.environment.clone_from(&node.env);
        for detail in &node.details {
            let Some(value) = detail.values.first() else {
                continue;
            };
            target = target.with_detail(detail.key, value, node.kind);
        }
        match node.kind {
            StarKind::Host => target.with(Property::Host, &node.label, "the Star Map label"),
            StarKind::Workload => {
                let name = node.label.rsplit('/').next().unwrap_or(&node.label);
                target.with(Property::Name, name, "the Star Map label")
            }
            _ => target,
        }
    }

    /// The node with what the detail `key` of value `value` says.
    fn with_detail(self, key: DetailKey, value: &str, kind: StarKind) -> Self {
        let source = format!("the Star Map detail {}", detail_name(key));
        match key {
            DetailKey::Endpoint => self.with_endpoint(value, &source, kind),
            DetailKey::NetworkPeer => {
                let address = value.rsplit_once(':').map_or(value, |(host, _)| host);
                self.with(Property::Address, address, &source)
            }
            DetailKey::Database => self.with(Property::Database, value, &source),
            DetailKey::Namespace => self.with(Property::Namespace, value, &source),
            _ => self,
        }
    }

    /// The node with the host, the port and `host:port` of `endpoint`, and
    /// its URL when the node is a service.
    fn with_endpoint(self, endpoint: &str, source: &str, kind: StarKind) -> Self {
        let Some((host, port)) = endpoint.rsplit_once(':') else {
            return self.with(Property::Host, endpoint, source);
        };
        let target = self
            .with(Property::Host, host, source)
            .with(Property::Port, port, source)
            .with(Property::HostPort, endpoint, source);
        if kind != StarKind::Service {
            return target;
        }
        target.with(Property::Url, &format!("http://{endpoint}/"), source)
    }
}

/// The name of a detail key, as the node lists it.
fn detail_name(key: DetailKey) -> String {
    serde_json::to_value(key)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{key:?}").to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kind, a technology, a role, whether it names a container, and
    /// the classes the node is.
    type Case<'a> = (
        &'a str,
        Option<&'a str>,
        Option<&'a str>,
        bool,
        &'a [TargetClass],
    );

    #[test]
    fn a_node_is_of_the_classes_of_its_technology_its_kind_and_its_container() {
        let cases: [Case<'_>; 7] = [
            (
                "ext",
                Some("PostgreSQL"),
                None,
                false,
                &[TargetClass::Postgres],
            ),
            (
                "ext",
                Some("postgresql"),
                Some("replica"),
                false,
                &[TargetClass::Postgres, TargetClass::PostgresReplica],
            ),
            (
                "ext",
                Some("redis"),
                None,
                true,
                &[TargetClass::Redis, TargetClass::Container],
            ),
            ("service", None, None, false, &[TargetClass::HttpService]),
            ("workload", None, None, false, &[TargetClass::K8sWorkload]),
            ("host", Some("linux"), None, false, &[TargetClass::Host]),
            ("ext", Some("oracle"), Some("replica"), false, &[]),
        ];
        for (kind, technology, role, container, classes) in cases {
            let mut target = Target::new("ext:x", "x", kind);
            target.technology = technology.map(String::from);
            target.role = role.map(String::from);
            if container {
                target = target.with(Property::Container, "x-1", "a test");
            }
            let expected: BTreeSet<TargetClass> = classes.iter().copied().collect();
            assert_eq!(target.classes(), expected, "{kind} {technology:?} {role:?}");
        }
    }

    #[test]
    fn a_star_map_node_gives_its_endpoint_database_namespace_and_peer() {
        let mut node = StarNode::new("svc:checkout", StarKind::Service, "checkout");
        node.env = Some("staging".into());
        let values = |v: &str| vec![v.to_string()];
        node.add_detail(DetailKey::Endpoint, &values("checkout.shop:8080"));
        node.add_detail(DetailKey::Database, &values("orders"));
        node.add_detail(DetailKey::Namespace, &values("shop"));
        node.add_detail(DetailKey::NetworkPeer, &values("10.0.0.7:8080"));

        let target = Target::from_star_node(&node);

        let value = |p: Property| target.properties[&p].value.as_str();
        assert_eq!(value(Property::Host), "checkout.shop");
        assert_eq!(value(Property::Port), "8080");
        assert_eq!(value(Property::HostPort), "checkout.shop:8080");
        assert_eq!(value(Property::Url), "http://checkout.shop:8080/");
        assert_eq!(value(Property::Database), "orders");
        assert_eq!(value(Property::Namespace), "shop");
        assert_eq!(value(Property::Address), "10.0.0.7");
        assert_eq!(target.environment.as_deref(), Some("staging"));
        assert_eq!(
            target.properties[&Property::Url].source,
            "the Star Map detail endpoint"
        );
    }

    #[test]
    fn a_host_and_a_workload_name_themselves_by_their_label() {
        let host = Target::from_star_node(&StarNode::new("host:db1", StarKind::Host, "db1"));
        assert_eq!(host.properties[&Property::Host].value, "db1");
        let workload = Target::from_star_node(&StarNode::new(
            "wl:shop/web",
            StarKind::Workload,
            "shop/web",
        ));
        assert_eq!(workload.properties[&Property::Name].value, "web");
        assert!(!workload.properties.contains_key(&Property::Url));
    }
}
