//! What a service reads of its own host for a run: the variables listed
//! under `env_names` and the secret files in a folder listed under
//! `secret_sources`. By default it reads none. A CLI reads the environment
//! and the files of its user and does not ask here.

use std::path::{Component, Path};

use super::file::{is_a_kernel_place, same_file, writable_by_others};
use super::ToolPolicy;

/// The largest secret file a service reads, in bytes.
pub const SECRET_FILE_CAP: u64 = 64 * 1024;

/// How an admin lists a variable a service may read.
pub const HOW_TO_ALLOW_ENV: &str = "An admin lists a variable with: tumult tools allow-env <NAME>";

/// How an admin lists a folder of secret files a service may read.
pub const HOW_TO_ALLOW_SECRET_FOLDER: &str =
    "An admin lists a folder of secret files with: tumult tools allow-secret-folder <folder>";

/// Why a service does not read a value of its host. The words name no
/// value and no fact of the host beyond the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceRule {
    /// The variable is not listed under `env_names`.
    VariableNotListed,
    /// Tumult or one of its services reads the variable for its own token,
    /// key, database or policy: it is never read for a run.
    ServiceVariable,
    /// The path is not in a folder listed under `secret_sources`.
    FileNotInFolder,
    /// The file is in a listed folder, but may not be read: a link out of
    /// the folder, not a regular file, too large, or one that the group or
    /// others may write. The log of the service says which.
    FileNotReadable,
}

impl std::fmt::Display for SourceRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::VariableNotListed => {
                "this server reads a variable only if its tool policy lists it under env_names"
            }
            Self::ServiceVariable => {
                "this server never gives a run a variable that Tumult uses for its own tokens, \
                 keys, databases or policy"
            }
            Self::FileNotInFolder => {
                "this server reads a secret file only from a folder its tool policy lists under \
                 secret_sources"
            }
            Self::FileNotReadable => {
                "the file can not be read from a secret folder of this server; the log of the \
                 service says why"
            }
        })
    }
}

impl ToolPolicy {
    /// Whether a service reads the variable `name` for a run.
    ///
    /// # Errors
    ///
    /// The rule that keeps it from the run.
    pub fn reads_variable(&self, name: &str) -> Result<(), SourceRule> {
        if tumult_spawn::environment::a_run_never_reads(name) {
            return Err(SourceRule::ServiceVariable);
        }
        if !self.file.env_names.iter().any(|listed| listed == name) {
            return Err(SourceRule::VariableNotListed);
        }
        Ok(())
    }

    /// The text of the secret file at `path`, for a service: a regular
    /// file whose real path lies in a folder of `secret_sources`, that the
    /// group and others may not write, owned by root or the user of the
    /// service, of at most [`SECRET_FILE_CAP`] bytes.
    ///
    /// A path that is not in a listed folder is refused before anything of
    /// the host is looked at. The reason a file in a listed folder can not
    /// be read goes to the log of the service only.
    ///
    /// # Errors
    ///
    /// The rule that keeps the file from the run.
    pub fn read_secret_file(&self, path: &Path) -> Result<String, SourceRule> {
        let folders: Vec<&Path> = self
            .file
            .secret_sources
            .iter()
            .map(Path::new)
            .filter(|folder| inside(path, folder))
            .collect();
        if folders.is_empty() {
            return Err(SourceRule::FileNotInFolder);
        }
        read_in(path, &folders).map_err(|reason| {
            tracing::warn!(
                name: "tool_policy.secret_file_not_read",
                target: super::SERVICE_ONLY,
                { file.path = %path.display(), reason = %reason },
                "a secret file in a secret folder was not read"
            );
            SourceRule::FileNotReadable
        })
    }
}

/// Whether the written `path` lies in `folder`, read as written: both
/// absolute, no `..` in the path, and the path below the folder.
fn inside(path: &Path, folder: &Path) -> bool {
    path.is_absolute()
        && folder.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && path.starts_with(folder)
        && path != folder
}

/// The text of the file at `path`, which as written lies in one of
/// `folders`, under the rules of [`ToolPolicy::read_secret_file`].
///
/// The path is resolved once; the file is opened at the resolved path
/// without following a link, and the checks read the open file. Its
/// folders are judged before the open and again after it, and the file at
/// the resolved path must still be the open file.
fn read_in(path: &Path, folders: &[&Path]) -> Result<String, String> {
    use std::io::Read as _;
    let real = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
    let folder = folders
        .iter()
        .filter_map(|folder| std::fs::canonicalize(folder).ok())
        .find(|folder| real.starts_with(folder) && &real != folder)
        .ok_or("its real path is not in the secret folder")?;
    if let Some(reason) = refused_folder(&folder) {
        return Err(reason);
    }
    guard_the_way(&real)?;
    if !std::fs::metadata(&real)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("it is not a regular file".into());
    }
    let file = open_no_follow(&real).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("it is not a regular file".into());
    }
    if writable_by_others(&metadata) {
        return Err("the group or others may write it".into());
    }
    if !owned_by_root_or_reader(&metadata) {
        return Err("it is owned by another user than root or the user of the service".into());
    }
    if has_more_than_one_name(&metadata) {
        return Err("it has more than one name: a hard link can lead to it from elsewhere".into());
    }
    guard_the_way(&real)?;
    let now = std::fs::metadata(&real).map_err(|error| error.to_string())?;
    if !same_file(&metadata, &now) {
        return Err("the file changed while it was read".into());
    }
    let mut bytes = Vec::new();
    file.take(SECRET_FILE_CAP + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > SECRET_FILE_CAP {
        return Err(format!("it is larger than {SECRET_FILE_CAP} bytes"));
    }
    String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())
}

/// Why `folder` may not be a secret folder, as written when an admin
/// lists it: it is not there or not a folder, it is the root or a file
/// system of the kernel, or a folder on the way to it belongs to another
/// user than root or the user of the service, or another user may write
/// it. The same guard as the folders of the policy file.
#[must_use]
pub fn secret_folder_refusal(folder: &Path) -> Option<String> {
    let real = match std::fs::canonicalize(folder) {
        Ok(real) => real,
        Err(error) => return Some(error.to_string()),
    };
    match std::fs::metadata(&real) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Some("it is not a folder".into()),
        Err(error) => return Some(error.to_string()),
    }
    if let Some(reason) = refused_folder(&real) {
        return Some(reason);
    }
    guard_the_way(&real.join("file")).err()
}

/// Why the real `folder` may not hold secret files: it is the root or in a
/// file system of the kernel.
fn refused_folder(folder: &Path) -> Option<String> {
    if is_a_kernel_place(folder) || in_a_kernel_file_system(folder) {
        return Some("the folder is the root or a file system of the kernel".into());
    }
    None
}

/// Judge each folder on the way to the real path `real`: it belongs to
/// root or the user of the service, and no other user may write it.
fn guard_the_way(real: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use super::PolicyError;
        super::file::guard_folders(
            real,
            super::file::reader_uid(),
            super::file::Missing::Refuse,
        )
        .map_err(|error| match error {
            PolicyError::FolderWritableByOthers { path } => format!(
                "the folder {} on the way to it may be written by others than its owner",
                path.display()
            ),
            PolicyError::FolderNotOwned { path } => format!(
                "the folder {} on the way to it is owned by another user than root or the \
                     user of the service",
                path.display()
            ),
            other => other.to_string(),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = real;
        Ok(())
    }
}

/// Open the file at the real path `real` to read: a link there is not
/// followed, and the open does not wait on a FIFO nor take a terminal.
fn open_no_follow(real: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY,
    );
    options.open(real)
}

/// Whether the file of `metadata` has more than one name.
fn has_more_than_one_name(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.nlink() > 1
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

/// The types of the file systems of the kernel on Linux, as `statfs` gives
/// them: proc, sysfs, devpts, cgroup, cgroup2, debugfs, securityfs,
/// tracefs, bpf, configfs, efivarfs, pstore and mqueue.
#[cfg(target_os = "linux")]
const KERNEL_FILE_SYSTEMS: [i64; 13] = [
    0x9fa0,
    0x6265_6572,
    0x1cd1,
    0x0027_e0eb,
    0x6367_7270,
    0x6462_6720,
    0x7363_6673,
    0x7472_6163,
    0xcafe_4a11,
    0x6265_6570,
    0xde5e_81e4,
    0x6165_676c,
    0x1980_0202,
];

/// Whether `folder` lies in a file system of the kernel, by the type the
/// platform gives. Where it gives none, [`is_a_kernel_place`] decides.
#[cfg(target_os = "linux")]
fn in_a_kernel_file_system(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: statfs is plain old data; zero is a valid value of it.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path is a valid C string and `stat` a valid out pointer.
    if unsafe { libc::statfs(path.as_ptr(), &raw mut stat) } != 0 {
        return true;
    }
    #[allow(
        clippy::useless_conversion,
        reason = "the type of f_type differs by target"
    )]
    let kind = i64::from(stat.f_type);
    KERNEL_FILE_SYSTEMS.contains(&kind)
}

/// Whether `folder` lies in a file system of the kernel: the platform gives
/// no type, so [`is_a_kernel_place`] decides alone.
#[cfg(not(target_os = "linux"))]
fn in_a_kernel_file_system(_folder: &Path) -> bool {
    false
}

/// Whether root or the user of this process owns the file of `metadata`.
fn owned_by_root_or_reader(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        super::file::owner_may_hold(metadata.uid(), super::file::reader_uid())
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn a_secret_folder_is_a_folder_of_its_own_away_from_the_kernel() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("secrets");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        let file = folder.join("token");
        std::fs::write(&file, "x").unwrap();

        assert_eq!(super::secret_folder_refusal(&folder), None);
        assert_eq!(
            super::secret_folder_refusal(&file).as_deref(),
            Some("it is not a folder")
        );
        assert!(super::secret_folder_refusal(&folder.join("missing")).is_some());
        assert_eq!(
            super::secret_folder_refusal(std::path::Path::new("/proc")).as_deref(),
            Some("the folder is the root or a file system of the kernel")
        );
        assert_eq!(
            super::secret_folder_refusal(std::path::Path::new("/")).as_deref(),
            Some("the folder is the root or a file system of the kernel")
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o777)).unwrap();
        let open = super::secret_folder_refusal(&folder).unwrap();
        assert!(open.contains("may be written by others"), "{open}");
    }

    #[test]
    fn a_secret_file_is_opened_without_following_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "text").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();

        assert!(super::open_no_follow(&file).is_ok());
        let refused = super::open_no_follow(&link).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(libc::ELOOP));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_type_of_a_file_system_tells_one_of_the_kernel() {
        let dir = tempfile::tempdir().unwrap();

        assert!(super::in_a_kernel_file_system(std::path::Path::new(
            "/proc/self"
        )));
        assert!(super::in_a_kernel_file_system(std::path::Path::new("/sys")));
        assert!(!super::in_a_kernel_file_system(dir.path()));
        assert!(super::in_a_kernel_file_system(&dir.path().join("missing")));
    }

    #[test]
    fn a_secret_file_is_opened_without_waiting_on_a_fifo() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("fifo");
        let path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: `path` is a valid C string that lives for the call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);

        assert!(super::open_no_follow(&fifo).is_ok());
    }
}
