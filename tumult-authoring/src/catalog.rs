//! Fault catalog derived from the live plugin catalog.
//!
//! The catalog is built from [`tumult_plugin::discovery::listed`], the script
//! plugins that may run, so it never drifts from the shipped plugins. Each discovered plugin's
//! actions and probes are grouped into a fault [`Domain`] via a small curated
//! `plugin -> domain` map (unknown plugins fall into [`Domain::Other`]).
//!
//! Script-plugin manifests do not declare per-action arguments, so each
//! action lists the arguments its script reads, from the script text (see
//! [`crate::script_args`]). Native plugins are not in this catalog.

use std::path::Path;

use serde::{Deserialize, Serialize};

use tumult_plugin::discovery::{listed, DiscoveredPlugin};

use crate::script_args::{script_arguments, ScriptArgument};

/// A fault domain groups related plugins (Network, Database, …). The name is
/// stable and used verbatim in the CLI picker and the MCP catalog tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Domain {
    Network,
    Database,
    State,
    Resource,
    Process,
    Container,
    Time,
    Messaging,
    Load,
    Agentic,
    Other,
}

impl Domain {
    /// Stable human-readable label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Network => "Network",
            Self::Database => "Database",
            Self::State => "State",
            Self::Resource => "Resource",
            Self::Process => "Process",
            Self::Container => "Container",
            Self::Time => "Time",
            Self::Messaging => "Messaging",
            Self::Load => "Load",
            Self::Agentic => "Agentic",
            Self::Other => "Other",
        }
    }

    /// A short tag suitable for the experiment `tags` list.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Database => "database",
            Self::State => "state",
            Self::Resource => "resource",
            Self::Process => "process",
            Self::Container => "container",
            Self::Time => "time",
            Self::Messaging => "messaging",
            Self::Load => "load",
            Self::Agentic => "agentic",
            Self::Other => "other",
        }
    }
}

/// Curated `plugin -> domain` map. Unknown plugins map to [`Domain::Other`].
#[must_use]
pub fn domain_for(plugin: &str) -> Domain {
    match plugin {
        "tumult-network" => Domain::Network,
        "tumult-db-postgres" | "tumult-db-mysql" => Domain::Database,
        "tumult-db-redis" => Domain::State,
        "tumult-stress" => Domain::Resource,
        "tumult-process" => Domain::Process,
        "tumult-containers" | "tumult-pumba" => Domain::Container,
        "tumult-timewarp" => Domain::Time,
        "tumult-kafka" => Domain::Messaging,
        "tumult-loadtest" => Domain::Load,
        "tumult-agentic" => Domain::Agentic,
        _ => Domain::Other,
    }
}

/// Whether a catalog entry is a fault-injecting action or a steady-state probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActionKind {
    Action,
    Probe,
}

/// A declared argument for a catalog action, surfaced to the picker/tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogArg {
    pub name: String,
    /// The kind of value it takes, in words, as the manifest declares it.
    /// Empty for a script whose manifest declares no argument.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub required: bool,
    pub description: String,
}

impl From<ScriptArgument> for CatalogArg {
    fn from(argument: ScriptArgument) -> Self {
        Self {
            name: argument.name,
            kind: String::new(),
            required: argument.required,
            description: argument.description,
        }
    }
}

impl From<&tumult_plugin::manifest::ScriptArgument> for CatalogArg {
    fn from(argument: &tumult_plugin::manifest::ScriptArgument) -> Self {
        Self {
            name: argument.name.clone(),
            kind: argument.kind.words().to_string(),
            required: argument.required,
            description: argument.description.clone(),
        }
    }
}

/// A single fault action or probe in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogAction {
    /// Owning plugin, e.g. `tumult-network`.
    pub plugin: String,
    /// Action/probe name, e.g. `add-latency`.
    pub name: String,
    /// Human description from the plugin manifest.
    pub description: String,
    /// Whether this is an `action` (fault) or a `probe`.
    pub kind: ActionKind,
    /// The arguments its manifest declares, else the arguments its
    /// script reads.
    pub args: Vec<CatalogArg>,
}

/// A fault domain and the actions grouped under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogDomain {
    pub domain: Domain,
    /// Domain label (redundant with `domain` but convenient for the tool
    /// output and templating).
    pub label: String,
    pub actions: Vec<CatalogAction>,
}

/// The full fault catalog: domains, each with their actions, and the
/// script plugins they come from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultCatalog {
    pub domains: Vec<CatalogDomain>,
    /// Each script plugin of the catalog: where it comes from and the
    /// digest of its tree.
    #[serde(default)]
    pub plugins: Vec<CatalogPlugin>,
}

/// A script plugin of the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPlugin {
    pub name: String,
    /// `bundled`, or `admin folder`; the CLI adds the folder:
    /// `admin folder <folder>`.
    pub origin: String,
    /// The SHA-256 of its tree, as 64 hex digits.
    pub tree_sha256: String,
}

impl FaultCatalog {
    /// Total number of actions and probes across all domains.
    #[must_use]
    pub fn action_count(&self) -> usize {
        self.domains.iter().map(|d| d.actions.len()).sum()
    }

    /// Every action across all domains, flattened.
    pub fn all_actions(&self) -> impl Iterator<Item = &CatalogAction> {
        self.domains.iter().flat_map(|d| d.actions.iter())
    }

    /// Find an action by `plugin` and `name`.
    #[must_use]
    pub fn find(&self, plugin: &str, action: &str) -> Option<&CatalogAction> {
        self.all_actions()
            .find(|a| a.plugin == plugin && a.name == action)
    }

    /// Whether the catalog contains any actions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.action_count() == 0
    }
}

/// Build the fault catalog from the script plugins that may run in this
/// process: the bundled ones and those of the admin folders of its tool
/// policy.
#[must_use]
pub fn build_catalog() -> FaultCatalog {
    catalog_from_plugins(&listed().plugins)
}

/// The fault catalog of `plugins`: each action and probe with the arguments
/// its script reads.
#[must_use]
pub fn catalog_from_plugins(plugins: &[DiscoveredPlugin]) -> FaultCatalog {
    use std::collections::BTreeMap;

    // Group actions/probes by domain, preserving a stable domain order.
    let mut by_domain: BTreeMap<i32, Vec<CatalogAction>> = BTreeMap::new();

    for plugin in plugins {
        let manifest = &plugin.manifest;
        let domain = domain_for(&manifest.name);
        let bucket = by_domain.entry(domain_order(domain)).or_default();
        for action in &manifest.actions {
            bucket.push(CatalogAction {
                plugin: manifest.name.clone(),
                name: action.name.clone(),
                description: action.description.clone(),
                kind: ActionKind::Action,
                args: args_of(plugin, &action.script, &action.arguments),
            });
        }
        for probe in &manifest.probes {
            bucket.push(CatalogAction {
                plugin: manifest.name.clone(),
                name: probe.name.clone(),
                description: probe.description.clone(),
                kind: ActionKind::Probe,
                args: args_of(plugin, &probe.script, &probe.arguments),
            });
        }
    }

    let domains = by_domain
        .into_iter()
        .map(|(order, mut actions)| {
            actions.sort_by(|a, b| a.plugin.cmp(&b.plugin).then(a.name.cmp(&b.name)));
            let domain = domain_from_order(order);
            CatalogDomain {
                domain,
                label: domain.label().to_string(),
                actions,
            }
        })
        .collect();

    let plugins = plugins
        .iter()
        .map(|plugin| CatalogPlugin {
            name: plugin.manifest.name.clone(),
            origin: plugin.origin.to_string(),
            tree_sha256: plugin.digest.clone(),
        })
        .collect();
    FaultCatalog { domains, plugins }
}

/// Stable ordering weight for a domain, so catalog output is deterministic.
fn domain_order(domain: Domain) -> i32 {
    match domain {
        Domain::Network => 0,
        Domain::Database => 1,
        Domain::State => 2,
        Domain::Resource => 3,
        Domain::Process => 4,
        Domain::Container => 5,
        Domain::Time => 6,
        Domain::Messaging => 7,
        Domain::Load => 8,
        Domain::Agentic => 9,
        Domain::Other => 10,
    }
}

fn domain_from_order(order: i32) -> Domain {
    match order {
        0 => Domain::Network,
        1 => Domain::Database,
        2 => Domain::State,
        3 => Domain::Resource,
        4 => Domain::Process,
        5 => Domain::Container,
        6 => Domain::Time,
        7 => Domain::Messaging,
        8 => Domain::Load,
        9 => Domain::Agentic,
        _ => Domain::Other,
    }
}

/// The arguments the script `script` of `plugin` reads, from the tree of
/// the plugin as it was read. A script that is not in the tree, or is not
/// text, lists none, and a warning names it.
/// The arguments of a function of `plugin`: those it `declared`, else
/// those its script reads.
fn args_of(
    plugin: &DiscoveredPlugin,
    script: &Path,
    declared: &[tumult_plugin::manifest::ScriptArgument],
) -> Vec<CatalogArg> {
    if declared.is_empty() {
        return script_args(plugin, script);
    }
    declared.iter().map(CatalogArg::from).collect()
}

fn script_args(plugin: &DiscoveredPlugin, script: &Path) -> Vec<CatalogArg> {
    let Some(text) = plugin.text_of(script) else {
        tracing::warn!(
            name: "authoring.catalog.script.read_failed",
            {
                plugin = %plugin.manifest.name,
                file.path = %script.display(),
            },
            "the script is not in the tree of the plugin, so the catalog lists no argument for it"
        );
        return Vec::new();
    };
    script_arguments(text)
        .into_iter()
        .map(CatalogArg::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_mapping_is_curated() {
        assert_eq!(domain_for("tumult-network"), Domain::Network);
        assert_eq!(domain_for("tumult-db-postgres"), Domain::Database);
        assert_eq!(domain_for("tumult-db-redis"), Domain::State);
        assert_eq!(domain_for("tumult-stress"), Domain::Resource);
        assert_eq!(domain_for("tumult-timewarp"), Domain::Time);
        assert_eq!(domain_for("some-third-party"), Domain::Other);
    }

    /// A network plugin with one action and one probe. The probe names a
    /// script that is not in its tree.
    fn network_plugin() -> DiscoveredPlugin {
        use std::path::PathBuf;
        use tumult_plugin::manifest::{ScriptAction, ScriptProbe};
        use tumult_plugin::tree::{PluginTree, TreeFile};
        use tumult_plugin::ScriptPluginManifest;

        let tree = PluginTree::from_files(
            vec![TreeFile {
                path: "actions/add-latency.sh".into(),
                executable: true,
                bytes: b"#   TUMULT_DELAY_MS - Latency in milliseconds\n\
                         D=\"${TUMULT_DELAY_MS:?required}\"\n"
                    .to_vec(),
            }],
            "",
        );
        DiscoveredPlugin {
            origin: tumult_plugin::discovery::PluginOrigin::Bundled,
            digest: tree.digest(),
            tree: std::sync::Arc::new(tree),
            manifest: ScriptPluginManifest {
                name: "tumult-network".into(),
                version: "0.1.0".into(),
                description: "net".into(),
                actions: vec![ScriptAction {
                    name: "add-latency".into(),
                    script: PathBuf::from("actions/add-latency.sh"),
                    description: "add latency".into(),
                    arguments: Vec::new(),
                    programs: Vec::new(),
                }],
                probes: vec![ScriptProbe {
                    name: "ping-latency".into(),
                    script: PathBuf::from("probes/ping-latency.sh"),
                    description: "ping".into(),
                    arguments: Vec::new(),
                    programs: Vec::new(),
                }],
            },
        }
    }

    #[test]
    fn the_catalog_groups_by_domain_and_lists_what_each_script_reads() {
        let catalog = catalog_from_plugins(&[network_plugin()]);

        assert_eq!(catalog.domains.len(), 1);
        assert_eq!(catalog.domains[0].domain, Domain::Network);
        assert_eq!(catalog.action_count(), 2);
        let latency = catalog.find("tumult-network", "add-latency").unwrap();
        assert_eq!(latency.kind, ActionKind::Action);
        assert_eq!(
            latency.args,
            [CatalogArg {
                name: "delay_ms".into(),
                kind: String::new(),
                required: true,
                description: "Latency in milliseconds".into(),
            }]
        );
    }

    #[test]
    fn the_catalog_lists_the_arguments_a_manifest_declares_with_their_kind() {
        let mut plugin = network_plugin();
        plugin.manifest.actions[0].arguments = vec![tumult_plugin::manifest::ScriptArgument {
            name: "latency_ms".into(),
            kind: tumult_plugin::manifest::ArgumentType::Number,
            required: false,
            default: Some("100".into()),
            pattern: None,
            min: Some(0),
            max: None,
            values: Vec::new(),
            description: "Latency in milliseconds".into(),
        }];

        let catalog = catalog_from_plugins(&[plugin]);

        let latency = catalog.find("tumult-network", "add-latency").unwrap();
        assert_eq!(
            latency.args,
            [CatalogArg {
                name: "latency_ms".into(),
                kind: "number".into(),
                required: false,
                description: "Latency in milliseconds".into(),
            }]
        );
    }

    #[test]
    fn an_entry_whose_script_cannot_be_read_lists_no_argument() {
        let catalog = catalog_from_plugins(&[network_plugin()]);

        let ping = catalog.find("tumult-network", "ping-latency").unwrap();
        assert_eq!(ping.kind, ActionKind::Probe);
        assert!(ping.args.is_empty(), "{:?}", ping.args);
    }

    #[test]
    fn every_domain_has_a_distinct_label_and_tag() {
        let domains = [
            Domain::Network,
            Domain::Database,
            Domain::State,
            Domain::Resource,
            Domain::Process,
            Domain::Container,
            Domain::Time,
            Domain::Messaging,
            Domain::Load,
            Domain::Agentic,
            Domain::Other,
        ];
        let labels: std::collections::HashSet<&str> = domains.iter().map(|d| d.label()).collect();
        let tags: std::collections::HashSet<&str> = domains.iter().map(|d| d.tag()).collect();
        assert_eq!(labels.len(), domains.len());
        assert_eq!(tags.len(), domains.len());
        assert_eq!(Domain::Agentic.label(), "Agentic");
        assert_eq!(Domain::Other.tag(), "other");
    }

    #[test]
    fn find_misses_and_empty_catalog_reports_empty() {
        let catalog = catalog_from_plugins(&[]);
        assert!(catalog.is_empty());
        assert_eq!(catalog.action_count(), 0);
        assert!(catalog.find("tumult-network", "add-latency").is_none());
        assert_eq!(catalog.all_actions().count(), 0);
    }
}
