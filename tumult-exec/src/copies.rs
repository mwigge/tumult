//! The private copy of the script plugins of one run.
//!
//! Each plugin tree a run uses was read once, and its digest checked. The
//! run writes those same bytes to a folder of its own, in the temp folder
//! of the system and never in the working folder: only its owner may use
//! the folder, and no file in it may be written. Every step runs from the
//! copy, so a change to the source during the run does nothing. Before
//! each step the copy is read again and its digest checked. The folder is
//! removed when the executor of the run is dropped: after the run, a
//! failed run, an aborted run and a refused run. Just before, the sessions
//! a script of the run left are ended ([`crate::left_behind`]). A run that a
//! service traces and whose last look was not clean keeps its claims, and only
//! those ([`crate::kept`]).
//!
//! Next to the copy of each plugin are two folders of the run: `run`, where
//! its scripts keep the files that one step leaves for a later step of the
//! same run (`TUMULT_RUN_DIR`), and `bin`, with a folder for each function
//! that holds the programs it may start, its `PATH`
//! ([`tumult_plugin::programs`]).
//!
//! What stays open: a process of the same user can still change the
//! private folder between the check of a step and the start of its script.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use tumult_core::spawn::folder;
use tumult_plugin::discovery::DiscoveredPlugin;
use tumult_plugin::tree::PluginTree;

/// The private copy of the plugins of one run.
#[derive(Default)]
pub(crate) struct RunCopies {
    inner: Mutex<Copies>,
}

#[derive(Default)]
struct Copies {
    /// The private folder of the run, made with the first copy.
    folder: Option<PathBuf>,
    /// Whether a service stored where the folder is, to look there after a
    /// crash.
    traced: bool,
    /// How many claims count for the next look, when the last one was not
    /// clean.
    open: Option<usize>,
    /// How many folders of load scripts were copied.
    loads: usize,
    /// For each plugin name: the folder of its tree and its plugin root.
    made: HashMap<String, (PathBuf, PathBuf)>,
}

impl RunCopies {
    /// The folder of `plugin` in the private copy of the run: written the
    /// first time from the bytes that were checked, then read again and
    /// checked against the digest of the plugin each time.
    ///
    /// # Errors
    ///
    /// Returns why the copy can not be made, or that it changed.
    pub(crate) fn root_of(&self, plugin: &DiscoveredPlugin) -> Result<PathBuf, String> {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let name = &plugin.manifest.name;
        let (tree, root) = if let Some(made) = copies.made.get(name) {
            made.clone()
        } else {
            let made = copies.write(plugin).map_err(|error| {
                format!("the private copy of the plugin '{name}' could not be made: {error}")
            })?;
            copies.made.insert(name.clone(), made.clone());
            made
        };
        check_copy(&tree, plugin)?;
        Ok(root)
    }

    /// The folder where the scripts of `plugin` keep files for a later step
    /// of the run. Made with the copy, by [`Self::root_of`].
    pub(crate) fn run_folder_of(&self, plugin: &DiscoveredPlugin) -> Result<PathBuf, String> {
        let tree = self.tree_of(plugin)?;
        let folder = beside(&tree, "run");
        self.made_folder(&folder).map_err(|error| {
            format!(
                "the folder of the run of the plugin '{}' could not be made: {error}",
                plugin.manifest.name
            )
        })?;
        Ok(folder)
    }

    /// The `PATH` of the step `plugin::function`: a folder with an entry
    /// for each of `programs` that is on `path`, the path of the programs
    /// of the run.
    pub(crate) fn programs_of(
        &self,
        plugin: &DiscoveredPlugin,
        function: &str,
        programs: &[String],
        path: &std::ffi::OsStr,
    ) -> Result<PathBuf, String> {
        let tree = self.tree_of(plugin)?;
        let folder = beside(&tree, "bin").join(function);
        tumult_plugin::programs::link_programs_on(programs, &folder, path).map_err(|error| {
            format!(
                "the programs of '{}::{function}' could not be linked: {error}",
                plugin.manifest.name
            )
        })?;
        Ok(folder)
    }

    /// The private folder of a run that a service traces, made now if no
    /// plugin was copied into it yet.
    pub(crate) fn traced_folder(&self) -> std::io::Result<PathBuf> {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = copies.private_folder()?.to_path_buf();
        copies.traced = true;
        Ok(folder)
    }

    /// The private folder, when a plugin or a service made it already.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        let copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        copies.folder.clone()
    }

    /// Make `folder`, which is in the private folder that a copy made.
    fn made_folder(&self, folder: &Path) -> std::io::Result<()> {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        copies.make_private_folder(folder).map(drop)
    }

    /// A new folder in the private folder for the copy of a folder of load
    /// scripts, so it goes with the run, also after a crash. No part of it is
    /// named `run`: what a script finds there claims nothing.
    pub(crate) fn folder_for_a_load(&self) -> std::io::Result<PathBuf> {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let number = copies.loads.to_string();
        copies.loads += 1;
        copies.make_private_folder(&Path::new("k6-files").join(number))
    }

    /// The folder `net/run` of the private folder, where the proxies of the
    /// run are named.
    pub(crate) fn proxies(&self) -> std::io::Result<PathBuf> {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        copies.make_private_folder(Path::new("net/run"))
    }

    /// Whether the claims of the run stay for a later look: `clean` is what
    /// the last look came to. Nobody looks again at a run that no service
    /// traces, or that claimed nothing.
    pub(crate) fn looked(&self, clean: bool) {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let claims = copies
            .folder
            .as_ref()
            .map_or(0, |folder| crate::kept::count_claims(folder));
        copies.open = Some(claims).filter(|claims| !clean && copies.traced && *claims > 0);
    }

    /// How many claims of the run count for a later look.
    pub(crate) fn open_claims(&self) -> Option<usize> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open
    }

    /// The folder where the load of a traced run is claimed, beside the
    /// folders of its plugins. `None` for a run that nobody traces.
    pub(crate) fn load_claims(&self) -> std::io::Result<Option<PathBuf>> {
        let mut copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if !copies.traced {
            return Ok(None);
        }
        copies
            .make_private_folder(Path::new("load/run/sessions"))
            .map(Some)
    }

    /// The folder of the copy of `plugin`, made by [`Self::root_of`].
    fn tree_of(&self, plugin: &DiscoveredPlugin) -> Result<PathBuf, String> {
        let copies = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        copies
            .made
            .get(&plugin.manifest.name)
            .map(|(tree, _)| tree.clone())
            .ok_or_else(|| format!("the plugin '{}' has no private copy", plugin.manifest.name))
    }
}

/// The folder `name` next to the `plugin` folder that holds the copy
/// `tree`: `<n>/plugin/tree` has `<n>/run` and `<n>/bin`.
fn beside(tree: &Path, name: &str) -> PathBuf {
    tree.parent()
        .and_then(Path::parent)
        .map_or_else(|| tree.join(name), |number| number.join(name))
}

impl Drop for Copies {
    /// At every end of the run, before the folder goes: end the sessions
    /// the run left ([`crate::left_behind`]).
    fn drop(&mut self) {
        let Some(folder) = self.folder.take() else {
            return;
        };
        crate::left_behind::end_claims(&folder);
        if self.open.is_some() {
            crate::kept::keep_claims_only(&folder);
        } else {
            folder::remove(&folder);
        }
    }
}

impl Copies {
    /// The private folder of the run, made the first time.
    fn private_folder(&mut self) -> std::io::Result<&Path> {
        if self.folder.is_none() {
            // The temp folder of the system, never the working folder, made
            // for its owner only.
            let mut builder = tempfile::Builder::new();
            builder.prefix("tumult-run-plugins-");
            #[cfg(unix)]
            builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
            self.folder = Some(builder.tempdir_in(folder::temp_folder())?.keep());
        }
        self.folder
            .as_deref()
            .ok_or_else(|| std::io::Error::other("no private folder"))
    }

    /// Make `folder`, a path in the private folder, and those on the way to
    /// it, for their owner only. A step can write there: a link on the way is
    /// an error.
    fn make_private_folder(&mut self, folder: &Path) -> std::io::Result<PathBuf> {
        let private = self.private_folder()?;
        let below = folder.strip_prefix(private).unwrap_or(folder);
        folder::make_below(private, below)?;
        Ok(private.join(below))
    }

    /// Write the tree of `plugin` into a new folder of the private folder,
    /// and return that folder and the plugin root in it.
    fn write(&mut self, plugin: &DiscoveredPlugin) -> std::io::Result<(PathBuf, PathBuf)> {
        // Two folders deeper than the copy itself: a script that climbs
        // out of its plugin folder with `..`, as the bundled scripts climb
        // to the shared `lib`, stays in the private folder of the run.
        let number = self.made.len().to_string();
        let folder = self
            .private_folder()?
            .join(number)
            .join("plugin")
            .join("tree");
        let root = plugin.tree.write_into(&folder)?;
        Ok((folder, root))
    }
}

/// Why the copy of the plugin `name` can not be read. The error names the
/// private folder; a caller of the daemon or MCP gets the name of the
/// plugin, and the log of the service gets the path.
fn unreadable_copy(name: &str, error: &tumult_plugin::tree::TreeError) -> String {
    let full = format!("the private copy of the plugin '{name}': {error}");
    if tumult_plugin::discovery::host_paths_shown() {
        return full;
    }
    tracing::warn!(
        name: "plugin.private_copy.unreadable",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        plugin = %name,
        reason = %full,
        "the private copy of a plugin can not be read"
    );
    format!(
        "the private copy of the plugin '{name}' changed during the run; the log of the service \
         says how"
    )
}

/// Read the copy of `plugin` in `tree` again and check its digest.
fn check_copy(tree: &Path, plugin: &DiscoveredPlugin) -> Result<(), String> {
    let name = &plugin.manifest.name;
    let read = PluginTree::read(tree).map_err(|error| unreadable_copy(name, &error))?;
    let digest = read.digest();
    if digest != plugin.digest {
        return Err(format!(
            "the private copy of the plugin '{name}' changed during the run: it was {}, it is \
             now {digest}. Changed: {}",
            plugin.digest,
            plugin.tree.changed_in(&read).join(", ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a run that a service traces claims its load: a crash of any
    /// other has nobody to look at the claim.
    #[test]
    fn only_a_traced_run_has_a_folder_for_the_claim_of_its_load() {
        let copies = RunCopies::default();
        assert_eq!(copies.load_claims().expect("no folder is made"), None);

        let folder = copies.traced_folder().expect("the private folder");
        let claims = copies.load_claims().expect("the folder of the claims");

        assert_eq!(claims, Some(folder.join("load/run/sessions")));
        drop(copies);
        assert!(!folder.exists(), "the folder goes with the run");
    }

    /// The claims stay only for a run that a service traces, that claimed
    /// something, and whose last look was not clean.
    #[test]
    fn the_claims_of_a_run_that_waits_outlive_its_executor() {
        for (traced, claims, clean, stay) in [
            (true, true, false, true),
            (true, true, true, false),
            (true, false, false, false),
            (false, true, false, false),
        ] {
            let copies = RunCopies::default();
            if traced {
                copies.traced_folder().expect("the private folder");
            }
            let run = copies.proxies().expect("a folder of the run");
            let folder = copies.folder().expect("the private folder");
            if claims {
                std::fs::create_dir(run.join("sessions")).expect("the claims");
                std::fs::write(run.join("sessions/4242"), "").expect("a claim");
            }

            copies.looked(clean);

            let what = format!("{traced} {claims} {clean}");
            assert_eq!(copies.open_claims(), stay.then_some(1), "{what}");
            drop(copies);
            assert_eq!(
                folder.join("net/run/sessions/4242").exists(),
                stay,
                "{what}"
            );
            crate::kept::forget(&folder);
            assert!(!folder.exists(), "{what}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_of_the_run_of_a_plugin_is_made_for_its_owner() {
        use std::os::unix::fs::PermissionsExt as _;
        let plugins = tumult_plugin::discovery::bundled();
        let plugin = plugins.find("tumult-loadtest").expect("a bundled plugin");
        let copies = RunCopies::default();
        copies.root_of(plugin).expect("the copy");

        let folder = copies.run_folder_of(plugin).expect("the folder");

        assert_eq!(folder, copies.folder().unwrap().join("0/run"));
        let mode = std::fs::metadata(folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    /// A step can put a link where the next folder of the run is made.
    #[cfg(unix)]
    #[test]
    fn no_folder_of_a_run_is_made_through_a_link() {
        let outside = tempfile::tempdir().unwrap();
        for planted in ["net", "load"] {
            let copies = RunCopies::default();
            let private = copies.traced_folder().unwrap();
            std::os::unix::fs::symlink(outside.path(), private.join(planted)).unwrap();

            let made = match planted {
                "net" => copies.proxies().is_ok(),
                _ => copies.load_claims().is_ok(),
            };

            assert!(!made, "{planted}");
            let inside = std::fs::read_dir(outside.path()).unwrap().count();
            assert_eq!(inside, 0, "{planted}");
        }
    }
}
