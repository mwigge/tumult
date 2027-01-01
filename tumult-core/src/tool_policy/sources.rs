//! What a service reads of its own host for a run: the variables listed
//! under `env_names` and the secret files in a folder listed under
//! `secret_sources`. By default it reads none. A CLI reads the environment
//! and the files of its user and does not ask here.

use std::path::{Component, Path, PathBuf};

use super::file::{same_file, writable_by_others};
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
                "the file cannot be read from a secret folder of this server; the log of the \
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
        if !self
            .file
            .env_names
            .iter()
            .any(|listed| same_variable(listed, name))
        {
            return Err(SourceRule::VariableNotListed);
        }
        Ok(())
    }

    /// Whether the secret file at `path` is in a folder of `secret_sources`.
    /// The file is not looked at, so this does not say whether it is there.
    ///
    /// # Errors
    ///
    /// The rule that keeps the file from the run.
    pub fn lists_secret_file(&self, path: &Path) -> Result<(), SourceRule> {
        self.secret_folder_of(path).map(|_| ())
    }

    /// The listed folder that holds `path`, and the rest of the path.
    fn secret_folder_of(&self, path: &Path) -> Result<(PathBuf, PathBuf), SourceRule> {
        let folders: Vec<&Path> = self.file.secret_sources.iter().map(Path::new).collect();
        listed_folder_of(path, &folders).ok_or(SourceRule::FileNotInFolder)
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
        let (folder, rest) = self.secret_folder_of(path)?;
        let roots = self.own.iter().fold(
            super::roots::Roots::of_this_service(self.path()),
            |roots, own| roots.with_own(own),
        );
        read_below(&folder, &rest, reader(), &roots).map_err(|reason| {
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

/// Whether `listed` and `name` name one variable: in any case on Windows,
/// which reads the name of a variable in any case; as written elsewhere.
fn same_variable(listed: &str, name: &str) -> bool {
    if cfg!(windows) {
        listed.eq_ignore_ascii_case(name)
    } else {
        listed == name
    }
}

/// The user that reads the secret files: the user of this process.
fn reader() -> u32 {
    #[cfg(unix)]
    {
        super::file::reader_uid()
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// The listed folder that holds the written `path`, resolved, and the rest
/// of the path below it. `path` is absolute and climbs nowhere. A folder
/// holds it when the folder, as written or as resolved, is the start of
/// the path as written or of the path with that start resolved: an entry
/// `/run/secrets/app` holds `/var/run/secrets/app/token` when `/var/run`
/// leads to `/run`. Only the start is resolved; the rest is walked by
/// [`read_below`], which judges each name on its way.
fn listed_folder_of(path: &Path, folders: &[&Path]) -> Option<(PathBuf, PathBuf)> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return None;
    }
    for folder in folders.iter().filter(|folder| folder.is_absolute()) {
        let Ok(real) = std::fs::canonicalize(folder) else {
            continue;
        };
        for start in path.ancestors().skip(1) {
            let same =
                start == real || std::fs::canonicalize(start).is_ok_and(|start| start == real);
            if same {
                let rest = path.strip_prefix(start).ok()?.to_path_buf();
                return Some((real, rest));
            }
        }
    }
    None
}

/// Why one read of a secret file gave no text.
#[derive(Debug, PartialEq, Eq)]
enum Unread {
    /// A name on the way or the file went away or was replaced: a rotated
    /// secret does that, and a read again finds the new one.
    Moved(String),
    /// A rule refuses it.
    Refused(String),
}

impl From<std::io::Error> for Unread {
    /// The kinds that a name gives while another one takes its place: it is
    /// gone, or it is no link any more when its target is read. macOS says
    /// the second of a link that a link replaces, too.
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind::{InvalidInput, NotFound};
        if matches!(error.kind(), NotFound | InvalidInput) {
            return Self::Moved(error.to_string());
        }
        Self::Refused(error.to_string())
    }
}

impl From<String> for Unread {
    fn from(reason: String) -> Self {
        Self::Refused(reason)
    }
}

/// What `read` gives, read again while the secret moves, at most
/// [`READS`](super::file::READS) times.
fn read_until_it_stands(
    mut read: impl FnMut() -> Result<String, Unread>,
) -> Result<String, String> {
    let mut moved = String::new();
    for _ in 0..super::file::READS {
        match read() {
            Ok(text) => return Ok(text),
            Err(Unread::Refused(reason)) => return Err(reason),
            Err(Unread::Moved(reason)) => moved = reason,
        }
    }
    Err(moved)
}

/// The text of the file `rest` below the listed folder `folder`, read again
/// while it is replaced, with every check: see [`read_once`].
fn read_below(
    folder: &Path,
    rest: &Path,
    reader: u32,
    roots: &super::roots::Roots,
) -> Result<String, String> {
    read_until_it_stands(|| read_once(folder, rest, reader, roots))
}

/// One read of the file `rest` below the listed folder `folder` (its real
/// path), for the user `reader`, under the rules of
/// [`ToolPolicy::read_secret_file`].
///
/// The listed folder is judged by [`guard_listed`], the rule an admin
/// lists it by, and the path below it by [`resolve_below`], name by name.
/// A listed folder neither holds nor lies in a file of Tumult, and a link
/// leads nowhere outside it, so no file of Tumult is read.
/// The file is opened at its real path without following a link, checked
/// on the open file, and the walk is done again after the open: it must
/// end at the open file.
fn read_once(
    folder: &Path,
    rest: &Path,
    reader: u32,
    roots: &super::roots::Roots,
) -> Result<String, Unread> {
    read_at(
        || {
            guard_listed(folder, reader, roots)?;
            resolve_below(folder, rest, reader)
        },
        reader,
        |_| Ok(()),
    )
}

/// The text of the file that `resolve` finds, for the user `reader`, when
/// `judge` takes the open file: see [`read_once`].
fn read_at(
    resolve: impl Fn() -> Result<PathBuf, Unread>,
    reader: u32,
    judge: impl Fn(&std::fs::Metadata) -> Result<(), String>,
) -> Result<String, Unread> {
    use std::io::Read as _;
    let real = resolve()?;
    let file = open_no_follow(&real)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Unread::Refused("it is not a regular file".into()));
    }
    if writable_by_others(&metadata) {
        return Err(Unread::Refused("the group or others may write it".into()));
    }
    if !owned_by(&metadata, reader) {
        return Err(Unread::Refused(
            "it is owned by another user than root or the user of the service".into(),
        ));
    }
    if has_more_than_one_name(&metadata) {
        return Err(Unread::Refused(
            "it has more than one name: a hard link can lead to it from elsewhere".into(),
        ));
    }
    judge(&metadata)?;
    let again = resolve()?;
    let now = std::fs::metadata(&again)?;
    if !same_file(&metadata, &now) {
        return Err(Unread::Moved("the file changed while it was read".into()));
    }
    let mut bytes = Vec::new();
    file.take(SECRET_FILE_CAP + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > SECRET_FILE_CAP {
        return Err(format!("it is larger than {SECRET_FILE_CAP} bytes").into());
    }
    String::from_utf8(bytes).map_err(|_| Unread::Refused("it is not UTF-8 text".into()))
}

/// The text of the key file at `path`, for the user that runs this code:
/// the file in which an operator keeps the key to another tool. It is no
/// secret of a run, so it needs no folder of `secret_sources`, and should
/// not lie in one: a run may read the files there.
///
/// The path is walked from the root, name by name, as the path below a
/// secret folder is. The file is a regular one of root or this user, of at
/// most [`SECRET_FILE_CAP`] bytes, that nobody else may write. Everyone
/// else may not read it; its group may when root owns it, as a secret that
/// Kubernetes mounts for a service.
///
/// # Errors
///
/// The reason, with no word of the text of the file.
pub fn read_key_file(path: &Path) -> Result<String, String> {
    if !path.is_absolute() {
        return Err("it is not an absolute path".into());
    }
    let start = path.ancestors().last().unwrap_or(path);
    let rest = path.strip_prefix(start).unwrap_or(path);
    let root = std::fs::canonicalize(start).map_err(|error| error.to_string())?;
    read_until_it_stands(|| {
        read_at(
            || resolve_below(&root, rest, reader()),
            reader(),
            not_open_to_others,
        )
    })
}

/// Refuse a key file that others may read.
fn not_open_to_others(metadata: &std::fs::Metadata) -> Result<(), String> {
    if open_to_others(metadata) {
        return Err("others than its owner may read it".into());
    }
    Ok(())
}

/// Whether the file of `metadata` is open to others.
fn open_to_others(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        mode_is_open(metadata.mode(), metadata.uid())
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

/// Whether a file with the mode `mode` of the user `owner` is open to
/// others: everyone has a right to it, or its group has and root does not
/// own it.
#[cfg_attr(not(unix), allow(dead_code))]
fn mode_is_open(mode: u32, owner: u32) -> bool {
    mode & 0o007 != 0 || (mode & 0o070 != 0 && owner != 0)
}

/// Judge the listed folder at its real path `real`, for the user
/// `reader`: when an admin lists it and at each read alike.
///
/// It may not be a folder of [`super::roots::refused_root`]. Root or
/// `reader` owns it and each folder above it, and no other user may write
/// a folder above it. The listed folder itself may be one that others may
/// write only when it is sticky, as the mount folder of a Kubernetes
/// secret volume is: in a sticky folder another user may add a name but
/// can not remove or rename a name they do not own, so a name there is
/// safe to follow when root or `reader` owns it, which [`resolve_below`]
/// asks of every name it follows.
fn guard_listed(real: &Path, reader: u32, roots: &super::roots::Roots) -> Result<(), String> {
    if let Some(reason) = super::roots::refused_root(real, roots) {
        return Err(reason);
    }
    if in_a_kernel_file_system(real) {
        return Err("the folder is the root or a file system of the kernel".into());
    }
    let metadata = std::fs::metadata(real).map_err(|error| error.to_string())?;
    if !metadata.is_dir() {
        return Err("it is not a folder".into());
    }
    #[cfg(not(unix))]
    let _ = (metadata, reader);
    #[cfg(unix)]
    {
        use super::PolicyError;
        judge_folder(real, &metadata, reader)?;
        super::file::guard_folders(real, reader, super::file::Missing::Refuse).map_err(
            |error| match error {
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
            },
        )?;
    }
    Ok(())
}

/// Judge the folder `folder` of `metadata` on the way to a secret: root or
/// `reader` owns it, and others may write it only when it is sticky.
#[cfg(unix)]
fn judge_folder(folder: &Path, metadata: &std::fs::Metadata, reader: u32) -> Result<(), String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if !super::file::owner_may_hold(metadata.uid(), reader) {
        return Err(format!(
            "the folder {} on the way to it is owned by another user than root or the user of \
             the service",
            folder.display()
        ));
    }
    let mode = metadata.permissions().mode();
    if mode & 0o022 != 0 && mode & 0o1000 == 0 {
        return Err(format!(
            "the folder {} on the way to it may be written by others than its owner",
            folder.display()
        ));
    }
    Ok(())
}

/// The real path of `rest` below the listed folder `folder`, walked one
/// name at a time, so that no name another user placed is followed.
///
/// Why each step is safe: a folder others may write lets them add, remove
/// or rename names in it, unless it is sticky; in a sticky folder they may
/// still add a name, but not remove or rename one they do not own. So each
/// folder passed must be owned by root or `reader` and be sticky when
/// others may write it ([`judge_folder`]), and each name followed in it, a
/// folder or a link, must be owned by root or `reader`: such a name can not
/// be swapped by another user. A link is followed only to a place inside
/// the listed folder. The folder that holds the file itself may not be one
/// that others may write at all: they could add a second name there.
fn resolve_below(folder: &Path, rest: &Path, reader: u32) -> Result<PathBuf, Unread> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let out = || {
            Unread::Refused("a link on the way to it leads out of the secret folder".to_string())
        };
        let mut at = folder.to_path_buf();
        let mut names: std::collections::VecDeque<std::ffi::OsString> =
            rest.iter().map(std::ffi::OsStr::to_os_string).collect();
        let mut links = 0;
        while let Some(name) = names.pop_front() {
            if name == ".." {
                if at == folder {
                    return Err(out());
                }
                at.pop();
                continue;
            }
            let here = std::fs::metadata(&at)?;
            judge_folder(&at, &here, reader)?;
            let next = at.join(&name);
            let entry = std::fs::symlink_metadata(&next)?;
            if !super::file::owner_may_hold(entry.uid(), reader) {
                return Err(Unread::Refused(format!(
                    "{} on the way to it is owned by another user than root or the user of the \
                     service",
                    next.display()
                )));
            }
            if !entry.file_type().is_symlink() {
                at = next;
                continue;
            }
            links += 1;
            if links > 40 {
                return Err(Unread::Refused(
                    "it is reached through too many links".into(),
                ));
            }
            let target = std::fs::read_link(&next)?;
            let below = if target.is_absolute() {
                target
                    .strip_prefix(folder)
                    .map_err(|_| out())?
                    .to_path_buf()
            } else {
                at.strip_prefix(folder).map_err(|_| out())?.join(target)
            };
            at = folder.to_path_buf();
            for (place, name) in below.iter().enumerate() {
                names.insert(place, name.to_os_string());
            }
        }
        let holder = at.parent().ok_or_else(out)?;
        let mode =
            std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(holder)?.permissions());
        if !super::file::folder_mode_may_hold(mode, true) {
            return Err(Unread::Refused(format!(
                "the folder {} that holds it may be written by others than its owner",
                holder.display()
            )));
        }
        Ok(at)
    }
    #[cfg(not(unix))]
    {
        let _ = reader;
        let real = std::fs::canonicalize(folder.join(rest))?;
        if real.starts_with(folder) {
            Ok(real)
        } else {
            Err(Unread::Refused(
                "a link on the way to it leads out of the secret folder".into(),
            ))
        }
    }
}

/// Why `folder` may not be a secret folder, as written when an admin
/// lists it with the tool policy file at `policy`: by the same rule as
/// each read. It is not there or not a folder; it is the
/// root, a file system of the kernel, a folder of the system as a whole, a
/// home folder or a folder that holds, lies above or lies in a file of
/// Tumult; or a folder on the way to it belongs to another user than root
/// or the user of the service, or another user may write it.
#[must_use]
pub fn secret_folder_refusal(folder: &Path, policy: Option<&Path>) -> Option<String> {
    secret_folder_refusal_as(
        folder,
        reader(),
        &super::roots::Roots::of_this_service(policy),
    )
}

/// [`secret_folder_refusal`], for the user `reader` and the roots `roots`.
fn secret_folder_refusal_as(
    folder: &Path,
    reader: u32,
    roots: &super::roots::Roots,
) -> Option<String> {
    if let Some(reason) = super::roots::refused_root(folder, roots) {
        return Some(reason);
    }
    let real = match std::fs::canonicalize(folder) {
        Ok(real) => real,
        Err(error) => return Some(error.to_string()),
    };
    guard_listed(&real, reader, roots).err()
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

/// Whether `folder` lies in a file system of the kernel, by the kind the
/// platform gives ([`super::folder::file_system_of_the_kernel`], the one
/// list of them). A folder whose kind Linux can not give counts as one.
/// Where the platform gives no kind, the place of the folder decides.
fn in_a_kernel_file_system(folder: &Path) -> bool {
    super::folder::file_system_of_the_kernel(folder).unwrap_or(cfg!(target_os = "linux"))
}

/// Whether root or `reader` owns the file of `metadata`.
fn owned_by(metadata: &std::fs::Metadata, reader: u32) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        super::file::owner_may_hold(metadata.uid(), reader)
    }
    #[cfg(not(unix))]
    {
        let _ = (metadata, reader);
        true
    }
}

/// The text of the secret file at `path` in one of `folders`, for the user
/// `reader` and the roots `roots`.
#[cfg(test)]
fn read_in(
    path: &Path,
    folders: &[&Path],
    reader: u32,
    roots: &super::roots::Roots,
) -> Result<String, String> {
    let (folder, rest) =
        listed_folder_of(path, folders).ok_or("it is not in a listed folder".to_string())?;
    read_below(&folder, &rest, reader, roots)
}

#[cfg(all(test, unix))]
mod folder_tests;
#[cfg(all(test, unix))]
mod key_file_tests;

#[cfg(test)]
mod every_platform_tests {
    #[test]
    fn a_listed_entry_that_is_a_file_is_not_a_secret_folder_on_any_platform() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("token");
        std::fs::write(&file, "x").unwrap();
        let real = std::fs::canonicalize(&file).unwrap();

        let judged = super::guard_listed(&real, 0, &super::super::roots::Roots::default());

        assert_eq!(judged, Err("it is not a folder".to_string()));
    }
}

#[cfg(all(test, unix))]
mod tests {
    fn secret_folder_refusal_none(folder: &std::path::Path) -> Option<String> {
        super::secret_folder_refusal(folder, None)
    }

    #[test]
    fn a_secret_folder_is_a_folder_of_its_own_away_from_the_kernel() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("secrets");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        let file = folder.join("token");
        std::fs::write(&file, "x").unwrap();

        assert_eq!(secret_folder_refusal_none(&folder), None);
        assert_eq!(
            secret_folder_refusal_none(&file).as_deref(),
            Some("it is not a folder")
        );
        assert!(secret_folder_refusal_none(&folder.join("missing")).is_some());
        assert_eq!(
            secret_folder_refusal_none(std::path::Path::new("/proc")).as_deref(),
            Some("the folder is the root or a file system of the kernel")
        );
        assert_eq!(
            secret_folder_refusal_none(std::path::Path::new("/")).as_deref(),
            Some("the folder is the root or a file system of the kernel")
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o777)).unwrap();
        let open = secret_folder_refusal_none(&folder).unwrap();
        assert!(open.contains("may be written by others"), "{open}");
    }

    #[test]
    fn a_listed_name_matches_by_case_only_where_the_system_reads_it_so() {
        assert!(super::same_variable("SHOP_ZONE", "SHOP_ZONE"));
        assert_eq!(
            super::same_variable("SHOP_ZONE", "shop_zone"),
            cfg!(windows)
        );
        assert!(!super::same_variable("SHOP_ZONE", "SHOP_ZONES"));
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
