//! The fault catalog: every action a run can call, script and native alike.
//!
//! It reads what `tumult discover` reads: the script plugins that discovery
//! finds on the search paths, and the native plugins of the registry the
//! runner dispatches through. The graph commands rank and list faults from
//! it, so they and `tumult discover` can never disagree.

use std::path::PathBuf;

use crate::discovery::{discover_all_report, plugin_search_paths, DiscoveryReport};
use crate::native::NativeExecutorRegistry;

/// One fault of the catalog: an action of a script plugin or a function of
/// a native plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFault {
    /// The plugin that owns the fault.
    pub plugin: String,
    /// The action or function name.
    pub action: String,
}

/// Every fault a run can call, and where script plugins were looked for.
#[derive(Debug, Clone, Default)]
pub struct FaultCatalog {
    /// The faults, plugins by name, each plugin's actions in its own order.
    pub faults: Vec<CatalogFault>,
    /// How many script plugins discovery found.
    pub script_plugins: usize,
    /// The folders script plugins were looked for in, in search order.
    pub search_paths: Vec<PathBuf>,
    /// What discovery skipped, one line each.
    pub warnings: Vec<String>,
}

impl FaultCatalog {
    /// The catalog of the script plugins of `discovery`, found on
    /// `search_paths`, and of the native plugins of `native`. A fault that
    /// both kinds name is listed once.
    #[must_use]
    pub fn new(
        discovery: DiscoveryReport,
        search_paths: Vec<PathBuf>,
        native: &NativeExecutorRegistry,
    ) -> Self {
        let mut faults: Vec<CatalogFault> = Vec::new();
        let mut add = |plugin: &str, action: &str| {
            let fault = CatalogFault {
                plugin: plugin.to_string(),
                action: action.to_string(),
            };
            if !faults.contains(&fault) {
                faults.push(fault);
            }
        };
        for found in &discovery.plugins {
            for action in &found.manifest.actions {
                add(&found.manifest.name, &action.name);
            }
        }
        for name in native.plugin_names() {
            let Some(plugin) = native.get(name) else {
                continue;
            };
            // A probe only reads: it is not a fault.
            for function in plugin.functions() {
                if plugin.is_probe(function) {
                    continue;
                }
                add(name, function);
            }
        }
        // A stable sort keeps the order of the actions within a plugin.
        faults.sort_by(|a, b| a.plugin.cmp(&b.plugin));
        Self {
            faults,
            script_plugins: discovery.plugins.len(),
            search_paths,
            warnings: discovery.warnings,
        }
    }

    /// The catalog of the script plugins on the search paths of discovery
    /// and of the native plugins of `native`.
    #[must_use]
    pub fn discover(native: &NativeExecutorRegistry) -> Self {
        Self::new(discover_all_report(), plugin_search_paths(), native)
    }

    /// A `hint:` line that says where script plugins are looked for, when
    /// discovery found none, followed by one `warning:` line per thing
    /// discovery skipped. `None` when there is a script plugin.
    #[must_use]
    pub fn hint(&self) -> Option<String> {
        if self.script_plugins > 0 {
            return None;
        }
        let folders: Vec<String> = self
            .search_paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let looked = format!(
            "no script plugin found in {}; add one there or name its folder in \
             TUMULT_PLUGIN_PATH.",
            folders.join(", ")
        );
        let mut hint = if self.faults.is_empty() {
            format!("hint: the fault catalog is empty: {looked}")
        } else {
            format!(
                "hint: {looked} The catalog holds only the {} faults of the native plugins.",
                self.faults.len()
            )
        };
        for warning in &self.warnings {
            hint.push_str("\nwarning: ");
            hint.push_str(warning);
        }
        Some(hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::DiscoveredPlugin;
    use crate::manifest::{ScriptAction, ScriptPluginManifest, ScriptProbe};
    use crate::native::{NativeArgs, NativeError, NativeExecutor};

    struct Native(&'static str, &'static [&'static str]);

    #[async_trait::async_trait(?Send)]
    impl NativeExecutor for Native {
        fn name(&self) -> &'static str {
            self.0
        }

        fn functions(&self) -> &'static [&'static str] {
            self.1
        }

        async fn execute(&self, function: &str, _: &NativeArgs) -> Result<String, NativeError> {
            Err(NativeError::unknown_function(self.0, function, self.1))
        }
    }

    /// A native plugin with one action and one probe.
    struct Probing;

    #[async_trait::async_trait(?Send)]
    impl NativeExecutor for Probing {
        fn name(&self) -> &'static str {
            "tumult-probing"
        }

        fn functions(&self) -> &'static [&'static str] {
            &["is_up", "break_it"]
        }

        fn probes(&self) -> &'static [&'static str] {
            &["is_up"]
        }

        async fn execute(&self, function: &str, _: &NativeArgs) -> Result<String, NativeError> {
            Err(NativeError::unknown_function(
                self.name(),
                function,
                self.functions(),
            ))
        }
    }

    fn natives(plugins: &[(&'static str, &'static [&'static str])]) -> NativeExecutorRegistry {
        let mut registry = NativeExecutorRegistry::new();
        for (name, functions) in plugins {
            registry.register(Box::new(Native(name, functions)));
        }
        registry
    }

    /// A discovery report with one script plugin per `(name, actions)`.
    fn found(plugins: &[(&str, &[&str])], warnings: &[&str]) -> DiscoveryReport {
        DiscoveryReport {
            plugins: plugins
                .iter()
                .map(|(name, actions)| DiscoveredPlugin {
                    root: PathBuf::from("/plugins").join(name),
                    manifest: ScriptPluginManifest {
                        name: (*name).into(),
                        version: "0.1.0".into(),
                        description: "a plugin of the test".into(),
                        actions: actions
                            .iter()
                            .map(|action| ScriptAction {
                                name: (*action).into(),
                                script: PathBuf::from(format!("actions/{action}.sh")),
                                description: "an action of the test".into(),
                            })
                            .collect(),
                        probes: vec![ScriptProbe {
                            name: "is-up".into(),
                            script: PathBuf::from("probes/is-up.sh"),
                            description: "a probe of the test".into(),
                        }],
                    },
                })
                .collect(),
            warnings: warnings.iter().map(|w| (*w).to_string()).collect(),
        }
    }

    fn paths() -> Vec<PathBuf> {
        vec![
            PathBuf::from("./plugins"),
            PathBuf::from("/srv/someone/.tumult/plugins"),
        ]
    }

    fn pairs(catalog: &FaultCatalog) -> Vec<(&str, &str)> {
        catalog
            .faults
            .iter()
            .map(|fault| (fault.plugin.as_str(), fault.action.as_str()))
            .collect()
    }

    #[test]
    fn the_catalog_holds_every_script_action_and_every_native_function_in_each_plugins_own_order() {
        let catalog = FaultCatalog::new(
            found(
                &[
                    ("tumult-zeta", &["stop", "start"]),
                    ("tumult-alpha", &["kill"]),
                ],
                &[],
            ),
            paths(),
            &natives(&[("tumult-native", &["inject", "drop"])]),
        );

        assert_eq!(
            pairs(&catalog),
            vec![
                ("tumult-alpha", "kill"),
                ("tumult-native", "inject"),
                ("tumult-native", "drop"),
                ("tumult-zeta", "stop"),
                ("tumult-zeta", "start"),
            ]
        );
        assert_eq!(catalog.script_plugins, 2);
    }

    #[test]
    fn a_native_probe_is_not_a_fault() {
        let mut native = natives(&[("tumult-plain", &["inject"])]);
        native.register(Box::new(Probing));

        let catalog = FaultCatalog::new(found(&[], &[]), paths(), &native);

        assert_eq!(
            pairs(&catalog),
            vec![("tumult-plain", "inject"), ("tumult-probing", "break_it")]
        );
    }

    #[test]
    fn a_script_plugin_named_like_a_native_one_adds_only_the_actions_it_lacks() {
        let catalog = FaultCatalog::new(
            found(&[("tumult-native", &["inject", "extra"])], &[]),
            paths(),
            &natives(&[("tumult-native", &["inject", "drop"])]),
        );

        assert_eq!(
            pairs(&catalog),
            vec![
                ("tumult-native", "inject"),
                ("tumult-native", "extra"),
                ("tumult-native", "drop"),
            ]
        );
    }

    #[test]
    fn a_catalog_with_script_plugins_gives_no_hint() {
        let catalog = FaultCatalog::new(
            found(&[("tumult-alpha", &["kill"])], &[]),
            paths(),
            &natives(&[]),
        );

        assert_eq!(catalog.hint(), None);
    }

    #[test]
    fn without_script_plugins_the_hint_says_where_they_are_looked_for() {
        let catalog = FaultCatalog::new(
            found(&[], &[]),
            paths(),
            &natives(&[("tumult-native", &["inject", "drop"])]),
        );

        assert_eq!(
            catalog.hint().as_deref(),
            Some(
                "hint: no script plugin found in ./plugins, /srv/someone/.tumult/plugins; \
                 add one there or name its folder in TUMULT_PLUGIN_PATH. \
                 The catalog holds only the 2 faults of the native plugins."
            )
        );
    }

    #[test]
    fn an_empty_catalog_says_so_and_where_plugins_are_looked_for() {
        let catalog = FaultCatalog::new(found(&[], &[]), paths(), &natives(&[]));

        assert!(catalog.faults.is_empty());
        assert_eq!(
            catalog.hint().as_deref(),
            Some(
                "hint: the fault catalog is empty: no script plugin found in ./plugins, \
                 /srv/someone/.tumult/plugins; add one there or name its folder in \
                 TUMULT_PLUGIN_PATH."
            )
        );
    }

    #[test]
    fn the_hint_carries_the_warnings_of_discovery() {
        let catalog = FaultCatalog::new(
            found(&[], &["failed to parse plugin manifest at /p/plugin.toon"]),
            paths(),
            &natives(&[]),
        );

        let hint = catalog.hint().expect("a hint");
        assert!(
            hint.ends_with("\nwarning: failed to parse plugin manifest at /p/plugin.toon"),
            "{hint}"
        );
        assert_eq!(
            catalog.warnings,
            ["failed to parse plugin manifest at /p/plugin.toon"]
        );
    }

    #[test]
    fn discover_reads_the_search_paths_and_the_plugins_of_discovery() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("catalog").join("tumult-found");
        std::fs::create_dir_all(&folder).unwrap();
        let manifest = found(&[("tumult-found", &["break"])], &[]).plugins[0]
            .manifest
            .clone();
        std::fs::write(
            folder.join("plugin.toon"),
            toon_format::encode_default(&manifest).unwrap(),
        )
        .unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("HOME", dir.path().join("home"));
        env.set("TUMULT_PLUGIN_PATH", dir.path().join("catalog"));

        let catalog = FaultCatalog::discover(&natives(&[]));

        assert_eq!(pairs(&catalog), vec![("tumult-found", "break")]);
        assert_eq!(
            catalog.search_paths.last(),
            Some(&dir.path().join("catalog"))
        );
        assert!(catalog
            .search_paths
            .contains(&dir.path().join("home").join(".tumult").join("plugins")));
    }
}
