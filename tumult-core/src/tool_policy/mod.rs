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
mod comments;
mod file;
mod folder;
#[cfg(test)]
mod function_tests;
mod http;
mod install_in;
mod judge;
mod load_script;
mod refusal;
mod roots;
mod service_entry;
#[cfg(test)]
mod service_entry_tests;
mod sources;
mod targets;
#[cfg(test)]
mod tests;
mod words;
mod written;

pub use cloud::{CloudEntry, CLOUD_DESTROYS, CLOUD_FUNCTIONS, CLOUD_PLUGIN, CLOUD_STARTS};
#[cfg(any(test, all(feature = "test-system-policy", debug_assertions)))]
pub use file::TEST_SYSTEM_POLICY_VARIABLE;
pub use file::{
    guard_place, is_a_function_name, is_a_variable_name, is_the_system_file, read_policy_bytes,
    system_policy, AllowedPlugin, AllowedRemote, AllowedStep, PolicyError, PolicyFile, Reader,
    POLICY_FILE_NAME, POLICY_VARIABLE, SYSTEM_POLICY,
};
pub use folder::{load_folder_refusal, refuse_system_folder, SYSTEM_FOLDERS};
pub use http::{
    address_kind, body_regex, body_regex_window, carries_server_value, is_a_client_header,
    is_a_header_token, AddressKind, HostPattern, HttpRule, HttpRules, Seat, BODY_REGEX_CAP,
    BODY_REGEX_SIZE, BODY_REGEX_WINDOW, CARRIES_SERVER_VALUE, HTTP_PLUGIN,
};
pub use install_in::{AskedBy, PackageRecord};
pub use judge::{
    is_a_control_argument, sets_a_control_variable, sets_a_refused_variable,
    sets_a_setting_of_the_service, AdminEntry, Image, PluginSource, Rule, StepFacts, Verdict,
};
pub use load_script::{files_folder, LoadCopy, LoadPlaces, ALLOW_LOAD_FOLDER, LOAD_SCRIPT_RULE};
pub use refusal::{
    file_arguments, for_the_service, AdminStep, Place, PlanRefusal, RefusedStep, HOW_TO_ALLOW,
    NOT_TAKEN,
};
pub use roots::{judge_root, refused_root, RefusedRoot, Roots, NEVER_LISTED};
pub use service_entry::{
    split_entry, ServiceEntry, EVERY_ADDRESS, EVERY_ADDRESS_ENTRIES, VALUE_ENTRIES,
};
pub use sources::{
    read_key_file, secret_folder_refusal, SourceRule, HOW_TO_ALLOW_ENV, HOW_TO_ALLOW_SECRET_FOLDER,
    SECRET_FILE_CAP,
};
pub use targets::{
    canonical_host, plain_target, PortArgument, TargetArgument, TargetKind, TargetPattern,
    NUMERIC_HOST_FORMS,
};
/// The target of a log event that holds a filled value: it stays in the
/// log of the service and is never exported.
pub use tumult_otel::logging::SERVICE_ONLY;
pub use words::RuleWords;
pub use written::{Written, WRITE_RULE};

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
    /// The name of each variable of the host the run read for its
    /// configuration and secrets. Never a value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_variables: Vec<String>,
    /// Each secret file the run read, as the experiment names it. Never its
    /// text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_files: Vec<String>,
    /// The name of each variable of `step_env` that the steps of the run
    /// got from the process that started them. Never a value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step_env: Vec<String>,
    /// Each package that Tumult installed for the run before its first
    /// step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<PackageRecord>,
}

/// What a run read of its host for its configuration and secrets: names
/// only, never a value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostRead {
    /// The name of each variable it read.
    pub variables: Vec<String>,
    /// Each secret file it read, as the experiment names it.
    pub files: Vec<String>,
}

impl ToolPolicyRecord {
    /// `record` with the names of what the run read of its host. A run
    /// that read nothing keeps `record` as it is.
    #[must_use]
    pub fn with_host_read(record: Option<Self>, read: &HostRead) -> Option<Self> {
        if read.variables.is_empty() && read.files.is_empty() {
            return record;
        }
        let mut record = record.unwrap_or_default();
        record.host_variables.clone_from(&read.variables);
        record.secret_files.clone_from(&read.files);
        Some(record)
    }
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
    /// More folders of Tumult itself, which the server that reads this
    /// policy knows: no secret folder holds, lies above or lies in one.
    own: Vec<PathBuf>,
    /// The line of each entry of `service_functions` in the file.
    function_lines: Vec<usize>,
    /// The environment of the run, as its operator or the daemon names it.
    /// Never one that only the experiment names.
    environment: Option<String>,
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
            own: Vec::new(),
            function_lines: Vec::new(),
            environment: None,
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
        Self::load_first_on(&reader.candidates()?, seat)
    }

    /// The policy of the first file of `candidates` that exists, for a
    /// service.
    ///
    /// # Errors
    ///
    /// As [`ToolPolicy::load`].
    pub fn load_first(candidates: &[PathBuf]) -> Result<Self, PolicyError> {
        Self::load_first_on(candidates, Seat::Service)
    }

    /// The policy of the first file of `candidates` that exists, for
    /// `seat`.
    ///
    /// # Errors
    ///
    /// As [`ToolPolicy::load`].
    pub fn load_first_on(candidates: &[PathBuf], seat: Seat) -> Result<Self, PolicyError> {
        for path in candidates {
            if let Some(policy) = Self::read(path, seat)? {
                return Ok(policy.on_seat(seat));
            }
        }
        Ok(Self::without_file().on_seat(seat))
    }

    /// The policy of the file at `path`, or `None` when there is no file.
    /// On a service the file holds no entry of `http_hosts` that names
    /// every port of this machine.
    fn read(path: &Path, seat: Seat) -> Result<Option<Self>, PolicyError> {
        let Some(bytes) = file::read_guarded(path)? else {
            return Ok(None);
        };
        let invalid = |reason| PolicyError::Invalid {
            path: path.to_path_buf(),
            reason,
        };
        let file = PolicyFile::from_bytes(&bytes).map_err(invalid)?;
        if seat == Seat::Service {
            file.check_on_a_service(&bytes).map_err(invalid)?;
        }
        let roots = roots::Roots::of_this_service(Some(path));
        if let Some(reason) = file.secret_sources.iter().find_map(|folder| {
            roots::refused_root(Path::new(folder), &roots)
                .map(|reason| format!("{folder} may not be a secret folder: {reason}"))
        }) {
            return Err(PolicyError::Invalid {
                path: path.to_path_buf(),
                reason,
            });
        }
        let function_lines =
            file::item_lines(&String::from_utf8_lossy(&bytes), "service_functions");
        Ok(Some(Self {
            file,
            source: Some((path.to_path_buf(), file::sha256_hex(&bytes))),
            seat: Seat::Service,
            own: Vec::new(),
            function_lines,
            environment: None,
        }))
    }

    /// This policy, unless an entry of `service_functions` names a plugin
    /// that `functions` knows and a function it does not have: `functions`
    /// gives the functions of a plugin, or `None` for a plugin it does not
    /// know, such as one of an admin folder.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError::Invalid`], with the line of the entry.
    pub fn refuse_unknown_functions(
        self,
        functions: impl Fn(&str) -> Option<Vec<String>>,
    ) -> Result<Self, PolicyError> {
        for (index, entry) in self.file.service_functions.iter().enumerate() {
            let named = entry
                .split_once(':')
                .map_or(entry.as_str(), |(named, _)| named);
            let Some((plugin, function)) = named.split_once('/') else {
                continue;
            };
            let Some(known) = functions(plugin) else {
                continue;
            };
            if known.iter().any(|name| name == function) {
                continue;
            }
            let reason = format!(
                "the service_functions entry {entry:?} names no function of the bundled plugin \
                 {plugin}. `tumult discover` lists its functions"
            );
            let reason = match self.function_lines.get(index) {
                Some(line) => format!("line {line}: {reason}"),
                None => reason,
            };
            return Err(PolicyError::Invalid {
                path: self.path().map(Path::to_path_buf).unwrap_or_default(),
                reason,
            });
        }
        Ok(self)
    }

    /// The same policy, for the steps that `seat` runs.
    #[must_use]
    pub fn on_seat(self, seat: Seat) -> Self {
        Self { seat, ..self }
    }

    /// This policy with `folder` as one more folder of Tumult itself: no
    /// secret folder holds it, lies above it or lies in it.
    #[must_use]
    pub fn with_own_folder(mut self, folder: &Path) -> Self {
        self.own.push(folder.to_path_buf());
        self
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

    /// The variables a step gets from the environment of the process that
    /// starts it, as the policy file lists them under `step_env`.
    #[must_use]
    pub fn step_env(&self) -> &[String] {
        &self.file.step_env
    }

    /// The folders of the `PATH` of a step, as the policy file lists them
    /// under `step_path`; none for the system folders.
    #[must_use]
    pub fn step_path(&self) -> Vec<std::path::PathBuf> {
        self.file
            .step_path
            .iter()
            .map(std::path::PathBuf::from)
            .collect()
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
