//! Script plugins: the bundled ones in the binary, and the folders the
//! admin allows in the tool policy.
//!
//! No other place is searched: not `./plugins`, not a folder of the home
//! folder, not `TUMULT_PLUGIN_PATH`. A bundled plugin is read from the
//! binary only. A plugin of an admin folder is read once, and loads only
//! when its tree has the digest the policy lists. A name that both have
//! is the bundled plugin: the copy of the admin folder is not used, and a
//! warning says so.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use crate::manifest::ScriptPluginManifest;
use crate::tree::PluginTree;

/// The command with which an admin allows a plugin folder.
pub const ALLOW_PLUGIN: &str = "tumult tools allow-plugin";

/// The variable that named plugin folders before 3.1.2. It is no longer
/// read.
pub const PLUGIN_PATH_VARIABLE: &str = "TUMULT_PLUGIN_PATH";

/// Where a script plugin comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginOrigin {
    /// In the binary.
    Bundled,
    /// From a folder the tool policy of the admin lists.
    Admin { folder: PathBuf },
}

impl std::fmt::Display for PluginOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bundled => f.write_str("bundled"),
            Self::Admin { folder } => write!(f, "admin folder {}", folder.display()),
        }
    }
}

/// A script plugin that may run: its manifest, where it comes from, the
/// digest of its tree and the bytes of its tree, read once.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub manifest: ScriptPluginManifest,
    pub origin: PluginOrigin,
    /// The SHA-256 of the tree, as 64 hex digits.
    pub digest: String,
    pub tree: Arc<PluginTree>,
}

impl DiscoveredPlugin {
    /// The text of the file at `path` from the folder of the plugin, such
    /// as a script its manifest names, as the tree was read. `None` when
    /// the tree has no such file or it is not UTF-8.
    #[must_use]
    pub fn text_of(&self, path: &Path) -> Option<&str> {
        self.tree
            .file(path)
            .and_then(|file| std::str::from_utf8(&file.bytes).ok())
    }
}

/// A plugin of an admin folder that may not run, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedPlugin {
    /// The name in its manifest, when the manifest could be read.
    pub name: Option<String>,
    /// The folder the policy lists.
    pub folder: PathBuf,
    /// Why it may not run, and how an admin allows it.
    pub reason: String,
}

/// Every script plugin that may run, each plugin of an admin folder that
/// may not, and one warning per thing that was left out.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryReport {
    pub plugins: Vec<DiscoveredPlugin>,
    pub warnings: Vec<String>,
    pub refused: Vec<RefusedPlugin>,
}

impl DiscoveryReport {
    /// Manifests only.
    #[must_use]
    pub fn into_manifests(self) -> Vec<ScriptPluginManifest> {
        self.plugins.into_iter().map(|p| p.manifest).collect()
    }

    /// Add the plugins, warnings and refusals of `other` after these.
    pub fn extend(&mut self, other: Self) {
        self.plugins.extend(other.plugins);
        self.warnings.extend(other.warnings);
        self.refused.extend(other.refused);
    }

    /// The plugin named `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&DiscoveredPlugin> {
        self.plugins.iter().find(|p| p.manifest.name == name)
    }

    /// Why the plugin named `name` may not run, when an admin folder holds
    /// it and it was refused.
    #[must_use]
    pub fn refusal_of(&self, name: &str) -> Option<&RefusedPlugin> {
        self.refused
            .iter()
            .find(|refused| refused.name.as_deref() == Some(name))
    }

    /// Keep the first plugin of each name; a later copy warns. The bundled
    /// plugins come first, so a bundled name always wins.
    pub fn keep_first_of_each_name(&mut self) {
        let mut unique: Vec<DiscoveredPlugin> = Vec::with_capacity(self.plugins.len());
        for plugin in std::mem::take(&mut self.plugins) {
            let Some(kept) = unique
                .iter()
                .find(|kept| kept.manifest.name == plugin.manifest.name)
            else {
                unique.push(plugin);
                continue;
            };
            if kept.origin == plugin.origin {
                continue;
            }
            self.warnings.push(format!(
                "plugin '{}' of the {} is not used: the {} plugin of that name runs",
                plugin.manifest.name, plugin.origin, kept.origin
            ));
        }
        self.plugins = unique;
    }
}

/// The bundled script plugins, from the binary. Each tree is checked
/// against the digest the build took of it.
#[must_use]
pub fn bundled() -> DiscoveryReport {
    static BUNDLED: OnceLock<DiscoveryReport> = OnceLock::new();
    BUNDLED.get_or_init(read_bundled).clone()
}

fn read_bundled() -> DiscoveryReport {
    let mut report = DiscoveryReport::default();
    for (folder, tree, digest) in crate::bundled::trees() {
        if tree.digest() != digest {
            report.warnings.push(format!(
                "the bundled plugin {folder} does not match the digest of its build; it is not \
                 used"
            ));
            continue;
        }
        match manifest_of(&tree) {
            Ok(manifest) => report.plugins.push(DiscoveredPlugin {
                manifest,
                origin: PluginOrigin::Bundled,
                digest: digest.to_string(),
                tree: Arc::new(tree),
            }),
            Err(reason) => report
                .warnings
                .push(format!("the bundled plugin {folder}: {reason}")),
        }
    }
    report
        .plugins
        .sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    report
}

/// The plugin of the admin folder `folder`, read once, when its tree has
/// the digest `listed`.
///
/// # Errors
///
/// Returns [`RefusedPlugin`] when the tree can not be read, holds a link,
/// a device or a FIFO, has no manifest that parses, or has another digest.
/// A changed tree is refused with the name, both digests and the command
/// that allows the new one.
pub fn admin_plugin(folder: &Path, listed: &str) -> Result<DiscoveredPlugin, RefusedPlugin> {
    let refused = |name: Option<String>, reason: String| RefusedPlugin {
        name,
        folder: folder.to_path_buf(),
        reason,
    };
    let tree = PluginTree::read(folder).map_err(|error| refused(None, error.to_string()))?;
    let manifest = manifest_of(&tree).map_err(|reason| {
        refused(
            None,
            format!("the plugin folder {}: {reason}", folder.display()),
        )
    })?;
    let digest = tree.digest();
    if !digest.eq_ignore_ascii_case(listed) {
        let reason = format!(
            "the plugin '{}' in the admin folder {} changed: the tool policy lists the tree \
             {listed}, the folder now has {digest}. An admin allows the new tree with: \
             {ALLOW_PLUGIN} {}",
            manifest.name,
            folder.display(),
            folder.display()
        );
        return Err(refused(Some(manifest.name), reason));
    }
    Ok(DiscoveredPlugin {
        manifest,
        origin: PluginOrigin::Admin {
            folder: folder.to_path_buf(),
        },
        digest,
        tree: Arc::new(tree),
    })
}

/// The bundled plugins, then the plugin of each admin folder of `admin`
/// (its folder and the digest the policy lists). The first plugin of a
/// name wins.
#[must_use]
pub fn with_admin(admin: &[(PathBuf, String)]) -> DiscoveryReport {
    let mut report = bundled();
    for (folder, digest) in admin {
        match admin_plugin(folder, digest) {
            Ok(plugin) => report.plugins.push(plugin),
            Err(refused) => {
                report.warnings.push(refused.reason.clone());
                report.refused.push(refused);
            }
        }
    }
    report.keep_first_of_each_name();
    report
}

/// Where the listings of this process find the admin folders the tool
/// policy allows, each its folder and the digest the policy lists.
type AdminFolders = Arc<dyn Fn() -> Vec<(PathBuf, String)> + Send + Sync>;

/// The admin folders of the tool policy of this process, for the listings:
/// the catalog, the recommendations and `tumult discover`.
static LISTED: RwLock<Option<AdminFolders>> = RwLock::new(None);

/// Let the listings of this process take the admin folders from `source`
/// each time they list, so they follow an edit of the tool policy. A
/// process sets it once, at its start; until then a listing holds the
/// bundled plugins only.
pub fn set_listing_source(source: impl Fn() -> Vec<(PathBuf, String)> + Send + Sync + 'static) {
    *LISTED.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(source));
}

/// Let the listings of this process show the admin folders `admin`, each
/// its folder and the digest the policy lists.
pub fn set_listed_admin_folders(admin: Vec<(PathBuf, String)>) {
    set_listing_source(move || admin.clone());
}

/// The plugins a run of this process may use, for a listing: the bundled
/// plugins and those of the admin folders of [`set_listing_source`].
#[must_use]
pub fn listed() -> DiscoveryReport {
    let source = LISTED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let admin = source.map_or_else(Vec::new, |source| source());
    with_admin(&admin)
}

/// A warning when `TUMULT_PLUGIN_PATH` is set: it is no longer read.
#[must_use]
pub fn plugin_path_warning() -> Option<String> {
    std::env::var_os(PLUGIN_PATH_VARIABLE)
        .filter(|value| !value.is_empty())
        .map(|_| {
            format!(
                "{PLUGIN_PATH_VARIABLE} is set but no longer read; an admin allows a plugin \
                 folder with: {ALLOW_PLUGIN} <folder>"
            )
        })
}

/// The manifest in `plugin.toon` of `tree`.
fn manifest_of(tree: &PluginTree) -> Result<ScriptPluginManifest, String> {
    let file = tree
        .file(Path::new("plugin.toon"))
        .ok_or_else(|| "it has no plugin.toon".to_string())?;
    let text =
        std::str::from_utf8(&file.bytes).map_err(|_| "its plugin.toon is not UTF-8".to_string())?;
    toon_format::decode_default(text)
        .map_err(|error| format!("its plugin.toon does not parse: {error}"))
}

#[cfg(test)]
mod tests;
