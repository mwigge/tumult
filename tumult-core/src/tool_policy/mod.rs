//! What a step may run: the tools Tumult provides, and what the admin
//! adds in one policy file.
//!
//! Without a policy file, a step may run a native action or a script plugin
//! bundled in the binary. A `process` step, an SSH command, a script
//! plugin of another folder and an image of your own each need an exact
//! entry in the policy file of the admin. There is no switch that turns the
//! policy off.
//!
//! [`ToolPolicy::judge`] judges one provider. The engine judges the whole
//! plan before the first step, and the executor judges each step again
//! when it starts.

mod cloud;
mod file;
mod folder;
mod http;
mod judge;
mod load_script;
mod refusal;
mod targets;
#[cfg(test)]
mod tests;

pub use cloud::{CloudEntry, CLOUD_DESTROYS, CLOUD_FUNCTIONS, CLOUD_PLUGIN, CLOUD_STARTS};
#[cfg(any(test, all(feature = "test-system-policy", debug_assertions)))]
pub use file::TEST_SYSTEM_POLICY_VARIABLE;
pub use file::{
    guard_place, read_policy_bytes, system_policy, AllowedPlugin, AllowedRemote, AllowedStep,
    PolicyError, PolicyFile, Reader, POLICY_FILE_NAME, POLICY_VARIABLE, SYSTEM_POLICY,
};
pub use folder::{refuse_system_folder, SYSTEM_FOLDERS};
pub use http::{
    body_regex, body_regex_window, carries_server_value, is_a_client_header, is_a_header_token,
    HostPattern, HttpRule, HttpRules, Seat, BODY_REGEX_CAP, BODY_REGEX_SIZE, BODY_REGEX_WINDOW,
    CARRIES_SERVER_VALUE, HTTP_PLUGIN,
};
pub use judge::{
    is_a_control_argument, sets_a_control_variable, AdminEntry, Image, PluginSource, Rule,
    StepFacts, Verdict,
};
pub use load_script::{files_folder, LoadPlaces, ALLOW_LOAD_FOLDER, LOAD_SCRIPT_RULE};
pub use refusal::{Place, PlanRefusal, RefusedStep, HOW_TO_ALLOW, HOW_TO_ALLOW_HOST};
pub use targets::{
    canonical_host, plain_target, PortArgument, TargetArgument, TargetKind, TargetPattern,
    NUMERIC_HOST_FORMS,
};
/// The target of a log event that holds a filled value: it stays in the
/// log of the service and is never exported.
pub use tumult_otel::logging::SERVICE_ONLY;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What a journal records of the tool policy of its run: the digest of the
/// policy file, each step that ran under an entry of the admin, and each
/// script plugin the plan uses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPolicyRecord {
    /// The SHA-256 of the policy file. Empty when the run had no policy
    /// file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub digest: String,
    /// One line for each step that ran under an entry of the admin, not as
    /// a tool Tumult provides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub admin_steps: Vec<String>,
    /// Each script plugin the plan uses: its name, where it came from and
    /// the digest of its tree. Empty in a journal written before 3.1.2.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<PluginRecord>,
}

/// One script plugin a run used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRecord {
    /// The name in its manifest.
    pub name: String,
    /// `bundled`, or `admin folder`; the CLI adds the folder:
    /// `admin folder <folder>`.
    pub origin: String,
    /// The SHA-256 of its tree, as 64 hex digits.
    pub tree_sha256: String,
}

/// The tool policy of one run: the policy file of the admin, if there is
/// one. The bundled script plugins are in the binary.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolPolicy {
    file: PolicyFile,
    /// Where the policy file was read, and the SHA-256 of its bytes.
    source: Option<(PathBuf, String)>,
    /// Who runs the steps: the CLI, or a service.
    seat: Seat,
}

impl ToolPolicy {
    /// The policy when the admin wrote no policy file: native actions and
    /// the bundled script plugins only.
    #[must_use]
    pub fn without_file() -> Self {
        Self {
            file: PolicyFile::default(),
            source: None,
            seat: Seat::Service,
        }
    }

    /// The policy that `reader` finds: the first policy file of
    /// [`Reader::candidates`] that exists, else none. The seat is the CLI
    /// for [`Reader::Cli`], else a service.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError`] when a policy file exists but can not be
    /// read, others can write it, or it does not parse. A run is then
    /// refused.
    pub fn load(reader: &Reader) -> Result<Self, PolicyError> {
        let seat = match reader {
            Reader::Cli => Seat::Cli,
            Reader::Service { .. } => Seat::Service,
        };
        Ok(Self::load_first(&reader.candidates()?)?.on_seat(seat))
    }

    /// The policy of the first file of `candidates` that exists, for a
    /// service.
    ///
    /// # Errors
    ///
    /// As [`ToolPolicy::load`].
    pub fn load_first(candidates: &[PathBuf]) -> Result<Self, PolicyError> {
        for path in candidates {
            if let Some(policy) = Self::read(path)? {
                return Ok(policy);
            }
        }
        Ok(Self::without_file())
    }

    /// The policy of the file at `path`, or `None` when there is no file.
    fn read(path: &Path) -> Result<Option<Self>, PolicyError> {
        let Some(bytes) = file::read_guarded(path)? else {
            return Ok(None);
        };
        let file = PolicyFile::from_bytes(&bytes).map_err(|reason| PolicyError::Invalid {
            path: path.to_path_buf(),
            reason,
        })?;
        Ok(Some(Self {
            file,
            source: Some((path.to_path_buf(), file::sha256_hex(&bytes))),
            seat: Seat::Service,
        }))
    }

    /// The same policy, for the steps that `seat` runs.
    #[must_use]
    pub fn on_seat(self, seat: Seat) -> Self {
        Self { seat, ..self }
    }

    /// Who runs the steps of this policy.
    #[must_use]
    pub fn seat(&self) -> Seat {
        self.seat
    }

    /// The rules for an HTTP step: the hosts of `http_hosts`, for the seat
    /// of this policy.
    #[must_use]
    pub fn http_rules(&self) -> HttpRules {
        HttpRules::new(&self.file.http_hosts, self.seat)
    }

    /// The policy file, as the admin wrote it.
    #[must_use]
    pub fn file(&self) -> &PolicyFile {
        &self.file
    }

    /// Where the policy file was read, when there is one.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|(path, _)| path.as_path())
    }

    /// The SHA-256 of the policy file, when there is one. A journal records
    /// it.
    #[must_use]
    pub fn digest(&self) -> Option<&str> {
        self.source.as_ref().map(|(_, digest)| digest.as_str())
    }

    /// Each `allow_plugins` folder of the policy file and the digest it
    /// lists for its tree.
    #[must_use]
    pub fn admin_plugin_folders(&self) -> Vec<(PathBuf, String)> {
        self.file
            .allow_plugins
            .iter()
            .map(|entry| (entry.folder.clone(), entry.tree_sha256.clone()))
            .collect()
    }
}
