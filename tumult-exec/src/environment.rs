//! The folder of one run and the small environment its steps get.
//!
//! A step never gets the environment of the process that starts it: see
//! [`tumult_core::spawn::environment`]. Its `HOME` and `TMPDIR` are folders of the
//! run, in the temp folder of the system, that only the owner may use. The
//! folder is removed when the executor of the run is dropped.

use std::sync::OnceLock;

use tumult_core::spawn::environment::StepEnvironment;

/// What a step is told when the folder of its run can not be made.
pub(crate) const FOLDER_NOT_MADE: &str =
    "the folder of the run could not be made; the log of the service says why";

/// The folder and the environment of the steps of one run, made when the
/// first step starts a program.
pub(crate) struct RunEnvironment {
    /// The names the operator lists under `step_env`.
    step_env: Vec<String>,
    /// The folders of the `PATH` of the steps, when not the fixed ones.
    path: Option<Vec<std::path::PathBuf>>,
    made: OnceLock<Result<Made, String>>,
}

struct Made {
    /// Held so the folder lives as long as the run.
    _folder: tempfile::TempDir,
    environment: StepEnvironment,
}

impl RunEnvironment {
    /// The environment of a run whose policy lists `step_env`.
    pub(crate) fn new(step_env: &[String], path: Option<Vec<std::path::PathBuf>>) -> Self {
        Self {
            step_env: step_env.to_vec(),
            path,
            made: OnceLock::new(),
        }
    }

    /// The environment of a step of the run, its folder made the first
    /// time.
    ///
    /// # Errors
    ///
    /// Why the folder of the run can not be made.
    pub(crate) fn get(&self) -> Result<&StepEnvironment, String> {
        self.made
            .get_or_init(|| make(&self.step_env, self.path.as_deref()))
            .as_ref()
            .map(|made| &made.environment)
            .map_err(Clone::clone)
    }
}

/// Make the folder of a run, with `home` and `tmp` in it, for its owner
/// only.
fn make(step_env: &[String], path: Option<&[std::path::PathBuf]>) -> Result<Made, String> {
    // The error can name a folder of the host: it goes to the log of the
    // service, and the step gets fixed words.
    let failed = |error: std::io::Error| {
        tracing::error!(
            name: "run.folder_not_made",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { reason = %error },
            "the folder of a run could not be made"
        );
        FOLDER_NOT_MADE.to_string()
    };
    let mut builder = tempfile::Builder::new();
    builder.prefix("tumult-run-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let folder = builder.tempdir().map_err(failed)?;
    let home = folder.path().join("home");
    let tmp = folder.path().join("tmp");
    for made in [&home, &tmp] {
        std::fs::create_dir(made).map_err(failed)?;
    }
    let environment = StepEnvironment::new(&home, &tmp, step_env);
    Ok(Made {
        environment: match path {
            Some(folders) => environment.with_path(folders),
            None => environment,
        },
        _folder: folder,
    })
}
