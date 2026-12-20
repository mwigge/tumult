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

use crate::spawn::environment::RunFolder;
use crate::tool_policy::ToolPolicy;

/// What the environment of a load driver is made from: the `step_env` and
/// the `step_path` of the tool policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriverEnvironment {
    step_env: Vec<String>,
    path: Option<Vec<PathBuf>>,
}

impl DriverEnvironment {
    /// The environment of a driver under `policy`.
    #[must_use]
    pub fn of(policy: &ToolPolicy) -> Self {
        let path = policy.step_path();
        Self {
            step_env: policy.step_env().to_vec(),
            path: (!path.is_empty()).then_some(path),
        }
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
