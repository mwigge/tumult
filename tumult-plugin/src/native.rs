//! Native plugin execution — trait, registry, and typed errors.
//!
//! Native plugin crates (`tumult-ssh`, `tumult-net`, `tumult-kubernetes`, …)
//! implement [`NativeExecutor`] and are registered once, at the composition
//! root, in a [`NativeExecutorRegistry`]. The registry dispatches a
//! `plugin::function` call to the owning executor, so adding a plugin or a
//! function never requires touching the dispatch site — only the plugin crate
//! and a single `register` call.
//!
//! Errors are typed as [`NativeError`] and converted to strings exactly once,
//! at the `ActivityOutcome` boundary in the caller.

use std::collections::{BTreeMap, HashMap};

use thiserror::Error;
use tumult_core::types::Layer;

use crate::arguments::{refuse_operator_settings, ArgumentRefused};

/// JSON arguments passed to a native plugin function, as parsed from the
/// `provider.arguments` map of an experiment activity.
pub type NativeArgs = HashMap<String, serde_json::Value>;

/// Errors raised while dispatching or executing a native plugin function.
#[derive(Error, Debug)]
pub enum NativeError {
    /// The requested plugin is not registered.
    #[error("there is no native plugin '{plugin}'. The native plugins: {available}")]
    UnknownPlugin {
        /// The plugin name that was requested.
        plugin: String,
        /// Comma-separated list of registered plugin names.
        available: String,
    },

    /// The plugin is registered but does not provide the requested function.
    #[error("{plugin} has no function '{function}'. Its functions: {available}")]
    UnknownFunction {
        /// The plugin that was addressed.
        plugin: String,
        /// The function name that was requested.
        function: String,
        /// Comma-separated list of functions the plugin provides.
        available: String,
    },

    /// A required argument was absent or `null`.
    #[error("argument `{argument}`: it is missing. Add it under arguments")]
    MissingArgument {
        /// The argument key that was missing.
        argument: String,
    },

    /// An argument was present but held an unusable value, such as a value
    /// of the wrong JSON type.
    #[error("argument `{argument}`: {reason}")]
    InvalidArgument {
        /// The argument key that was invalid.
        argument: String,
        /// Human-readable explanation of why the value is invalid.
        reason: String,
    },

    /// The underlying plugin operation failed.
    ///
    /// `message` is the rendered error (optionally with context) and
    /// `source` preserves the plugin crate's typed error for chain
    /// inspection.
    #[error("{message}")]
    Execution {
        /// Rendered error message shown at the outcome boundary.
        message: String,
        /// Underlying typed error from the plugin crate.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    /// The plugin function ran to completion but reported failure
    /// (e.g. a remote command exited non-zero).
    #[error("{0}")]
    Failed(String),
}

impl NativeError {
    /// Build an [`NativeError::InvalidArgument`] from a key and a reason.
    #[must_use]
    pub fn invalid_argument(argument: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::InvalidArgument {
            argument: argument.into(),
            reason: reason.into(),
        }
    }

    /// Build an [`NativeError::UnknownFunction`] listing the functions a
    /// plugin actually provides.
    #[must_use]
    pub fn unknown_function(plugin: &str, function: &str, available: &[&str]) -> Self {
        Self::UnknownFunction {
            plugin: plugin.to_string(),
            function: function.to_string(),
            available: available.join(", "),
        }
    }

    /// Wrap a plugin crate's typed error as an [`NativeError::Execution`].
    #[must_use]
    pub fn execution(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        let source = source.into();
        Self::Execution {
            message: source.to_string(),
            source,
        }
    }

    /// Wrap a plugin crate's typed error with a context prefix.
    #[must_use]
    pub fn execution_context(
        context: impl std::fmt::Display,
        source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        let source = source.into();
        Self::Execution {
            message: format!("{context}: {source}"),
            source,
        }
    }
}

impl From<ArgumentRefused> for NativeError {
    fn from(refused: ArgumentRefused) -> Self {
        Self::invalid_argument(refused.argument, refused.reason)
    }
}

// Every native plugin reads its arguments with the functions below, so one
// rule holds for all of them: an absent or `null` argument is not given, and
// a value of the wrong type is refused with an error that names the
// argument, the type wanted and the value given. A value is never dropped
// in silence and replaced by a default.

/// A whole-number type that a native argument can be read as.
///
/// `LOWEST` and `HIGHEST` are the range an argument of the type takes, and
/// the range the error for a value out of it names. A value is read through
/// `i64`, so the highest `u64` is `i64::MAX`.
pub trait WholeNumber: TryFrom<i64> {
    /// The lowest value an argument of this type takes.
    const LOWEST: i64;
    /// The highest value an argument of this type takes.
    const HIGHEST: i64;
}

impl WholeNumber for u16 {
    const LOWEST: i64 = 0;
    const HIGHEST: i64 = 65_535;
}

impl WholeNumber for u32 {
    const LOWEST: i64 = 0;
    const HIGHEST: i64 = 4_294_967_295;
}

impl WholeNumber for i32 {
    const LOWEST: i64 = -2_147_483_648;
    const HIGHEST: i64 = 2_147_483_647;
}

impl WholeNumber for u64 {
    const LOWEST: i64 = 0;
    const HIGHEST: i64 = i64::MAX;
}

/// The value of `key`, or `None` when the key is absent or `null`.
fn given_value<'a>(args: &'a NativeArgs, key: &str) -> Option<&'a serde_json::Value> {
    args.get(key).filter(|value| !value.is_null())
}

/// The error for `value` at `key`, when the function wants `wanted`.
fn wrong_type(key: &str, wanted: &str, value: &serde_json::Value) -> NativeError {
    NativeError::invalid_argument(key, format!("expected {wanted}, got {}", described(value)))
}

/// `value` as an error shows it: text in quotes, a number or a `true` as
/// written, and only the kind of a list or an object.
fn described(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(_) => format!("the text {value}"),
        serde_json::Value::Array(_) => "a list".to_string(),
        serde_json::Value::Object(_) => "an object".to_string(),
        _ => value.to_string(),
    }
}

/// Extract a required text argument.
///
/// # Errors
///
/// Returns [`NativeError::MissingArgument`] if the key is absent or `null`,
/// and [`NativeError::InvalidArgument`] if the value is not a JSON string.
pub fn arg_str<'a>(args: &'a NativeArgs, key: &str) -> Result<&'a str, NativeError> {
    arg_opt_str(args, key)?.ok_or_else(|| NativeError::MissingArgument {
        argument: key.to_string(),
    })
}

/// Extract an optional text argument: `None` when the key is absent or
/// `null`.
///
/// # Errors
///
/// Returns [`NativeError::InvalidArgument`] if the value is not a JSON
/// string.
pub fn arg_opt_str<'a>(args: &'a NativeArgs, key: &str) -> Result<Option<&'a str>, NativeError> {
    let Some(value) = given_value(args, key) else {
        return Ok(None);
    };
    value
        .as_str()
        .map(Some)
        .ok_or_else(|| wrong_type(key, "text", value))
}

/// Extract an optional whole-number argument: `None` when the key is absent
/// or `null`.
///
/// # Errors
///
/// Returns [`NativeError::InvalidArgument`] if the value is not a whole
/// JSON number, or is out of the range of `T`. The error names that range.
pub fn arg_num<T: WholeNumber>(args: &NativeArgs, key: &str) -> Result<Option<T>, NativeError> {
    let Some(value) = given_value(args, key) else {
        return Ok(None);
    };
    value
        .as_i64()
        .and_then(|number| T::try_from(number).ok())
        .map(Some)
        .ok_or_else(|| {
            let wanted = format!("a whole number from {} to {}", T::LOWEST, T::HIGHEST);
            wrong_type(key, &wanted, value)
        })
}

/// The whole number `value` holds: a JSON number that is whole and not
/// below zero, or a text of ASCII digits only, as a `${var}` fills it in.
#[must_use]
pub fn digits_of(value: &serde_json::Value) -> Option<u64> {
    let Some(text) = value.as_str() else {
        return value.as_u64();
    };
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// As [`arg_num`], and a text of digits as well, so a value a `${var}`
/// fills in reads as the number it names, with the same bounds.
///
/// # Errors
///
/// As [`arg_num`].
pub fn arg_num_or_digits<T: WholeNumber>(
    args: &NativeArgs,
    key: &str,
) -> Result<Option<T>, NativeError> {
    let Some(value) = given_value(args, key) else {
        return Ok(None);
    };
    if !value.is_string() {
        return arg_num(args, key);
    }
    digits_of(value)
        .and_then(|number| i64::try_from(number).ok())
        .and_then(|number| T::try_from(number).ok())
        .map(Some)
        .ok_or_else(|| {
            let wanted = format!("a whole number from {} to {}", T::LOWEST, T::HIGHEST);
            wrong_type(key, &wanted, value)
        })
}

/// Extract an optional number argument, whole or with a fraction: `None`
/// when the key is absent or `null`.
///
/// # Errors
///
/// Returns [`NativeError::InvalidArgument`] if the value is not a JSON
/// number.
pub fn arg_float(args: &NativeArgs, key: &str) -> Result<Option<f64>, NativeError> {
    let Some(value) = given_value(args, key) else {
        return Ok(None);
    };
    value
        .as_f64()
        .map(Some)
        .ok_or_else(|| wrong_type(key, "a number", value))
}

/// One argument that a function of a native plugin declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeArgument {
    /// The name, as a step writes it under `arguments`.
    pub name: &'static str,
    /// The kind of value, such as `text`, `number` or `true or false`.
    pub kind: &'static str,
    /// Whether a step must give it.
    pub required: bool,
    /// What it means, in one line.
    pub meaning: &'static str,
}

/// A native Rust plugin that can execute functions on behalf of the
/// experiment runner.
///
/// Implementations live in the plugin crates themselves (`tumult-ssh`,
/// `tumult-net`, `tumult-kubernetes`, …) so this crate stays
/// dependency-light and the dependency direction stays clean.
#[async_trait::async_trait(?Send)]
pub trait NativeExecutor: Send + Sync {
    /// Plugin name as referenced by `provider.plugin` in experiment files.
    fn name(&self) -> &'static str;

    /// The function names this plugin can execute, for discovery and
    /// dispatch validation.
    fn functions(&self) -> &'static [&'static str];

    /// The functions of [`Self::functions`] that only read state: the
    /// probes. Discovery lists them as probes and the fault catalog leaves
    /// them out. Every other function is an action. None by default.
    fn probes(&self) -> &'static [&'static str] {
        &[]
    }

    /// The functions of [`Self::functions`] that a service (`tumultd` or
    /// the MCP server) starts only when the operator lists them under
    /// `service_functions` of the tool policy: those that act on the
    /// machine of the service or destroy data. None by default.
    fn listed_on_a_service(&self) -> &'static [&'static str] {
        &[]
    }

    /// The argument of `function`, one of [`Self::listed_on_a_service`],
    /// whose value a `service_functions` entry names, as
    /// `plugin/function:<value>`. None by default.
    fn entry_names(&self, _function: &str) -> Option<&'static str> {
        None
    }

    /// Whether `function` is one of [`Self::probes`].
    fn is_probe(&self, function: &str) -> bool {
        self.probes().contains(&function)
    }

    /// Where `function` looks from when a step gives it `args`. `None`, the
    /// default, is "not said": the author did not say it, or only the author
    /// of the step can know.
    fn layer(&self, _function: &str, _args: &NativeArgs) -> Option<Layer> {
        None
    }

    /// When the layer of `function` changes with the arguments of a step:
    /// when it does, in words, for a list that has no step. None by default.
    fn layer_note(&self, _function: &str) -> Option<&'static str> {
        None
    }

    /// The arguments `function` takes, for `tumult discover` and the fault
    /// catalog. None declared by default.
    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        let _ = function;
        &[]
    }

    /// The arguments of `function` that name a target, and the kind of
    /// each. The tool policy of a service judges them. None by default.
    fn targets(&self, _function: &str) -> &'static [(&'static str, crate::manifest::TargetKind)] {
        &[]
    }

    /// The host arguments of `function` among [`Self::targets`] that take
    /// their port in another argument, each with the name of that
    /// argument. The tool policy judges the host at that port. None by
    /// default.
    fn target_ports(&self, _function: &str) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// The arguments of `function` among [`Self::targets`] whose absence
    /// makes the function reach every address. None by default.
    fn absent_means_all(&self, _function: &str) -> &'static [&'static str] {
        &[]
    }

    /// The first argument of a step of `function` with `args` whose value
    /// is not of the form the function takes for it, such as a cloud id
    /// that becomes a part of the path of a call. The judge refuses such a
    /// step before the run, on every seat. None by default.
    fn malformed_argument(&self, _function: &str, _args: &NativeArgs) -> Option<&'static str> {
        None
    }

    /// Execute `function` with `args`, returning its textual output.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::UnknownFunction`] for a function not listed by
    /// [`Self::functions`], argument errors for missing or invalid inputs,
    /// and [`NativeError::Execution`] / [`NativeError::Failed`] when the
    /// underlying operation fails.
    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError>;
}

/// The names of the native plugins of Tumult, each that of a
/// [`NativeExecutor`] the executor registers. No plugin of an admin folder
/// may take one. A test of the executor keeps the list and the registry the
/// same.
pub const NATIVE_PLUGIN_NAMES: [&str; 8] = [
    "tumult-agentic",
    "tumult-cloud",
    "tumult-hold",
    "tumult-http",
    "tumult-kubernetes",
    "tumult-net",
    "tumult-ssh",
    "tumult-windows",
];

/// Dispatch table for [`NativeExecutor`] trait objects.
///
/// Plugins are keyed by [`NativeExecutor::name`]; lookup failures produce
/// typed errors listing what is available.
#[derive(Default)]
pub struct NativeExecutorRegistry {
    executors: BTreeMap<&'static str, Box<dyn NativeExecutor>>,
}

impl NativeExecutorRegistry {
    /// Create an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a native executor under its own [`NativeExecutor::name`].
    pub fn register(&mut self, executor: Box<dyn NativeExecutor>) {
        self.executors.insert(executor.name(), executor);
    }

    /// Names of all registered plugins, in sorted order.
    #[must_use]
    pub fn plugin_names(&self) -> Vec<&'static str> {
        self.executors.keys().copied().collect()
    }

    /// Look up a registered executor by plugin name.
    #[must_use]
    pub fn get(&self, plugin: &str) -> Option<&dyn NativeExecutor> {
        self.executors.get(plugin).map(AsRef::as_ref)
    }

    /// `plugin::function` names for every registered executor, sorted by
    /// plugin name — the native counterpart of a script plugin's action
    /// list, used by discovery.
    #[must_use]
    pub fn qualified_functions(&self) -> Vec<String> {
        self.executors
            .iter()
            .flat_map(|(name, executor)| {
                executor
                    .functions()
                    .iter()
                    .map(move |function| format!("{name}::{function}"))
            })
            .collect()
    }

    /// `plugin::function` names of the actions of every registered
    /// executor: the functions that are not probes.
    #[must_use]
    pub fn qualified_actions(&self) -> Vec<String> {
        self.qualified_of_kind(false)
    }

    /// `plugin::function` names of the probes of every registered executor.
    #[must_use]
    pub fn qualified_probes(&self) -> Vec<String> {
        self.qualified_of_kind(true)
    }

    /// `plugin::function` names of the functions that are probes, or of
    /// those that are not.
    fn qualified_of_kind(&self, probes: bool) -> Vec<String> {
        self.executors
            .iter()
            .flat_map(|(name, executor)| {
                executor
                    .functions()
                    .iter()
                    .filter(move |function| executor.is_probe(function) == probes)
                    .map(move |function| format!("{name}::{function}"))
            })
            .collect()
    }

    /// Dispatch `plugin::function` to the owning executor.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::UnknownPlugin`] or
    /// [`NativeError::UnknownFunction`] (each listing what is available)
    /// when the lookup fails, [`NativeError::InvalidArgument`] for an
    /// argument that only the operator sets, otherwise whatever the executor
    /// returns.
    pub async fn dispatch(
        &self,
        plugin: &str,
        function: &str,
        args: &NativeArgs,
    ) -> Result<String, NativeError> {
        let Some(executor) = self.executors.get(plugin) else {
            return Err(NativeError::UnknownPlugin {
                plugin: plugin.to_string(),
                available: self.plugin_names().join(", "),
            });
        };
        if !executor.functions().contains(&function) {
            return Err(NativeError::unknown_function(
                plugin,
                function,
                executor.functions(),
            ));
        }
        refuse_operator_settings(plugin, args)?;
        executor.execute(function, args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EchoExecutor;

    #[async_trait::async_trait(?Send)]
    impl NativeExecutor for EchoExecutor {
        fn name(&self) -> &'static str {
            "tumult-echo"
        }

        fn functions(&self) -> &'static [&'static str] {
            &["echo", "fail"]
        }

        async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
            match function {
                "echo" => Ok(arg_str(args, "message")?.to_string()),
                "fail" => Err(NativeError::Failed("it failed".into())),
                _ => Err(NativeError::unknown_function(
                    self.name(),
                    function,
                    self.functions(),
                )),
            }
        }
    }

    #[test]
    fn a_plugin_that_says_nothing_of_its_arguments_has_no_rule_for_them() {
        let args = NativeArgs::new();

        assert!(EchoExecutor.target_ports("echo").is_empty());
        assert!(EchoExecutor.absent_means_all("echo").is_empty());
        assert_eq!(EchoExecutor.malformed_argument("echo", &args), None);
        assert_eq!(EchoExecutor.layer("echo", &args), None);
        assert_eq!(EchoExecutor.layer_note("echo"), None);
    }

    /// A plugin with one action and one probe.
    struct ProbingExecutor;

    #[async_trait::async_trait(?Send)]
    impl NativeExecutor for ProbingExecutor {
        fn name(&self) -> &'static str {
            "tumult-probing"
        }

        fn functions(&self) -> &'static [&'static str] {
            &["break_it", "is_up"]
        }

        fn probes(&self) -> &'static [&'static str] {
            &["is_up"]
        }

        async fn execute(&self, function: &str, _: &NativeArgs) -> Result<String, NativeError> {
            Ok(function.to_string())
        }
    }

    #[test]
    fn a_plugin_that_marks_nothing_lists_no_function_for_an_entry() {
        assert!(EchoExecutor.listed_on_a_service().is_empty());
        assert_eq!(EchoExecutor.entry_names("echo"), None);
    }

    #[test]
    fn a_plugin_without_probes_has_only_actions() {
        let registry = registry();

        assert!(EchoExecutor.probes().is_empty());
        assert_eq!(
            registry.qualified_actions(),
            vec!["tumult-echo::echo", "tumult-echo::fail"]
        );
        assert!(registry.qualified_probes().is_empty());
    }

    #[test]
    fn the_functions_of_a_plugin_split_into_actions_and_probes() {
        let mut registry = registry();
        registry.register(Box::new(ProbingExecutor));

        assert_eq!(
            registry.qualified_actions(),
            vec![
                "tumult-echo::echo",
                "tumult-echo::fail",
                "tumult-probing::break_it"
            ]
        );
        assert_eq!(registry.qualified_probes(), vec!["tumult-probing::is_up"]);
        assert!(ProbingExecutor.is_probe("is_up"));
        assert!(!ProbingExecutor.is_probe("break_it"));
        assert!(!EchoExecutor.is_probe("echo"));
    }

    fn registry() -> NativeExecutorRegistry {
        let mut registry = NativeExecutorRegistry::new();
        registry.register(Box::new(EchoExecutor));
        registry
    }

    #[tokio::test]
    async fn dispatch_routes_to_registered_executor() {
        let args = NativeArgs::from([("message".into(), serde_json::json!("hello"))]);
        let output = registry()
            .dispatch("tumult-echo", "echo", &args)
            .await
            .unwrap();
        assert_eq!(output, "hello");
    }

    #[tokio::test]
    async fn dispatch_unknown_plugin_lists_available() {
        let err = registry()
            .dispatch("tumult-nope", "echo", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownPlugin { .. }),
            "expected UnknownPlugin, got: {err:?}"
        );
        let message = err.to_string();
        assert!(message.contains("there is no native plugin 'tumult-nope'"));
        assert!(message.contains("tumult-echo"));
    }

    #[tokio::test]
    async fn dispatch_unknown_function_lists_available() {
        let err = registry()
            .dispatch("tumult-echo", "shout", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownFunction { .. }),
            "expected UnknownFunction, got: {err:?}"
        );
        let message = err.to_string();
        assert!(message.contains("tumult-echo has no function 'shout'"));
        assert!(message.contains("echo, fail"));
    }

    #[tokio::test]
    async fn dispatch_propagates_executor_failure() {
        let err = registry()
            .dispatch("tumult-echo", "fail", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::Failed(_)));
        assert_eq!(err.to_string(), "it failed");
    }

    #[test]
    fn registry_lookup_and_names() {
        let registry = registry();
        assert_eq!(registry.plugin_names(), vec!["tumult-echo"]);
        assert!(registry.get("tumult-echo").is_some());
        assert!(registry.get("tumult-nope").is_none());
    }

    #[test]
    fn qualified_functions_lists_plugin_function_pairs() {
        let registry = registry();
        assert_eq!(
            registry.qualified_functions(),
            vec!["tumult-echo::echo", "tumult-echo::fail"]
        );
    }

    #[test]
    fn arg_str_missing_key_is_typed_error() {
        let err = arg_str(&NativeArgs::new(), "host").unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
        assert_eq!(
            err.to_string(),
            "argument `host`: it is missing. Add it under arguments"
        );
    }

    #[test]
    fn arg_str_treats_null_as_missing() {
        let args = NativeArgs::from([("host".into(), serde_json::Value::Null)]);
        let err = arg_str(&args, "host").unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
    }

    #[test]
    fn arg_str_reads_text() {
        let args = NativeArgs::from([("host".into(), serde_json::json!("db-1"))]);
        assert_eq!(arg_str(&args, "host").unwrap(), "db-1");
    }

    /// The message of the error `result` holds.
    fn refusal<T: std::fmt::Debug>(result: Result<T, NativeError>) -> String {
        let err = result.unwrap_err();
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
        err.to_string()
    }

    #[test]
    fn a_text_argument_of_another_type_names_the_argument_the_type_and_the_value() {
        let args = NativeArgs::from([
            ("host".into(), serde_json::json!(42)),
            ("user".into(), serde_json::json!(true)),
            ("image".into(), serde_json::json!(["a", "b"])),
            ("iface".into(), serde_json::json!({"name": "eth0"})),
        ]);
        assert_eq!(
            refusal(arg_str(&args, "host")),
            "argument `host`: expected text, got 42"
        );
        assert_eq!(
            refusal(arg_str(&args, "user")),
            "argument `user`: expected text, got true"
        );
        assert_eq!(
            refusal(arg_opt_str(&args, "image")),
            "argument `image`: expected text, got a list"
        );
        assert_eq!(
            refusal(arg_opt_str(&args, "iface")),
            "argument `iface`: expected text, got an object"
        );
    }

    #[test]
    fn an_optional_text_argument_is_none_when_absent_or_null() {
        let args = NativeArgs::from([
            ("pod".into(), serde_json::json!("web-0")),
            ("image".into(), serde_json::Value::Null),
        ]);
        assert_eq!(arg_opt_str(&args, "pod").unwrap(), Some("web-0"));
        assert_eq!(arg_opt_str(&args, "image").unwrap(), None);
        assert_eq!(arg_opt_str(&args, "absent").unwrap(), None);
    }

    #[test]
    fn a_whole_number_argument_reads_a_number_that_fits() {
        let args = NativeArgs::from([
            ("port".into(), serde_json::json!(22)),
            ("replicas".into(), serde_json::json!(-1)),
            ("grace".into(), serde_json::Value::Null),
        ]);
        assert_eq!(arg_num::<u16>(&args, "port").unwrap(), Some(22));
        assert_eq!(arg_num::<i32>(&args, "replicas").unwrap(), Some(-1));
        assert_eq!(arg_num::<u32>(&args, "grace").unwrap(), None);
        assert_eq!(arg_num::<u16>(&args, "absent").unwrap(), None);
    }

    #[test]
    fn a_whole_number_argument_written_as_text_names_the_argument_the_type_and_the_value() {
        let args = NativeArgs::from([("port".into(), serde_json::json!("2222"))]);
        assert_eq!(
            refusal(arg_num::<u16>(&args, "port")),
            "argument `port`: expected a whole number from 0 to 65535, got the text \"2222\""
        );
    }

    #[test]
    fn a_whole_number_argument_that_does_not_fit_names_the_range_of_its_type() {
        let args = NativeArgs::from([
            ("port".into(), serde_json::json!(70_000)),
            ("workers".into(), serde_json::json!(-1)),
            ("replicas".into(), serde_json::json!(3_000_000_000_i64)),
            ("bytes".into(), serde_json::json!(-1)),
        ]);
        assert_eq!(
            refusal(arg_num::<u16>(&args, "port")),
            "argument `port`: expected a whole number from 0 to 65535, got 70000"
        );
        assert_eq!(
            refusal(arg_num::<u32>(&args, "workers")),
            "argument `workers`: expected a whole number from 0 to 4294967295, got -1"
        );
        assert_eq!(
            refusal(arg_num::<i32>(&args, "replicas")),
            "argument `replicas`: expected a whole number from -2147483648 to 2147483647, got 3000000000"
        );
        assert_eq!(
            refusal(arg_num::<u64>(&args, "bytes")),
            "argument `bytes`: expected a whole number from 0 to 9223372036854775807, got -1"
        );
    }

    #[test]
    fn a_whole_number_argument_from_a_var_reads_its_digits_with_the_same_bounds() {
        let args = NativeArgs::from([
            ("port".into(), serde_json::json!("2222")),
            ("number".into(), serde_json::json!(22)),
            ("far".into(), serde_json::json!("70000")),
            ("signed".into(), serde_json::json!("-1")),
            ("spaced".into(), serde_json::json!(" 22")),
            ("empty".into(), serde_json::json!("")),
            ("fraction".into(), serde_json::json!("2.5")),
            ("huge".into(), serde_json::json!("99999999999999999999999")),
        ]);
        assert_eq!(arg_num_or_digits::<u16>(&args, "port").unwrap(), Some(2222));
        assert_eq!(arg_num_or_digits::<u16>(&args, "number").unwrap(), Some(22));
        assert_eq!(arg_num_or_digits::<u16>(&args, "absent").unwrap(), None);
        assert_eq!(
            refusal(arg_num_or_digits::<u16>(&args, "far")),
            "argument `far`: expected a whole number from 0 to 65535, got the text \"70000\""
        );
        for refused in ["signed", "spaced", "empty", "fraction", "huge"] {
            assert!(
                refusal(arg_num_or_digits::<u16>(&args, refused))
                    .contains("expected a whole number from 0 to 65535"),
                "{refused}"
            );
        }
        assert_eq!(digits_of(&serde_json::json!("0042")), Some(42));
        assert_eq!(digits_of(&serde_json::json!(7)), Some(7));
        assert_eq!(digits_of(&serde_json::json!("+7")), None);
    }

    #[test]
    fn a_whole_number_argument_refuses_a_fraction() {
        let args = NativeArgs::from([("delay_ms".into(), serde_json::json!(2.5))]);
        assert_eq!(
            refusal(arg_num::<u32>(&args, "delay_ms")),
            "argument `delay_ms`: expected a whole number from 0 to 4294967295, got 2.5"
        );
    }

    #[test]
    fn the_range_of_each_whole_number_type_is_the_range_of_the_type() {
        assert_eq!(
            (u16::LOWEST, u16::HIGHEST),
            (i64::from(u16::MIN), i64::from(u16::MAX))
        );
        assert_eq!(
            (u32::LOWEST, u32::HIGHEST),
            (i64::from(u32::MIN), i64::from(u32::MAX))
        );
        assert_eq!(
            (i32::LOWEST, i32::HIGHEST),
            (i64::from(i32::MIN), i64::from(i32::MAX))
        );
        assert_eq!((u64::LOWEST, u64::HIGHEST), (0, i64::MAX));
    }

    #[test]
    fn a_number_argument_reads_a_whole_number_or_a_fraction() {
        let args = NativeArgs::from([
            ("probability".into(), serde_json::json!(0.5)),
            ("rate".into(), serde_json::json!(2)),
            ("seed".into(), serde_json::Value::Null),
        ]);
        assert_eq!(arg_float(&args, "probability").unwrap(), Some(0.5));
        assert_eq!(arg_float(&args, "rate").unwrap(), Some(2.0));
        assert_eq!(arg_float(&args, "seed").unwrap(), None);
        assert_eq!(arg_float(&args, "absent").unwrap(), None);
    }

    #[test]
    fn a_number_argument_written_as_text_names_the_argument_the_type_and_the_value() {
        let args = NativeArgs::from([("probability".into(), serde_json::json!("0.5"))]);
        assert_eq!(
            refusal(arg_float(&args, "probability")),
            "argument `probability`: expected a number, got the text \"0.5\""
        );
    }

    #[test]
    fn execution_error_preserves_source() {
        let io = std::io::Error::new(std::io::ErrorKind::AddrInUse, "boom");
        let err = NativeError::execution_context("proxy start failed", io);
        assert_eq!(err.to_string(), "proxy start failed: boom");
        assert!(std::error::Error::source(&err).is_some());
    }
}
