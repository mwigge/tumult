//! The fault catalog: every action a run can call, script and native alike.
//!
//! It reads what `tumult discover` reads: the script plugins that may run
//! (the bundled ones and those of the admin folders of the tool policy),
//! and the native plugins of the registry the runner dispatches through. The graph commands rank and list faults from
//! it, so they and `tumult discover` can never disagree.

use crate::discovery::{listed, DiscoveryReport, ALLOW_PLUGIN};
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

/// Every fault a run can call.
#[derive(Debug, Clone, Default)]
pub struct FaultCatalog {
    /// The faults, plugins by name, each plugin's actions in its own order.
    pub faults: Vec<CatalogFault>,
    /// How many script plugins may run.
    pub script_plugins: usize,
    /// What discovery skipped, one line each.
    pub warnings: Vec<String>,
}

impl FaultCatalog {
    /// The catalog of the script plugins of `discovery` and of the native
    /// plugins of `native`. A fault that both kinds name is listed once.
    #[must_use]
    pub fn new(discovery: DiscoveryReport, native: &NativeExecutorRegistry) -> Self {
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
            warnings: discovery.warnings,
        }
    }

    /// The catalog of the script plugins that may run in this process and
    /// of the native plugins of `native`.
    #[must_use]
    pub fn discover(native: &NativeExecutorRegistry) -> Self {
        Self::new(listed(), native)
    }

    /// A `hint:` line that says how a script plugin is added, when none may
    /// run or one was left out, followed by one `warning:` line per thing
    /// that was left out. `None` when script plugins run and none was left
    /// out.
    #[must_use]
    pub fn hint(&self) -> Option<String> {
        if self.script_plugins > 0 {
            return self.left_out();
        }
        let looked =
            format!("no script plugin may run; an admin allows a plugin folder with: {ALLOW_PLUGIN} <folder>.");
        let hint = if self.faults.is_empty() {
            format!("hint: the fault catalog is empty: {looked}")
        } else {
            format!(
                "hint: {looked} The catalog holds only the {} faults of the native plugins.",
                self.faults.len()
            )
        };
        Some(with_warnings(hint, &self.warnings))
    }

    /// The hint of a catalog with script plugins: `None` when none was
    /// left out.
    fn left_out(&self) -> Option<String> {
        if self.warnings.is_empty() {
            return None;
        }
        let hint = format!(
            "hint: a script plugin was left out; an admin allows a plugin folder with: \
             {ALLOW_PLUGIN} <folder>."
        );
        Some(with_warnings(hint, &self.warnings))
    }
}

/// `hint`, then one `warning:` line per warning of `warnings`.
fn with_warnings(mut hint: String, warnings: &[String]) -> String {
    for warning in warnings {
        hint.push_str("\nwarning: ");
        hint.push_str(warning);
    }
    hint
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::DiscoveredPlugin;
    use crate::manifest::{ScriptAction, ScriptPluginManifest, ScriptProbe};
    use crate::native::{NativeArgs, NativeError, NativeExecutor};
    use std::path::PathBuf;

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
                    origin: crate::discovery::PluginOrigin::Bundled,
                    digest: "0".repeat(64),
                    tree: std::sync::Arc::new(crate::tree::PluginTree::from_files(Vec::new(), "")),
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
                                arguments: Vec::new(),
                                programs: Vec::new(),
                                on_a_service: crate::manifest::OnAService::default(),
                                entry_names: None,
                                docker_socket: false,
                            })
                            .collect(),
                        probes: vec![ScriptProbe {
                            name: "is-up".into(),
                            script: PathBuf::from("probes/is-up.sh"),
                            description: "a probe of the test".into(),
                            layer: None,
                            arguments: Vec::new(),
                            programs: Vec::new(),
                            on_a_service: crate::manifest::OnAService::default(),
                            entry_names: None,
                            docker_socket: false,
                        }],
                    },
                })
                .collect(),
            warnings: warnings.iter().map(|w| (*w).to_string()).collect(),
            refused: Vec::new(),
        }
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

        let catalog = FaultCatalog::new(found(&[], &[]), &native);

        assert_eq!(
            pairs(&catalog),
            vec![("tumult-plain", "inject"), ("tumult-probing", "break_it")]
        );
    }

    #[test]
    fn a_script_plugin_named_like_a_native_one_adds_only_the_actions_it_lacks() {
        let catalog = FaultCatalog::new(
            found(&[("tumult-native", &["inject", "extra"])], &[]),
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
    fn a_plugin_that_was_left_out_beside_others_gives_a_hint_with_its_warning() {
        let catalog = FaultCatalog::new(
            found(
                &[("tumult-alpha", &["kill"])],
                &["the plugin 'lab' in the admin folder /p changed"],
            ),
            &natives(&[]),
        );

        assert_eq!(
            catalog.hint().as_deref(),
            Some(
                "hint: a script plugin was left out; an admin allows a plugin folder with: \
                 tumult tools allow-plugin <folder>.\n\
                 warning: the plugin 'lab' in the admin folder /p changed"
            )
        );
    }

    #[test]
    fn a_catalog_with_script_plugins_gives_no_hint() {
        let catalog = FaultCatalog::new(found(&[("tumult-alpha", &["kill"])], &[]), &natives(&[]));

        assert_eq!(catalog.hint(), None);
    }

    #[test]
    fn without_script_plugins_the_hint_says_how_an_admin_adds_one() {
        let catalog = FaultCatalog::new(
            found(&[], &[]),
            &natives(&[("tumult-native", &["inject", "drop"])]),
        );

        assert_eq!(
            catalog.hint().as_deref(),
            Some(
                "hint: no script plugin may run; an admin allows a plugin folder with: \
                 tumult tools allow-plugin <folder>. The catalog holds only the 2 faults of \
                 the native plugins."
            )
        );
    }

    #[test]
    fn an_empty_catalog_says_so_and_how_an_admin_adds_a_plugin() {
        let catalog = FaultCatalog::new(found(&[], &[]), &natives(&[]));

        assert!(catalog.faults.is_empty());
        assert_eq!(
            catalog.hint().as_deref(),
            Some(
                "hint: the fault catalog is empty: no script plugin may run; an admin allows \
                 a plugin folder with: tumult tools allow-plugin <folder>."
            )
        );
    }

    #[test]
    fn the_hint_carries_the_warnings_of_discovery() {
        let catalog = FaultCatalog::new(
            found(&[], &["failed to parse plugin manifest at /p/plugin.toon"]),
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
    fn discover_holds_the_bundled_plugins_and_not_a_folder_of_the_working_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("plugins").join("tumult-found");
        std::fs::create_dir_all(&folder).unwrap();
        let manifest = found(&[("tumult-found", &["break"])], &[]).plugins[0]
            .manifest
            .clone();
        std::fs::write(
            folder.join("plugin.toon"),
            tumult_core::toon::write(&manifest).unwrap(),
        )
        .unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("HOME", dir.path())
            .set("TUMULT_PLUGIN_PATH", dir.path().join("plugins"));

        let catalog = FaultCatalog::discover(&natives(&[]));

        assert!(catalog
            .faults
            .iter()
            .all(|fault| fault.plugin != "tumult-found"));
        assert!(catalog
            .faults
            .iter()
            .any(|fault| fault.plugin == "tumult-containers"));
        assert_eq!(
            catalog.script_plugins,
            crate::discovery::bundled().plugins.len()
        );
    }
}
