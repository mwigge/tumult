//! The folders that may never hold the secrets of a run: folders of the
//! system as a whole, the home folders of users, the temp folder of the
//! system, and the files and folders of Tumult itself. A folder below one
//! of the first three is fine; a folder that holds, lies above or lies in
//! a file or folder of Tumult is not.
//!
//! One function, [`judge_root`], judges a folder entry against the roots it
//! is given: a secret folder with the roots of [`Roots::of_this_service`],
//! a folder of load scripts with those of [`Roots::for_load_folders`].

use std::path::{Component, Path, PathBuf};

/// The folders of the system that may never be listed as a whole.
pub const NEVER_LISTED: [&str; 5] = ["/etc", "/home", "/root", "/var", "/run"];

/// The folders of macOS that may never be listed as a whole, on macOS:
/// `/Users` holds the homes, and `/etc` and `/var` are links into
/// `/private`.
pub const NEVER_LISTED_ON_MACOS: [&str; 4] = ["/Users", "/private", "/System", "/Library"];

/// `folders`, and on macOS those of [`NEVER_LISTED_ON_MACOS`] too.
fn with_those_of_macos(folders: &[&str], is_macos: bool) -> Vec<PathBuf> {
    let more: &[&str] = if is_macos {
        &NEVER_LISTED_ON_MACOS
    } else {
        &[]
    };
    folders.iter().chain(more).map(PathBuf::from).collect()
}

/// The home folders of users: `/root` and each folder of `/home`, and on
/// macOS each folder of `/Users`.
fn homes_of_users(is_macos: bool) -> Vec<PathBuf> {
    let more: &[&str] = if is_macos { &["/Users/*"] } else { &[] };
    ["/root", "/home/*"]
        .iter()
        .chain(more)
        .map(PathBuf::from)
        .collect()
}

/// The folders a folder entry is judged against. A root whose last part
/// ends in `*`, such as `/lib*` or `/home/*`, stands for each folder of its
/// parent whose name starts so.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roots {
    /// Folders that may not be listed as a whole; a folder below one is
    /// fine.
    pub never: Vec<PathBuf>,
    /// Home folders of users (`/home/*` for each of them): never listed as
    /// a whole.
    pub homes: Vec<PathBuf>,
    /// Files and folders of Tumult itself: no listed folder holds one,
    /// lies above one or lies in one, and no file in one is read.
    pub own: Vec<PathBuf>,
}

impl Roots {
    /// The roots of the service that runs this code, with its tool policy
    /// file at `policy`: the folders of the system and its temp folder,
    /// in which each run makes its own folders and its copies of the
    /// plugins; the home folder of the service and `/root`; and as its own
    /// files the folder `.tumult` of its home as the store finds it (the
    /// lake, the policy and the tokens by default), the policy file of the
    /// system, the policy file of the service, each path a setting of
    /// Tumult names (a `TUMULT_`, `TUMULTD_` or `KRONIKA_` variable: the
    /// lake, the stores, the keys, the token files and the folders of the
    /// daemon), and each key or certificate file of the OTLP exporter. A
    /// relative path is taken from the working folder.
    #[must_use]
    pub fn of_this_service(policy: Option<&Path>) -> Self {
        let mut never = with_those_of_macos(&NEVER_LISTED, cfg!(target_os = "macos"));
        never.push(crate::spawn::folder::temp_folder());
        // The home of the service: `HOME` when it is set and not empty,
        // else the home the system gives the user.
        let mut homes = homes_of_users(cfg!(target_os = "macos"));
        homes.extend(dirs_next::home_dir());
        Self {
            never,
            homes,
            own: own_files(policy, &[]),
        }
    }

    /// The roots of a folder of load scripts of the service that runs this
    /// code, with its tool policy file at `policy`: the system folders of
    /// [`super::SYSTEM_FOLDERS`] as a whole, and the files and folders of
    /// Tumult itself as [`Roots::of_this_service`] finds them, but the
    /// workspace of the MCP server, whose k6 scripts are what an operator
    /// lists.
    #[must_use]
    pub fn for_load_folders(policy: Option<&Path>) -> Self {
        Self {
            never: with_those_of_macos(super::SYSTEM_FOLDERS, cfg!(target_os = "macos")),
            homes: Vec::new(),
            own: own_files(policy, &[MCP_WORKSPACE]),
        }
    }

    /// These roots with `folder` as one more file or folder of Tumult.
    #[must_use]
    pub fn with_own(mut self, folder: &Path) -> Self {
        self.own.push(folder.to_path_buf());
        self
    }
}

/// The variable that names the workspace of the MCP server.
const MCP_WORKSPACE: &str = "TUMULT_MCP_WORKSPACE";

/// The files and folders of Tumult itself: the policy file of the system,
/// the folder `.tumult` of the home as the store finds it, the policy file
/// `policy`, each path a setting of Tumult names but the settings `left`,
/// and each key or certificate file of the OTLP exporter.
fn own_files(policy: Option<&Path>, left: &[&str]) -> Vec<PathBuf> {
    let mut own = vec![PathBuf::from(super::file::SYSTEM_POLICY)];
    own.extend(crate::store::default_folder());
    own.extend(policy.map(Path::to_path_buf));
    for (name, value) in std::env::vars_os() {
        let Some(name) = name.to_str() else {
            continue;
        };
        if left.contains(&name) {
            continue;
        }
        let of_tumult = tumult_spawn::environment::TUMULT_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix));
        if of_tumult || tumult_spawn::environment::names_a_file_of_the_exporter(name) {
            own.extend(path_of_a_setting(Path::new(&value)));
        }
    }
    own
}

/// The path the value `value` of a setting names: an absolute path but
/// the root, or a relative one taken from the working folder when it reads
/// as a path (it holds a separator or starts with a dot) or names a file
/// or folder there. A value such as `production` names none.
fn path_of_a_setting(value: &Path) -> Option<PathBuf> {
    if value.is_absolute() {
        return value.parent().is_some().then(|| value.to_path_buf());
    }
    let text = value.to_string_lossy();
    let working = std::env::current_dir().ok()?;
    let reads_as_a_path = text.contains(std::path::is_separator) || text.starts_with('.');
    (!text.is_empty() && (reads_as_a_path || working.join(value).exists()))
        .then(|| working.join(value))
}

/// Why the one judge refuses a folder entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedRoot {
    /// The root folder.
    Root,
    /// A folder in a file system of the kernel or of devices.
    Kernel,
    /// A folder of `never` as a whole.
    System,
    /// A home folder of a user.
    Home,
    /// A folder that holds, lies above or lies in a file or folder of
    /// Tumult.
    Own,
}

/// Why `folder` may never be a folder entry with the roots `roots`, judged
/// as written and as resolved: the root, a folder in a file system of the
/// kernel, a folder of `roots.never` as a whole, a home folder, or a folder
/// that holds, lies above or lies in a file or folder of Tumult.
#[must_use]
pub fn judge_root(folder: &Path, roots: &Roots) -> Option<RefusedRoot> {
    let forms = forms_of(folder);
    if forms
        .iter()
        .any(|form| form.components().all(|part| part == Component::RootDir))
    {
        return Some(RefusedRoot::Root);
    }
    if forms.iter().any(|form| {
        super::file::is_a_kernel_place(form) || super::folder::on_a_pseudo_file_system(form)
    }) {
        return Some(RefusedRoot::Kernel);
    }
    let is = |list: &[PathBuf]| {
        list.iter()
            .any(|root| forms.iter().any(|form| names(root, form)))
    };
    if is(&roots.never) {
        return Some(RefusedRoot::System);
    }
    if is(&roots.homes) {
        return Some(RefusedRoot::Home);
    }
    if roots.own.iter().flat_map(|own| forms_of(own)).any(|own| {
        forms
            .iter()
            .any(|form| own.starts_with(form) || form.starts_with(&own))
    }) {
        return Some(RefusedRoot::Own);
    }
    None
}

/// Whether the root `root` names the folder `form`: the same folder,
/// written or resolved, or a folder of its pattern.
fn names(root: &Path, form: &Path) -> bool {
    let pattern = root
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix('*'));
    let Some(start) = pattern else {
        return forms_of(root).iter().any(|root| root == form);
    };
    form.parent() == root.parent()
        && form
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(start))
}

/// Why `folder` may never be a secret folder: [`judge_root`] with `roots`,
/// in words for a secret folder.
#[must_use]
pub fn refused_root(folder: &Path, roots: &Roots) -> Option<String> {
    let why = match judge_root(folder, roots)? {
        RefusedRoot::Root | RefusedRoot::Kernel => {
            "the folder is the root or a file system of the kernel"
        }
        RefusedRoot::System => {
            "the folder is a folder of the system as a whole; list the folder below it that \
             holds the secrets"
        }
        RefusedRoot::Home => "the folder is the home folder of a user",
        RefusedRoot::Own => {
            "the folder holds, lies above or lies in a file or a folder of Tumult itself"
        }
    };
    Some(why.to_string())
}

/// `path` as written and as resolved: when it is not there yet, its
/// nearest parent that is there, resolved, with the rest of it.
pub(super) fn forms_of(path: &Path) -> Vec<PathBuf> {
    let mut forms = vec![path.to_path_buf()];
    let real = path.ancestors().find_map(|parent| {
        let real = std::fs::canonicalize(parent).ok()?;
        let rest = path.strip_prefix(parent).ok()?;
        Some(real.join(rest))
    });
    if let Some(real) = real {
        if real != path {
            forms.push(real);
        }
    }
    forms
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The roots of a secret folder and of a folder of load scripts.
    fn both(is_macos: bool) -> [Roots; 2] {
        let secrets = Roots {
            never: with_those_of_macos(&NEVER_LISTED, is_macos),
            homes: homes_of_users(is_macos),
            own: Vec::new(),
        };
        let load = Roots {
            never: with_those_of_macos(super::super::SYSTEM_FOLDERS, is_macos),
            ..Roots::default()
        };
        [secrets, load]
    }

    #[test]
    fn on_macos_the_homes_and_the_folders_of_the_system_are_no_folder_of_an_entry() {
        for roots in both(true) {
            for folder in ["/Users", "/private", "/System", "/Library", "/etc", "/home"] {
                let why = judge_root(Path::new(folder), &roots);
                assert_eq!(why, Some(RefusedRoot::System), "{folder}");
            }
            for below in ["/Users/someone/secrets", "/private/etc/tumult/secrets"] {
                assert_eq!(judge_root(Path::new(below), &roots), None, "{below}");
            }
        }
        for roots in both(false) {
            assert_eq!(judge_root(Path::new("/Library"), &roots), None);
        }
    }

    #[test]
    fn the_root_is_no_folder_of_an_entry() {
        for roots in both(false) {
            let why = judge_root(Path::new("/"), &roots);
            assert_eq!(why, Some(RefusedRoot::Root));
            assert_eq!(judge_root(Path::new("/opt/secrets"), &roots), None);
        }
    }

    #[test]
    fn a_home_folder_of_macos_is_no_secret_folder() {
        let [on_macos, _] = both(true);
        let home = Path::new("/Users/someone");
        assert_eq!(judge_root(home, &on_macos), Some(RefusedRoot::Home));
        let [elsewhere, _] = both(false);
        assert_eq!(judge_root(home, &elsewhere), None);
        let home = Path::new("/home/someone");
        assert_eq!(judge_root(home, &elsewhere), Some(RefusedRoot::Home));
    }

    #[test]
    fn the_roots_of_this_service_are_those_of_its_system() {
        let is_macos = cfg!(target_os = "macos");
        let users = PathBuf::from("/Users");
        let secrets = Roots::of_this_service(None);
        assert_eq!(secrets.never.contains(&users), is_macos);
        assert_eq!(secrets.homes.contains(&users.join("*")), is_macos);
        assert_eq!(
            Roots::for_load_folders(None).never.contains(&users),
            is_macos
        );
    }
}
