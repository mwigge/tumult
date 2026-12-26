//! Where a service writes a file at a path its caller chose. A folder the
//! tool policy lists gives each file in it a use: a load script is code,
//! a secret folder feeds a run, a plugin folder and a folder of the `PATH`
//! of the steps hold programs. No caller may make or change a file there,
//! nor in a folder of a run or a file or folder of Tumult itself.

use std::path::{Component, Path, PathBuf};

use super::roots::{forms_of, Roots};
use super::ToolPolicy;

/// What a caller is told when the service does not write at a path. It
/// names no folder of the host.
pub const WRITE_RULE: &str = "the service does not write in a folder the tool policy lists \
     (load scripts, secret folders, plugin folders, the PATH of the steps), in a folder of a \
     run, or in a file or folder of Tumult itself; choose another path";

/// What a service writes at a path a caller chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// One file at the path, new or in place of the one that is there.
    File,
    /// Files in the folder at the path.
    FilesIn,
}

/// The start of the name of each folder a run makes in the temp folder of
/// the system: its own folder, the private copy of its plugins and the
/// summary of k6.
const FOLDERS_OF_A_RUN: [&str; 2] = ["tumult-run-", "tumult-k6-summary-"];

impl ToolPolicy {
    /// Whether the service may write at `path`, a full path a caller chose.
    /// It may not when the path, as written or with every link followed,
    /// lies in or is a folder the policy lists (`load_scripts`,
    /// `secret_sources`, `allow_plugins`, `step_path`), the folder of the
    /// policy file, a folder of a run, or a file or folder of Tumult itself (see
    /// [`super::Roots::for_load_folders`]). A [`Written::File`] may not lie
    /// above one either. A path with a `..` is refused, and so is a form of
    /// it with a `.` or `..` in the part that is not there yet. A part that
    /// is not there yet meets a kept folder in any case, as it would on a
    /// file system that ignores case.
    #[must_use]
    pub fn may_write(&self, path: &Path, written: Written) -> bool {
        if path.components().any(|part| part == Component::ParentDir) {
            return false;
        }
        let forms = forms_with_link(path);
        if forms.iter().any(|form| steps_where_nothing_is(form)) {
            return false;
        }
        let kept = self
            .kept_from_writes()
            .iter()
            .flat_map(|kept| forms_of(kept))
            .any(|kept| {
                forms
                    .iter()
                    .any(|form| meets(form, &there(form), &kept, written))
            });
        !kept && !forms.iter().any(|form| in_a_folder_of_a_run(form))
    }

    /// The folders and files the service never writes in at the request
    /// of a caller.
    fn kept_from_writes(&self) -> Vec<PathBuf> {
        let file = &self.file;
        let mut kept = file.load_scripts.clone();
        kept.extend(file.secret_sources.iter().map(PathBuf::from));
        kept.extend(file.allow_plugins.iter().map(|entry| entry.folder.clone()));
        kept.extend(file.step_path.iter().map(PathBuf::from));
        kept.extend(Roots::for_load_folders(self.path()).own);
        kept.extend(self.path().and_then(Path::parent).map(Path::to_path_buf));
        kept
    }
}

/// Whether `form` lies in `kept`, or for a [`Written::File`] is or lies
/// above it. `there` is the part of `form` that is there now, with the case
/// the file system keeps: a part after it compares without case.
pub(super) fn meets(form: &Path, there: &Path, kept: &Path, written: Written) -> bool {
    let exact = there.components().count();
    let form: Vec<Component> = form.components().collect();
    let kept: Vec<Component> = kept.components().collect();
    let same = |(at, (one, other)): (usize, (&Component, &Component))| {
        if at < exact {
            return one == other;
        }
        fold(one) == fold(other)
    };
    form.iter().zip(kept.iter()).enumerate().all(same)
        && (form.len() >= kept.len() || written == Written::File)
}

/// A part of a path without case.
fn fold(part: &Component) -> String {
    part.as_os_str().to_string_lossy().to_lowercase()
}

/// The longest part of `form` that is there now.
fn there(form: &Path) -> PathBuf {
    form.ancestors()
        .find(|part| part.symlink_metadata().is_ok())
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

/// Whether the part of `form` that is not there yet holds a `.` or `..`.
fn steps_where_nothing_is(form: &Path) -> bool {
    let Ok(rest) = form.strip_prefix(there(form)) else {
        return false;
    };
    rest.components()
        .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
}

/// `path` as written and with every link followed, and when it is a link
/// itself, the path it leads to.
fn forms_with_link(path: &Path) -> Vec<PathBuf> {
    let mut forms = forms_of(path);
    if let Ok(target) = std::fs::read_link(path) {
        let target = path
            .parent()
            .map_or(target.clone(), |parent| parent.join(&target));
        forms.extend(forms_of(&target));
    }
    forms
}

/// Whether `form` lies in a folder a run makes in the temp folder of the
/// system.
fn in_a_folder_of_a_run(form: &Path) -> bool {
    let temp = forms_of(&crate::spawn::folder::temp_folder());
    form.ancestors().any(|folder| {
        let of_temp = folder
            .parent()
            .is_some_and(|parent| temp.iter().any(|temp| temp == parent));
        let named = folder
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| FOLDERS_OF_A_RUN.iter().any(|start| name.starts_with(start)));
        of_temp && named
    })
}
