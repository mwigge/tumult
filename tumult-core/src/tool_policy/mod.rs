//! What a step may run: the tools Tumult provides, and what the admin
//! adds in one policy file.
//!
//! Without a policy file, a step may run a native action or a script plugin
//! of the bundled plugin folder. A `process` step, an SSH command, a script
//! plugin of another folder and an image of your own each need an exact
//! entry in the policy file of the admin. There is no switch that turns the
//! policy off.
//!
//! [`ToolPolicy::judge`] judges one provider. The engine judges the whole
//! plan before the first step, and the executor judges each step again
//! when it starts.

mod file;
mod http;
mod judge;
mod refusal;
#[cfg(test)]
mod tests;

#[cfg(any(test, all(feature = "test-system-policy", debug_assertions)))]
pub use file::TEST_SYSTEM_POLICY_VARIABLE;
pub use file::{
    guard_place, read_policy_bytes, system_policy, AllowedPlugin, AllowedRemote, AllowedStep,
    PolicyError, PolicyFile, Reader, POLICY_FILE_NAME, POLICY_VARIABLE, SYSTEM_POLICY,
};
pub use http::{
    body_regex, body_regex_window, carries_server_value, is_a_client_header, is_a_header_token,
    HostPattern, HttpRule, HttpRules, Seat, BODY_REGEX_CAP, BODY_REGEX_SIZE, BODY_REGEX_WINDOW,
    CARRIES_SERVER_VALUE, HTTP_PLUGIN,
};
pub use judge::{
    is_a_control_argument, sets_a_control_variable, AdminEntry, Image, Rule, StepFacts, Verdict,
};
pub use refusal::{Place, PlanRefusal, RefusedStep, HOW_TO_ALLOW, HOW_TO_ALLOW_HOST};
/// The target of a log event that holds a filled value: it stays in the
/// log of the service and is never exported.
pub use tumult_otel::logging::SERVICE_ONLY;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What a journal records of the tool policy of its run: the digest of the
/// policy file, and each step that ran under an entry of the admin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPolicyRecord {
    /// The SHA-256 of the policy file.
    pub digest: String,
    /// One line for each step that ran under an entry of the admin, not as
    /// a tool Tumult provides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub admin_steps: Vec<String>,
}

/// The tool policy of one run: the policy file of the admin, if there is
/// one, and the bundled plugin folders.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolPolicy {
    file: PolicyFile,
    /// Where the policy file was read, and the SHA-256 of its bytes.
    source: Option<(PathBuf, String)>,
    /// The folders of the bundled script plugins, canonical.
    bundled: Vec<PathBuf>,
    /// Who runs the steps: the CLI, or a service.
    seat: Seat,
}

impl ToolPolicy {
    /// The policy when the admin wrote no policy file: native actions and
    /// the script plugins of `bundled` only.
    #[must_use]
    pub fn without_file(bundled: Vec<PathBuf>) -> Self {
        Self {
            file: PolicyFile::default(),
            source: None,
            bundled: canonical(bundled),
            seat: Seat::Service,
        }
    }

    /// The policy that `reader` finds: the first policy file of
    /// [`Reader::candidates`] that exists, else none. The bundled plugin
    /// folders are the folders of `TUMULT_PLUGIN_PATH`, which the operator
    /// sets for Tumult. The seat is the CLI for [`Reader::Cli`], else a
    /// service.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError`] when a policy file exists but can not be
    /// read, others can write it, or it does not parse. A run is then
    /// refused.
    pub fn load(reader: &Reader) -> Result<Self, PolicyError> {
        let bundled = std::env::var_os("TUMULT_PLUGIN_PATH")
            .map(|paths| std::env::split_paths(&paths).collect())
            .unwrap_or_default();
        let seat = match reader {
            Reader::Cli => Seat::Cli,
            Reader::Service { .. } => Seat::Service,
        };
        Ok(Self::load_first(&reader.candidates()?, bundled)?.on_seat(seat))
    }

    /// The policy of the first file of `candidates` that exists, with the
    /// script plugins of `bundled`, for a service.
    ///
    /// # Errors
    ///
    /// As [`ToolPolicy::load`].
    pub fn load_first(candidates: &[PathBuf], bundled: Vec<PathBuf>) -> Result<Self, PolicyError> {
        for path in candidates {
            if let Some(policy) = Self::read(path, &bundled)? {
                return Ok(policy);
            }
        }
        Ok(Self::without_file(bundled))
    }

    /// The policy of the file at `path`, or `None` when there is no file.
    fn read(path: &Path, bundled: &[PathBuf]) -> Result<Option<Self>, PolicyError> {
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
            bundled: canonical(bundled.to_vec()),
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

    /// The folders of the bundled script plugins.
    #[must_use]
    pub fn bundled_folders(&self) -> &[PathBuf] {
        &self.bundled
    }
}

/// Each folder that exists, as its canonical path, so a plugin root
/// compares equal.
fn canonical(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    folders
        .into_iter()
        .filter_map(|folder| folder.canonicalize().ok())
        .collect()
}
