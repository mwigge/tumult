//! Fault catalog derived from the live plugin catalog.
//!
//! The catalog is built from [`tumult_plugin::discovery::listed`], the script
//! plugins that may run, so it never drifts from the shipped plugins. Each discovered plugin's
//! actions and probes are grouped into a fault [`Domain`] via a small curated
//! `plugin -> domain` map (unknown plugins fall into [`Domain::Other`]).
//!
//! Each action and probe lists the arguments its manifest declares, the
//! only ones a run takes. One that declares none is marked as taking none.
//! A function of a native plugin joins the catalog through
//! [`add_native_functions`] when it declares its arguments, in the same
//! shape.

use serde::{Deserialize, Serialize};

use tumult_plugin::discovery::{listed, DiscoveredPlugin};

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

/// Where an action of a plugin does its work, in words for a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActsOn {
    /// It changes nothing, such as a wait.
    Nothing,
    /// Such as `container` or `network`.
    Place(&'static str),
    /// Nobody told Tumult: a command over SSH, or a plugin of someone else.
    NotKnown,
}

/// What the actions of `plugin` act on. A fault does not look, so it has a
/// place and no layer. The domains group the catalog; these words say what was
/// faulted, also for a plugin in [`Domain::Other`].
#[must_use]
pub fn acts_on(plugin: &str) -> ActsOn {
    ActsOn::Place(match plugin {
        "tumult-hold" => return ActsOn::Nothing,
        "tumult-network" | "tumult-net" => "network",
        "tumult-containers" | "tumult-pumba" => "container",
        "tumult-process" => "process",
        "tumult-stress" => "host",
        "tumult-timewarp" => "clock",
        "tumult-db-postgres" | "tumult-db-mysql" => "database",
        "tumult-db-redis" => "data store",
        "tumult-kafka" => "message broker",
        "tumult-http" | "tumult-loadtest" => "service",
        "tumult-agentic" => "AI agent",
        "tumult-kubernetes" => "Kubernetes",
        "tumult-cloud" => "cloud",
        "tumult-windows" => "Windows host",
        "tumult-rehearsal" => "folder of the run",
        _ => return ActsOn::NotKnown,
    })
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub required: bool,
    pub description: String,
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
    /// Where a probe looks from: `black`, `grey`, `white` or `none`. Absent
    /// on an action, which does not look, and on a probe whose plugin does
    /// not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<tumult_plugin::Layer>,
    /// When the layer of the probe changes with its arguments, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_note: Option<String>,
    /// The arguments its manifest declares. A run refuses any other.
    pub args: Vec<CatalogArg>,
    /// Its manifest declares no argument, so a step of it takes none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_no_arguments: bool,
    /// What a service needs to run a step of it, as `needs an operator
    /// entry: <why>`, when its tool policy must name something first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_a_service: Option<String>,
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
                layer: None,
                layer_note: None,
                args: args_of(&action.arguments),
                takes_no_arguments: action.arguments.is_empty(),
                on_a_service: None,
            });
        }
        for probe in &manifest.probes {
            bucket.push(CatalogAction {
                plugin: manifest.name.clone(),
                name: probe.name.clone(),
                description: probe.description.clone(),
                kind: ActionKind::Probe,
                layer: probe.layer,
                layer_note: None,
                args: args_of(&probe.arguments),
                takes_no_arguments: probe.arguments.is_empty(),
                on_a_service: None,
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

/// Add to `catalog` each function of the native plugins of `native` that
/// declares its arguments, with those arguments, in the domain of its
/// plugin. A function that declares none is left out: the catalog could
/// say nothing of what it takes.
pub fn add_native_functions(
    catalog: &mut FaultCatalog,
    native: &tumult_plugin::native::NativeExecutorRegistry,
) {
    for name in native.plugin_names() {
        let Some(plugin) = native.get(name) else {
            continue;
        };
        let domain = domain_for(name);
        for function in plugin.functions() {
            let declared = plugin.arguments(function);
            if declared.is_empty() {
                continue;
            }
            let is_probe = plugin.is_probe(function);
            let (layer, layer_note) = if is_probe {
                (
                    plugin.layer(function, &tumult_plugin::native::NativeArgs::new()),
                    plugin.layer_note(function).map(str::to_string),
                )
            } else {
                (None, None)
            };
            let action = CatalogAction {
                plugin: name.to_string(),
                name: (*function).to_string(),
                description: String::new(),
                kind: if is_probe {
                    ActionKind::Probe
                } else {
                    ActionKind::Action
                },
                layer,
                layer_note,
                args: declared
                    .iter()
                    .map(|argument| CatalogArg {
                        name: argument.name.to_string(),
                        kind: argument.kind.to_string(),
                        required: argument.required,
                        description: argument.meaning.to_string(),
                    })
                    .collect(),
                takes_no_arguments: false,
                on_a_service: None,
            };
            domain_bucket(catalog, domain).push(action);
        }
    }
}

/// The actions of `domain` in `catalog`, a new domain in its place when
/// the catalog has none. The domains of a catalog are in the order of
/// [`domain_order`].
fn domain_bucket(catalog: &mut FaultCatalog, domain: Domain) -> &mut Vec<CatalogAction> {
    let found = catalog
        .domains
        .binary_search_by_key(&domain_order(domain), |d| domain_order(d.domain));
    let at = match found {
        Ok(at) => at,
        Err(at) => {
            catalog.domains.insert(
                at,
                CatalogDomain {
                    domain,
                    label: domain.label().to_string(),
                    actions: Vec::new(),
                },
            );
            at
        }
    };
    &mut catalog.domains[at].actions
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

/// The arguments a function declares: a run refuses any other, so the
/// catalog lists no argument its script reads and does not declare.
fn args_of(declared: &[tumult_plugin::manifest::ScriptArgument]) -> Vec<CatalogArg> {
    declared.iter().map(CatalogArg::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A native plugin named `name` with one function, `act`, that
    /// declares one argument, and one, `bare`, that declares none. The
    /// `act` of `tumult-kafka` is a probe.
    struct Native(&'static str);

    const ACT_ARGUMENTS: &[tumult_plugin::native::NativeArgument] =
        &[tumult_plugin::native::NativeArgument {
            name: "target",
            kind: "text",
            required: true,
            meaning: "what to act on",
        }];

    #[async_trait::async_trait(?Send)]
    impl tumult_plugin::native::NativeExecutor for Native {
        fn name(&self) -> &'static str {
            self.0
        }
        fn functions(&self) -> &'static [&'static str] {
            &["act", "bare"]
        }
        fn probes(&self) -> &'static [&'static str] {
            if self.0 == "tumult-kafka" {
                return &["act"];
            }
            &[]
        }
        fn layer(
            &self,
            _function: &str,
            _args: &tumult_plugin::native::NativeArgs,
        ) -> Option<tumult_plugin::Layer> {
            Some(tumult_plugin::Layer::Grey)
        }
        fn layer_note(&self, _function: &str) -> Option<&'static str> {
            Some("by its target")
        }
        fn arguments(&self, function: &str) -> &'static [tumult_plugin::native::NativeArgument] {
            if function == "act" {
                return ACT_ARGUMENTS;
            }
            &[]
        }
        async fn execute(
            &self,
            _function: &str,
            _args: &tumult_plugin::native::NativeArgs,
        ) -> Result<String, tumult_plugin::native::NativeError> {
            Ok(String::new())
        }
    }

    fn domain(domain: Domain, actions: usize) -> CatalogDomain {
        CatalogDomain {
            domain,
            label: domain.label().to_string(),
            actions: (0..actions)
                .map(|n| CatalogAction {
                    plugin: "script".into(),
                    name: format!("a{n}"),
                    description: String::new(),
                    kind: ActionKind::Action,
                    layer: None,
                    layer_note: None,
                    args: Vec::new(),
                    takes_no_arguments: true,
                    on_a_service: None,
                })
                .collect(),
        }
    }

    #[test]
    fn a_native_function_with_arguments_joins_its_domain_in_order() {
        let mut catalog = FaultCatalog {
            domains: vec![domain(Domain::Network, 1), domain(Domain::Time, 1)],
            plugins: Vec::new(),
        };
        let mut native = tumult_plugin::native::NativeExecutorRegistry::new();
        native.register(Box::new(Native("tumult-network")));
        native.register(Box::new(Native("tumult-db-redis")));
        native.register(Box::new(Native("tumult-kafka")));

        add_native_functions(&mut catalog, &native);

        let shape: Vec<(Domain, Vec<String>)> = catalog
            .domains
            .iter()
            .map(|d| {
                let names = d
                    .actions
                    .iter()
                    .map(|a| format!("{}::{}", a.plugin, a.name))
                    .collect();
                (d.domain, names)
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                (
                    Domain::Network,
                    vec!["script::a0".to_string(), "tumult-network::act".to_string()]
                ),
                (Domain::State, vec!["tumult-db-redis::act".to_string()]),
                (Domain::Time, vec!["script::a0".to_string()]),
                (Domain::Messaging, vec!["tumult-kafka::act".to_string()]),
            ]
        );
        let act = &catalog.domains[1].actions[0];
        assert_eq!(act.kind, ActionKind::Action);
        assert_eq!(act.args.len(), 1);
        assert_eq!(act.args[0].name, "target");
        assert!(act.args[0].required);
        assert_eq!(act.args[0].kind, "text");
        assert_eq!(act.args[0].description, "what to act on");
        assert_eq!((act.layer, act.layer_note.as_deref()), (None, None));
        let probe = &catalog.domains[3].actions[0];
        assert_eq!(probe.kind, ActionKind::Probe);
        assert_eq!(probe.layer, Some(tumult_plugin::Layer::Grey));
        assert_eq!(probe.layer_note.as_deref(), Some("by its target"));
    }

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
    #[test]
    fn a_plugin_has_a_place_a_wait_has_none_and_an_unknown_one_is_not_guessed() {
        for (plugin, place) in [
            ("tumult-containers", "container"),
            ("tumult-net", "network"),
            ("tumult-http", "service"),
            ("tumult-kubernetes", "Kubernetes"),
            ("tumult-cloud", "cloud"),
            ("tumult-windows", "Windows host"),
            ("tumult-agentic", "AI agent"),
        ] {
            assert_eq!(acts_on(plugin), ActsOn::Place(place), "{plugin}");
        }
        assert_eq!(acts_on("tumult-hold"), ActsOn::Nothing);
        for plugin in ["tumult-ssh", "their-plugin", ""] {
            assert_eq!(acts_on(plugin), ActsOn::NotKnown, "{plugin}");
        }
    }

    /// Each bundled plugin with an action says what it acts on.
    #[test]
    fn every_bundled_plugin_that_acts_has_a_place() {
        let bundled = tumult_plugin::discovery::bundled().plugins;
        let acting = bundled
            .iter()
            .filter(|plugin| !plugin.manifest.actions.is_empty());
        let silent: Vec<&str> = acting
            .map(|plugin| plugin.manifest.name.as_str())
            .filter(|name| acts_on(name) == ActsOn::NotKnown)
            .collect();
        assert!(bundled.len() > 5, "{}", bundled.len());
        assert_eq!(silent, Vec::<&str>::new());
    }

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
                    on_a_service: tumult_plugin::manifest::OnAService::default(),
                    entry_names: None,
                    docker_socket: false,
                }],
                probes: vec![ScriptProbe {
                    name: "ping-latency".into(),
                    script: PathBuf::from("probes/ping-latency.sh"),
                    description: "ping".into(),
                    layer: None,
                    arguments: Vec::new(),
                    programs: Vec::new(),
                    on_a_service: tumult_plugin::manifest::OnAService::default(),
                    entry_names: None,
                    docker_socket: false,
                }],
            },
        }
    }

    #[test]
    fn an_entry_that_declares_no_argument_lists_none_and_says_it_takes_none() {
        let catalog = catalog_from_plugins(&[network_plugin()]);

        assert_eq!(catalog.domains.len(), 1);
        assert_eq!(catalog.domains[0].domain, Domain::Network);
        assert_eq!(catalog.action_count(), 2);
        let latency = catalog.find("tumult-network", "add-latency").unwrap();
        assert_eq!(latency.kind, ActionKind::Action);
        assert!(latency.args.is_empty(), "{:?}", latency.args);
        assert!(latency.takes_no_arguments);
        let text = serde_json::to_string(latency).unwrap();
        assert!(text.contains("\"takes_no_arguments\":true"), "{text}");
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
            target: None,
            reached_from: None,
            port_of: None,
            absent: None,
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
