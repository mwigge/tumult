//! The policy file of the admin: where it is found, how it is read, and
//! what it holds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The policy file of the system. It comes first, for every caller.
pub const SYSTEM_POLICY: &str = "/etc/tumult/tools.toon";

/// The variable that names the system policy file in a test build, in
/// place of [`SYSTEM_POLICY`]. Without it a test build reads no system
/// file. A release build has no such variable: it reads [`SYSTEM_POLICY`].
#[cfg(any(test, all(feature = "test-system-policy", debug_assertions)))]
pub const TEST_SYSTEM_POLICY_VARIABLE: &str = "TUMULT_TEST_SYSTEM_POLICY";

/// The policy file of the system: [`SYSTEM_POLICY`].
#[cfg(not(any(test, all(feature = "test-system-policy", debug_assertions))))]
#[must_use]
pub fn system_policy() -> Option<PathBuf> {
    Some(PathBuf::from(SYSTEM_POLICY))
}

/// The policy file of the system in a test build: the file
/// [`TEST_SYSTEM_POLICY_VARIABLE`] names, else none, so a test never reads
/// the file of the machine it runs on.
#[cfg(any(test, all(feature = "test-system-policy", debug_assertions)))]
#[must_use]
pub fn system_policy() -> Option<PathBuf> {
    std::env::var_os(TEST_SYSTEM_POLICY_VARIABLE)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// The name of the policy file in the `.tumult` folder of the home folder.
/// Only the CLI reads it.
pub const POLICY_FILE_NAME: &str = "tools.toon";

/// The variable in which the operator names the policy file of the daemon
/// or of MCP.
pub const POLICY_VARIABLE: &str = "TUMULT_TOOL_POLICY";

/// Who reads the policy, which decides where it is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reader {
    /// The CLI: [`SYSTEM_POLICY`] when it is there, else
    /// `~/.tumult/tools.toon`. Both there is an error.
    Cli,
    /// The daemon or MCP: [`SYSTEM_POLICY`] when it is there, else the file
    /// the operator names with a flag or [`POLICY_VARIABLE`]. Both there is
    /// an error.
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
    /// does not exist. A named file is never replaced by another one.
    /// Returns [`PolicyError::NotAFile`] when something other than a file
    /// is at the path of the system file. Returns [`PolicyError::Shadowed`]
    /// or [`PolicyError::ShadowedHome`] when the system file is there and
    /// so is the other file: the rules of the other file would not apply.
    pub fn candidates(&self) -> Result<Vec<PathBuf>, PolicyError> {
        let system = system_policy();
        if let Some(system) = system.as_ref().filter(|system| is_no_file(system)) {
            return Err(PolicyError::NotAFile {
                path: system.clone(),
            });
        }
        let other = match self {
            Self::Cli => std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".tumult").join(POLICY_FILE_NAME)),
            Self::Service { operator: None } => None,
            Self::Service {
                operator: Some(operator),
            } => {
                let missing = std::fs::symlink_metadata(operator)
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
                if missing {
                    return Err(PolicyError::Missing(operator.clone()));
                }
                Some(operator.clone())
            }
        };
        let (Some(system), Some(other)) = (system.clone(), other.clone()) else {
            return Ok(system.into_iter().chain(other).collect());
        };
        if is_there(&system) && same_path(&system, &other) {
            return Ok(vec![system]);
        }
        if !is_there(&system) || !is_there(&other) {
            return Ok(vec![system, other]);
        }
        Err(match self {
            Self::Cli => PolicyError::ShadowedHome { system, other },
            Self::Service { .. } => PolicyError::Shadowed { system, other },
        })
    }
}

/// Whether `path` is the system policy file: naming it is reading it, also
/// while another policy file is beside it.
#[must_use]
pub fn is_the_system_file(path: &Path) -> bool {
    system_policy().is_some_and(|system| same_path(&system, path))
}

/// Whether something that is no file, such as a folder, is at `path`.
fn is_no_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| !metadata.is_file())
}

/// Whether something is at `path`.
fn is_there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Whether `one` and `other` lead to the same file.
fn same_path(one: &Path, other: &Path) -> bool {
    one == other
        || std::fs::canonicalize(one)
            .ok()
            .zip(std::fs::canonicalize(other).ok())
            .is_some_and(|(one, other)| one == other)
}

/// Why a policy file was not taken. A run is refused for each.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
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
    /// Neither root nor the user that reads the file owns it.
    #[error(
        "the tool policy {} is owned by another user than root or the user that reads it",
        .path.display()
    )]
    NotOwned { path: PathBuf },
    /// Others than its owner may write the folder of the file, which is
    /// not a sticky folder that holds a file of root.
    #[error(
        "the folder {} of the tool policy may be written by others than its owner",
        .path.display()
    )]
    FolderWritableByOthers { path: PathBuf },
    /// Neither root nor the user that reads the file owns a folder on the
    /// way to it.
    #[error(
        "the folder {} on the way to the tool policy is owned by another user than root or the \
         user that reads it",
        .path.display()
    )]
    FolderNotOwned { path: PathBuf },
    /// What is at the path is not a regular file.
    #[error("the tool policy {} is not a file", .path.display())]
    NotAFile { path: PathBuf },
    /// The file does not parse, or holds a field it does not know.
    #[error("the tool policy {} is not valid: {reason}", .path.display())]
    Invalid { path: PathBuf, reason: String },
    /// The system file is there, and so is `other`, the file the operator
    /// names. Only the system file would rule, so the rules of `other`
    /// would not apply.
    #[error(
        "two tool policy files are there: {} and {}. Only {} rules, so the rules of {} would not \
         apply. Move the entries you need into {} and stop naming {}",
        .system.display(), .other.display(), .system.display(), .other.display(),
        .system.display(), .other.display()
    )]
    Shadowed { system: PathBuf, other: PathBuf },
    /// The system file is there, and so is `other`, the file in the home
    /// folder of the CLI. Only the system file would rule.
    #[error(
        "two tool policy files are there: {} and {}. Only {} rules, so the rules of {} would not \
         apply. Ask the admin to move the entries you need into {}, then remove {} or move it \
         away",
        .system.display(), .other.display(), .system.display(), .other.display(),
        .system.display(), .other.display()
    )]
    ShadowedHome { system: PathBuf, other: PathBuf },
}

impl PolicyError {
    /// The file the error is about: the one that was not taken, or for
    /// [`PolicyError::Shadowed`] the one that would not rule.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Missing(path)
            | Self::Unreadable { path, .. }
            | Self::WritableByOthers { path }
            | Self::NotOwned { path }
            | Self::FolderWritableByOthers { path }
            | Self::FolderNotOwned { path }
            | Self::NotAFile { path }
            | Self::Invalid { path, .. } => path,
            Self::Shadowed { other, .. } | Self::ShadowedHome { other, .. } => other,
        }
    }

    /// The cause, for a caller of a service: which file, the rule it
    /// breaks and, for a file that is not valid, its line. Never its path
    /// nor a word of its text: the log of the service has those.
    #[must_use]
    pub fn for_a_caller(&self) -> String {
        let file = if system_policy().is_some_and(|system| system == self.path()) {
            "the system tool policy file"
        } else {
            "the tool policy file the operator names"
        };
        let owner = "another user than root or the user of the server";
        match self {
            Self::Missing(_) => format!("{file} is not there"),
            Self::Unreadable { .. } => format!("{file} can not be read"),
            Self::WritableByOthers { .. } => format!("others than its owner may write {file}"),
            Self::NotOwned { .. } => format!("{file} is owned by {owner}"),
            Self::FolderWritableByOthers { .. } => {
                format!("others than its owner may write a folder on the way to {file}")
            }
            Self::FolderNotOwned { .. } => {
                format!("a folder on the way to {file} is owned by {owner}")
            }
            Self::NotAFile { .. } => format!("{file} is not a regular file"),
            Self::Invalid { reason, .. } => match line_of(reason) {
                Some(line) => format!("{file} is not valid at line {line}"),
                None => format!("{file} is not valid"),
            },
            Self::Shadowed { .. } | Self::ShadowedHome { .. } => {
                "two tool policy files are there, and only the system file rules".to_string()
            }
        }
    }

    /// The cause, for the log of a service: [`Self::for_a_caller`], and why
    /// a file can not be read. The log names the file in a field of its
    /// own; never a word of its text: the operator opens the file.
    #[must_use]
    pub fn for_the_log(&self) -> String {
        match self {
            Self::Unreadable { reason, .. } => format!("{}: {reason}", self.for_a_caller()),
            _ => self.for_a_caller(),
        }
    }
}

/// The line a reason of an invalid file starts with: `line N:` of the
/// checks of the reader, or `Parse error at line N,` of the TOON decoder.
fn line_of(reason: &str) -> Option<usize> {
    let rest = reason
        .strip_prefix("line ")
        .or_else(|| reason.strip_prefix("Parse error at line "))?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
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
    /// Hosts that an HTTP step may call with a server value, or at an
    /// address it may not reach otherwise. See [`super::HttpRules`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub http_hosts: Vec<String>,
    /// The folders from which a service reads a secret of type file, each
    /// from the root. A CLI reads the files of its user.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_sources: Vec<String>,
    /// The variables of its own environment that a service reads for a
    /// configuration or a secret of type env, by their exact names. A CLI
    /// reads the environment of its user.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_names: Vec<String>,
    /// The variables that a step gets from the environment of the process
    /// that starts it, by their exact names, such as `DOCKER_HOST`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step_env: Vec<String>,
    /// The folders, from the root, of the `PATH` a step gets, in place of
    /// the system folders. A folder that is not there, or that its group or
    /// others may write, is left out. An experiment never names one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step_path: Vec<String>,
    /// Folders whose files a run on a service may start as a load script.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub load_scripts: Vec<PathBuf>,
    /// The targets that a step of a service may name: a host or an
    /// address with an optional port, a range of addresses, or a
    /// container. See [`super::TargetPattern`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
    /// The functions of `tumult-cloud` a service may call with the cloud
    /// account of the service, each as `<provider>/<function>`, with a `!`
    /// at the end for one that destroys. See [`super::CloudEntry`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cloud: Vec<String>,
    /// The functions that a run on a service may start although their
    /// manifest marks them as ones the operator lists, each as
    /// `plugin/function`, `plugin/function:every-address` or
    /// `plugin/function:<value>`, such as
    /// `tumult-db-postgres/drop-database:orders`. No pattern: each names one
    /// function. See [`super::ServiceEntry`]. The CLI does not read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub service_functions: Vec<String>,
    /// The environments, by their exact names, in which a run installs the
    /// packages its bundled tools lack, before its first step. Never one
    /// that counts as production. An experiment names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub install_in: Vec<String>,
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
    /// The user the step logs in as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The port of the SSH server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The command, exactly as the step sends it.
    pub command: String,
    /// The key file the step may name. A step that names one needs it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,
    /// Whether the step may accept any host key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accept_any_host_key: bool,
    /// Whether the step may trust a host key on first use.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trust_on_first_use: bool,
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
    /// its arguments and all its environment. `None` for another provider.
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
            env: env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            ..Self::default()
        })
    }
}

/// The port the SSH plugin uses when a step names none.
const SSH_DEFAULT_PORT: u16 = 22;

/// How an SSH step checks the key of its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HostKeys {
    /// Against the known hosts: the default of the plugin.
    Known,
    /// Trust a key the first time, then check it.
    FirstUse,
    /// Take any key.
    Any,
}

/// An SSH command as the plugin runs it, with the defaults of the plugin
/// filled in.
#[derive(Debug)]
pub(super) struct RemoteCall<'a> {
    host: &'a str,
    user: &'a str,
    port: u16,
    command: &'a str,
    key_file: Option<&'a str>,
    keys: HostKeys,
}

/// The SSH command of the arguments of an SSH step. `None` when a value the
/// plugin needs is missing, or a value is not one the plugin takes.
pub(super) fn remote_call(
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> Option<RemoteCall<'_>> {
    let command = arguments.get("command")?.as_str()?;
    call_with(arguments, command)
}

/// The SSH call of a `run_tool` step, whose command is the bundled tool it
/// sends: [`super::judge::RUN_TOOL`].
pub(super) fn tool_call(
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> Option<RemoteCall<'_>> {
    call_with(arguments, super::judge::RUN_TOOL)
}

/// The header of the top-level list `list` on `line`, as TOON writes it:
/// `list[N]:`, with `|` or a tab before the `]` for another delimiter and
/// `{fields}` before the colon for a table. The delimiter, whether it is a
/// table, and the text after the colon.
fn list_header<'a>(line: &'a str, list: &str) -> Option<(char, bool, &'a str)> {
    let rest = match line.strip_prefix('"') {
        Some(quoted) => quoted.strip_prefix(list)?.strip_prefix('"')?,
        None => line.strip_prefix(list)?,
    };
    let (inside, rest) = rest.strip_prefix('[')?.split_once(']')?;
    let delimiter = match inside.chars().last() {
        Some('|') => '|',
        Some('\t') => '\t',
        _ => ',',
    };
    let (table, rest) = match rest.strip_prefix('{') {
        Some(fields) => (true, fields.split_once('}')?.1),
        None => (false, rest),
    };
    Some((delimiter, table, rest.strip_prefix(':')?))
}

/// The line of each item of the top-level list `list` of `text`, in the
/// order of the items, in each form the reader takes: the line of the
/// header for an inline list (`,`, `|` or tab between the items), the line
/// of each row of a table, and the line of each `-` of a list of its own
/// lines. Read by position, so an item whose text is also in another line
/// is still at its own line.
pub(super) fn item_lines(text: &str, list: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let Some((at, (delimiter, table, value))) = lines
        .iter()
        .enumerate()
        .find_map(|(at, line)| list_header(line, list).map(|header| (at, header)))
    else {
        return Vec::new();
    };
    if !value.trim().is_empty() {
        return vec![at + 1; inline_items(value, delimiter)];
    }
    let mut items = Vec::new();
    let mut depth = None;
    for (at, line) in lines.iter().enumerate().skip(at + 1) {
        if line.trim().is_empty() || super::comments::is_comment(line) {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            break;
        }
        // The items are at the depth of the first one; the fields of an
        // object and the items of a list in it are deeper.
        if indent != *depth.get_or_insert(indent) {
            continue;
        }
        if table || line.trim_start().starts_with('-') {
            items.push(at + 1);
        }
    }
    items
}

/// The number of items of the inline list `value` with `delimiter` between
/// them: its delimiters outside quotes, and one, or none when it is empty.
pub(super) fn inline_items(value: &str, delimiter: char) -> usize {
    if value.trim().is_empty() {
        return 0;
    }
    let mut quoted = false;
    let mut escaped = false;
    let mut items = 1;
    for c in value.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => items += 1,
            _ => {}
        }
    }
    items
}

/// `reason`, after the line of item `index` of the list `list` of `text`.
/// Without the line when the list is not found, which a file the reader
/// took always has.
fn at_item(text: &str, list: &str, index: usize, reason: &str) -> String {
    match item_lines(text, list).get(index) {
        Some(line) => format!("line {line}: {reason}"),
        None => reason.to_string(),
    }
}

/// Refuse the switch `cloud: true` of a file from before the `cloud` list,
/// with its line: a service would else stop every cloud step with no word
/// on why.
fn refuse_cloud_true(text: &str) -> Result<(), String> {
    let Some(index) = text.lines().position(|line| {
        line.split_once(':')
            .is_some_and(|(key, value)| key.trim() == "cloud" && value.trim() == "true")
    }) else {
        return Ok(());
    };
    Err(format!(
        "line {}: `cloud: true` is gone: the cloud list names each function of tumult-cloud \
         a service may call, such as cloud[1]: \"aws/ec2_stop_instance\". An admin adds one \
         with: tumult tools allow-cloud <provider>/<function>",
        index + 1
    ))
}

/// The whole number `value` holds, as the SSH tool reads a port: a JSON
/// number, or a text of ASCII digits only, as a `${var}` fills it in.
fn digits_of(value: &serde_json::Value) -> Option<u64> {
    let Some(text) = value.as_str() else {
        return value.as_u64();
    };
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn call_with<'a>(
    arguments: &'a std::collections::HashMap<String, serde_json::Value>,
    command: &'a str,
) -> Option<RemoteCall<'a>> {
    let text = |name: &str| arguments.get(name).and_then(serde_json::Value::as_str);
    let port = match arguments.get("port") {
        None => SSH_DEFAULT_PORT,
        Some(port) => u16::try_from(digits_of(port)?).ok()?,
    };
    let key_file = match arguments.get("key_file") {
        None => None,
        Some(key_file) => Some(key_file.as_str()?),
    };
    let keys = match arguments.get("host_key_policy") {
        None => HostKeys::Known,
        Some(policy) => match policy.as_str()? {
            "verify" => HostKeys::Known,
            "trust-on-first-use" => HostKeys::FirstUse,
            "accept-any" => HostKeys::Any,
            _ => return None,
        },
    };
    Some(RemoteCall {
        host: text("host")?,
        user: text("user")?,
        port,
        command,
        key_file,
        keys,
    })
}

impl RemoteCall<'_> {
    /// Whether the call takes the key of the agent and checks the host key
    /// against the known hosts: what needs no entry for a bundled tool.
    pub(super) fn is_plain(&self) -> bool {
        self.key_file.is_none() && self.keys == HostKeys::Known
    }
}

impl AllowedRemote {
    /// The exact entry for the SSH step `provider`: its host, its user, its
    /// port, its command, its key file and how it checks the host key,
    /// with the defaults of the plugin filled in. `None` for another
    /// provider, or an SSH step the plugin would not run.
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
        if plugin != super::judge::SSH_PLUGIN {
            return None;
        }
        let call = match function.as_str() {
            super::judge::SSH_FUNCTION => remote_call(arguments)?,
            super::judge::RUN_TOOL => tool_call(arguments)?,
            _ => return None,
        };
        Some(Self {
            host: call.host.to_string(),
            user: Some(call.user.to_string()),
            port: Some(call.port),
            command: call.command.to_string(),
            key_file: call.key_file.map(str::to_string),
            accept_any_host_key: call.keys == HostKeys::Any,
            trust_on_first_use: call.keys == HostKeys::FirstUse,
            ..Self::default()
        })
    }

    /// Whether the entry names `call` exactly. An entry without a user
    /// names no call; one without a port names port 22 only. A known-hosts
    /// check needs no flag; trust on first use and any key each need their
    /// own.
    pub(super) fn allows(&self, call: &RemoteCall<'_>) -> bool {
        self.command == call.command && self.allows_the_host_of(call)
    }

    /// Whether the entry names the host of `call`: its host, user, port,
    /// key file and check of the host key, whatever its command.
    pub(super) fn allows_the_host_of(&self, call: &RemoteCall<'_>) -> bool {
        let keys = match call.keys {
            HostKeys::Known => true,
            HostKeys::FirstUse => self.trust_on_first_use,
            HostKeys::Any => self.accept_any_host_key,
        };
        self.host == call.host
            && self.user.as_deref() == Some(call.user)
            && self.port.unwrap_or(SSH_DEFAULT_PORT) == call.port
            && self.key_file.as_deref() == call.key_file
            && keys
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
        refuse_cloud_true(text)?;
        let file: Self = crate::toon::read_current(text).map_err(|error| error.to_string())?;
        file.check(text)?;
        Ok(file)
    }

    /// The checks of a file a service reads: an entry of `http_hosts` names
    /// one port of this machine, with the line of the entry.
    pub(super) fn check_on_a_service(&self, bytes: &[u8]) -> Result<(), String> {
        let text = String::from_utf8_lossy(bytes);
        for (index, host) in self.http_hosts.iter().enumerate() {
            if let Some(reason) = super::HostPattern::service_refusal(host) {
                return Err(at_item(&text, "http_hosts", index, &reason));
            }
        }
        Ok(())
    }

    /// The checks of the values that the format can not make. Each refusal
    /// names the line of the item it refuses. Warns once of a `targets`
    /// entry that can clear nothing on a service.
    fn check(&self, text: &str) -> Result<(), String> {
        let at = |list: &str, index: usize, reason: String| at_item(text, list, index, &reason);
        for (index, step) in self.allow_steps.iter().enumerate() {
            if step.program.is_empty() {
                return Err(at(
                    "allow_steps",
                    index,
                    "an allow_steps entry has an empty program".into(),
                ));
            }
            if let Some(expires) = &step.expires {
                expiry_date(expires).map_err(|reason| at("allow_steps", index, reason))?;
            }
        }
        for (index, remote) in self.allow_remote.iter().enumerate() {
            if remote.host.is_empty() || remote.command.is_empty() {
                return Err(at(
                    "allow_remote",
                    index,
                    "an allow_remote entry needs a host and a command".into(),
                ));
            }
        }
        for (index, plugin) in self.allow_plugins.iter().enumerate() {
            if !plugin.folder.is_absolute() {
                return Err(at(
                    "allow_plugins",
                    index,
                    format!(
                        "the plugin folder {} is not an absolute path; allow_plugins names each \
                         folder from the root",
                        plugin.folder.display()
                    ),
                ));
            }
            let digest = &plugin.tree_sha256;
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(at(
                    "allow_plugins",
                    index,
                    format!(
                        "the tree_sha256 of the plugin folder {} is not 64 hex digits",
                        plugin.folder.display()
                    ),
                ));
            }
        }
        for (index, folder) in self.step_path.iter().enumerate() {
            if !Path::new(folder).is_absolute() {
                return Err(at(
                    "step_path",
                    index,
                    format!(
                        "the folder {folder} of step_path is not an absolute path; step_path \
                         names each folder from the root"
                    ),
                ));
            }
        }
        for (index, folder) in self.secret_sources.iter().enumerate() {
            if !Path::new(folder).is_absolute() {
                return Err(at(
                    "secret_sources",
                    index,
                    format!(
                        "the secret folder {folder} is not an absolute path; secret_sources \
                         names each folder from the root"
                    ),
                ));
            }
            if is_a_kernel_place(Path::new(folder)) {
                return Err(at(
                    "secret_sources",
                    index,
                    format!(
                        "{folder} may not be a secret folder: it is the root or a file system \
                         of the kernel"
                    ),
                ));
            }
        }
        for (list, names) in [("env_names", &self.env_names), ("step_env", &self.step_env)] {
            for (index, name) in names.iter().enumerate() {
                if !is_a_variable_name(name) {
                    return Err(at(
                        list,
                        index,
                        format!("`{name}` in {list} is not the exact name of a variable"),
                    ));
                }
            }
        }
        for (index, name) in self.step_env.iter().enumerate() {
            if !tumult_spawn::environment::may_pass(name) {
                return Err(at(
                    "step_env",
                    index,
                    format!(
                        "a step never gets `{name}` through step_env: it is a variable of the \
                         loader, of Tumult or of one of its services, or one Tumult sets or \
                         passes by itself"
                    ),
                ));
            }
        }
        for (index, folder) in self.load_scripts.iter().enumerate() {
            if !folder.is_absolute() {
                return Err(at(
                    "load_scripts",
                    index,
                    format!(
                        "the load script folder {} is not an absolute path; load_scripts names \
                         each folder from the root",
                        folder.display()
                    ),
                ));
            }
        }
        for (index, host) in self.http_hosts.iter().enumerate() {
            super::HostPattern::parse(host).map_err(|reason| at("http_hosts", index, reason))?;
        }
        for (index, entry) in self.service_functions.iter().enumerate() {
            super::split_entry(entry).map_err(|reason| at("service_functions", index, reason))?;
            if self.service_functions[..index].contains(entry) {
                return Err(at(
                    "service_functions",
                    index,
                    format!("the service_functions entry {entry:?} is listed twice. Keep one"),
                ));
            }
        }
        for (index, target) in self.targets.iter().enumerate() {
            let pattern = super::TargetPattern::parse(target)
                .map_err(|reason| at("targets", index, reason))?;
            if pattern.clears_nothing_on_a_service() {
                tracing::warn!(
                    name: "tool_policy.target_clears_nothing",
                    target: super::SERVICE_ONLY,
                    { entry = %target },
                    "a targets entry of the tool policy clears no target on a service"
                );
            }
        }
        for (index, entry) in self.cloud.iter().enumerate() {
            super::CloudEntry::parse(entry).map_err(|reason| at("cloud", index, reason))?;
        }
        for (index, name) in self.install_in.iter().enumerate() {
            super::install_in::refusal(name)
                .map_or(Ok(()), |reason| Err(at("install_in", index, reason)))?;
        }
        Ok(())
    }

    /// The file as TOON, as [`PolicyFile::from_bytes`] reads it.
    ///
    /// # Errors
    ///
    /// Returns the reason when the encoder fails.
    pub fn to_toon(&self) -> Result<String, String> {
        crate::toon::write(self).map_err(|error| error.to_string())
    }

    /// The file as TOON in the place of `was`, whose comments are kept.
    ///
    /// # Errors
    ///
    /// Returns the reason when the encoder fails, or when the file would not
    /// be read as `self` again.
    pub fn to_toon_in_place_of(&self, was: &[u8]) -> Result<String, String> {
        let was = String::from_utf8_lossy(was);
        let text = super::comments::keep_comments(&was, &self.to_toon()?);
        let read: Self = crate::toon::read_current(&text).map_err(|error| error.to_string())?;
        if read != *self {
            return Err(
                "the tool policy file would not say what it should. It is as it was: \
                        change it with an editor"
                    .to_string(),
            );
        }
        Ok(text)
    }
}

/// Whether `name` is the name of a variable: `[A-Za-z_][A-Za-z0-9_]*`. A
/// pattern is not a name.
#[must_use]
pub fn is_a_variable_name(name: &str) -> bool {
    tumult_spawn::environment::is_a_variable_name(name)
}

/// Whether `folder`, read as written, is the root or lies in a file system
/// of the kernel: `/proc`, `/sys` or `/dev`. None of them is a secret
/// folder; `/run/user` is one a user may list.
#[must_use]
pub(super) fn is_a_kernel_place(folder: &Path) -> bool {
    folder == Path::new("/")
        || ["/proc", "/sys", "/dev"]
            .iter()
            .any(|place| folder.starts_with(place))
}

/// The date of an `expires` value.
pub(super) fn expiry_date(expires: &str) -> Result<chrono::NaiveDate, String> {
    chrono::NaiveDate::parse_from_str(expires, "%Y-%m-%d")
        .map_err(|_| format!("the date `{expires}` of an entry is not YYYY-MM-DD"))
}

/// How often a file that is replaced while it is read is read.
pub(super) const READS: usize = 10;

/// What one read of the policy file found.
pub(super) enum Found {
    /// There is no file.
    Nothing,
    /// Another file took its place while it was read.
    Replaced,
    /// Its bytes.
    Bytes(Vec<u8>),
}

/// The bytes of the policy file at `path`, or `None` when there is none.
/// `tumult tools allow-step` puts a new file in the place of the old one:
/// a read that meets that begins again, with every check.
pub(super) fn read_guarded(path: &Path) -> Result<Option<Vec<u8>>, PolicyError> {
    read_until_it_stands(path, || read_once(path))
}

/// What `read` finds at `path`, read again while the file is replaced, at
/// most [`READS`] times.
pub(super) fn read_until_it_stands(
    path: &Path,
    mut read: impl FnMut() -> Result<Found, PolicyError>,
) -> Result<Option<Vec<u8>>, PolicyError> {
    for _ in 0..READS {
        match read()? {
            Found::Nothing => return Ok(None),
            Found::Bytes(bytes) => return Ok(Some(bytes)),
            Found::Replaced => {}
        }
    }
    Err(PolicyError::Unreadable {
        path: path.to_path_buf(),
        reason: "the file changed while it was read".into(),
    })
}

/// One read of the policy file at `path`. A link is judged by the file it
/// leads to. What is there is judged before it is opened, and the open does
/// not wait on a FIFO or a device nor take a terminal. The checks read the
/// open file; then the file at the path must still be the open file, and its
/// bytes come from it.
fn read_once(path: &Path) -> Result<Found, PolicyError> {
    let unreadable = |error: std::io::Error| PolicyError::Unreadable {
        path: path.to_path_buf(),
        reason: error.to_string(),
    };
    match std::fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Found::Nothing),
        Err(error) => return Err(unreadable(error)),
    }
    let target = std::fs::canonicalize(path).map_err(unreadable)?;
    read_looked_up(path, &target)
}

/// One read of the policy file at `path`, which was looked up as `target`.
/// A link that took the place of `target` since then is not followed: the
/// next read looks the path up again and judges where the link leads.
pub(super) fn read_looked_up(path: &Path, target: &Path) -> Result<Found, PolicyError> {
    use std::io::Read as _;
    let unreadable = |error: std::io::Error| PolicyError::Unreadable {
        path: path.to_path_buf(),
        reason: error.to_string(),
    };
    let not_a_file = || PolicyError::NotAFile {
        path: path.to_path_buf(),
    };
    if !std::fs::metadata(target).map_err(unreadable)?.is_file() {
        return Err(not_a_file());
    }
    let mut file = match open_without_waiting(target) {
        Err(error) if is_a_link(&error) => return Ok(Found::Replaced),
        opened => opened.map_err(unreadable)?,
    };
    let metadata = file.metadata().map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(not_a_file());
    }
    guard_file(path, &metadata)?;
    guard_read_place(path)?;
    guard_read_place(target)?;
    for at in [path, target] {
        if !same_file(&metadata, &std::fs::metadata(at).map_err(unreadable)?) {
            return Ok(Found::Replaced);
        }
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(unreadable)?;
    Ok(Found::Bytes(bytes))
}

/// The bytes of the policy file at `path`, or `None` when there is none,
/// read with every check the loader makes.
///
/// # Errors
///
/// Returns the refusal the loader would give.
pub fn read_policy_bytes(path: &Path) -> Result<Option<Vec<u8>>, PolicyError> {
    read_guarded(path)
}

/// Open `path` to read. On unix the open does not wait for a writer of a
/// FIFO, takes no terminal and does not follow a link at `path`; a regular
/// file reads as ever.
pub(super) fn open_without_waiting(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY,
    );
    options.open(path)
}

/// Whether [`open_without_waiting`] failed on a link.
fn is_a_link(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(libc::ELOOP)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

/// Whether `open` and `at` are the same file: the same device and inode.
/// Windows reads the file by its handle only.
pub(super) fn same_file(open: &std::fs::Metadata, at: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        open.dev() == at.dev() && open.ino() == at.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (open, at);
        true
    }
}

/// What to do with a folder on the way to a policy file that is not there.
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Missing {
    /// Leave it out: a new file is placed, and whoever makes the folder
    /// owns it.
    Skip,
    /// Refuse it: a file that is read has every folder on its way.
    Refuse,
}

/// Refuse the place of a policy file at `path` that is read: as
/// [`guard_place`], and a folder on the way that is not there is an error.
fn guard_read_place(path: &Path) -> Result<(), PolicyError> {
    guard_place_with(path, Missing::Refuse)
}

/// Refuse a place for a policy file at `path`, absolute or relative to
/// the current folder, when a folder on the way to it belongs to another
/// user than root or the reader, or others may write it. The folders that
/// are not there yet are left out: whoever makes them owns them.
///
/// # Errors
///
/// Returns the refusal, naming the folder.
pub fn guard_place(path: &Path) -> Result<(), PolicyError> {
    guard_place_with(path, Missing::Skip)
}

/// [`guard_place`], with `missing` for a folder that is not there.
fn guard_place_with(path: &Path, missing: Missing) -> Result<(), PolicyError> {
    #[cfg(unix)]
    {
        let absolute = std::path::absolute(path).map_err(|error| PolicyError::Unreadable {
            path: path.to_path_buf(),
            reason: error.to_string(),
        })?;
        guard_folders(&absolute, reader_uid(), missing)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, missing);
        Ok(())
    }
}

/// Refuse a file that others may write, or that neither root nor the user
/// that reads it owns.
pub(super) fn guard_file(path: &Path, metadata: &std::fs::Metadata) -> Result<(), PolicyError> {
    if writable_by_others(metadata) {
        return Err(PolicyError::WritableByOthers {
            path: path.to_path_buf(),
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !owner_may_hold(metadata.uid(), reader_uid()) {
            return Err(PolicyError::NotOwned {
                path: path.to_path_buf(),
            });
        }
    }
    Ok(())
}

/// Judge each folder from the absolute `path` of a file up to the root,
/// for the user `reader`: it belongs to root or to the reader, and no one
/// else may write it. A folder higher up than the folder of the file may
/// be sticky. A folder that is not there is left out or refused, by
/// `missing`.
#[cfg(unix)]
pub(super) fn guard_folders(path: &Path, reader: u32, missing: Missing) -> Result<(), PolicyError> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let mut nearest = true;
    for folder in path.ancestors().skip(1) {
        let metadata = match std::fs::metadata(folder) {
            Ok(metadata) => metadata,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && missing == Missing::Skip =>
            {
                continue
            }
            Err(error) => {
                return Err(PolicyError::Unreadable {
                    path: folder.to_path_buf(),
                    reason: error.to_string(),
                })
            }
        };
        if !owner_may_hold(metadata.uid(), reader) {
            return Err(PolicyError::FolderNotOwned {
                path: folder.to_path_buf(),
            });
        }
        if !folder_mode_may_hold(metadata.permissions().mode(), nearest) {
            return Err(PolicyError::FolderWritableByOthers {
                path: folder.to_path_buf(),
            });
        }
        nearest = false;
    }
    Ok(())
}

/// The user that reads the policy file.
#[cfg(unix)]
pub(super) fn reader_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and can not fail.
    unsafe { libc::geteuid() }
}

/// Whether a policy file of the user `owner` may be read by the user
/// `reader`: root owns it, or the reader does.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn owner_may_hold(owner: u32, reader: u32) -> bool {
    owner == 0 || owner == reader
}

/// Whether a folder with the mode `mode` may be on the way to a policy
/// file: no one but its owner may write it. A folder higher up than the
/// folder of the file (not `nearest`) may be sticky, as the temp folder of
/// the system is: no one else can move a folder of the reader out of it.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn folder_mode_may_hold(mode: u32, nearest: bool) -> bool {
    let sticky = mode & 0o1000 != 0;
    mode & 0o022 == 0 || (sticky && !nearest)
}

/// Whether the group or everyone may write the file. Windows has no mode
/// bits; the access list of the folder guards the file there.
pub(super) fn writable_by_others(metadata: &std::fs::Metadata) -> bool {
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

/// Whether `entry` is one exact `plugin/function`: two names of lower-case
/// letters, digits, `-` and `_`, each starting with a letter or a digit.
#[must_use]
pub fn is_a_function_name(entry: &str) -> bool {
    let name = |part: &str| {
        part.len() <= 64
            && part
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    };
    entry
        .split_once('/')
        .is_some_and(|(plugin, function)| name(plugin) && name(function))
}
