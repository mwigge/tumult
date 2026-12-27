//! Native dispatch — [`NativeExecutor`] implementation for `tumult-ssh`.
//!
//! Exposes remote command execution to the experiment runner: `execute`
//! runs a command, and `run_tool` runs an action or a probe of a bundled
//! script plugin, sent to `sh -s` on the host with its library and its
//! arguments as quoted assignments ([`tumult_plugin::remote`]). It installs
//! nothing there, and it always checks the host key. The host key
//! policy is read from the `host_key_policy` activity argument and defaults
//! to this crate's secure default, [`HostKeyPolicy::Verify`]; connecting to
//! ephemeral targets with unverifiable keys requires an explicit
//! `host_key_policy: accept-any` opt-in.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use tumult_plugin::native::{
    arg_num_or_digits, arg_opt_str, arg_str, NativeArgs, NativeArgument, NativeError,
    NativeExecutor,
};

use crate::config::{AuthMethod, HostKeyPolicy, SshConfig};
use crate::session::SshSession;

/// Functions `tumult-ssh` provides to the experiment runner.
const FUNCTIONS: &[&str] = &["execute", RUN_TOOL];

/// The function that runs a bundled script plugin on the remote host.
pub const RUN_TOOL: &str = "run_tool";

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

/// The arguments of `execute`, as [`build_config`] and
/// [`execute_command`] read them.
const EXECUTE: &[NativeArgument] = &[
    argument("host", "text", true, "the SSH server"),
    argument(
        "port",
        "whole number",
        false,
        "the port of the server; default 22",
    ),
    argument("user", "text", true, "the user to log in as"),
    argument(
        "key_file",
        "path",
        false,
        "the private key; the SSH agent when left out",
    ),
    argument(
        "host_key_policy",
        "text",
        false,
        "verify, trust-on-first-use or accept-any; default verify",
    ),
    argument(
        "connect_timeout_s",
        "whole number",
        false,
        "seconds to wait for the connection, 1 to 3600; default 30",
    ),
    argument(
        "command_timeout_s",
        "whole number",
        false,
        "seconds to wait for the command, 1 to 3600; default 60",
    ),
    argument("command", "text", true, "the command to run"),
];

/// The arguments of `run_tool`: those of `execute` but the command, and
/// the tool with its arguments.
const RUN_TOOL_ARGUMENTS: &[NativeArgument] = &[
    EXECUTE[0],
    EXECUTE[1],
    EXECUTE[2],
    EXECUTE[3],
    EXECUTE[4],
    EXECUTE[5],
    EXECUTE[6],
    argument("plugin", "text", true, "a bundled script plugin"),
    argument(
        "function",
        "text",
        true,
        "an action or a probe of the plugin",
    ),
    argument(
        "arguments",
        "object",
        false,
        "the arguments of the function, by name",
    ),
];

/// [`NativeExecutor`] for the `tumult-ssh` plugin.
pub struct SshExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for SshExecutor {
    fn name(&self) -> &'static str {
        "tumult-ssh"
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        match function {
            "execute" => EXECUTE,
            RUN_TOOL => RUN_TOOL_ARGUMENTS,
            _ => &[],
        }
    }

    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        match function {
            "execute" => execute_command(args).await,
            RUN_TOOL => run_tool(args).await,
            _ => Err(NativeError::unknown_function(
                self.name(),
                function,
                FUNCTIONS,
            )),
        }
    }
}

/// Parse the optional `host_key_policy` argument.
///
/// Accepted values are `verify`, `trust-on-first-use`, and `accept-any`;
/// an absent argument yields the crate's secure default
/// ([`HostKeyPolicy::Verify`]).
fn parse_host_key_policy(args: &NativeArgs) -> Result<HostKeyPolicy, NativeError> {
    let Some(value) = arg_opt_str(args, "host_key_policy")? else {
        return Ok(HostKeyPolicy::default());
    };
    match value {
        "verify" => Ok(HostKeyPolicy::Verify),
        "trust-on-first-use" => Ok(HostKeyPolicy::TrustOnFirstUse),
        "accept-any" => Ok(HostKeyPolicy::AcceptAny),
        other => Err(NativeError::invalid_argument(
            "host_key_policy",
            format!(
                "unknown policy `{other}` (expected `verify`, `trust-on-first-use`, or `accept-any`)"
            ),
        )),
    }
}

/// The most seconds a step may wait for its connection or its command.
const MAX_WAIT_S: u64 = 3600;

/// The wait the argument `name` gives, in whole seconds from 1 to
/// [`MAX_WAIT_S`], as a number or its digits: `None` when not given.
fn seconds_of(args: &NativeArgs, name: &str) -> Result<Option<Duration>, NativeError> {
    let refused = || {
        let value = args.get(name).map(|value| match value {
            serde_json::Value::String(_) => format!("the text {value}"),
            other => other.to_string(),
        });
        NativeError::invalid_argument(
            name,
            format!(
                "expected a whole number of seconds from 1 to {MAX_WAIT_S}, got {}",
                value.unwrap_or_default()
            ),
        )
    };
    let Some(seconds) = arg_num_or_digits::<u64>(args, name).map_err(|_| refused())? else {
        return Ok(None);
    };
    if seconds == 0 || seconds > MAX_WAIT_S {
        return Err(refused());
    }
    Ok(Some(Duration::from_secs(seconds)))
}

/// Build an [`SshConfig`] from activity arguments.
///
/// Requires `host` and `user`; `port` defaults to 22, and `connect_timeout_s`
/// and `command_timeout_s` to 30 and 60 seconds. Authentication uses
/// the key at `key_file` when given, otherwise the SSH agent.
pub(crate) fn build_config(args: &NativeArgs) -> Result<SshConfig, NativeError> {
    let host = arg_str(args, "host")?;
    let port = arg_num_or_digits::<u16>(args, "port")?.unwrap_or(22);
    let user = arg_str(args, "user")?;

    let key_path = arg_opt_str(args, "key_file")?.map(PathBuf::from);

    let auth = if let Some(key_path) = key_path {
        AuthMethod::Key {
            key_path,
            passphrase: None,
        }
    } else {
        AuthMethod::Agent
    };

    Ok(SshConfig {
        host: host.to_string(),
        port,
        user: user.to_string(),
        auth,
        host_key_policy: parse_host_key_policy(args)?,
        connect_timeout: seconds_of(args, "connect_timeout_s")?.unwrap_or(Duration::from_secs(30)),
        command_timeout: Some(
            seconds_of(args, "command_timeout_s")?.unwrap_or(Duration::from_mins(1)),
        ),
        known_hosts_path: None,
    })
}

/// The plugin, the function and the arguments of a `run_tool` step, its
/// arguments as text.
pub(crate) fn tool_of(
    args: &NativeArgs,
) -> Result<(&str, &str, HashMap<String, String>), NativeError> {
    let plugin = arg_str(args, "plugin")?;
    let function = arg_str(args, "function")?;
    let arguments = match args.get("arguments") {
        None => HashMap::new(),
        Some(serde_json::Value::Object(arguments)) => arguments
            .iter()
            .map(|(name, value)| {
                let text = match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                (name.clone(), text)
            })
            .collect(),
        Some(_) => {
            return Err(NativeError::invalid_argument(
                "arguments",
                "it must be a map of argument names to values",
            ))
        }
    };
    Ok((plugin, function, arguments))
}

/// The bundled plugin `name`.
pub(crate) fn bundled(
    name: &str,
) -> Result<tumult_plugin::discovery::DiscoveredPlugin, NativeError> {
    tumult_plugin::discovery::bundled()
        .find(name)
        .cloned()
        .ok_or_else(|| {
            NativeError::invalid_argument(
                "plugin",
                format!("run_tool runs a bundled plugin only, and {name} is none"),
            )
        })
}

/// Check a `run_tool` step before it connects: a bundled plugin, its
/// function, the arguments its manifest declares, and a check of the host
/// key. A value with a `${...}` in it is checked only when `filled`.
///
/// # Errors
///
/// Returns [`NativeError::InvalidArgument`] for the first thing it refuses.
pub fn check_run_tool(args: &NativeArgs, filled: bool) -> Result<(), NativeError> {
    if parse_host_key_policy(args)? == HostKeyPolicy::AcceptAny {
        return Err(NativeError::invalid_argument(
            "host_key_policy",
            "run_tool always checks the host key: use verify or trust-on-first-use",
        ));
    }
    let (plugin, function, arguments) = tool_of(args)?;
    let found = bundled(plugin)?;
    let declared = found.manifest.function(function).ok_or_else(|| {
        NativeError::invalid_argument(
            "function",
            format!("{plugin} has no action or probe {function}"),
        )
    })?;
    tumult_plugin::remote::check_arguments(plugin, function, declared.arguments, &arguments, filled)
        .map_err(|reason| NativeError::invalid_argument("arguments", reason))
}

/// Run an action or a probe of a bundled script plugin on the remote host
/// described by `args`.
async fn run_tool(args: &NativeArgs) -> Result<String, NativeError> {
    check_run_tool(args, true)?;
    let (plugin, function, arguments) = tool_of(args)?;
    run_bundled_tool(build_config(args)?, plugin, function, &arguments).await
}

/// Run `function` of the bundled script plugin `plugin` with `arguments`
/// on the host of `config`: the script, its library and its arguments go
/// to `sh -s` there. Its output, or why it failed.
///
/// # Errors
///
/// Returns [`NativeError::InvalidArgument`] when the tool or an argument is
/// refused or the host key is not checked, before any connection, and
/// [`NativeError::Failed`] or an execution error when the connection or
/// the tool fails.
pub async fn run_bundled_tool<S: std::hash::BuildHasher>(
    config: SshConfig,
    plugin: &str,
    function: &str,
    arguments: &HashMap<String, String, S>,
) -> Result<String, NativeError> {
    if config.host_key_policy == HostKeyPolicy::AcceptAny {
        return Err(NativeError::invalid_argument(
            "host_key_policy",
            "run_tool always checks the host key: use verify or trust-on-first-use",
        ));
    }
    let program = tumult_plugin::remote::program_of(&bundled(plugin)?, function, arguments)
        .map_err(|reason| NativeError::invalid_argument("arguments", reason))?;

    let session = SshSession::connect(config)
        .await
        .map_err(|e| NativeError::execution_context("SSH connect failed", e))?;
    let result = session
        .execute_with_input("sh -s", program.as_bytes())
        .await
        .map_err(|e| NativeError::execution_context("SSH execute failed", e))?;
    let _ = session.close().await;

    if result.exit_code == 0 {
        Ok(result.stdout)
    } else {
        Err(NativeError::Failed(format!(
            "{plugin}::{function} on the remote host exited {}: {}",
            result.exit_code, result.stderr
        )))
    }
}

/// Run `command` on the remote host described by `args`.
async fn execute_command(args: &NativeArgs) -> Result<String, NativeError> {
    let command = arg_str(args, "command")?;
    let config = build_config(args)?;

    let session = SshSession::connect(config)
        .await
        .map_err(|e| NativeError::execution_context("SSH connect failed", e))?;

    let result = session
        .execute(command)
        .await
        .map_err(|e| NativeError::execution_context("SSH execute failed", e))?;

    let _ = session.close().await;

    if result.exit_code == 0 {
        Ok(result.stdout)
    } else {
        Err(NativeError::Failed(format!(
            "SSH command exited {}: {}",
            result.exit_code, result.stderr
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_function_gives_its_own_arguments() {
        let names = |function: &str| -> Vec<&str> {
            let arguments = SshExecutor.arguments(function).iter();
            arguments.map(|argument| argument.name).collect()
        };

        assert!(names("execute").contains(&"command"));
        assert!(!names("execute").contains(&"plugin"));
        for name in ["plugin", "function", "arguments"] {
            assert!(names(RUN_TOOL).contains(&name), "{name}");
        }
        assert!(names("no_such").is_empty());
    }

    fn base_args() -> NativeArgs {
        NativeArgs::from([
            ("host".into(), serde_json::json!("db-primary")),
            ("user".into(), serde_json::json!("ops")),
            ("command".into(), serde_json::json!("uname -a")),
        ])
    }

    #[test]
    fn metadata_names_plugin_and_functions() {
        let executor = SshExecutor;
        assert_eq!(executor.name(), "tumult-ssh");
        assert_eq!(executor.functions(), &["execute", "run_tool"]);
    }

    #[tokio::test]
    async fn unknown_function_is_rejected() {
        let err = SshExecutor
            .execute("upload", &base_args())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownFunction { .. }),
            "expected UnknownFunction, got: {err:?}"
        );
        assert!(err.to_string().contains("execute"));
    }

    #[test]
    fn host_key_policy_defaults_to_verify() {
        let config = build_config(&base_args()).unwrap();
        assert_eq!(
            config.host_key_policy,
            HostKeyPolicy::Verify,
            "absent host_key_policy must fall back to the secure default"
        );
    }

    #[test]
    fn host_key_policy_accept_any_is_explicit_opt_in() {
        let mut args = base_args();
        args.insert("host_key_policy".into(), serde_json::json!("accept-any"));
        let config = build_config(&args).unwrap();
        assert_eq!(config.host_key_policy, HostKeyPolicy::AcceptAny);
    }

    #[test]
    fn host_key_policy_parses_all_named_policies() {
        let mut args = base_args();
        args.insert("host_key_policy".into(), serde_json::json!("verify"));
        assert_eq!(
            build_config(&args).unwrap().host_key_policy,
            HostKeyPolicy::Verify
        );
        args.insert(
            "host_key_policy".into(),
            serde_json::json!("trust-on-first-use"),
        );
        assert_eq!(
            build_config(&args).unwrap().host_key_policy,
            HostKeyPolicy::TrustOnFirstUse
        );
    }

    #[test]
    fn host_key_policy_rejects_unknown_value() {
        let mut args = base_args();
        args.insert("host_key_policy".into(), serde_json::json!("yolo"));
        let err = build_config(&args).unwrap_err();
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
        assert!(err.to_string().contains("yolo"));
    }

    #[test]
    fn host_key_policy_rejects_non_string_value() {
        let mut args = base_args();
        args.insert("host_key_policy".into(), serde_json::json!(true));
        assert!(build_config(&args).is_err());
    }

    #[test]
    fn config_defaults_port_and_agent_auth() {
        let config = build_config(&base_args()).unwrap();
        assert_eq!(config.host, "db-primary");
        assert_eq!(config.port, 22);
        assert_eq!(config.user, "ops");
        assert!(matches!(config.auth, AuthMethod::Agent));
    }

    #[test]
    fn key_file_selects_key_auth() {
        let mut args = base_args();
        args.insert("port".into(), serde_json::json!(2222));
        args.insert(
            "key_file".into(),
            serde_json::json!("/home/ops/.ssh/id_ed25519"),
        );
        let config = build_config(&args).unwrap();
        assert_eq!(config.port, 2222);
        match config.auth {
            AuthMethod::Key {
                key_path,
                passphrase,
            } => {
                assert_eq!(key_path, PathBuf::from("/home/ops/.ssh/id_ed25519"));
                assert!(passphrase.is_none());
            }
            AuthMethod::Agent => panic!("expected key auth"),
        }
    }

    #[test]
    fn missing_host_is_typed_error() {
        let mut args = base_args();
        args.remove("host");
        let err = build_config(&args).unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
    }

    /// The error of `build_config` when `key` holds `value`.
    fn error_with(key: &str, value: serde_json::Value) -> String {
        let mut args = base_args();
        args.insert(key.into(), value);
        let Err(err) = build_config(&args) else {
            panic!("{key} of the wrong type must be refused, not used");
        };
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
        err.to_string()
    }

    #[test]
    fn a_port_from_a_var_reads_its_digits_and_text_that_is_not_a_port_is_refused() {
        let mut args = base_args();
        args.insert("port".into(), serde_json::json!("12222"));
        assert_eq!(build_config(&args).unwrap().port, 12222);
        assert_eq!(
            error_with("port", serde_json::json!("22x")),
            "argument `port`: expected a whole number from 0 to 65535, got the text \"22x\""
        );
        assert_eq!(
            error_with("port", serde_json::json!("70000")),
            "argument `port`: expected a whole number from 0 to 65535, got the text \"70000\""
        );
    }

    #[test]
    fn the_waits_for_the_connection_and_the_command_are_the_steps_own() {
        let mut args = base_args();
        let config = build_config(&args).unwrap();
        assert_eq!(config.connect_timeout, Duration::from_secs(30));
        assert_eq!(config.command_timeout, Some(Duration::from_mins(1)));

        args.insert("connect_timeout_s".into(), serde_json::json!(10));
        args.insert("command_timeout_s".into(), serde_json::json!("30"));
        let config = build_config(&args).unwrap();
        assert_eq!(config.connect_timeout, Duration::from_secs(10));
        assert_eq!(config.command_timeout, Some(Duration::from_secs(30)));

        args.insert("connect_timeout_s".into(), serde_json::json!(3600));
        let config = build_config(&args).unwrap();
        assert_eq!(config.connect_timeout, Duration::from_hours(1));

        for (name, value) in [
            ("connect_timeout_s", serde_json::json!(0)),
            ("connect_timeout_s", serde_json::json!(3601)),
            ("command_timeout_s", serde_json::json!("0")),
            ("command_timeout_s", serde_json::json!(2.5)),
        ] {
            assert_eq!(
                error_with(name, value.clone()),
                format!("argument `{name}`: expected a whole number of seconds from 1 to 3600, got {value}")
                    .replace("got \"0\"", "got the text \"0\""),
                "{name} {value}"
            );
        }
    }

    #[test]
    fn a_port_out_of_range_is_refused_and_not_replaced_by_22() {
        assert_eq!(
            error_with("port", serde_json::json!(70_000)),
            "argument `port`: expected a whole number from 0 to 65535, got 70000"
        );
    }

    #[test]
    fn a_key_file_that_is_not_text_is_refused_and_not_replaced_by_the_agent() {
        assert_eq!(
            error_with("key_file", serde_json::json!(42)),
            "argument `key_file`: expected text, got 42"
        );
    }

    #[test]
    fn a_host_key_policy_that_is_not_text_names_the_value_given() {
        assert_eq!(
            error_with("host_key_policy", serde_json::json!(true)),
            "argument `host_key_policy`: expected text, got true"
        );
    }
}
