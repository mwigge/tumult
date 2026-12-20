//! The folders that may never hold the secrets of a run: folders of the
//! system as a whole, the home folders of users, the temp folder of the
//! system, and the files and folders of Tumult itself. A folder below one
//! of the first three is fine; a folder that holds, lies above or lies in
//! a file or folder of Tumult is not.
//!
//! One function judges a folder against the roots it is given, so a rule
//! for another kind of folder can give its own roots.

use std::path::{Path, PathBuf};

/// The folders of the system that may never be listed as a whole.
pub const NEVER_LISTED: [&str; 5] = ["/etc", "/home", "/root", "/var", "/run"];

/// The folders a secret folder is judged against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roots {
    /// Folders that may not be listed as a whole; a folder below one is
    /// fine.
    pub never: Vec<PathBuf>,
    /// Home folders of users: never listed as a whole.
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
    /// files the folder `.tumult` of its home (the lake, the policy and
    /// the tokens by default), the policy file of the system, the policy
    /// file of the service, and each
    /// absolute path a setting of Tumult names (a `TUMULT_`, `TUMULTD_` or
    /// `KRONIKA_` variable: the lake, the stores, the keys, the token files
    /// and the folders of the daemon).
    #[must_use]
    pub fn of_this_service(policy: Option<&Path>) -> Self {
        let mut never: Vec<PathBuf> = NEVER_LISTED.iter().map(PathBuf::from).collect();
        never.push(std::env::temp_dir());
        let home = std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from);
        let mut homes = vec![PathBuf::from("/root")];
        homes.extend(home.clone());
        let mut own = vec![PathBuf::from(super::file::SYSTEM_POLICY)];
        own.extend(home.map(|home| home.join(".tumult")));
        own.extend(policy.map(Path::to_path_buf));
        for (name, value) in std::env::vars_os() {
            let Some(name) = name.to_str() else {
                continue;
            };
            let of_tumult = tumult_spawn::environment::TUMULT_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix));
            let path = PathBuf::from(value);
            if of_tumult && path.is_absolute() && path.parent().is_some() {
                own.push(path);
            }
        }
        Self { never, homes, own }
    }
}

/// Why `folder` may never be a secret folder, judged as written and as
/// resolved: the root or a file system of the kernel, a folder of
/// `roots.never` as a whole, a home folder, or a folder that holds, lies
/// above or lies in a file or folder of Tumult.
#[must_use]
pub fn refused_root(folder: &Path, roots: &Roots) -> Option<String> {
    let forms = forms_of(folder);
    let is = |list: &[PathBuf]| {
        list.iter()
            .flat_map(|root| forms_of(root))
            .any(|root| forms.contains(&root))
    };
    if forms
        .iter()
        .any(|form| super::file::is_a_kernel_place(form))
    {
        return Some("the folder is the root or a file system of the kernel".into());
    }
    if is(&roots.never) {
        return Some(
            "the folder is a folder of the system as a whole; list the folder below it that \
             holds the secrets"
                .into(),
        );
    }
    if is(&roots.homes)
        || forms
            .iter()
            .any(|form| form.parent() == Some(Path::new("/home")))
    {
        return Some("the folder is the home folder of a user".into());
    }
    if roots.own.iter().flat_map(|own| forms_of(own)).any(|own| {
        forms
            .iter()
            .any(|form| own.starts_with(form) || form.starts_with(&own))
    }) {
        return Some(
            "the folder holds, lies above or lies in a file or a folder of Tumult itself".into(),
        );
    }
    None
}

/// `path` as written and, when it is there, as resolved.
fn forms_of(path: &Path) -> Vec<PathBuf> {
    let mut forms = vec![path.to_path_buf()];
    if let Ok(real) = std::fs::canonicalize(path) {
        if real != path {
            forms.push(real);
        }
    }
    forms
}
