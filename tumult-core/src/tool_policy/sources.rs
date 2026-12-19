//! What a service reads of its own host for a run: the variables listed
//! under `env_names` and the secret files in a folder listed under
//! `secret_sources`. By default it reads none. A CLI reads the environment
//! and the files of its user and does not ask here.

use std::path::{Component, Path};

use super::file::{open_without_waiting, same_file, writable_by_others};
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
        if tumult_spawn::environment::is_a_service_variable(name) {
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
fn read_in(path: &Path, folders: &[&Path]) -> Result<String, String> {
    use std::io::Read as _;
    let real = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
    let in_a_folder = folders.iter().any(|folder| {
        std::fs::canonicalize(folder)
            .is_ok_and(|folder| real.starts_with(&folder) && real != folder)
    });
    if !in_a_folder {
        return Err("its real path is not in the secret folder".into());
    }
    if !std::fs::metadata(&real)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("it is not a regular file".into());
    }
    let file = open_without_waiting(&real).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("it is not a regular file".into());
    }
    if metadata.len() > SECRET_FILE_CAP {
        return Err(format!("it is larger than {SECRET_FILE_CAP} bytes"));
    }
    if writable_by_others(&metadata) {
        return Err("the group or others may write it".into());
    }
    if !owned_by_root_or_reader(&metadata) {
        return Err("it is owned by another user than root or the user of the service".into());
    }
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
