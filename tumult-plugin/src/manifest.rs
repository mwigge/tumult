//! Script plugin manifest types.
//!
//! Community plugins are directories with a `plugin.toon` manifest
//! declaring available actions and probes as executable scripts. Each
//! action and probe declares the arguments it takes and the programs its
//! script starts.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tumult_core::types::Layer;

/// The kind of value an argument takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArgumentType {
    /// Any text. A `pattern` can narrow it.
    Text,
    /// A whole number. `min` and `max` can narrow it.
    Integer,
    /// A number, whole or with a fraction. `min` and `max` can narrow it.
    Number,
    /// `true` or `false`.
    Boolean,
    /// A duration such as `30`, `30s`, `5m` or `1h30m`.
    Duration,
    /// One of the words in `values`.
    Choice,
    /// A file inside the folder for files.
    Path,
}

impl ArgumentType {
    /// The kind of value in words, as a listing shows it.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Integer => "whole number",
            Self::Number => "number",
            Self::Boolean => "true or false",
            Self::Duration => "duration",
            Self::Choice => "one of a list",
            Self::Path => "file in the folder for files",
        }
    }
}

/// The kind of target an argument names. On a service the tool policy
/// lets such an argument name only a target of its `targets` list, or for
/// a URL of its `http_hosts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// A host name or an address, without a port.
    Host,
    /// `host:port`, or several with commas between them.
    HostPort,
    /// An IPv4 or IPv6 address, without a port.
    Address,
    /// Addresses with commas between them.
    AddressList,
    /// The name of a container.
    Container,
    /// An `http` or `https` URL.
    Url,
    /// A Kubernetes namespace.
    Namespace,
}

/// Where a function reaches the target an argument names, when that is
/// not the host the step runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReachedFrom {
    /// From inside the container that the step names: the target is not
    /// judged then, the container is.
    Container,
}

/// What a function reaches when a step leaves out an optional target
/// argument that has no default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Absent {
    /// Every address, such as a network fault on the whole interface. On a
    /// service it needs an entry of its own.
    All,
    /// No target beyond the others the step names.
    Nothing,
}

/// One argument that an action or a probe of a script plugin takes. It
/// reaches the script as `TUMULT_<NAME>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptArgument {
    /// The name, as a step writes it under `arguments`.
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ArgumentType,
    /// Whether a step must give it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// What the script takes when a step gives none, as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// A regular expression that the whole of a text must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// The lowest value of a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    /// The highest value of a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    /// The words of a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    /// What it means, in one line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The kind of target the argument names, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<TargetKind>,
    /// Where the function reaches that target, when not from the host the
    /// step runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reached_from: Option<ReachedFrom>,
    /// The host argument whose port this argument holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_of: Option<String>,
    /// What the function reaches when a step leaves this target argument
    /// out and it has no default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent: Option<Absent>,
}

/// Who may start a function on a service (`tumultd` or the MCP server).
/// The CLI runs every function as the user who starts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnAService {
    /// Any caller: the function works only on its own target or folder.
    #[default]
    Cleared,
    /// Only when the operator lists it in `service_functions` of the tool
    /// policy: it drops data on purpose or loads the host that runs it.
    Listed,
}

impl OnAService {
    // serde's skip_serializing_if passes the field by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_cleared(&self) -> bool {
        *self == Self::Cleared
    }
}

/// A script-based action declared in a plugin manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptAction {
    pub name: String,
    pub script: PathBuf,
    pub description: String,
    /// The arguments it takes. A step that gives another is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<ScriptArgument>,
    /// The programs its script starts, by name. See [`crate::programs`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<String>,
    /// Whether a service starts it only for an operator's entry.
    #[serde(default, skip_serializing_if = "OnAService::is_cleared")]
    pub on_a_service: OnAService,
    /// The argument whose value an entry of a listed function names, as
    /// `plugin/function:<value>`, such as the database a function drops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_names: Option<String>,
    /// Whether its script gives the socket of Docker to a container as a
    /// file. Such a function runs only where Docker is reached through a
    /// socket, unless another program of its list is there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docker_socket: bool,
}

/// A script-based probe declared in a plugin manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptProbe {
    pub name: String,
    pub script: PathBuf,
    pub description: String,
    /// Where it looks from: `black`, `grey`, `white`, or `none` when it
    /// looks at nothing. Left out, Tumult says that it is not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<Layer>,
    /// The arguments it takes. A step that gives another is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<ScriptArgument>,
    /// The programs its script starts, by name. See [`crate::programs`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<String>,
    /// Whether a service starts it only for an operator's entry.
    #[serde(default, skip_serializing_if = "OnAService::is_cleared")]
    pub on_a_service: OnAService,
    /// The argument whose value an entry of a listed function names, as
    /// `plugin/function:<value>`, such as the database a function drops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_names: Option<String>,
    /// Whether its script gives the socket of Docker to a container as a
    /// file. Such a function runs only where Docker is reached through a
    /// socket, unless another program of its list is there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docker_socket: bool,
}

/// Manifest for a script-based community plugin.
///
/// Loaded from `plugin.toon` in the plugin directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptPluginManifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub actions: Vec<ScriptAction>,
    pub probes: Vec<ScriptProbe>,
}

impl ScriptPluginManifest {
    /// The function `name`: its action, else its probe of that name, as a
    /// run looks them up.
    #[must_use]
    pub fn function(&self, name: &str) -> Option<Function<'_>> {
        let action = self
            .actions
            .iter()
            .find(|a| a.name == name)
            .map(|a| Function {
                script: &a.script,
                arguments: &a.arguments,
                programs: &a.programs,
                on_a_service: a.on_a_service,
                entry_names: a.entry_names.as_deref(),
                docker_socket: a.docker_socket,
            });
        action.or_else(|| {
            self.probes
                .iter()
                .find(|p| p.name == name)
                .map(|p| Function {
                    script: &p.script,
                    arguments: &p.arguments,
                    programs: &p.programs,
                    on_a_service: p.on_a_service,
                    entry_names: p.entry_names.as_deref(),
                    docker_socket: p.docker_socket,
                })
        })
    }
}

/// What the manifest says of one action or probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function<'a> {
    pub script: &'a PathBuf,
    pub arguments: &'a [ScriptArgument],
    pub programs: &'a [String],
    pub on_a_service: OnAService,
    pub entry_names: Option<&'a str>,
    pub docker_socket: bool,
}
