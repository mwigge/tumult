//! The environment a load driver starts with.
//!
//! k6 and oha start as a step does (see
//! [`crate::spawn::environment`]): the environment is cleared, and they get
//! the fixed `PATH` (or the `step_path` of the tool policy), a `HOME` and a
//! `TMPDIR` in a folder of their own, the locale, and the variables the
//! operator lists under `step_env`. The driver adds the values it sets
//! itself. Nothing else of the process that starts them reaches them: a
//! proxy, for one, is the choice of the operator through `step_env`.

use std::path::PathBuf;

use super::claim::{self, Claim};

use crate::spawn::environment::RunFolder;
use crate::tool_policy::ToolPolicy;

/// What the environment of a load driver is made from: the `step_env` and
/// the `step_path` of the tool policy, and the folder where a service
/// claims the driver.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriverEnvironment {
    step_env: Vec<String>,
    path: Option<Vec<PathBuf>>,
    claims: Option<PathBuf>,
}

impl DriverEnvironment {
    /// The environment of a driver under `policy`.
    #[must_use]
    pub fn of(policy: &ToolPolicy) -> Self {
        let path = policy.step_path();
        Self {
            step_env: policy.step_env().to_vec(),
            path: (!path.is_empty()).then_some(path),
            claims: None,
        }
    }

    /// The environment of a driver that is claimed in the folder `claims`
    /// of its run while it runs. `None` claims nothing.
    #[must_use]
    pub fn claimed_in(self, claims: Option<PathBuf>) -> Self {
        Self { claims, ..self }
    }

    /// Make `command` start its driver in a session of its own, when it is
    /// claimed. Whether it is.
    pub(crate) fn lead_a_session(&self, command: &mut std::process::Command) -> bool {
        let Some(claims) = &self.claims else {
            return false;
        };
        claim::lead_a_session(command, claims);
        true
    }

    /// Claim the driver `child`, just started. One that can not be claimed
    /// is ended: a crash would leave it running with nobody to know.
    ///
    /// # Errors
    ///
    /// Why the claim can not be written.
    pub(crate) fn claim(&self, child: &mut std::process::Child) -> Result<Option<Claim>, String> {
        let Some(claims) = &self.claims else {
            return Ok(None);
        };
        Claim::write(claims, child.id())
            .map(Some)
            .inspect_err(|_| super::oha::kill_tree(child))
    }

    /// Make the folder of one start of a driver. The folder is removed
    /// when the result is dropped, so it is held for as long as the driver
    /// runs.
    ///
    /// # Errors
    ///
    /// Why the folder can not be made.
    pub(crate) fn make(&self) -> Result<RunFolder, String> {
        RunFolder::make(&self.step_env, self.path.as_deref())
            .map_err(|e| format!("the folder of the load driver could not be made: {e}"))
    }
}

/// Clear the environment of `command` and give it the environment of a
/// driver in `folder`.
pub(crate) fn apply(command: &mut std::process::Command, folder: &RunFolder) {
    command.env_clear();
    for (name, value) in folder.environment().clone().for_a_driver().pairs() {
        command.env(name, value);
    }
}
