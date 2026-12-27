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
pub const LOADER_VARIABLES: [&str; 7] = [
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "GLIBC_TUNABLES",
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
///
/// The argument rules of the plugins name the settings they leave to the
/// operator from this list too.
pub const OPERATOR_SETTINGS: [&str; 13] = [
    "TUMULT_FAKETIME_CMD",
    "TUMULT_TARGET_CMD",
    "TUMULT_K6_BINARY",
    "TUMULT_KAFKA_DIR",
    PUMBA_IMAGE,
    STRESS_IMAGE,
    K8S_NETEM_IMAGE,
    K8S_STRESS_IMAGE,
    "TUMULT_K6_PIDFILE",
    K6_OUT,
    "TUMULT_K6_RESULTS",
    "TUMULT_TW_STATE_DIR",
    "TUMULT_OTEL_ENDPOINT",
];

/// The image of Pumba, a setting of the operator.
pub const PUMBA_IMAGE: &str = "TUMULT_PUMBA_IMAGE";
/// The image of the stress tool Pumba starts, a setting of the operator.
pub const STRESS_IMAGE: &str = "TUMULT_STRESS_IMAGE";
/// The image `pod_network_latency` starts, a setting of the operator.
pub const K8S_NETEM_IMAGE: &str = "TUMULT_K8S_NETEM_IMAGE";
/// The image `pod_stress` starts, a setting of the operator.
pub const K8S_STRESS_IMAGE: &str = "TUMULT_K8S_STRESS_IMAGE";
/// Where k6 sends its results when no argument names it, a setting of the
/// operator.
pub const K6_OUT: &str = "TUMULT_K6_OUT";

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
    is_one_of(name, &LOADER_VARIABLES) || starts_with_one_of(name, &LOADER_PREFIXES)
}

/// Whether `name` is one of `names`, in any case: Windows reads the name of
/// a variable in any case, and a list kept by case alone is easy to miss.
fn is_one_of(name: &str, names: &[&str]) -> bool {
    names.iter().any(|listed| listed.eq_ignore_ascii_case(name))
}

/// Whether `name` starts with one of `prefixes`, in any case.
fn starts_with_one_of(name: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| {
        name.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    })
}

/// Whether Tumult or one of its services reads `name` for its own token,
/// password, key, database or policy.
#[must_use]
pub fn is_a_service_variable(name: &str) -> bool {
    is_one_of(name, &SERVICE_VARIABLES)
}

/// The variables of Tumult and its services that a run may read when the
/// operator lists them: each only names where a run is, and is in the log
/// of every service anyway.
pub const HARMLESS_TUMULT_VARIABLES: [&str; 1] = ["TUMULT_ENVIRONMENT"];

/// The starts of the names of the variables of Tumult and its services. A
/// run never reads one, unless it is in [`HARMLESS_TUMULT_VARIABLES`].
pub const TUMULT_PREFIXES: [&str; 3] = ["TUMULT_", "TUMULTD_", "KRONIKA_"];

/// The variables that change how a shell, a language runtime, a tool, the
/// C library, TLS or a proxy behaves, besides those of
/// [`KEPT_PREFIXES`]. An experiment never sets one in the `env` of a step;
/// the operator may pass one with `step_env`.
pub const KEPT_FROM_EXPERIMENTS: [&str; 41] = [
    // Shells.
    "SHELLOPTS",
    "BASHOPTS",
    "PS4",
    "PROMPT_COMMAND",
    "CDPATH",
    "GLOBIGNORE",
    "HOME",
    "TMPDIR",
    "SHELL",
    "ZDOTDIR",
    // Language runtimes, but those of Python: see [`KEPT_PREFIXES`].
    "PERL5LIB",
    "PERL5OPT",
    "PERL5DB",
    "RUBYOPT",
    "RUBYLIB",
    "NODE_OPTIONS",
    "NODE_PATH",
    "NODE_EXTRA_CA_CERTS",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    // Tools.
    "KUBECONFIG",
    // The C library and the locale.
    "HOSTALIASES",
    "RES_OPTIONS",
    "LOCPATH",
    "NLSPATH",
    "GCONV_PATH",
    "TZDIR",
    "LOCALDOMAIN",
    // TLS and proxies.
    "CURL_CA_BUNDLE",
    "REQUESTS_CA_BUNDLE",
    "SSLKEYLOGFILE",
    "http_proxy",
    "HTTP_PROXY",
    "https_proxy",
    "HTTPS_PROXY",
    "ftp_proxy",
    "FTP_PROXY",
    "all_proxy",
    "ALL_PROXY",
    "no_proxy",
    "NO_PROXY",
];

/// The starts of the names an experiment never sets in the `env` of a
/// step: Python, tool families (git, ssh, docker), the allocator, the
/// certificates of TLS, k6 and OpenTelemetry. A `TUMULT_*` name stays open
/// to a step of the CLI, as the bundled plugins read their settings from
/// one, but for the variables of the services; see
/// [`a_service_step_may_set`] for a step of a service.
pub const KEPT_PREFIXES: [&str; 8] = [
    "PYTHON",
    "GIT_",
    "SSH_",
    "DOCKER_",
    "MALLOC_",
    "SSL_CERT_",
    "K6_",
    "OTEL_",
];

/// Whether `name` is the name of a variable: `[A-Za-z_][A-Za-z0-9_]*`. A
/// pattern is not a name.
#[must_use]
pub fn is_a_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether a run never reads `name` as a value of the server, even when
/// the operator lists it under `env_names`, and never passes it to a step:
/// a variable of a service, a header, a key or a certificate file of the export of the
/// telemetry of the services, or a variable of Tumult or its services that
/// is not in [`HARMLESS_TUMULT_VARIABLES`].
#[must_use]
pub fn a_run_never_reads(name: &str) -> bool {
    is_a_service_variable(name)
        || is_an_export_credential(&name.to_ascii_uppercase())
        || (starts_with_one_of(name, &TUMULT_PREFIXES)
            && !is_one_of(name, &HARMLESS_TUMULT_VARIABLES))
}

/// Whether `name` is a header, or names a key or a certificate file, of an
/// OTLP exporter, for all signals or for one: see [`EXPORT_FILES`].
#[must_use]
pub fn is_an_export_credential(name: &str) -> bool {
    export_setting(name).is_some_and(|rest| rest == "HEADERS" || EXPORT_FILES.contains(&rest))
}

/// The settings of an OTLP exporter that name a file, after
/// `OTEL_EXPORTER_OTLP_` and the signal, if one: its client key, its client
/// certificate and the certificate it trusts.
pub const EXPORT_FILES: [&str; 3] = ["CLIENT_KEY", "CLIENT_CERTIFICATE", "CERTIFICATE"];

/// Whether `name` names a key or a certificate file of an OTLP exporter,
/// for all signals or for one.
#[must_use]
pub fn names_a_file_of_the_exporter(name: &str) -> bool {
    export_setting(name).is_some_and(|rest| EXPORT_FILES.contains(&rest))
}

/// The setting `name` names of an OTLP exporter, without
/// `OTEL_EXPORTER_OTLP_` and the signal (`TRACES_`, `METRICS_`, `LOGS_`).
fn export_setting(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("OTEL_EXPORTER_OTLP_")?;
    Some(
        ["TRACES_", "METRICS_", "LOGS_"]
            .iter()
            .find_map(|signal| rest.strip_prefix(signal))
            .unwrap_or(rest),
    )
}

/// Whether an experiment may not set `name` in the `env` of a step,
/// though the operator may pass it: see [`KEPT_FROM_EXPERIMENTS`] and
/// [`KEPT_PREFIXES`]. The files of a postgres client (`PGPASSFILE`,
/// `PGSERVICEFILE`, ...) are kept too.
fn kept_from_experiments(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    is_one_of(name, &KEPT_FROM_EXPERIMENTS)
        || starts_with_one_of(name, &KEPT_PREFIXES)
        || (upper.starts_with("PG") && upper.ends_with("FILE"))
}

/// Whether `name` is a variable and none of the loader, of a service, of
/// the mark of an entry of a program ([`ENTRY_MARK_PREFIX`]), or the
/// `PATH`.
fn may_reach_a_step(name: &str) -> bool {
    is_a_variable_name(name)
        && !name.eq_ignore_ascii_case("PATH")
        && !is_a_loader_variable(name)
        && !is_a_service_variable(name)
        && !starts_with_one_of(name, &[ENTRY_MARK_PREFIX])
}

/// The folders Tumult names for a step of a run by itself: the folder of
/// the run and the folder of the files a step names.
pub const SET_FOR_A_RUN: [&str; 2] = [RUN_DIR, FILES_DIR];

/// The folder of the run of a script step: the private copy of its
/// plugins, beside the folder of its programs. Removed with the run.
pub const RUN_DIR: &str = "TUMULT_RUN_DIR";

/// The folder for the files a step names. Without it the folder is
/// `.tumult/files` in the home folder.
pub const FILES_DIR: &str = "TUMULT_FILES_DIR";

/// The start of the name in which the entry of a program of a script step
/// keeps its mark, one name for each program. A step never sets one and
/// the operator never passes one: only the entry does.
pub const ENTRY_MARK_PREFIX: &str = "TUMULT_ENTRY_";

/// The starts of the names under which the CLI gives a step the values of
/// its configuration and secrets.
pub const VALUE_PREFIXES: [&str; 2] = ["TUMULT_CONFIG_", "TUMULT_SECRET_"];

/// Whether a step of a service may set `name`: as [`a_step_may_set`], and
/// not a setting of the operator ([`OPERATOR_SETTINGS`]), a folder Tumult
/// names for the run ([`SET_FOR_A_RUN`]), nor a name of a value of the
/// configuration or the secrets ([`VALUE_PREFIXES`]). On a service those
/// are the operator's, and an `allow_steps` entry does not change that.
#[must_use]
pub fn a_service_step_may_set(name: &str) -> bool {
    a_step_may_set(name)
        && !is_one_of(name, &OPERATOR_SETTINGS)
        && !names_a_folder_or_a_value_of_the_run(name)
}

/// Whether `name` is a folder Tumult names for a run ([`SET_FOR_A_RUN`]) or
/// a name of a value of its configuration or secrets ([`VALUE_PREFIXES`]).
#[must_use]
pub fn names_a_folder_or_a_value_of_the_run(name: &str) -> bool {
    is_one_of(name, &SET_FOR_A_RUN) || starts_with_one_of(name, &VALUE_PREFIXES)
}

/// Whether a step may set `name` in its own `env`: a variable name, not a
/// variable of the loader or of a service, not the `PATH`, and none that
/// changes how a program behaves (see [`KEPT_FROM_EXPERIMENTS`]).
#[must_use]
pub fn a_step_may_set(name: &str) -> bool {
    may_reach_a_step(name) && !kept_from_experiments(name)
}

/// Whether the operator may pass `name` from the environment of the
/// process to a step with `step_env`: a variable name, not a variable of
/// the loader, of a service or of Tumult, and not one Tumult sets or passes
/// by itself. A name an experiment may not set, such as a proxy, may be
/// passed.
#[must_use]
pub fn may_pass(name: &str) -> bool {
    may_reach_a_step(name)
        && !a_run_never_reads(name)
        && !is_one_of(name, &SET_BY_TUMULT)
        && !is_one_of(name, &OPERATOR_SETTINGS)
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
        let path = listed_path(folders);
        if let Some(pair) = self.pairs.iter_mut().find(|(name, _)| name == "PATH") {
            pair.1 = path;
        }
        self
    }

    /// This environment without the settings of [`OPERATOR_SETTINGS`]:
    /// the environment of a program Tumult itself drives, such as a load
    /// driver, which reads none of them.
    #[must_use]
    pub fn for_a_driver(mut self) -> Self {
        self.pairs
            .retain(|(name, _)| !OPERATOR_SETTINGS.iter().any(|setting| name == setting));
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

/// The folder of one run, for its owner only, with the `HOME` and the
/// `TMPDIR` of its programs in it, and the environment they get. The folder
/// is removed when this is dropped.
#[derive(Debug)]
pub struct RunFolder {
    folder: std::path::PathBuf,
    environment: StepEnvironment,
}

impl RunFolder {
    /// Make the folder of a run in the temp folder of the system, with the
    /// environment of [`StepEnvironment::new`] for the names of `step_env`,
    /// and `path` as its `PATH` when given (see
    /// [`StepEnvironment::with_path`]).
    ///
    /// # Errors
    ///
    /// Why the folder can not be made.
    pub fn make(step_env: &[String], path: Option<&[std::path::PathBuf]>) -> std::io::Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("tumult-run-");
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let folder = builder.tempdir_in(crate::folder::temp_folder())?;
        let home = folder.path().join("home");
        let tmp = folder.path().join("tmp");
        for made in [&home, &tmp] {
            std::fs::create_dir(made)?;
        }
        let environment = StepEnvironment::new(&home, &tmp, step_env);
        Ok(Self {
            environment: match path {
                Some(folders) => environment.with_path(folders),
                None => environment,
            },
            folder: folder.keep(),
        })
    }

    /// The environment of the programs of the run.
    #[must_use]
    pub fn environment(&self) -> &StepEnvironment {
        &self.environment
    }

    /// Where the folder is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.folder
    }
}

impl Drop for RunFolder {
    fn drop(&mut self) {
        crate::folder::remove(&self.folder);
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

/// The `PATH` of the folders `folders` the operator lists under
/// `step_path`: each that is there and that neither the group nor others
/// may write, in order.
#[must_use]
pub fn listed_path(folders: &[std::path::PathBuf]) -> OsString {
    let kept: Vec<&std::path::PathBuf> = folders
        .iter()
        .filter(|folder| safe_folder(folder))
        .collect();
    std::env::join_paths(kept).unwrap_or_default()
}

/// The folders of `folders` that are there and that a step never gets on
/// its `PATH`, because someone else than root or the user that runs could
/// put a program in them.
#[must_use]
pub fn left_out(folders: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    folders
        .iter()
        .filter(|folder| folder.is_dir() && !safe_folder(folder))
        .cloned()
        .collect()
}

/// Whether `folder` is a folder that neither its group nor others may
/// write, but for the group of the admins of macOS (see [`ADMINS`]).
fn safe_folder(folder: &Path) -> bool {
    #[cfg(unix)]
    // SAFETY: geteuid has no preconditions and can not fail.
    let reader = unsafe { libc::geteuid() };
    #[cfg(not(unix))]
    let reader = 0;
    safe_folder_for(folder, reader)
}

/// The group whose members may write a folder of the `PATH` of a step: on
/// macOS the group `admin`. The installer of Homebrew lets that group write
/// `/opt/homebrew/bin`, and each member of it may become root with `sudo`,
/// so it can do no more there than root can. No other system has one.
const ADMINS: Option<u32> = if cfg!(target_os = "macos") {
    Some(80)
} else {
    None
};

/// Whether a folder of the mode `mode`, whose group is `group`, may be
/// written by nobody but its owner and the group `admins`.
#[cfg_attr(not(unix), allow(dead_code))]
fn only_its_owner_writes(mode: u32, group: u32, admins: Option<u32>) -> bool {
    let kept = if admins == Some(group) { 0o002 } else { 0o022 };
    mode & kept == 0
}

/// Whether `folder` is a folder that neither its group nor others may
/// write (see [`only_its_owner_writes`]), owned by root or by the user
/// `reader`.
#[cfg_attr(not(unix), allow(unused_variables))]
fn safe_folder_for(folder: &Path, reader: u32) -> bool {
    let Ok(metadata) = std::fs::metadata(folder) else {
        return false;
    };
    if !metadata.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        only_its_owner_writes(metadata.permissions().mode(), metadata.gid(), ADMINS)
            && owner_may_hold(metadata.uid(), reader)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Whether a folder of the `PATH` of a step that `owner` owns may be used
/// by the user `reader` that runs the step: root owns it, or the reader.
#[cfg_attr(not(unix), allow(dead_code))]
fn owner_may_hold(owner: u32, reader: u32) -> bool {
    owner == 0 || owner == reader
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_a_run_goes_with_the_run() {
        let run = RunFolder::make(&[], None).unwrap();
        let folder = run.path().to_path_buf();
        std::fs::write(folder.join("home/left"), "by a step").unwrap();

        drop(run);

        assert!(!folder.exists(), "{}", folder.display());
    }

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
    fn an_experiment_sets_no_variable_that_steers_a_runtime_tls_or_the_resolver_in_any_case() {
        for name in [
            "GLIBC_TUNABLES",
            "PERL5DB",
            "PYTHONWARNINGS",
            "PYTHONINSPECT",
            "PYTHONSTARTUP",
            "ZDOTDIR",
            "LOCALDOMAIN",
            "SSLKEYLOGFILE",
            "REQUESTS_CA_BUNDLE",
            "NODE_EXTRA_CA_CERTS",
            "ld_preload",
            "Ld_Audit",
            "dyld_insert_libraries",
            "pythonpath",
            "Bash_Env",
            "node_options",
            "Https_Proxy",
            "git_dir",
            "tumult_daemon_token",
            "path",
        ] {
            assert!(!a_step_may_set(name), "{name}");
        }
        assert!(a_step_may_set("RETRIES"));
        assert!(is_a_loader_variable("GLIBC_TUNABLES"));
        assert!(is_a_loader_variable("glibc_tunables"));
        assert!(a_run_never_reads("tumult_daemon_token"));
        assert!(a_run_never_reads("Kronika_Db"));
        assert!(!a_run_never_reads("tumult_environment"));
        assert!(may_pass("REQUESTS_CA_BUNDLE"), "the operator may pass one");
        assert!(!may_pass("glibc_tunables"));
    }

    #[test]
    fn a_step_of_a_service_sets_no_setting_of_the_operator_nor_a_folder_or_value_of_tumult() {
        for name in [
            "TUMULT_K6_BINARY",
            "tumult_kafka_dir",
            "TUMULT_RUN_DIR",
            "TUMULT_FILES_DIR",
            "TUMULT_CONFIG_ZONE",
            "TUMULT_SECRET_TOKEN",
            "Tumult_Secret_X",
            "LD_PRELOAD",
        ] {
            assert!(!a_service_step_may_set(name), "{name}");
        }
        assert!(
            a_step_may_set("TUMULT_FILES_DIR"),
            "the user of the CLI may"
        );
        assert!(a_service_step_may_set("TUMULT_KAFKA_BOOTSTRAP"));
        assert!(a_service_step_may_set("RETRIES"));
    }

    #[test]
    fn a_driver_keeps_the_small_environment_without_the_settings_of_the_plugins() {
        let environment =
            StepEnvironment::new(Path::new("/run/home"), Path::new("/run/tmp"), &[]).for_a_driver();
        let names: Vec<&OsStr> = environment.pairs().map(|(name, _)| name).collect();

        assert_eq!(names, ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"]);
    }

    #[test]
    fn a_folder_of_the_path_is_owned_by_root_or_the_user_of_the_step() {
        assert!(owner_may_hold(0, 1000));
        assert!(owner_may_hold(1000, 1000));
        assert!(!owner_may_hold(1001, 1000));
    }

    /// The folders Homebrew makes on macOS have the mode 775 and the group
    /// `admin`, whose members may become root anyway.
    #[test]
    fn the_group_of_the_admins_of_macos_may_write_a_folder_of_the_path_and_no_other_group() {
        let admins = Some(80);
        assert!(only_its_owner_writes(0o40775, 80, admins));
        assert!(!only_its_owner_writes(0o40777, 80, admins), "others too");
        assert!(!only_its_owner_writes(0o40775, 20, admins), "staff");
        assert!(only_its_owner_writes(0o40755, 20, admins));
        assert!(!only_its_owner_writes(0o40775, 80, None), "not on Linux");
        assert_eq!(ADMINS.is_some(), cfg!(target_os = "macos"));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_another_user_is_left_out_of_the_path() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let owner = std::fs::metadata(dir.path()).unwrap().uid();

        assert!(safe_folder_for(dir.path(), owner));
        assert!(!safe_folder_for(dir.path(), owner + 1));
    }

    #[cfg(unix)]
    #[test]
    fn only_a_folder_that_is_there_and_that_others_may_write_is_left_out() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = |name: &str, mode: u32| {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        let open = folder("open", 0o777);
        let of_the_group = folder("group", 0o775);
        let closed = folder("closed", 0o755);
        let missing = dir.path().join("missing");
        let all = [open.clone(), closed.clone(), missing, of_the_group.clone()];

        assert_eq!(left_out(&all), [open, of_the_group]);
        assert_eq!(listed_path(&all), closed);
    }

    #[test]
    fn a_run_never_reads_a_header_a_key_or_a_certificate_of_the_export() {
        for setting in ["HEADERS", "CLIENT_KEY", "CLIENT_CERTIFICATE", "CERTIFICATE"] {
            for signal in ["", "TRACES_", "METRICS_", "LOGS_"] {
                let name = format!("OTEL_EXPORTER_OTLP_{signal}{setting}");
                assert!(a_run_never_reads(&name), "{name}");
                assert!(!may_pass(&name), "{name}");
                assert_eq!(
                    names_a_file_of_the_exporter(&name),
                    setting != "HEADERS",
                    "{name}"
                );
            }
        }
        assert!(!a_run_never_reads("OTEL_EXPORTER_OTLP_ENDPOINT"));
        assert!(!names_a_file_of_the_exporter("OTEL_EXPORTER_OTLP_ENDPOINT"));
    }

    #[test]
    fn a_step_never_sets_the_mark_of_an_entry_of_its_programs() {
        for name in ["TUMULT_ENTRY_656e76", "tumult_entry_6b36", "TUMULT_ENTRY_"] {
            assert!(!a_step_may_set(name), "{name}");
            assert!(!a_service_step_may_set(name), "{name}");
            assert!(!may_pass(name), "{name}");
        }
        assert!(a_step_may_set("TUMULT_ENTRYWAY"));
    }

    #[test]
    fn a_step_sets_neither_home_nor_path_and_the_operator_passes_neither() {
        assert!(!a_step_may_set("PATH"));
        assert!(!a_step_may_set("HOME"));
        assert!(a_step_may_set("RETRIES"));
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
