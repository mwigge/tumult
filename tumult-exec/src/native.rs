use std::sync::OnceLock;

use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityOutcome;
use tumult_core::sync_bridge::sync_await;
use tumult_core::tool_policy::ToolPolicy;
use tumult_plugin::native::{NativeError, NativeExecutor as _, NativeExecutorRegistry};

/// The shared composition root for native plugin dispatch and discovery.
///
/// Each native crate implements [`tumult_plugin::native::NativeExecutor`]
/// for its own functions; registering the trait object here is the only
/// change needed to expose a new plugin. Lookup and function validation are
/// handled by the registry, which returns typed errors listing what is
/// available. `tumult discover` reads the same registry, so registered
/// plugins are discoverable automatically.
pub fn registry() -> &'static NativeExecutorRegistry {
    static REGISTRY: OnceLock<NativeExecutorRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = NativeExecutorRegistry::new();
        registry.register(Box::new(tumult_kubernetes::KubernetesExecutor));
        registry.register(Box::new(tumult_ssh::SshExecutor));
        registry.register(Box::new(tumult_net::NetExecutor));
        registry.register(Box::new(tumult_cloud::CloudExecutor));
        registry.register(Box::new(tumult_windows::WindowsExecutor));
        registry.register(Box::new(tumult_http::HttpExecutor));
        registry.register(Box::new(super::hold::HoldExecutor));
        registry.register(Box::new(tumult_agentic::native::AgenticExecutor));
        registry
    })
}

/// Dispatch a native plugin call to the appropriate Rust implementation.
///
/// Runs the async executor on the current Tokio runtime and converts the
/// typed [`tumult_plugin::native::NativeError`] to a string exactly once,
/// at this `ActivityOutcome` boundary. `tumult-http` runs under the host
/// rules of `policy`. A `stop` that fires ends a step of `tumult-http` or
/// `tumult-hold` at once; another native step runs to its end.
///
/// # Panics
///
/// Panics if called from outside a Tokio multi-threaded runtime context; see
/// [`sync_await`].
pub(super) fn execute_native(
    plugin: &str,
    function: &str,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
    policy: &ToolPolicy,
    stop: Option<&CancellationToken>,
    copies: &super::copies::RunCopies,
) -> ActivityOutcome {
    let start = std::time::Instant::now();

    let result = match plugin {
        tumult_http::PLUGIN => {
            let rules = policy.http_rules();
            let call = tumult_http::run(function, arguments, &rules, &tumult_http::SystemResolver);
            sync_await(until_stopped(call, stop))
        }
        tumult_net::PLUGIN => in_the_run(function, arguments, copies),
        super::hold::PLUGIN => sync_await(until_stopped(hold(function, arguments), stop)),
        _ => sync_await(registry().dispatch(plugin, function, arguments)),
    };

    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);

    match result {
        Ok(output) => ActivityOutcome {
            success: true,
            output: Some(output),
            error: None,
            duration_ms,
        },
        Err(e) => ActivityOutcome {
            success: false,
            output: None,
            error: Some(e.to_string()),
            duration_ms,
        },
    }
}

/// The step `function` of `tumult-net`: a proxy outlives its step, so the run
/// names it in its private folder, and the end of the run ends it.
fn in_the_run(
    function: &str,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
    copies: &super::copies::RunCopies,
) -> Result<String, NativeError> {
    let folder = copies
        .proxies()
        .map_err(|error| NativeError::Failed(super::folder_not_made(&error)))?;
    let run = tumult_net::RunFolder::new(&folder);
    sync_await(tumult_net::run(function, arguments, Some(run)))
}

/// The wait of `tumult-hold` with `arguments`.
async fn hold(
    function: &str,
    arguments: &std::collections::HashMap<String, serde_json::Value>,
) -> Result<String, NativeError> {
    super::hold::HoldExecutor.execute(function, arguments).await
}

/// `call`, ended when `stop` fires.
async fn until_stopped(
    call: impl std::future::Future<Output = Result<String, NativeError>>,
    stop: Option<&CancellationToken>,
) -> Result<String, NativeError> {
    tokio::select! {
        result = call => result,
        () = super::fired(stop) => Err(NativeError::Failed(STOPPED.into())),
    }
}

/// The error of a step that a stop of the run ended.
const STOPPED: &str = "stopped before it finished";
