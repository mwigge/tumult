//! Native dispatch — [`NativeExecutor`] implementation for `tumult-windows`.
//!
//! Routes `tumult-windows.<function>` calls to [`crate::faults`], parsing the
//! JSON activity arguments into the process, CPU, and firewall parameters each
//! fault needs. Argument validation is host-independent and happens here; the
//! Windows-specific effects happen in [`crate::faults`] when the underlying
//! tools are actually present.

use std::time::Duration;

use tumult_plugin::manifest::TargetKind;
use tumult_plugin::native::{
    arg_num, arg_opt_str, NativeArgs, NativeArgument, NativeError, NativeExecutor,
};

use crate::error::WindowsError;
use crate::{commands::BlackholeTarget, faults};

/// Functions `tumult-windows` provides to the experiment runner.
const FUNCTIONS: &[&str] = &[
    "process_kill",
    "cpu_stress",
    "network_blackhole",
    "network_blackhole_rollback",
];

/// Default CPU-stress duration, in seconds, when `duration_secs` is absent.
const DEFAULT_CPU_DURATION_SECS: u64 = 10;

/// The target of a blackhole: the remote host whose traffic it blocks.
const BLACKHOLE_TARGETS: &[(&str, TargetKind)] = &[("remote_host", TargetKind::Host)];

/// One declared argument.
const fn argument(
    name: &'static str,
    kind: &'static str,
    required: bool,
    meaning: &'static str,
) -> NativeArgument {
    NativeArgument {
        name,
        kind,
        required,
        meaning,
    }
}

const BLACKHOLE: &[NativeArgument] = &[
    argument(
        "port",
        "whole number",
        false,
        "the port of the outgoing TCP to block; or give remote_host",
    ),
    argument(
        "remote_host",
        "text",
        false,
        "the host of the outgoing TCP to block; or give port",
    ),
];

/// The arguments of each function, as [`NativeExecutor::execute`] reads
/// them.
const ARGUMENTS: &[(&str, &[NativeArgument])] = &[
    (
        "process_kill",
        &[
            argument(
                "image",
                "text",
                false,
                "the image name of the process; or give pid",
            ),
            argument(
                "pid",
                "whole number",
                false,
                "the process id; or give image",
            ),
        ],
    ),
    (
        "cpu_stress",
        &[
            argument(
                "workers",
                "whole number",
                false,
                "the busy threads; default one per CPU, at most 4 per CPU and 256",
            ),
            argument(
                "duration_secs",
                "whole number",
                false,
                "how long in seconds; default 10",
            ),
        ],
    ),
    ("network_blackhole", BLACKHOLE),
    ("network_blackhole_rollback", BLACKHOLE),
];

/// [`NativeExecutor`] for the `tumult-windows` native-fault plugin.
pub struct WindowsExecutor;

/// Convert a crate [`WindowsError`] into the plugin-facing [`NativeError`].
///
/// Argument problems stay typed as `InvalidArgument`; a non-zero tool exit is a
/// completed-but-failed run (`Failed`); an un-spawnable tool is an execution
/// error carrying the source.
fn to_native(err: WindowsError) -> NativeError {
    match err {
        WindowsError::InvalidArgument { argument, reason } => {
            NativeError::InvalidArgument { argument, reason }
        }
        WindowsError::CommandFailed { .. } => NativeError::Failed(err.to_string()),
        WindowsError::Spawn { .. } => NativeError::execution(err),
    }
}

#[async_trait::async_trait(?Send)]
impl NativeExecutor for WindowsExecutor {
    fn name(&self) -> &'static str {
        "tumult-windows"
    }

    /// Each one acts on the machine Tumult runs on.
    fn listed_on_a_service(&self) -> &'static [&'static str] {
        &[
            "process_kill",
            "cpu_stress",
            "network_blackhole",
            "network_blackhole_rollback",
        ]
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        ARGUMENTS
            .iter()
            .find(|(name, _)| *name == function)
            .map_or(&[], |(_, arguments)| arguments)
    }

    fn targets(&self, function: &str) -> &'static [(&'static str, TargetKind)] {
        match function {
            "network_blackhole" | "network_blackhole_rollback" => BLACKHOLE_TARGETS,
            _ => &[],
        }
    }

    /// A blackhole without `remote_host` blocks a local port for every
    /// remote address. Its rollback only takes a rule away.
    fn absent_means_all(&self, function: &str) -> &'static [&'static str] {
        match function {
            "network_blackhole" => &["remote_host"],
            _ => &[],
        }
    }

    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        // Validate the function name before touching arguments, so typos fail
        // with the available-function list instead of argument errors.
        if !FUNCTIONS.contains(&function) {
            return Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            ));
        }

        match function {
            "process_kill" => {
                let image = arg_opt_str(args, "image")?;
                let pid = arg_num::<u32>(args, "pid")?;
                let report = faults::process_kill(image, pid).map_err(to_native)?;
                Ok(report.to_json().to_string())
            }
            "cpu_stress" => {
                let requested = arg_num::<u32>(args, "workers")?
                    .and_then(|w| usize::try_from(w).ok())
                    .unwrap_or_else(faults::default_workers);
                // Clamp to a sane maximum — an unbounded worker count would
                // spawn that many busy-spin threads on the target host.
                let max = faults::max_workers();
                let clamped = requested > max;
                let workers = requested.min(max);
                let duration_secs = arg_num::<u32>(args, "duration_secs")?
                    .map_or(DEFAULT_CPU_DURATION_SECS, u64::from);
                let report = faults::cpu_stress(workers, Duration::from_secs(duration_secs));
                let mut json = report.to_json();
                if clamped {
                    json["warning"] = serde_json::json!(format!(
                        "requested {requested} workers exceeds the maximum {max} \
                         (4x logical CPUs, hard cap 256); clamped to {workers}"
                    ));
                }
                Ok(json.to_string())
            }
            "network_blackhole" => {
                let port = arg_num::<u16>(args, "port")?;
                let remote_host = arg_opt_str(args, "remote_host")?;
                let target = BlackholeTarget::from_args(port, remote_host).map_err(to_native)?;
                let report = faults::network_blackhole(&target).map_err(to_native)?;
                Ok(report.to_json().to_string())
            }
            "network_blackhole_rollback" => {
                let port = arg_num::<u16>(args, "port")?;
                let remote_host = arg_opt_str(args, "remote_host")?;
                let target = BlackholeTarget::from_args(port, remote_host).map_err(to_native)?;
                let removed = faults::remove_network_blackhole(&target).map_err(to_native)?;
                let json = serde_json::json!({
                    "rule_name": target.rule_name(),
                    "deleted": removed.is_some(),
                    "stdout": removed.unwrap_or_default(),
                });
                Ok(json.to_string())
            }
            _ => Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_function_gives_its_own_arguments() {
        for (function, declared) in ARGUMENTS {
            let given = WindowsExecutor.arguments(function);
            let names = |arguments: &[NativeArgument]| -> Vec<&str> {
                arguments.iter().map(|argument| argument.name).collect()
            };
            assert_eq!(names(given), names(declared), "{function}");
        }
        let kill = WindowsExecutor.arguments("process_kill");
        assert_eq!((kill[0].name, kill[1].name), ("image", "pid"));
        assert!(WindowsExecutor.arguments("no_such").is_empty());
    }

    #[test]
    fn a_service_starts_these_functions_only_under_an_entry_of_its_operator() {
        assert_eq!(
            WindowsExecutor.listed_on_a_service(),
            [
                "process_kill",
                "cpu_stress",
                "network_blackhole",
                "network_blackhole_rollback",
            ]
        );
    }

    #[test]
    fn the_blackhole_names_its_remote_host_as_a_target() {
        let executor = WindowsExecutor;
        for function in ["network_blackhole", "network_blackhole_rollback"] {
            assert_eq!(
                executor.targets(function),
                [("remote_host", TargetKind::Host)]
            );
        }
        assert!(executor.targets("process_kill").is_empty());
        assert!(executor.targets("cpu_stress").is_empty());
    }

    #[test]
    fn only_the_blackhole_reaches_every_address_without_its_remote_host() {
        let executor = WindowsExecutor;
        assert_eq!(
            executor.absent_means_all("network_blackhole"),
            ["remote_host"]
        );
        assert!(executor
            .absent_means_all("network_blackhole_rollback")
            .is_empty());
        assert!(executor.absent_means_all("cpu_stress").is_empty());
    }

    #[test]
    fn metadata_names_plugin_and_functions() {
        let executor = WindowsExecutor;
        assert_eq!(executor.name(), "tumult-windows");
        assert_eq!(
            executor.functions(),
            &[
                "process_kill",
                "cpu_stress",
                "network_blackhole",
                "network_blackhole_rollback"
            ]
        );
    }

    #[tokio::test]
    async fn unknown_function_is_rejected() {
        let err = WindowsExecutor
            .execute("reboot", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownFunction { .. }),
            "expected UnknownFunction, got: {err:?}"
        );
        assert!(err.to_string().contains("process_kill"));
    }

    #[tokio::test]
    async fn process_kill_without_selector_is_invalid_argument() {
        let err = WindowsExecutor
            .execute("process_kill", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
    }

    /// Each case runs nothing on the host: before the type check, the
    /// value was dropped and the step failed on a missing selector, or the
    /// stress ran for no time.
    #[tokio::test]
    async fn an_argument_of_the_wrong_type_names_the_argument_the_type_and_the_value() {
        let cases = [
            (
                "process_kill",
                "pid",
                serde_json::json!("123"),
                "a whole number from 0 to 4294967295, got the text \"123\"",
            ),
            (
                "process_kill",
                "image",
                serde_json::json!(42),
                "text, got 42",
            ),
            (
                "network_blackhole",
                "port",
                serde_json::json!("8080"),
                "a whole number from 0 to 65535, got the text \"8080\"",
            ),
            (
                "network_blackhole_rollback",
                "remote_host",
                serde_json::json!(10),
                "text, got 10",
            ),
            (
                "cpu_stress",
                "workers",
                serde_json::json!("4"),
                "a whole number from 0 to 4294967295, got the text \"4\"",
            ),
        ];
        for (function, key, value, expected) in cases {
            let args = NativeArgs::from([
                (key.into(), value),
                ("duration_secs".into(), serde_json::json!(0)),
            ]);
            let err = WindowsExecutor
                .execute(function, &args)
                .await
                .expect_err("a value of the wrong type must be refused");
            assert!(
                matches!(err, NativeError::InvalidArgument { .. }),
                "{function}: expected InvalidArgument, got: {err:?}"
            );
            assert_eq!(
                err.to_string(),
                format!("argument `{key}`: expected {expected}"),
                "{function}"
            );
        }
    }

    #[tokio::test]
    async fn network_blackhole_without_target_is_invalid_argument() {
        let err = WindowsExecutor
            .execute("network_blackhole", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::InvalidArgument { .. }));
    }

    #[tokio::test]
    async fn the_blackhole_rollback_without_target_is_invalid_argument() {
        let err = WindowsExecutor
            .execute("network_blackhole_rollback", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
    }

    #[tokio::test]
    async fn the_blackhole_rollback_on_non_windows_surfaces_execution_error() {
        if cfg!(not(windows)) {
            let args = NativeArgs::from([("port".into(), serde_json::json!(443))]);
            let err = WindowsExecutor
                .execute("network_blackhole_rollback", &args)
                .await
                .unwrap_err();
            // netsh cannot spawn on Linux: the rollback reached it.
            assert!(
                matches!(err, NativeError::Execution { .. }),
                "expected Execution, got: {err:?}"
            );
        }
    }

    #[tokio::test]
    async fn cpu_stress_runs_and_reports_json() {
        // cpu_stress is pure Rust, so it executes on the Linux test host. Use a
        // short duration to keep the test fast.
        let args = NativeArgs::from([
            ("workers".into(), serde_json::json!(2)),
            ("duration_secs".into(), serde_json::json!(0)),
        ]);
        let output = WindowsExecutor.execute("cpu_stress", &args).await.unwrap();
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["workers"], 2);
        assert!(value.get("warning").is_none(), "no clamp, no warning");
    }

    #[tokio::test]
    async fn cpu_stress_clamps_absurd_worker_counts_with_a_warning() {
        let args = NativeArgs::from([
            ("workers".into(), serde_json::json!(u32::MAX)),
            ("duration_secs".into(), serde_json::json!(0)),
        ]);
        let output = WindowsExecutor.execute("cpu_stress", &args).await.unwrap();
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();
        let max = faults::max_workers();
        assert_eq!(value["workers"], max, "workers must be clamped to the max");
        assert!(
            value["warning"]
                .as_str()
                .unwrap_or_default()
                .contains("clamped"),
            "a clamp must surface a warning: {output}"
        );
    }

    #[tokio::test]
    async fn process_kill_on_non_windows_surfaces_execution_error() {
        if cfg!(not(windows)) {
            let args = NativeArgs::from([("image".into(), serde_json::json!("notepad.exe"))]);
            let err = WindowsExecutor
                .execute("process_kill", &args)
                .await
                .unwrap_err();
            // taskkill cannot spawn on Linux → Execution, not a panic.
            assert!(
                matches!(err, NativeError::Execution { .. }),
                "expected Execution, got: {err:?}"
            );
        }
    }
}
