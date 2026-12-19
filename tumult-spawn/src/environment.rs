//! The environment of a program that Tumult starts for a step.
//!
//! A step never gets the environment of the process that starts it. It
//! gets a small one: a fixed `PATH`, `HOME` and `TMPDIR` in a folder of
//! its run, `LANG` and `LC_ALL`, the [`OPERATOR_SETTINGS`] of the bundled
//! plugins, the variables the operator lists under `step_env` in the tool
//! policy, and the values of the step itself.
//!
//! The lists of variables here are the one place that says which names a
//! step may never get or set, and which names a run never reads as a value
//! of the server.

use std::ffi::{OsStr, OsString};
use std::path::Path;

/// The folders of the `PATH` a step gets, in order. A folder that is not
/// there, or that the group or others may write, is left out.
#[cfg(not(target_os = "macos"))]
pub const STEP_PATH: &[&str] = &[
    "/usr/local/sbin",
    "/usr/local/bin",
    "/usr/sbin",
    "/usr/bin",
    "/sbin",
    "/bin",
];

/// The folders of the `PATH` a step gets, in order. A folder that is not
/// there, or that the group or others may write, is left out.
#[cfg(target_os = "macos")]
pub const STEP_PATH: &[&str] = &[
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];

/// The locale a step gets, in `LANG` and `LC_ALL`.
pub const STEP_LOCALE: &str = "C.UTF-8";

/// The variables Tumult sets for each step. The operator may not list them
/// under `step_env`; a step may set `HOME`, `TMPDIR`, `LANG` and `LC_ALL`
/// in its own `env`, never `PATH`.
pub const SET_BY_TUMULT: [&str; 5] = ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"];

/// The variables that the loader or a shell reads before the program runs.
/// A step never gets them and may not set them.
pub const LOADER_VARIABLES: [&str; 6] = [
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "BASH_ENV",
    "ENV",
    "IFS",
    "PYTHONPATH",
];

/// The settings of Tumult that the bundled plugins read from the
/// environment of the process: the program, the image or the folder a
/// plugin starts or uses, the files it writes when no argument names one,
/// and where the load driver sends its metrics. A step gets each of them
/// that the process has, as the operator set it, without a `step_env`
/// entry. An experiment can not set the ones that name what a plugin starts
/// or writes: the argument that would set one is refused. Any other
/// variable, such as `DOCKER_HOST`, reaches a step only through `step_env`.
pub const OPERATOR_SETTINGS: [&str; 13] = [
    "TUMULT_FAKETIME_CMD",
    "TUMULT_TARGET_CMD",
    "TUMULT_K6_BINARY",
    "TUMULT_KAFKA_DIR",
    "TUMULT_PUMBA_IMAGE",
    "TUMULT_STRESS_IMAGE",
    "TUMULT_K8S_NETEM_IMAGE",
    "TUMULT_K8S_STRESS_IMAGE",
    "TUMULT_K6_PIDFILE",
    "TUMULT_K6_OUT",
    "TUMULT_K6_RESULTS",
    "TUMULT_TW_STATE_DIR",
    "TUMULT_OTEL_ENDPOINT",
];

/// The starts of the names of more variables of the loader: every name that
/// starts with one of them is a variable of the loader.
pub const LOADER_PREFIXES: [&str; 2] = ["LD_", "DYLD_"];

/// The variables that Tumult and its services read for their own tokens,
/// passwords, keys, databases and policies. A run never reads one of them
/// as a value of the server, even when the operator lists it, and a step
/// never gets one. A test fails when the code reads a new variable of this
/// kind that is neither here nor decided otherwise.
pub const SERVICE_VARIABLES: [&str; 25] = [
    // The tool policy itself.
    "TUMULT_TOOL_POLICY",
    "TUMULT_TEST_SYSTEM_POLICY",
    // The lake and the analytics stores.
    "TUMULT_LAKE_PATH",
    "TUMULT_ANALYTICS_PATH",
    "TUMULT_CLICKHOUSE_URL",
    "TUMULT_CLICKHOUSE_USER",
    "TUMULT_CLICKHOUSE_PASSWORD",
    "TUMULT_CLICKHOUSE_DATABASE",
    // The daemon and its clients.
    "TUMULT_DAEMON_TOKEN",
    "TUMULT_DAEMON_CA_FILE",
    // MCP.
    "TUMULT_MCP_TOKEN",
    "TUMULT_MCP_AUTH_CONFIG",
    // Krönika.
    "KRONIKA_DB",
    "KRONIKA_LAKE_DIR",
    "KRONIKA_INGEST_TOKEN",
    "KRONIKA_BOOTSTRAP_TOKEN",
    "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
    "KRONIKA_TLS_KEY",
    "KRONIKA_TLS_CERT",
    "KRONIKA_LLM_API_KEY",
    "KRONIKA_AUTOPILOT_POLICY",
    // The models the services ask.
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    // The export of the telemetry of the services.
    "OTEL_EXPORTER_OTLP_HEADERS",
    "OTEL_EXPORTER_OTLP_CERTIFICATE",
];

/// Whether the loader or a shell reads `name` before the program runs.
#[must_use]
pub fn is_a_loader_variable(name: &str) -> bool {
    LOADER_VARIABLES.contains(&name)
        || LOADER_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// Whether Tumult or one of its services reads `name` for its own token,
/// password, key, database or policy.
#[must_use]
pub fn is_a_service_variable(name: &str) -> bool {
    SERVICE_VARIABLES.contains(&name)
}

/// Whether a step may set `name` in its own `env`: not a variable of the
/// loader, of a service, or the `PATH`.
#[must_use]
pub fn a_step_may_set(name: &str) -> bool {
    name != "PATH" && !is_a_loader_variable(name) && !is_a_service_variable(name)
}

/// Whether the operator may pass `name` from the environment of the
/// process to a step with `step_env`: a name a step may set, and not one
/// Tumult sets or passes by itself.
#[must_use]
pub fn may_pass(name: &str) -> bool {
    a_step_may_set(name) && !SET_BY_TUMULT.contains(&name) && !OPERATOR_SETTINGS.contains(&name)
}

/// The small environment of the steps of one run, before the values of a
/// step are added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepEnvironment {
    pairs: Vec<(OsString, OsString)>,
    passed: Vec<String>,
}

impl StepEnvironment {
    /// The environment of a step whose `HOME` is `home` and whose `TMPDIR`
    /// is `tmp`, with each variable of `step_env` that the process has and
    /// that [`may_pass`]. A name it may not pass is left out.
    #[must_use]
    pub fn new(home: &Path, tmp: &Path, step_env: &[String]) -> Self {
        let mut pairs = vec![
            (OsString::from("PATH"), step_path()),
            (OsString::from("HOME"), home.as_os_str().to_os_string()),
            (OsString::from("TMPDIR"), tmp.as_os_str().to_os_string()),
            (OsString::from("LANG"), OsString::from(STEP_LOCALE)),
            (OsString::from("LC_ALL"), OsString::from(STEP_LOCALE)),
        ];
        for name in OPERATOR_SETTINGS {
            if let Some(value) = std::env::var_os(name) {
                pairs.push((OsString::from(name), value));
            }
        }
        let passed = passed_names(step_env);
        for name in &passed {
            if let Some(value) = std::env::var_os(name) {
                pairs.push((OsString::from(name), value));
            }
        }
        Self { pairs, passed }
    }

    /// This environment with `folders` as its `PATH` in place of
    /// [`STEP_PATH`], as the operator lists them under `step_path` in the
    /// tool policy. A folder that is not there, or that the group
    /// or others may write, is left out. The experiment never sets it.
    #[must_use]
    pub fn with_path(mut self, folders: &[std::path::PathBuf]) -> Self {
        let kept: Vec<&std::path::PathBuf> = folders
            .iter()
            .filter(|folder| safe_folder(folder))
            .collect();
        let path = std::env::join_paths(kept).unwrap_or_default();
        if let Some(pair) = self.pairs.iter_mut().find(|(name, _)| name == "PATH") {
            pair.1 = path;
        }
        self
    }

    /// Each variable and its value, in the order they are set.
    pub fn pairs(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        self.pairs
            .iter()
            .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
    }

    /// The names of the variables of `step_env` that a step gets, in the
    /// order of the list.
    #[must_use]
    pub fn passed(&self) -> &[String] {
        &self.passed
    }
}

/// The names of `step_env` that a step gets: each that [`may_pass`] and
/// that this process has, once, in the order of the list.
#[must_use]
pub fn passed_names(step_env: &[String]) -> Vec<String> {
    let mut passed: Vec<String> = Vec::new();
    for name in step_env {
        if may_pass(name) && std::env::var_os(name).is_some() && !passed.contains(name) {
            passed.push(name.clone());
        }
    }
    passed
}

/// The `PATH` a step gets: each folder of [`STEP_PATH`] that is there and
/// that neither the group nor others may write.
#[must_use]
pub fn step_path() -> OsString {
    let folders: Vec<&str> = STEP_PATH
        .iter()
        .copied()
        .filter(|folder| safe_folder(Path::new(folder)))
        .collect();
    OsString::from(folders.join(":"))
}

/// Whether `folder` is a folder that neither its group nor others may
/// write.
fn safe_folder(folder: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(folder) else {
        return false;
    };
    if !metadata.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o022 == 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loader_variables_and_their_prefixes_are_refused() {
        for name in [
            "LD_PRELOAD",
            "LD_AUDIT",
            "DYLD_INSERT_LIBRARIES",
            "BASH_ENV",
            "ENV",
            "IFS",
            "PYTHONPATH",
        ] {
            assert!(is_a_loader_variable(name), "{name}");
            assert!(!a_step_may_set(name), "{name}");
            assert!(!may_pass(name), "{name}");
        }
        assert!(!is_a_loader_variable("OLD_PRELOAD"));
        assert!(!is_a_loader_variable("ENVIRONMENT"));
    }

    #[test]
    fn a_step_may_set_home_but_not_path_and_the_operator_passes_neither() {
        assert!(!a_step_may_set("PATH"));
        assert!(a_step_may_set("HOME"));
        assert!(!may_pass("HOME"));
        assert!(!may_pass("PATH"));
        assert!(may_pass("KUBECONFIG"));
        assert!(may_pass("DOCKER_HOST"), "passed only when listed");
        assert!(!may_pass("TUMULT_PUMBA_IMAGE"), "passed by itself");
    }

    #[test]
    fn a_service_variable_is_never_set_nor_passed() {
        for name in SERVICE_VARIABLES {
            assert!(is_a_service_variable(name), "{name}");
            assert!(!a_step_may_set(name), "{name}");
            assert!(!may_pass(name), "{name}");
        }
        assert!(!is_a_service_variable("DOCKER_HOST"));
    }

    #[test]
    fn the_step_path_has_no_folder_others_may_write() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o1777)).unwrap();
        let group = dir.path().join("group");
        std::fs::create_dir(&group).unwrap();
        std::fs::set_permissions(&group, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(!safe_folder(&open), "a folder anyone may write");
        assert!(!safe_folder(&group), "a folder its group may write");
        assert!(safe_folder(dir.path()));
        assert!(!safe_folder(Path::new("/no/such/folder")));
        let path = step_path();
        let path = path.to_string_lossy();
        assert!(!path.is_empty());
        for folder in path.split(':') {
            assert!(STEP_PATH.contains(&folder), "{folder}");
        }
    }

    #[test]
    fn a_step_environment_holds_the_base_and_the_listed_names_only() {
        let home = Path::new("/run-folder/home");
        let tmp = Path::new("/run-folder/tmp");
        let listed = vec![
            "PATH".to_string(),
            "LD_PRELOAD".to_string(),
            "TUMULT_DAEMON_TOKEN".to_string(),
            "STEP_ENVIRONMENT_NOT_SET_ANYWHERE_3C".to_string(),
        ];
        let environment = StepEnvironment::new(home, tmp, &listed);
        let names: Vec<&OsStr> = environment.pairs().map(|(name, _)| name).collect();
        assert_eq!(names, ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"]);
        assert!(environment.passed().is_empty());
        let home_value = environment
            .pairs()
            .find(|(name, _)| *name == "HOME")
            .map(|(_, value)| value.to_os_string());
        assert_eq!(home_value, Some(OsString::from("/run-folder/home")));
    }

    /// Cargo sets `CARGO_MANIFEST_DIR` for every test it runs.
    #[test]
    fn a_listed_name_the_process_has_is_passed_once() {
        let listed = vec![
            "CARGO_MANIFEST_DIR".to_string(),
            "CARGO_MANIFEST_DIR".to_string(),
            "STEP_ENVIRONMENT_NOT_SET_ANYWHERE_3C".to_string(),
        ];
        let environment = StepEnvironment::new(Path::new("/h"), Path::new("/t"), &listed);

        assert_eq!(passed_names(&listed), ["CARGO_MANIFEST_DIR"]);
        assert_eq!(environment.passed(), ["CARGO_MANIFEST_DIR"]);
        assert!(environment
            .pairs()
            .any(|(name, _)| name == "CARGO_MANIFEST_DIR"));
    }

    #[test]
    fn the_step_path_of_the_operator_replaces_the_path_only() {
        let dir = tempfile::tempdir().unwrap();
        let environment = StepEnvironment::new(Path::new("/h"), Path::new("/t"), &[])
            .with_path(&[dir.path().to_path_buf()]);
        let value = |wanted: &str| {
            environment
                .pairs()
                .find(|(name, _)| *name == wanted)
                .map(|(_, value)| value.to_os_string())
        };

        assert_eq!(value("PATH"), Some(dir.path().as_os_str().to_os_string()));
        assert_eq!(value("HOME"), Some(OsString::from("/h")));
    }
}
