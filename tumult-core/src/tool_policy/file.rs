//! The policy file of the admin: where it is found, how it is read, and
//! what it holds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The policy file of the system. It comes first, for every caller.
pub const SYSTEM_POLICY: &str = "/etc/tumult/tools.toon";

/// The name of the policy file in the `.tumult` folder of the home folder.
/// Only the CLI reads it.
pub const POLICY_FILE_NAME: &str = "tools.toon";

/// The variable in which the operator names the policy file of the daemon
/// or of MCP.
pub const POLICY_VARIABLE: &str = "TUMULT_TOOL_POLICY";

/// Who reads the policy, which decides where it is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reader {
    /// The CLI: [`SYSTEM_POLICY`], then `~/.tumult/tools.toon`.
    Cli,
    /// The daemon or MCP: [`SYSTEM_POLICY`], then the file the operator
    /// names with a flag or [`POLICY_VARIABLE`].
    Service { operator: Option<PathBuf> },
}

impl Reader {
    /// The files to look for, in order. The first that exists is the
    /// policy. Never a file of the working folder, an experiment, a
    /// workspace or a call.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError::Missing`] when the operator names a file that
    /// does not exist and the system has none either.
    pub fn candidates(&self) -> Result<Vec<PathBuf>, PolicyError> {
        let system = PathBuf::from(SYSTEM_POLICY);
        match self {
            Self::Cli => {
                let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
                let own =
                    home.map(|home| PathBuf::from(home).join(".tumult").join(POLICY_FILE_NAME));
                Ok(std::iter::once(system).chain(own).collect())
            }
            Self::Service { operator: None } => Ok(vec![system]),
            Self::Service {
                operator: Some(operator),
            } => {
                let found = |path: &Path| std::fs::symlink_metadata(path).is_ok();
                if !found(&system) && !found(operator) {
                    return Err(PolicyError::Missing(operator.clone()));
                }
                Ok(vec![system, operator.clone()])
            }
        }
    }
}

/// Why a policy file was not taken. A run is refused for each.
#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    /// The file the operator names is not there.
    #[error("the tool policy {} that the operator names does not exist", .0.display())]
    Missing(PathBuf),
    /// The file is there but can not be read.
    #[error("the tool policy {} can not be read: {reason}", .path.display())]
    Unreadable { path: PathBuf, reason: String },
    /// Others than its owner may write the file.
    #[error(
        "the tool policy {} may be written by others than its owner; only the admin may write it",
        .path.display()
    )]
    WritableByOthers { path: PathBuf },
    /// The file does not parse, or holds a field it does not know.
    #[error("the tool policy {} is not valid: {reason}", .path.display())]
    Invalid { path: PathBuf, reason: String },
}

/// What the admin allows, as the policy file holds it. A field it does not
/// know refuses the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyFile {
    /// `process` steps, each with its exact program, arguments and
    /// environment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_steps: Vec<AllowedStep>,
    /// SSH commands, each for one host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_remote: Vec<AllowedRemote>,
    /// Folders of script plugins of the admin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_plugins: Vec<AllowedPlugin>,
    /// Images that a step may start, besides the defaults of Tumult.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Hosts that an HTTP step may call. Read and kept; no step uses it yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub http_hosts: Vec<String>,
    /// Where a step may read a secret. Read and kept; no step uses it yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_sources: Vec<String>,
}

/// One `process` step that the admin allows: the whole command.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedStep {
    /// The `path` of the step, as the experiment writes it.
    pub program: String,
    /// The arguments of the step, all of them, in order.
    #[serde(default)]
    pub arguments: Vec<String>,
    /// The `env` of the step, all of it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The last day the entry holds, as `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    /// Who added the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    /// Why the entry is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One SSH command that the admin allows on one host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedRemote {
    pub host: String,
    /// The command, exactly as the step sends it.
    pub command: String,
    /// The key file the step may name. A step that names one needs it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,
    /// Whether the step may accept any host key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accept_any_host_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One folder of a script plugin of the admin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedPlugin {
    /// The folder that holds the manifest of the plugin.
    pub folder: PathBuf,
    /// The SHA-256 of the tree of the folder, as 64 hex digits.
    pub tree_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl AllowedStep {
    /// The exact entry for the `process` step `provider`: its program, all
    /// its arguments and all its environment, but for the variables a
    /// control gets from Tumult at each event. `None` for another provider.
    #[must_use]
    pub fn exactly(provider: &crate::types::Provider) -> Option<Self> {
        let crate::types::Provider::Process {
            path,
            arguments,
            env,
            ..
        } = provider
        else {
            return None;
        };
        Some(Self {
            program: path.clone(),
            arguments: arguments.clone(),
            env: env
                .iter()
                .filter(|(name, _)| !super::judge::CONTROL_VARIABLES.contains(&name.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            ..Self::default()
        })
    }
}

impl AllowedRemote {
    /// The exact entry for the SSH step `provider`: its host, its command,
    /// its key file and whether it accepts any host key. `None` for another
    /// provider, or an SSH step without a host or a command.
    #[must_use]
    pub fn exactly(provider: &crate::types::Provider) -> Option<Self> {
        let crate::types::Provider::Native {
            plugin,
            function,
            arguments,
        } = provider
        else {
            return None;
        };
        if plugin != super::judge::SSH_PLUGIN || function != super::judge::SSH_FUNCTION {
            return None;
        }
        let text = |name: &str| arguments.get(name).and_then(serde_json::Value::as_str);
        Some(Self {
            host: text("host")?.to_string(),
            command: text("command")?.to_string(),
            key_file: text("key_file").map(str::to_string),
            accept_any_host_key: text("host_key_policy") == Some("accept-any"),
            ..Self::default()
        })
    }
}

impl PolicyFile {
    /// Parse the bytes of a policy file. An empty file allows nothing.
    ///
    /// # Errors
    ///
    /// Returns the reason when the bytes are not UTF-8, do not parse, hold
    /// an unknown field, or hold a date or a digest that is not valid.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8".to_string())?;
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let file: Self = toon_format::decode_default(text).map_err(|error| error.to_string())?;
        file.check()?;
        Ok(file)
    }

    /// The file as TOON, as [`PolicyFile::from_bytes`] reads it.
    ///
    /// # Errors
    ///
    /// Returns the reason when the encoder fails.
    pub fn to_toon(&self) -> Result<String, String> {
        toon_format::encode_default(self).map_err(|error| error.to_string())
    }

    /// The checks of the values that the format can not make.
    fn check(&self) -> Result<(), String> {
        for step in &self.allow_steps {
            if step.program.is_empty() {
                return Err("an allow_steps entry has an empty program".into());
            }
            if let Some(expires) = &step.expires {
                expiry_date(expires)?;
            }
        }
        for remote in &self.allow_remote {
            if remote.host.is_empty() || remote.command.is_empty() {
                return Err("an allow_remote entry needs a host and a command".into());
            }
        }
        for plugin in &self.allow_plugins {
            let digest = &plugin.tree_sha256;
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!(
                    "the tree_sha256 of the plugin folder {} is not 64 hex digits",
                    plugin.folder.display()
                ));
            }
        }
        Ok(())
    }
}

/// The date of an `expires` value.
pub(super) fn expiry_date(expires: &str) -> Result<chrono::NaiveDate, String> {
    chrono::NaiveDate::parse_from_str(expires, "%Y-%m-%d")
        .map_err(|_| format!("the date `{expires}` of an entry is not YYYY-MM-DD"))
}

/// The bytes of the policy file at `path`, or `None` when there is none.
/// A file that others may write is refused.
pub(super) fn read_guarded(path: &Path) -> Result<Option<Vec<u8>>, PolicyError> {
    let unreadable = |error: std::io::Error| PolicyError::Unreadable {
        path: path.to_path_buf(),
        reason: error.to_string(),
    };
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unreadable(error)),
    };
    if writable_by_others(&metadata) {
        return Err(PolicyError::WritableByOthers {
            path: path.to_path_buf(),
        });
    }
    std::fs::read(path).map(Some).map_err(unreadable)
}

/// Whether the group or everyone may write the file. Windows has no mode
/// bits; the access list of the folder guards the file there.
fn writable_by_others(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o022 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

/// The SHA-256 of `bytes`, as hex.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}
