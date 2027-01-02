//! Native dispatch — [`NativeExecutor`] implementation for `tumult-net`.
//!
//! Routes `tumult-net.<function>` calls to [`crate::actions`], parsing the
//! JSON arguments into the socket addresses, timing, rate, and probability
//! parameters each userspace fault needs.

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use tumult_plugin::manifest::TargetKind;
use tumult_plugin::native::{
    arg_float, arg_num, arg_str, NativeArgs, NativeArgument, NativeError, NativeExecutor,
};
use tumult_plugin::Layer;

use crate::actions;
use crate::config::FaultProfile;
use crate::owner::RunFolder;
use crate::probes;

/// The name of the plugin.
pub const PLUGIN: &str = "tumult-net";

/// Functions `tumult-net` provides to the experiment runner.
const FUNCTIONS: &[&str] = &[
    "start_proxy",
    "stop_proxy",
    "inject_latency",
    "throttle_bandwidth",
    "fragment_stream",
    "corrupt_bytes",
    "terminate_connections",
    "reachable",
    "measured_latency",
    "answers",
];

/// The functions of [`FUNCTIONS`] that only read: they take `host` and
/// `port`, not the proxy addresses.
const PROBES: &[&str] = &["reachable", "measured_latency", "answers"];

/// How long `answers` waits when the step gives no `wait_s`.
const DEFAULT_WAIT: Duration = Duration::from_secs(2);

/// The longest `answers` may wait.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// The target of a probe: the host it connects to, at the port of the
/// argument `port`.
const PROBE_TARGETS: &[(&str, TargetKind)] = &[("host", TargetKind::Host)];

/// The host of a probe and the argument that holds its port.
const PROBE_PORT: &[(&str, &str)] = &[("host", "port")];

/// The targets of a proxy: where it listens and where it connects.
const PROXY_TARGETS: &[(&str, TargetKind)] = &[
    ("listen", TargetKind::HostPort),
    ("upstream", TargetKind::HostPort),
];

/// The target of `stop_proxy`: where the proxy listens.
const STOP_TARGETS: &[(&str, TargetKind)] = &[("listen", TargetKind::HostPort)];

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

const LISTEN: NativeArgument = argument(
    "listen",
    "host:port",
    true,
    "the address the proxy listens on",
);
const UPSTREAM: NativeArgument = argument(
    "upstream",
    "host:port",
    true,
    "the service the proxy forwards to",
);
const SEED: NativeArgument = argument(
    "seed",
    "whole number",
    false,
    "the seed of the random choices; default 0",
);
const DELAY_MS: NativeArgument = argument(
    "delay_ms",
    "whole number",
    false,
    "the delay of each write in milliseconds; default 0",
);
const JITTER_MS: NativeArgument = argument(
    "jitter_ms",
    "whole number",
    false,
    "the most extra delay in milliseconds; default 0",
);
const RATE_BPS: NativeArgument = argument(
    "rate_bps",
    "whole number",
    false,
    "the most bytes a second; default 0, no limit",
);
const SLICE_BYTES: NativeArgument = argument(
    "slice_bytes",
    "whole number",
    false,
    "the size of each piece of a write; default 0, no split",
);
const PROBABILITY: NativeArgument = argument(
    "probability",
    "number",
    false,
    "the chance from 0.0 to 1.0; default 0.0",
);
const HOST: NativeArgument = argument("host", "text", true, "the host to connect to");
const PORT: NativeArgument = argument("port", "whole number", true, "the TCP port");

/// The arguments of each function, as [`NativeExecutor::execute`] reads
/// them.
const ARGUMENTS: &[(&str, &[NativeArgument])] = &[
    (
        "start_proxy",
        &[
            LISTEN,
            UPSTREAM,
            DELAY_MS,
            JITTER_MS,
            RATE_BPS,
            SLICE_BYTES,
            argument(
                "corrupt_prob",
                "number",
                false,
                "the chance from 0.0 to 1.0 to change a byte; default 0.0",
            ),
            argument(
                "terminate_prob",
                "number",
                false,
                "the chance from 0.0 to 1.0 to close a connection on a write; default 0.0",
            ),
            SEED,
        ],
    ),
    ("stop_proxy", &[LISTEN]),
    (
        "inject_latency",
        &[LISTEN, UPSTREAM, DELAY_MS, JITTER_MS, SEED],
    ),
    ("throttle_bandwidth", &[LISTEN, UPSTREAM, RATE_BPS]),
    ("fragment_stream", &[LISTEN, UPSTREAM, SLICE_BYTES]),
    ("corrupt_bytes", &[LISTEN, UPSTREAM, PROBABILITY, SEED]),
    (
        "terminate_connections",
        &[LISTEN, UPSTREAM, PROBABILITY, SEED],
    ),
    ("reachable", &[HOST, PORT]),
    ("measured_latency", &[HOST, PORT]),
    (
        "answers",
        &[
            HOST,
            PORT,
            argument(
                "greeting",
                "text",
                true,
                "the question to send: redis-ping, a Redis PING",
            ),
            argument(
                "wait_s",
                "number",
                false,
                "seconds to wait for an answer; default 2, at most 60",
            ),
        ],
    ),
];

/// [`NativeExecutor`] for the `tumult-net` TCP chaos-proxy plugin.
pub struct NetExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for NetExecutor {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    /// A proxy listens on a port of the machine Tumult runs on.
    fn listed_on_a_service(&self) -> &'static [&'static str] {
        &[
            "start_proxy",
            "stop_proxy",
            "inject_latency",
            "throttle_bandwidth",
            "fragment_stream",
            "corrupt_bytes",
            "terminate_connections",
        ]
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn probes(&self) -> &'static [&'static str] {
        PROBES
    }

    fn layer(&self, function: &str, _args: &NativeArgs) -> Option<Layer> {
        // They connect as a client does.
        self.is_probe(function).then_some(Layer::Black)
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        ARGUMENTS
            .iter()
            .find(|(name, _)| *name == function)
            .map_or(&[], |(_, arguments)| arguments)
    }

    fn targets(&self, function: &str) -> &'static [(&'static str, TargetKind)] {
        match function {
            "stop_proxy" => STOP_TARGETS,
            probe if PROBES.contains(&probe) => PROBE_TARGETS,
            proxy if FUNCTIONS.contains(&proxy) => PROXY_TARGETS,
            _ => &[],
        }
    }

    fn target_ports(&self, function: &str) -> &'static [(&'static str, &'static str)] {
        if PROBES.contains(&function) {
            return PROBE_PORT;
        }
        &[]
    }

    /// Only a probe: a proxy belongs to a run, see [`run`].
    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        run(function, args, None).await
    }
}

/// Run `function` for the run whose folder is `run`. A proxy belongs to that
/// run; a probe needs none.
///
/// # Errors
///
/// The error of the function, or that a proxy has no run to belong to.
pub async fn run(
    function: &str,
    args: &NativeArgs,
    run: Option<RunFolder<'_>>,
) -> Result<String, NativeError> {
    // Validate the function name before touching arguments, so typos
    // fail with the available-function list instead of argument errors.
    if !FUNCTIONS.contains(&function) {
        return Err(NativeError::unknown_function(PLUGIN, function, FUNCTIONS));
    }

    match function {
        "reachable" | "measured_latency" => probe(function, args).await,
        "answers" => answers(args).await,
        // The rollback only needs the listen address.
        "stop_proxy" => actions::stop_proxy(owner(run)?, arg_addr(args, "listen")?)
            .await
            .map_err(NativeError::execution),
        "inject_latency" => {
            let (listen, upstream) = endpoints(args)?;
            let delay_ms = as_ms(args, "delay_ms")?;
            let jitter_ms = as_ms(args, "jitter_ms")?;
            actions::inject_latency(
                owner(run)?,
                listen,
                upstream,
                delay_ms,
                jitter_ms,
                seed(args)?,
            )
            .await
            .map_err(NativeError::execution)
        }
        "throttle_bandwidth" => {
            let (listen, upstream) = endpoints(args)?;
            actions::throttle_bandwidth(owner(run)?, listen, upstream, as_usize(args, "rate_bps")?)
                .await
                .map_err(NativeError::execution)
        }
        "fragment_stream" => {
            let (listen, upstream) = endpoints(args)?;
            actions::fragment_stream(
                owner(run)?,
                listen,
                upstream,
                as_usize(args, "slice_bytes")?,
            )
            .await
            .map_err(NativeError::execution)
        }
        "corrupt_bytes" => {
            let (listen, upstream) = endpoints(args)?;
            let probability = as_prob(args, "probability")?;
            actions::corrupt_bytes(owner(run)?, listen, upstream, probability, seed(args)?)
                .await
                .map_err(NativeError::execution)
        }
        "terminate_connections" => {
            let (listen, upstream) = endpoints(args)?;
            let probability = as_prob(args, "probability")?;
            actions::terminate_connections(owner(run)?, listen, upstream, probability, seed(args)?)
                .await
                .map_err(NativeError::execution)
        }
        "start_proxy" => {
            let (listen, upstream) = endpoints(args)?;
            let profile = FaultProfile {
                delay_ms: as_ms(args, "delay_ms")?,
                jitter_ms: as_ms(args, "jitter_ms")?,
                rate_bps: as_usize(args, "rate_bps")?,
                slice_bytes: as_usize(args, "slice_bytes")?,
                corrupt_prob: as_prob(args, "corrupt_prob")?,
                terminate_prob: as_prob(args, "terminate_prob")?,
                seed: seed(args)?,
            };
            actions::start_proxy(owner(run)?, listen, upstream, profile)
                .await
                .map_err(NativeError::execution)
        }
        _ => Err(NativeError::unknown_function(PLUGIN, function, FUNCTIONS)),
    }
}

/// The run that a proxy belongs to.
fn owner(run: Option<RunFolder<'_>>) -> Result<RunFolder<'_>, NativeError> {
    run.ok_or_else(|| {
        NativeError::Failed("a chaos proxy belongs to a run, and none runs here".into())
    })
}

/// The `listen` and `upstream` addresses of a proxy function.
fn endpoints(args: &NativeArgs) -> Result<(SocketAddr, SocketAddr), NativeError> {
    Ok((arg_addr(args, "listen")?, arg_addr(args, "upstream")?))
}

/// The `seed` of a function that draws at random: 0 when a step gives none.
fn seed(args: &NativeArgs) -> Result<u64, NativeError> {
    Ok(u64::from(arg_num::<u32>(args, "seed")?.unwrap_or(0)))
}

/// The milliseconds of the argument `key`: 0 when a step gives none.
fn as_ms(args: &NativeArgs, key: &str) -> Result<u64, NativeError> {
    Ok(u64::from(arg_num::<u32>(args, key)?.unwrap_or(0)))
}

/// The count of the argument `key`: 0 when a step gives none.
fn as_usize(args: &NativeArgs, key: &str) -> Result<usize, NativeError> {
    let value = arg_num::<u32>(args, key)?.unwrap_or(0);
    Ok(usize::try_from(value).unwrap_or(usize::MAX))
}

/// The probability of the argument `key`: 0 when a step gives none.
fn as_prob(args: &NativeArgs, key: &str) -> Result<f64, NativeError> {
    Ok(arg_float(args, key)?.unwrap_or(0.0))
}

/// Run the probe `function` against the `host` and `port` arguments.
/// `reachable` gives `true` or `false`; `measured_latency` gives the
/// handshake time in milliseconds.
async fn probe(function: &str, args: &NativeArgs) -> Result<String, NativeError> {
    let (host, port) = endpoint(args)?;
    if function == "reachable" {
        return probes::reachable(host, port)
            .await
            .map(|up| up.to_string())
            .map_err(NativeError::execution);
    }
    probes::measured_latency(host, port)
        .await
        .map(|millis| millis.to_string())
        .map_err(NativeError::execution)
}

/// Whether the `host` and `port` arguments answer the greeting the step
/// picks: `true` or `false`.
async fn answers(args: &NativeArgs) -> Result<String, NativeError> {
    let (host, port) = endpoint(args)?;
    let question = probes::greeting(arg_str(args, "greeting")?)
        .ok_or_else(|| NativeError::invalid_argument("greeting", "expected redis-ping"))?;
    let up = probes::answers(host, port, question, wait_of(args)?).await;
    Ok(up.to_string())
}

/// The `host` and `port` arguments of a probe.
fn endpoint(args: &NativeArgs) -> Result<(&str, u16), NativeError> {
    let host = arg_str(args, "host")?;
    let port = arg_num::<u16>(args, "port")?.ok_or_else(|| NativeError::MissingArgument {
        argument: "port".to_string(),
    })?;
    Ok((host, port))
}

/// The seconds of `wait_s`, more than 0 and at most [`MAX_WAIT`].
fn wait_of(args: &NativeArgs) -> Result<Duration, NativeError> {
    let Some(seconds) = arg_float(args, "wait_s")? else {
        return Ok(DEFAULT_WAIT);
    };
    Duration::try_from_secs_f64(seconds)
        .ok()
        .filter(|wait| !wait.is_zero() && *wait <= MAX_WAIT)
        .ok_or_else(|| {
            NativeError::invalid_argument(
                "wait_s",
                format!(
                    "expected a number of seconds more than 0 and at most {}",
                    MAX_WAIT.as_secs()
                ),
            )
        })
}

/// Extract a socket-address argument.
fn arg_addr(args: &NativeArgs, key: &str) -> Result<SocketAddr, NativeError> {
    // Resolve via `to_socket_addrs` rather than a bare `SocketAddr` parse so a
    // DNS name works as well as a literal IP — `upstream: demo-app:8080` is the
    // norm on container/Kubernetes networks, not `10.0.0.5:8080`. A literal
    // `host:port` still resolves through this path unchanged.
    let value = arg_str(args, key)?;
    value
        .to_socket_addrs()
        .map_err(|e| NativeError::invalid_argument(key, e.to_string()))?
        .next()
        .ok_or_else(|| NativeError::invalid_argument(key, "resolved to no addresses"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_probe_says_where_it_looks_from_and_an_action_does_not() {
        let args = NativeArgs::new();
        for function in NetExecutor.functions() {
            let layer = NetExecutor
                .is_probe(function)
                .then_some(tumult_plugin::Layer::Black);
            assert_eq!(NetExecutor.layer(function, &args), layer, "{function}");
        }
    }

    #[test]
    fn each_function_gives_its_own_arguments() {
        let names = |arguments: &[NativeArgument]| -> Vec<&'static str> {
            arguments.iter().map(|argument| argument.name).collect()
        };

        for (function, declared) in ARGUMENTS {
            let given = NetExecutor.arguments(function);
            assert_eq!(names(given), names(declared), "{function}");
        }
        assert_eq!(names(NetExecutor.arguments("reachable")), ["host", "port"]);
        assert!(NetExecutor.arguments("no_such").is_empty());
    }

    #[test]
    fn a_service_starts_these_functions_only_under_an_entry_of_its_operator() {
        assert_eq!(
            NetExecutor.listed_on_a_service(),
            [
                "start_proxy",
                "stop_proxy",
                "inject_latency",
                "throttle_bandwidth",
                "fragment_stream",
                "corrupt_bytes",
                "terminate_connections",
            ]
        );
    }

    #[test]
    fn a_probe_names_the_argument_of_its_port_and_a_proxy_none() {
        let executor = NetExecutor;
        for probe in PROBES {
            assert_eq!(executor.target_ports(probe), [("host", "port")]);
        }
        assert!(executor.target_ports("start_proxy").is_empty());
    }

    #[test]
    fn each_function_names_the_targets_it_reaches() {
        let executor = NetExecutor;
        let proxy = [
            ("listen", TargetKind::HostPort),
            ("upstream", TargetKind::HostPort),
        ];
        assert_eq!(executor.targets("start_proxy"), proxy);
        assert_eq!(executor.targets("inject_latency"), proxy);
        assert_eq!(
            executor.targets("stop_proxy"),
            [("listen", TargetKind::HostPort)]
        );
        for probe in ["reachable", "measured_latency"] {
            assert_eq!(executor.targets(probe), [("host", TargetKind::Host)]);
        }
        assert!(executor.targets("no_such_function").is_empty());
    }

    #[test]
    fn metadata_names_plugin_and_functions() {
        let executor = NetExecutor;
        assert_eq!(executor.name(), "tumult-net");
        assert!(executor.functions().contains(&"start_proxy"));
        assert!(executor.functions().contains(&"stop_proxy"));
    }

    #[test]
    fn reachable_and_measured_latency_are_registered_probes() {
        let executor = NetExecutor;
        assert_eq!(
            executor.probes(),
            ["reachable", "measured_latency", "answers"]
        );
        for probe in executor.probes() {
            assert!(executor.functions().contains(probe), "{probe}");
        }
    }

    /// [`run`] for a run that has a folder.
    async fn in_a_run(function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        let folder = RunFolder::new(std::path::Path::new("/nowhere"));
        run(function, args, Some(folder)).await
    }

    fn host_and_port(port: u16) -> NativeArgs {
        NativeArgs::from([
            ("host".into(), serde_json::json!("127.0.0.1")),
            ("port".into(), serde_json::json!(port)),
        ])
    }

    #[tokio::test]
    async fn reachable_says_true_for_a_listener_on_this_machine() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let output = NetExecutor
            .execute("reachable", &host_and_port(port))
            .await
            .unwrap();

        assert_eq!(output, "true");
    }

    #[tokio::test]
    async fn measured_latency_gives_the_handshake_time_in_milliseconds() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let output = NetExecutor
            .execute("measured_latency", &host_and_port(port))
            .await
            .unwrap();

        let millis: f64 = output.parse().expect("a number of milliseconds");
        assert!((0.0..5000.0).contains(&millis), "{millis}");
    }

    /// The arguments of `answers` to a port on this machine.
    fn asks(port: u16, wait_s: serde_json::Value) -> NativeArgs {
        let mut args = host_and_port(port);
        args.insert("greeting".into(), serde_json::json!("redis-ping"));
        args.insert("wait_s".into(), wait_s);
        args
    }

    #[tokio::test]
    async fn answers_says_false_for_a_port_that_accepts_and_stays_silent() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let args = asks(port, serde_json::json!(0.2));
        let output = NetExecutor.execute("answers", &args).await.unwrap();

        assert_eq!(output, "false");
    }

    #[tokio::test]
    async fn answers_takes_only_a_greeting_it_knows_and_a_wait_within_its_limits() {
        let mut free_text = asks(80, serde_json::json!(1));
        free_text.insert("greeting".into(), serde_json::json!("FLUSHALL"));
        let refused = NetExecutor.execute("answers", &free_text).await;
        assert!(
            refused.unwrap_err().to_string().contains("redis-ping"),
            "a step never gives the bytes to send"
        );
        for wait_s in [0.0, -1.0, 60.1] {
            let args = asks(80, serde_json::json!(wait_s));
            let refused = NetExecutor.execute("answers", &args).await.unwrap_err();
            assert!(refused.to_string().contains("at most 60"), "{refused}");
        }
        assert_eq!(
            wait_of(&asks(80, serde_json::json!(60))).unwrap(),
            Duration::from_secs(60)
        );
        assert_eq!(wait_of(&host_and_port(80)).unwrap(), Duration::from_secs(2));
    }

    #[tokio::test]
    async fn a_probe_without_a_port_names_the_missing_argument() {
        let args = NativeArgs::from([("host".into(), serde_json::json!("127.0.0.1"))]);
        for probe in ["reachable", "measured_latency"] {
            let err = NetExecutor.execute(probe, &args).await.unwrap_err();
            assert_eq!(
                err.to_string(),
                "argument `port`: it is missing. Add it under arguments"
            );
        }
    }

    #[tokio::test]
    async fn a_probe_without_a_host_names_the_missing_argument() {
        let args = NativeArgs::from([("port".into(), serde_json::json!(80))]);
        for probe in ["reachable", "measured_latency"] {
            let err = NetExecutor.execute(probe, &args).await.unwrap_err();
            assert_eq!(
                err.to_string(),
                "argument `host`: it is missing. Add it under arguments"
            );
        }
    }

    #[tokio::test]
    async fn unknown_function_is_rejected() {
        let args = NativeArgs::from([("listen".into(), serde_json::json!("127.0.0.1:19999"))]);
        let err = NetExecutor.execute("drop_all", &args).await.unwrap_err();
        assert!(
            matches!(err, NativeError::UnknownFunction { .. }),
            "expected UnknownFunction, got: {err:?}"
        );
    }

    #[tokio::test]
    async fn invalid_listen_address_is_typed_error() {
        let args = NativeArgs::from([("listen".into(), serde_json::json!("not-an-addr"))]);
        let err = in_a_run("inject_latency", &args).await.unwrap_err();
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
        assert!(err.to_string().contains("listen"));
    }

    #[tokio::test]
    async fn missing_listen_address_is_typed_error() {
        let err = in_a_run("stop_proxy", &NativeArgs::new())
            .await
            .unwrap_err();
        assert!(matches!(err, NativeError::MissingArgument { .. }));
    }

    #[tokio::test]
    async fn stop_proxy_without_running_proxy_is_idempotent() {
        // Kernel-assigned, and held until the test ends, so the pidfile keyed
        // on the address cannot be shared with another test.
        let reserved = std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
        let listen = reserved.local_addr().expect("read the bound address");
        let args = NativeArgs::from([("listen".into(), serde_json::json!(listen.to_string()))]);
        let dir = tempfile::tempdir().unwrap();
        let folder = Some(RunFolder::new(dir.path()));
        let output = run("stop_proxy", &args, folder).await.unwrap();
        assert!(output.contains("no chaos proxy of this run"));

        let without_a_run = NetExecutor.execute("stop_proxy", &args).await;
        assert!(without_a_run
            .unwrap_err()
            .to_string()
            .contains("belongs to a run"));
    }

    /// listen == upstream with every optional argument present: each arm's
    /// argument parsing runs, then the action's proxy-loop guard rejects the
    /// call deterministically without any proxyd daemon.
    fn proxy_loop_args() -> NativeArgs {
        NativeArgs::from([
            ("listen".into(), serde_json::json!("127.0.0.1:64123")),
            ("upstream".into(), serde_json::json!("127.0.0.1:64123")),
            ("delay_ms".into(), serde_json::json!(10)),
            ("jitter_ms".into(), serde_json::json!(5)),
            ("rate_bps".into(), serde_json::json!(1024)),
            ("slice_bytes".into(), serde_json::json!(64)),
            ("probability".into(), serde_json::json!(0.5)),
            ("corrupt_prob".into(), serde_json::json!(0.1)),
            ("terminate_prob".into(), serde_json::json!(0.2)),
            ("seed".into(), serde_json::json!(42)),
        ])
    }

    #[tokio::test]
    async fn every_fault_arm_rejects_a_proxy_loop() {
        for function in [
            "start_proxy",
            "inject_latency",
            "throttle_bandwidth",
            "fragment_stream",
            "corrupt_bytes",
            "terminate_connections",
        ] {
            let folder = Some(RunFolder::new(std::path::Path::new("/nowhere")));
            let err = run(function, &proxy_loop_args(), folder).await.unwrap_err();
            assert!(
                matches!(err, NativeError::Execution { .. }),
                "{function}: expected Execution, got: {err:?}"
            );
            assert!(
                err.to_string().contains("proxy loop"),
                "{function}: err: {err}"
            );
        }
    }

    #[tokio::test]
    async fn invalid_upstream_address_is_typed_error() {
        let args = NativeArgs::from([
            ("listen".into(), serde_json::json!("127.0.0.1:64124")),
            ("upstream".into(), serde_json::json!("not-an-addr")),
        ]);
        let err = in_a_run("start_proxy", &args).await.unwrap_err();
        assert!(
            matches!(err, NativeError::InvalidArgument { .. }),
            "expected InvalidArgument, got: {err:?}"
        );
        assert!(err.to_string().contains("upstream"));
    }

    /// Each fault refuses a number of the wrong type before it starts a
    /// proxy, so the value is not read as 0. The proxy loop of
    /// `proxy_loop_args` would fail the call later, without the check.
    #[tokio::test]
    async fn a_number_of_the_wrong_type_is_refused_and_not_read_as_zero() {
        let whole = "a whole number from 0 to 4294967295";
        let cases = [
            (
                "inject_latency",
                "delay_ms",
                serde_json::json!("10"),
                format!("{whole}, got the text \"10\""),
            ),
            (
                "inject_latency",
                "jitter_ms",
                serde_json::json!(-5),
                format!("{whole}, got -5"),
            ),
            (
                "start_proxy",
                "seed",
                serde_json::json!("42"),
                format!("{whole}, got the text \"42\""),
            ),
            (
                "throttle_bandwidth",
                "rate_bps",
                serde_json::json!(1.5),
                format!("{whole}, got 1.5"),
            ),
            (
                "fragment_stream",
                "slice_bytes",
                serde_json::json!([64]),
                format!("{whole}, got a list"),
            ),
            (
                "corrupt_bytes",
                "probability",
                serde_json::json!("0.5"),
                "a number, got the text \"0.5\"".to_string(),
            ),
            (
                "terminate_connections",
                "probability",
                serde_json::json!({"p": 0.2}),
                "a number, got an object".to_string(),
            ),
            (
                "start_proxy",
                "corrupt_prob",
                serde_json::json!(true),
                "a number, got true".to_string(),
            ),
            (
                "start_proxy",
                "terminate_prob",
                serde_json::json!("0.2"),
                "a number, got the text \"0.2\"".to_string(),
            ),
        ];
        for (function, key, value, expected) in cases {
            let mut args = proxy_loop_args();
            args.insert(key.into(), value);
            let err = in_a_run(function, &args).await.unwrap_err();
            assert!(
                matches!(err, NativeError::InvalidArgument { .. }),
                "{function} {key}: expected InvalidArgument, got: {err:?}"
            );
            assert_eq!(
                err.to_string(),
                format!("argument `{key}`: expected {expected}"),
                "{function}"
            );
        }
    }

    #[tokio::test]
    async fn a_listen_address_that_is_not_text_names_the_value_given() {
        let args = NativeArgs::from([("listen".into(), serde_json::json!(8080))]);
        let err = in_a_run("stop_proxy", &args).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "argument `listen`: expected text, got 8080"
        );
    }
}
