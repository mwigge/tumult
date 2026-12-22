//! The folders of k6 scripts a run uses.
//!
//! On a service a k6 script lies in a folder of the `load_scripts` list of
//! the tool policy. A script can read each file of that folder: a module it
//! imports, or data it opens. So the run reads the whole folder once, an
//! approval binds the digest of every file, and k6 starts from a private
//! copy of the bytes that were digested. A change to the folder after that
//! reaches no run.
//!
//! A script that names a file outside the folder is refused
//! ([`crate::k6_imports`]), and so is a folder over [`MAX_FILES`] or
//! [`MAX_BYTES`].

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tumult_core::tool_policy::{LoadCopy, ToolPolicy};
use tumult_plugin::tree::{PluginTree, TreeFile};

/// How many files a folder of load scripts may hold.
pub(crate) const MAX_FILES: usize = 2_000;

/// How many bytes the files of a folder of load scripts may hold together.
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The folders of load scripts one run read, by their real path.
#[derive(Default)]
pub(crate) struct LoadFolders {
    read: Mutex<HashMap<PathBuf, Result<Arc<LoadFolder>, String>>>,
}

/// One folder of load scripts, as the run read it.
struct LoadFolder {
    tree: PluginTree,
    digest: String,
    /// The copy, made when the run starts.
    copy: std::sync::OnceLock<Result<Copied, String>>,
}

struct Copied {
    /// Removed when the run ends.
    folder: tempfile::TempDir,
    /// The top of the copy in it.
    inner: PathBuf,
}

impl Copied {
    fn top(&self) -> PathBuf {
        self.folder.path().join(&self.inner)
    }
}

impl LoadFolders {
    /// The digest of every file of the folder that holds the load script
    /// `given`, or `None` when it is in no listed folder.
    ///
    /// # Errors
    ///
    /// Returns why the folder may not be used, in words that name no folder
    /// of the host.
    pub(crate) fn digest_for(
        &self,
        policy: &ToolPolicy,
        given: &Path,
    ) -> Result<Option<String>, String> {
        let Some((listed, script)) = policy.load_folder_of(given) else {
            return Ok(None);
        };
        let folder = self.folder(&listed)?;
        folder.check_entry(&listed, &script)?;
        Ok(Some(folder.digest.clone()))
    }

    /// The private copy of the folder that holds the load script `given`,
    /// made the first time, or `None` when it is in no listed folder.
    ///
    /// # Errors
    ///
    /// As [`Self::digest_for`], and when the copy can not be made.
    pub(crate) fn copy_for(
        &self,
        policy: &ToolPolicy,
        given: &Path,
    ) -> Result<Option<LoadCopy>, String> {
        let Some((listed, script)) = policy.load_folder_of(given) else {
            return Ok(None);
        };
        let folder = self.folder(&listed)?;
        folder.check_entry(&listed, &script)?;
        let copy = folder.top()?;
        Ok(Some(LoadCopy { listed, copy }))
    }

    /// Each copy the run made.
    pub(crate) fn copies(&self) -> Vec<LoadCopy> {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.iter()
            .filter_map(|(listed, folder)| {
                let copied = folder.as_ref().ok()?.copy.get()?.as_ref().ok()?;
                Some(LoadCopy {
                    listed: listed.clone(),
                    copy: copied.top(),
                })
            })
            .collect()
    }

    /// The folder `listed`, read the first time it is asked for.
    fn folder(&self, listed: &Path) -> Result<Arc<LoadFolder>, String> {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.entry(listed.to_path_buf())
            .or_insert_with(|| {
                LoadFolder::read(listed)
                    .map(Arc::new)
                    .map_err(|refused| refused.for_a_caller(listed))
            })
            .clone()
    }
}

/// Why a folder of load scripts may not be used: the words for a caller,
/// and the place in the folder for the log of the service.
#[derive(Debug, PartialEq, Eq)]
struct Refused {
    words: String,
    at: PathBuf,
}

impl Refused {
    fn new(words: impl Into<String>, at: &Path) -> Self {
        Self {
            words: words.into(),
            at: at.to_path_buf(),
        }
    }

    fn for_a_caller(self, listed: &Path) -> String {
        tracing::warn!(
            name: "load.folder.refused",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { folder = %listed.display(), at = %self.at.display(), reason = %self.words },
            "a folder of load scripts may not be used"
        );
        format!(
            "the folder of the load script may not be used: {}. The log of the service names \
             the place",
            self.words
        )
    }
}

impl LoadFolder {
    fn read(listed: &Path) -> Result<Self, Refused> {
        let mut reading = Reading {
            top: listed,
            files: Vec::new(),
            bytes: 0,
        };
        reading.folder(listed, "", &mut vec![listed.to_path_buf()])?;
        for file in &reading.files {
            crate::k6_imports::check(&file.path, &file.bytes)
                .map_err(|words| Refused::new(words, Path::new(&file.path)))?;
        }
        let tree = PluginTree::from_files(reading.files, "");
        Ok(Self {
            digest: tree.digest(),
            tree,
            copy: std::sync::OnceLock::new(),
        })
    }

    /// Refuse the script `script` that k6 starts with, as every script of
    /// the folder `listed` is: k6 runs it whatever its name ends in.
    fn check_entry(&self, listed: &Path, script: &Path) -> Result<(), String> {
        let path = script.strip_prefix(listed).unwrap_or(script);
        let Some(file) = self.tree.file(path) else {
            return Err("the load script came into its folder after the folder was read".into());
        };
        crate::k6_imports::check_script(&file.path, &file.bytes)
            .map_err(|words| Refused::new(words, path).for_a_caller(listed))
    }

    /// The top of the private copy, made the first time and checked against
    /// the digest each time.
    fn top(&self) -> Result<PathBuf, String> {
        let copied = self.copy.get_or_init(|| {
            self.write().map_err(|error| {
                tracing::error!(
                    name: "load.folder.not_copied",
                    target: tumult_core::tool_policy::SERVICE_ONLY,
                    { error.message = %error },
                    "the private copy of a folder of load scripts could not be made"
                );
                "the private copy of the load scripts could not be made; the log of the service \
                 says why"
                    .to_string()
            })
        });
        let top = copied.as_ref().map_err(Clone::clone)?.top();
        let now = tumult_plugin::tree::folder_digest(&top);
        if now.as_ref() != Ok(&self.digest) {
            return Err("the private copy of the load scripts changed during the run".into());
        }
        Ok(top)
    }

    fn write(&self) -> std::io::Result<Copied> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("tumult-run-load-");
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let folder = builder.tempdir()?;
        // k6 may read a path from the script it started with and not from
        // the module that names it. Then a `..` that stays in the tree for
        // the module climbs out of it, by the depth of the module at most:
        // so many empty folders keep it in the private folder.
        let depth = |file: &TreeFile| file.path.matches('/').count();
        let padding = self.tree.files().iter().map(depth).max().unwrap_or(0);
        let mut inner: PathBuf = std::iter::repeat_n("in", padding).collect();
        inner.push("load");
        let copied = Copied { folder, inner };
        self.tree.write_into(&copied.top())?;
        Ok(copied)
    }
}

/// A folder of load scripts while it is read.
struct Reading<'a> {
    top: &'a Path,
    files: Vec<TreeFile>,
    bytes: u64,
}

impl Reading<'_> {
    /// Read the files of `folder`, whose path from the top is `prefix`.
    /// `above` are the real paths of the folder and those above it, so a
    /// link to one of them ends.
    fn folder(
        &mut self,
        folder: &Path,
        prefix: &str,
        above: &mut Vec<PathBuf>,
    ) -> Result<(), Refused> {
        let unreadable = |at: &Path| Refused::new("a part of it can not be read", at);
        for entry in std::fs::read_dir(folder).map_err(|_| unreadable(folder))? {
            let at = entry.map_err(|_| unreadable(folder))?.path();
            let name = at.file_name().and_then(std::ffi::OsStr::to_str);
            let name = name.ok_or_else(|| Refused::new("a name in it is not UTF-8", &at))?;
            let path = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            // A link is followed when it stays in the folder, as a mounted
            // configuration has them.
            let real = std::fs::canonicalize(&at).map_err(|_| unreadable(&at))?;
            if !real.starts_with(self.top) {
                return Err(Refused::new("a link in it leads out of it", &at));
            }
            let kind = std::fs::symlink_metadata(&real).map_err(|_| unreadable(&at))?;
            if kind.is_dir() {
                if above.contains(&real) {
                    return Err(Refused::new("a link in it leads to a folder above it", &at));
                }
                above.push(real.clone());
                self.folder(&real, &path, above)?;
                above.pop();
                continue;
            }
            if !kind.is_file() {
                return Err(Refused::new("it holds a device, a FIFO or a socket", &at));
            }
            self.file(&real, path)?;
        }
        Ok(())
    }

    /// Read the regular file `real` as the file `path` of the tree, within
    /// what is left of the bounds.
    fn file(&mut self, real: &Path, path: String) -> Result<(), Refused> {
        let left = MAX_BYTES - self.bytes;
        let mut bytes = Vec::new();
        let taken = open_plain(real).and_then(|file| file.take(left + 1).read_to_end(&mut bytes));
        let size = taken.map_err(|_| Refused::new("a file in it can not be read", real))? as u64;
        if size > left || self.files.len() >= MAX_FILES {
            return Err(Refused::new(
                format!(
                    "it holds more than {MAX_FILES} files or {} MiB, and a run copies all of it. \
                     An admin lists a folder with the load scripts only",
                    MAX_BYTES / 1024 / 1024
                ),
                real,
            ));
        }
        self.bytes += size;
        self.files.push(TreeFile {
            path,
            executable: false,
            bytes,
        });
        Ok(())
    }
}

/// Open the file at `path`, no link and no wait on a FIFO that took its
/// place.
fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY,
    );
    options.open(path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn read(dir: &tempfile::TempDir) -> Result<LoadFolder, Refused> {
        LoadFolder::read(&std::fs::canonicalize(dir.path()).unwrap())
    }

    fn words(dir: &tempfile::TempDir) -> String {
        read(dir).err().expect("a refusal").words
    }

    #[test]
    fn a_folder_is_copied_whole_with_the_bytes_that_were_digested() {
        let dir = folder(&[("a.js", "import './lib/x.js'"), ("lib/x.js", "one")]);
        let loaded = read(&dir).unwrap();
        std::fs::write(dir.path().join("lib/x.js"), "two").unwrap();

        let top = loaded.top().unwrap();

        assert_eq!(
            std::fs::read_to_string(top.join("lib/x.js")).unwrap(),
            "one"
        );
        assert_ne!(read(&dir).unwrap().digest, loaded.digest);
        // One folder above the copy is still in the private folder.
        let private = loaded.copy.get().unwrap().as_ref().unwrap();
        assert!(top.parent().unwrap() != private.folder.path());
        assert!(top.starts_with(private.folder.path()));
    }

    #[test]
    fn a_copy_that_changed_is_not_used() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = folder(&[("a.js", "one")]);
        let loaded = read(&dir).unwrap();
        let file = loaded.top().unwrap().join("a.js");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&file, "two").unwrap();

        assert!(loaded.top().unwrap_err().contains("changed during the run"));
    }

    #[test]
    fn a_link_inside_the_folder_is_followed_and_one_that_leaves_it_is_refused() {
        use std::os::unix::fs::symlink;
        // As a mounted configuration lays its files out.
        let dir = folder(&[("..data-1/a.js", "one")]);
        symlink("..data-1", dir.path().join("..data")).unwrap();
        symlink("..data/a.js", dir.path().join("a.js")).unwrap();
        let loaded = read(&dir).unwrap();
        let paths: Vec<&str> = loaded.tree.files().iter().map(|f| &*f.path).collect();
        assert_eq!(paths, ["..data-1/a.js", "..data/a.js", "a.js"]);

        symlink("/etc/hostname", dir.path().join("b.js")).unwrap();
        assert_eq!(words(&dir), "a link in it leads out of it");
        std::fs::remove_file(dir.path().join("b.js")).unwrap();
        symlink(".", dir.path().join("round")).unwrap();
        assert_eq!(words(&dir), "a link in it leads to a folder above it");
    }

    #[test]
    fn a_folder_over_the_bounds_is_refused_with_the_bounds() {
        let dir = folder(&[("a.js", "one")]);
        let big = std::fs::File::create(dir.path().join("data.bin")).unwrap();
        big.set_len(MAX_BYTES - 3).unwrap();
        assert!(read(&dir).is_ok(), "as much as it may hold");
        big.set_len(MAX_BYTES - 2).unwrap();
        assert!(words(&dir).contains("2000 files or 64 MiB"));
        drop(big);

        std::fs::remove_file(dir.path().join("data.bin")).unwrap();
        for n in 1..MAX_FILES {
            std::fs::write(dir.path().join(n.to_string()), "").unwrap();
        }
        assert!(read(&dir).is_ok(), "as many as it may hold");
        std::fs::write(dir.path().join("one-more"), "").unwrap();
        assert!(words(&dir).contains("2000 files or 64 MiB"));
    }

    #[test]
    fn a_link_or_a_fifo_that_took_the_place_of_a_file_is_not_waited_for() {
        let dir = folder(&[("a.js", "one")]);
        let link = dir.path().join("link.js");
        std::os::unix::fs::symlink("a.js", &link).unwrap();
        assert!(open_plain(&link).is_err());

        let fifo = dir.path().join("fifo.js");
        let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: the path is a valid C string; mkfifo has no other needs.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (done, opened) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(open_plain(&fifo).is_ok()));
        let opened = opened.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(opened, Ok(true), "the open waits for a writer");
    }
}
