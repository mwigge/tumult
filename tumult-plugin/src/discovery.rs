//! Script plugins: the bundled ones in the binary, and the folders the
//! admin allows in the tool policy.
//!
//! No other place is searched: not `./plugins`, not a folder of the home
//! folder, not `TUMULT_PLUGIN_PATH`. A bundled plugin is read from the
//! binary only. A plugin of an admin folder is read once, and loads only
//! when its tree has the digest the policy lists. A name that both have
//! is the bundled plugin: the copy of the admin folder is not used, and a
//! warning says so. Two admin folders with one name: the first in the
//! order of the tool policy runs, and a warning names the other. A refused
//! admin folder stops a name only when no plugin of that name may run.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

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

/// Whether the texts of this process name the folder of an admin plugin
/// on the host.
static HOST_PATHS: AtomicBool = AtomicBool::new(false);

/// Let the texts of this process name the folder of an admin plugin on the
/// host, or not. The CLI does: its user owns the host. The daemon and MCP
/// do not, which is the default: their callers get the name of a plugin
/// and its digest, and the log of the service gets the folder.
pub fn set_host_paths_shown(shown: bool) {
    HOST_PATHS.store(shown, Ordering::Relaxed);
}

/// Whether the texts of this process name the folder of an admin plugin.
#[must_use]
pub fn host_paths_shown() -> bool {
    HOST_PATHS.load(Ordering::Relaxed)
}

impl std::fmt::Display for PluginOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bundled => f.write_str("bundled"),
            Self::Admin { folder } if host_paths_shown() => {
                write!(f, "admin folder {}", folder.display())
            }
            Self::Admin { .. } => f.write_str("admin folder"),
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

    /// The plugin named `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&DiscoveredPlugin> {
        self.plugins.iter().find(|p| p.manifest.name == name)
    }

    /// Why the plugin named `name` may not run, when an admin folder holds
    /// it and it was refused. `None` when a plugin of that name may run:
    /// the bundled plugin, or the plugin of another admin folder. Every
    /// lookup of a name, by the judge, the check, the step and the
    /// listings, goes through [`Self::find`] first, then this.
    #[must_use]
    pub fn refusal_of(&self, name: &str) -> Option<&RefusedPlugin> {
        if self.find(name).is_some() {
            return None;
        }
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
    read_bundled_from(crate::bundled::trees())
}

/// The bundled plugins of `trees`: each folder, its tree and the digest
/// the build took. A tree with another digest is not used.
fn read_bundled_from(trees: Vec<(&str, PluginTree, &str)>) -> DiscoveryReport {
    let mut report = DiscoveryReport::default();
    for (folder, tree, digest) in trees {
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
/// Returns [`RefusedPlugin`] when another user than root or the user that
/// runs could change the folder, the tree can not be read, holds a link, a
/// device or a FIFO, has no manifest that parses, or has another digest. A
/// changed tree is refused with the name, both digests and the command
/// that allows the new one. When the texts of this process name no folder
/// of the host ([`set_host_paths_shown`]), the reason names the plugin and
/// its digest, and the log of the service gets the reason with the folder.
pub fn admin_plugin(folder: &Path, listed: &str) -> Result<DiscoveredPlugin, RefusedPlugin> {
    let shown = host_paths_shown();
    read_admin_plugin(folder, listed).map_err(|(name, full, hidden)| {
        if !shown {
            tracing::warn!(
                name: "plugin.admin_folder.refused",
                target: tumult_otel::logging::SERVICE_ONLY,
                folder = %folder.display(),
                reason = %full,
                "a plugin of an admin folder is refused"
            );
        }
        RefusedPlugin {
            name,
            folder: folder.to_path_buf(),
            reason: if shown { full } else { hidden },
        }
    })
}

/// A refusal of an admin folder: the name of its plugin when it is known,
/// the reason that names the folder, and the reason that does not.
type Refusal = (Option<String>, String, String);

/// [`admin_plugin`], with both forms of a refusal.
fn read_admin_plugin(folder: &Path, listed: &str) -> Result<DiscoveredPlugin, Refusal> {
    let short = listed.get(..12).unwrap_or(listed);
    let unknown = |full: String| {
        let hidden = format!(
            "the plugin of an admin folder with the tree {short} may not be used; the log of \
             the service says why"
        );
        (None, full, hidden)
    };
    // The guard and the read see one folder: its real path.
    let real = std::fs::canonicalize(folder).map_err(|error| {
        unknown(format!(
            "the plugin folder {} can not be read: {error}",
            folder.display()
        ))
    })?;
    crate::tree::guard_folder(&real).map_err(|error| unknown(error.to_string()))?;
    let tree = PluginTree::read(&real).map_err(|error| unknown(error.to_string()))?;
    let manifest = manifest_of(&tree)
        .map_err(|reason| unknown(format!("the plugin folder {}: {reason}", folder.display())))?;
    if takes_a_name_of_tumult(&manifest.name) {
        let reason = format!(
            "the plugin '{}' of an admin folder takes the name of a plugin of Tumult, so it is \
             refused. Give it a name of its own in its plugin.toon",
            manifest.name
        );
        return Err((Some(manifest.name.clone()), reason.clone(), reason));
    }
    if let Some(reason) = bundled_only_form(&manifest) {
        return Err((Some(manifest.name.clone()), reason.clone(), reason));
    }
    let digest = tree.digest();
    if !digest.eq_ignore_ascii_case(listed) {
        let changed = |at: &str, command: &str| {
            format!(
                "the plugin '{}' {at} changed: the tool policy lists the tree {listed}, the \
                 folder now has {digest}. An admin allows the new tree with: {ALLOW_PLUGIN} \
                 {command}",
                manifest.name
            )
        };
        let shown_at = format!("in the admin folder {}", folder.display());
        let full = changed(&shown_at, &folder.display().to_string());
        let hidden = changed("of an admin folder", "<folder>");
        return Err((Some(manifest.name.clone()), full, hidden));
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

/// Whether `name` is the name of a plugin of Tumult: a native one or a
/// bundled script plugin. A step of that name runs the plugin of Tumult,
/// and an entry for a function of it would name a function it does not
/// have.
fn takes_a_name_of_tumult(name: &str) -> bool {
    crate::native::NATIVE_PLUGIN_NAMES.contains(&name) || bundled().find(name).is_some()
}

/// Why an admin plugin may not run: a function of `manifest` uses a form
/// that is for the bundled functions only, `entry_names` or a target with
/// `absent: all`. A service could never start it with an entry the reader
/// takes. The reason names no folder.
fn bundled_only_form(manifest: &crate::manifest::ScriptPluginManifest) -> Option<String> {
    let actions = manifest
        .actions
        .iter()
        .map(|action| (&action.name, &action.entry_names, &action.arguments));
    let probes = manifest
        .probes
        .iter()
        .map(|probe| (&probe.name, &probe.entry_names, &probe.arguments));
    actions
        .chain(probes)
        .find_map(|(function, entry_names, arguments)| {
            let every = arguments
                .iter()
                .any(|argument| argument.absent == Some(crate::manifest::Absent::All));
            let form = match (entry_names, every) {
                (Some(_), _) => "entry_names",
                (None, true) => "absent: all",
                (None, false) => return None,
            };
            Some(format!(
                "the function {function} of the plugin '{}' uses {form}: it is for the bundled \
             functions only. Mark the function on_a_service: listed and take the value as a \
             checked argument",
                manifest.name
            ))
        })
}

/// The bundled plugins, then the plugin of each admin folder of `admin`
/// (its folder and the digest the policy lists). The first plugin of a
/// name wins.
#[must_use]
pub fn with_admin(admin: &[(PathBuf, String)]) -> DiscoveryReport {
    report_of(admin, admin_plugin)
}

/// The bundled plugins, then the plugin `read` gives for each admin folder
/// of `admin`, in the order of the policy. The first plugin of a name
/// wins.
fn report_of(
    admin: &[(PathBuf, String)],
    read: impl Fn(&Path, &str) -> Result<DiscoveredPlugin, RefusedPlugin>,
) -> DiscoveryReport {
    let mut report = bundled();
    for (folder, digest) in admin {
        match read(folder, digest) {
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
    report_of(&admin, listed_admin_plugin)
}

/// The plugin of the admin folder `folder` with the listed digest
/// `digest`, for the listings: a tree that loads is read once per process
/// for the digest the policy lists, and a new digest reads it again. A
/// refusal is read again each time. A run reads and checks the tree
/// itself.
fn listed_admin_plugin(folder: &Path, digest: &str) -> Result<DiscoveredPlugin, RefusedPlugin> {
    let mut read = listed_reads()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(kept) = read.get(folder).filter(|kept| kept.0 == digest) {
        return Ok(kept.1.clone());
    }
    // A refusal is not kept: a folder fixed after it is listed next time.
    let plugin = admin_plugin(folder, digest)?;
    read.insert(folder.to_path_buf(), (digest.to_string(), plugin.clone()));
    Ok(plugin)
}

/// One read for each folder, with the digest it was read for: a new
/// digest takes the place of the old one.
type ListedReads = HashMap<PathBuf, (String, DiscoveredPlugin)>;

/// The reads the listings keep.
fn listed_reads() -> &'static Mutex<ListedReads> {
    static READ: OnceLock<Mutex<ListedReads>> = OnceLock::new();
    READ.get_or_init(Mutex::default)
}

/// How many reads of `folder` the listings keep.
#[cfg(test)]
fn listed_reads_of(folder: &Path) -> usize {
    listed_reads()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .keys()
        .filter(|kept| *kept == folder)
        .count()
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
