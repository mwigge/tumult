//! The `tumultd serve` wiring: config, TLS ([`tls`]), the OTLP gRPC/HTTP
//! servers, the background supervisors, and the shutdown drain. The
//! embedded web UI lives in [`ui`], what a browser is told about an answer
//! in [`browser_policy`], tests in `tests`.

mod browser_policy;
mod runs_at_stop;
#[cfg(test)]
mod tests;
mod tls;
mod ui;

use std::sync::Arc;

use anyhow::{Context, Result};
use tumult_ingest::{Config, IngestWriter};
use tumult_lake::Store;

use crate::admin::enforce_bind_guard;
use crate::lake_jobs::{
    lake_interval_from_env, spawn_lake_scheduler, spawn_version_backfill, BACKFILL_PAUSE,
};
use crate::reports::{
    report_interval_from_env, report_router, spawn_report_scheduler, ReportState,
};
use tls::{load_tls, warn_if_plaintext_on_network};
use ui::page_or_no_route;

/// One listener task and how it ended.
type Listener<E> = tokio::task::JoinHandle<std::result::Result<(), E>>;

async fn stopped<E>(listener: &mut Listener<E>, name: &'static str) -> Result<()>
where
    E: std::error::Error + Send + Sync + 'static,
{
    listener
        .await
        .with_context(|| format!("{name} task panicked"))?
        .context(name)
}

/// Something that pushes pending telemetry out, to a listener that must
/// still be serving when it is asked to.
trait Flush: Send + Sync + 'static {
    fn flush(&self);
}

/// How long a stopping daemon waits for its pending telemetry to be
/// exported. An ordinary flush takes milliseconds; this is for an exporter
/// that hangs, which must not hold up the shutdown.
const FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Flushes `telemetry` and waits at most [`FLUSH_TIMEOUT`] for it.
async fn flush_telemetry<F: Flush>(telemetry: Arc<F>) {
    flush_within(telemetry, FLUSH_TIMEOUT).await;
}

/// Flushes `telemetry` off the async workers: the exporters block on
/// network I/O. After `limit` the shutdown goes on without the flush, which
/// is left to finish or fail on its own thread.
async fn flush_within<F: Flush>(telemetry: Arc<F>, limit: std::time::Duration) {
    let flush = tokio::task::spawn_blocking(move || telemetry.flush());
    let Ok(flushed) = tokio::time::timeout(limit, flush).await else {
        tracing::warn!(
            name: "daemon.telemetry.flush.timed_out",
            { timeout_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX) },
            "telemetry flush did not finish in time; pending telemetry may be lost"
        );
        return;
    };
    let Err(error) = flushed else {
        return;
    };
    tracing::warn!(
        name: "daemon.telemetry.flush.failed",
        { error.message = %tumult_otel::logging::err(&error), error.type = "task_join" },
        "telemetry flush task failed; pending telemetry is lost"
    );
}

/// Waits until both listeners have stopped. A listener that fails ends
/// the wait at once and stops the other one: a daemon that could not
/// bind its HTTP address must not stay up answering gRPC only.
///
/// The failure ends the process, so it is logged as `process.fatal` here
/// and `telemetry` is flushed before any listener is stopped: stopped
/// first, the listener that receives the daemon's own telemetry would be
/// gone, the failure would never reach the store, and the export would sit
/// out its timeouts against a closed port. When the listener that failed is
/// that very one, there is nobody to flush to and the events reach stderr
/// only.
async fn until_both_stop<G, H, F>(
    mut grpc: Listener<G>,
    mut http: Listener<H>,
    telemetry: &Arc<F>,
) -> Result<()>
where
    G: std::error::Error + Send + Sync + 'static,
    H: std::error::Error + Send + Sync + 'static,
    F: Flush,
{
    let outcome = tokio::try_join!(
        stopped(&mut grpc, "gRPC server"),
        stopped(&mut http, "HTTP server"),
    );
    let Err(error) = outcome else {
        return Ok(());
    };
    tracing::error!(
        name: "daemon.listener.failed",
        { error.message = %tumult_otel::logging::err(&error) },
        "a listener failed; stopping the daemon"
    );
    let error = crate::events::report_fatal(error);
    flush_telemetry(Arc::clone(telemetry)).await;
    grpc.abort();
    http.abort();
    Err(error)
}

/// What runs beside the listeners and holds the ingest writer open.
struct Workers {
    /// Tells the background tasks to stop.
    shutdown: tokio_util::sync::CancellationToken,
    /// The background tasks by name; each holds an `IngestWriter` clone.
    tasks: Vec<(&'static str, tokio::task::JoinHandle<()>)>,
    run_queue: tumult_ingest::RunQueue,
    writer: tokio::task::JoinHandle<()>,
}

impl Workers {
    /// Stop everything and wait until the writer has persisted what was
    /// queued. Order matters: signal the background tasks that hold an
    /// `IngestWriter` clone, wait for them to finish so those clones are
    /// dropped, and only then wait for the writer channel to close: the
    /// drain completes only once every sender is gone.
    async fn drain(self) -> Result<()> {
        self.shutdown.cancel();
        for (name, task) in self.tasks {
            task.await
                .with_context(|| format!("{name} task panicked"))?;
        }
        self.run_queue.shutdown();
        drop(self.run_queue);
        self.writer.await.context("ingest writer task")
    }
}

/// How long a daemon that stops because a listener failed waits for the
/// drain. A failed listener is aborted, not shut down gracefully, so a
/// connection it accepted may live on holding the writer open; a clean
/// stop has no such connection and waits without a limit.
const FAILED_DRAIN_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The end of the daemon's life, once the public listeners have stopped
/// as `served` says: the loopback listener, then the drain. A listener
/// that failed is still the outcome, but only after the drain: what was
/// queued for the writer is persisted on every way out.
async fn finish<E>(
    served: Result<()>,
    loopback: Option<Listener<E>>,
    workers: Workers,
    failed_drain_limit: std::time::Duration,
) -> Result<()>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let served = match (served, loopback) {
        (Ok(()), Some(mut task)) => stopped(&mut task, "internal gRPC loopback server").await,
        (failed, Some(task)) => {
            task.abort();
            failed
        }
        (served, None) => served,
    };
    let Err(failure) = served else {
        tracing::info!(name: "daemon.ingest.draining", "servers stopped; draining ingest writer");
        return workers.drain().await;
    };
    tracing::info!(
        name: "daemon.ingest.draining_after_failure",
        "a listener failed; draining ingest writer before exit"
    );
    match tokio::time::timeout(failed_drain_limit, workers.drain()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::error!(
            name: "daemon.ingest.drain_failed",
            { error.message = %tumult_otel::logging::err(&error) },
            "drain after a listener failure failed"
        ),
        Err(_) => tracing::error!(
            name: "daemon.ingest.drain_timed_out",
            { timeout_ms = failed_drain_limit.as_millis() as u64 },
            "ingest writer still held open after a listener failure; exiting without waiting longer"
        ),
    }
    Err(failure)
}

/// Bind one of the daemon's public addresses, naming it when it cannot
/// be had. A listener the caller bound already is used as it is.
async fn bind(
    bound: Option<tokio::net::TcpListener>,
    addr: std::net::SocketAddr,
    name: &'static str,
) -> Result<tokio::net::TcpListener> {
    if let Some(listener) = bound {
        return Ok(listener);
    }
    tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("{name}: bind {addr}"))
}

/// Wait for SIGTERM or SIGINT.
async fn shutdown_signal(name: &'static str) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = sigterm.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
        tracing::info!(
            name: "daemon.shutdown.signal",
            { resilience.task.name = name },
            "shutdown signal received"
        );
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Flushes and shuts down the daemon's telemetry exactly once: on the
/// shutdown signal while the listener it exports to still accepts (see
/// [`shutdown_after_telemetry_flush`]), or else on drop, which covers every
/// other exit path from `serve` — including `?` early returns — so telemetry
/// is not lost exactly on the failed runs where it matters most.
struct TelemetryShutdown {
    telemetry: tumult_otel::telemetry::TumultTelemetry,
    finished: std::sync::atomic::AtomicBool,
}

impl TelemetryShutdown {
    fn new(telemetry: tumult_otel::telemetry::TumultTelemetry) -> Self {
        Self {
            telemetry,
            finished: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn finish(&self) {
        if self
            .finished
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        self.telemetry.shutdown();
    }
}

impl Drop for TelemetryShutdown {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Flush for TelemetryShutdown {
    fn flush(&self) {
        self.finish();
    }
}

/// Shutdown trigger for the gRPC listener that receives the daemon's own
/// telemetry. It resolves only after the pending spans, metrics and log
/// events have been exported, so the listener is still there to take them.
/// Events logged later in the shutdown reach stderr only.
async fn shutdown_after_telemetry_flush(name: &'static str, telemetry: Arc<TelemetryShutdown>) {
    shutdown_signal(name).await;
    flush_telemetry(telemetry).await;
}

/// Shutdown trigger for a gRPC listener: the one carrying the daemon's own
/// telemetry (`telemetry` is `Some`) flushes it first.
async fn grpc_shutdown(name: &'static str, telemetry: Option<Arc<TelemetryShutdown>>) {
    let Some(telemetry) = telemetry else {
        return shutdown_signal(name).await;
    };
    shutdown_after_telemetry_flush(name, telemetry).await;
}

/// The public listeners a caller has bound already, so that no other
/// socket can take their ports before the daemon starts. An address with
/// no listener here is bound from the configuration.
#[derive(Default)]
struct Bound {
    grpc: Option<tokio::net::TcpListener>,
    http: Option<tokio::net::TcpListener>,
}

/// Serve under the tool policy: `/etc/tumult/tools.toon` when it is there,
/// else the file of the operator, `tool_policy` or the one
/// `TUMULT_TOOL_POLICY` names. Both there stops the start.
pub(crate) async fn serve(tool_policy: Option<std::path::PathBuf>) -> Result<()> {
    serve_with(Bound::default(), tool_policy_reader(tool_policy)).await
}

/// Who reads the tool policy of the daemon: the system file when it is
/// there, else the file of the operator, given as `flag` or in
/// `TUMULT_TOOL_POLICY`. Nothing a run sends names the file.
fn tool_policy_reader(flag: Option<std::path::PathBuf>) -> tumult_core::tool_policy::Reader {
    let operator = flag.or_else(|| {
        std::env::var_os(tumult_core::tool_policy::POLICY_VARIABLE)
            .filter(|path| !path.is_empty())
            .map(std::path::PathBuf::from)
    });
    tumult_core::tool_policy::Reader::Service { operator }
}

/// Say at the start which tool policy the runs of the daemon use. A file
/// that can not be taken refuses each run; the daemon still serves.
fn announce_tool_policy(reader: &tumult_core::tool_policy::Reader) {
    if let Some(warning) = tumult_plugin::discovery::plugin_path_warning() {
        tracing::warn!(name: "tool_policy.plugin_path", target: tumult_core::tool_policy::SERVICE_ONLY, { warning = %warning }, "a variable is no longer read");
    }
    tumult_exec::warn_of_hidden_processes();
    tumult_exec::list_plugins_under(reader.clone());
    let policy = match tumult_exec::load_policy(reader) {
        Ok(policy) => policy,
        Err(error) => {
            tracing::error!(
                name: "tool_policy.not_taken",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { error.message = %error.for_the_log(), file.path = %error.path().display() },
                "the tool policy file was not taken; every run is refused until it is fixed"
            );
            return;
        }
    };
    tumult_exec::warn_of_unknown_functions(&policy);
    match (policy.path(), policy.digest()) {
        (Some(path), Some(digest)) => tracing::info!(
            name: "tool_policy.loaded",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { tool_policy.path = %path.display(), tool_policy.digest = %digest },
            "runs use the tools Tumult provides and the entries of this policy file"
        ),
        _ => tracing::info!(
            name: "tool_policy.none",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            "no tool policy file; runs use only the tools Tumult provides"
        ),
    }
}

/// The tools of others that the daemon reads, from the file that
/// `TUMULT_CONNECTORS_FILE` names, and what the API says of that file. The
/// log says it at the start. A file that can not be taken gives none; the
/// daemon still serves.
fn read_connectors() -> (tumult_api::ConnectorsFile, Vec<tumult_connect::Connector>) {
    let Some(path) = tumult_connect::named_file(None) else {
        return (tumult_api::ConnectorsFile::None, Vec::new());
    };
    match tumult_connect::Connectors::read(&path) {
        Ok(connectors) => {
            let names: Vec<&str> = connectors.all().iter().map(|c| c.name.as_str()).collect();
            tracing::info!(
                name: "connectors.loaded",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { file.path = %path.display(), connector.names = %names.join(", ") },
                "the daemon knows these connectors"
            );
            let all = connectors.all().to_vec();
            (crate::connectors::as_the_api_shows(&all), all)
        }
        Err(error) => {
            tracing::error!(
                name: "connectors.not_taken",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { error.message = %error, file.path = %path.display() },
                "the connectors file was not taken; the daemon runs with no connector until it is \
                 fixed and the daemon starts again"
            );
            (tumult_api::ConnectorsFile::NotTaken, Vec::new())
        }
    }
}

/// [`serve`], on the listeners in `bound`, with the tool policy file of
/// `TUMULT_TOOL_POLICY`.
#[cfg(test)]
async fn serve_on(bound: Bound) -> Result<()> {
    serve_with(bound, tool_policy_reader(None)).await
}

/// [`serve`], on the listeners in `bound`. Each one must be bound to its
/// configured address: the daemon exports its own telemetry to the
/// configured gRPC address.
async fn serve_with(bound: Bound, tool_policy: tumult_core::tool_policy::Reader) -> Result<()> {
    // A tool policy file the operator names must be there: no other file
    // takes its place.
    tool_policy.candidates()?;
    // A list of production names that can not be read says nothing of what
    // is production.
    tumult_core::environment::production_names().map_err(anyhow::Error::msg)?;
    // The simple sign-in of a demo stops the start of any other server.
    let sign_in_rules = crate::sign_in::rules_of_this_process()?;
    let mut config = Config::from_env().map_err(anyhow::Error::msg)?;
    // Fail-closed: refuse a token-less OTLP ingest on a network interface.
    config.ensure_ingest_auth().map_err(anyhow::Error::msg)?;
    // A forecast URL the daemon can never use stops the start here, before
    // an address is bound or the daemon's own telemetry starts.
    tumult_api::ApiState::check_forecast_env().map_err(anyhow::Error::msg)?;
    // Load (and thereby validate) the TLS materials before binding anything:
    // a bad cert/key fails startup here with a clear message.
    let tls = load_tls(&config).await?;
    warn_if_plaintext_on_network(&config, tls.is_some());
    let environment = tumult_core::environment::of_this_process();
    crate::events::starting(&config, tls.is_some(), environment.as_deref());
    crate::events::warn_of_no_environment(environment.as_deref());
    crate::events::warn_of_unclear_names(&config.db_path, environment.as_deref());
    crate::sign_in::warn_of_the_demo(sign_in_rules);

    // With gRPC TLS enabled, the daemon's own exporter does not dial its
    // public TLS listener: the certificate need not name a loopback address,
    // nor the daemon trust the CA that signed it. It exports to a plaintext
    // listener on an ephemeral loopback port instead: network-facing ingest
    // stays TLS-only while self-telemetry keeps working.
    let internal_grpc_listener = if tls.is_some() {
        Some(
            tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .await
                .context("bind internal loopback gRPC listener")?,
        )
    } else {
        None
    };
    // When the ingest is token-guarded the loopback must authenticate too —
    // otherwise its spans are rejected (UNAUTHENTICATED) and silently dropped.
    let loopback_headers = config.ingest_token.as_deref().map(|token| {
        let mut map = tonic::metadata::MetadataMap::new();
        map.insert(
            "authorization",
            format!("Bearer {token}")
                .parse()
                .expect("ingest token is valid gRPC metadata"),
        );
        map
    });
    let (store, writer) =
        Store::open_to_write(&config.db_path, tumult_lake::Hold::Long).context("open store")?;
    // One writer per lake: the daemon holds the writer lock of its lake as
    // long as it runs, also while no writer of its own is open, so a write
    // from another process is refused. The writer above has a share of it.
    let _lake_lock =
        tumult_lake::LakeLock::acquire(&config.db_path).context("hold the writer lock")?;

    // Auth bind guard + demo bootstrap: refuses a network-exposed bind with
    // zero users and no bootstrap password; provisions the env bootstrap
    // admin/token on the zero-users path. Runs before any server binds.
    enforce_bind_guard(&writer, &store, &config, sign_in_rules)?;

    // Both public addresses are bound here, before the writer, the run
    // queue or any background task exists: a daemon that cannot have its
    // addresses exits having started, and touched, nothing.
    let grpc_listener = bind(bound.grpc, config.otlp_grpc_addr, "gRPC server").await?;
    let http_listener = bind(bound.http, config.otlp_http_addr, "HTTP server").await?;
    // For port 0 the system picked the ports; from here on they are known.
    config.otlp_grpc_addr = grpc_listener.local_addr()?;
    config.otlp_http_addr = http_listener.local_addr()?;
    crate::events::listening(&config);
    // An unspecified public bind (0.0.0.0) exports via localhost.
    let loopback = if let Some(listener) = &internal_grpc_listener {
        format!("http://{}", listener.local_addr()?)
    } else if config.otlp_grpc_addr.ip().is_unspecified() {
        format!("http://127.0.0.1:{}", config.otlp_grpc_addr.port())
    } else {
        format!("http://{}", config.otlp_grpc_addr)
    };

    // The daemon's own telemetry starts only now that the address it is
    // exported to is bound: started earlier, a slow start (a large store
    // to open, a loaded host) has the first batches find nobody there,
    // lose them and log an export error. What was logged before this
    // point is on stderr only.
    let otel_config = tumult_otel::config::TelemetryConfig {
        enabled: true,
        service_name: crate::events::service_name(),
        otlp_endpoint: Some(loopback),
        otlp_headers: loopback_headers,
        // It runs in many environments, and each run names its own.
        names_environment: false,
        ..tumult_otel::config::TelemetryConfig::from_env()
    };
    let telemetry = Arc::new(TelemetryShutdown::new(
        tumult_otel::telemetry::TumultTelemetry::new(otel_config),
    ));
    // The public gRPC listener carries the daemon's own telemetry unless the
    // internal loopback listener exists.
    let public_grpc_telemetry = internal_grpc_listener
        .is_none()
        .then(|| Arc::clone(&telemetry));

    let (ingest, writer_task) = IngestWriter::spawn_reconnect(writer, config.db_path.clone(), 1024);
    let entities = entity_events(&config);
    // The Star Map follows the flag, not the store: stored entities
    // outlive it.
    let entities_on_map = entities.is_some();
    let ingest = ingest.with_entity_events(entities);

    // The run queue's executor: the CLI's providers with the run's
    // resolved TUMULT_CONFIG_* / TUMULT_SECRET_* environment injected,
    // under the tool policy, read again for each run.
    announce_tool_policy(&tool_policy);
    let (connectors_file, connectors) = read_connectors();
    // The build an approval binds a native plugin to, read while the file
    // of this process is the one that started.
    std::thread::spawn(tumult_exec::of_this_build);
    let run_factory: tumult_ingest::runs::ExecutorFactory = {
        let reader = tool_policy.clone();
        std::sync::Arc::new(move |env| tumult_exec::for_service(&reader, env))
    };
    // What a run may read of this host: the variables and the secret
    // folders the tool policy lists, read again for each run.
    let run_sources: tumult_ingest::runs::ServerSources = {
        let reader = tool_policy.clone();
        std::sync::Arc::new(move || tumult_exec::take_policy(&reader))
    };

    // Reconcile runs left active by a previous process lifetime (crash,
    // kill -9) before accepting traffic: mark orphaned, attempt rollbacks,
    // record the outcome in each run's audit trail.
    match tumult_ingest::runs::reconcile_orphans(
        &ingest,
        &config.db_path,
        &run_factory,
        &run_sources,
    )
    .await
    {
        Ok(0) => {}
        Ok(count) => tracing::warn!(
            name: "runs.orphans.reconciled",
            count,
            "reconciled orphaned runs from a previous process lifetime"
        ),
        Err(e) => tracing::error!(
            name: "runs.orphans.reconcile_failed",
            { error.message = %e },
            "orphan reconciliation failed"
        ),
    }

    let run_queue = tumult_ingest::RunQueue::spawn_serving(
        ingest.clone(),
        config.db_path.clone(),
        tumult_ingest::RunQueueConfig::from_env(),
        run_factory,
        run_check(tool_policy),
        run_sources,
    );

    // OTLP/gRPC server (tumult exporter target) — TLS when configured.
    let grpc_router =
        tumult_ingest::grpc::router_with_token(ingest.clone(), config.ingest_token.clone());
    // Connections are admitted under `KRONIKA_GRPC_MAX_CONNECTIONS` and the
    // per-peer and per-site shares; unary OTLP exports and OTel-Arrow
    // streams share them. With an ingest token a connection must make an
    // authorised call in time and gives way to a newcomer until it has;
    // without one the listener cannot tell clients apart.
    let grpc_limits = tumult_ingest::listener::ConnectionLimits::from_env();
    let grpc_access = match config.ingest_token {
        Some(_) => tumult_ingest::listener::Access::Token,
        None => tumult_ingest::listener::Access::Open,
    };
    let grpc_incoming = tumult_ingest::listener::incoming(grpc_listener, grpc_limits, grpc_access);
    // The listener does the TLS handshake: its deadline ends when the
    // handshake is complete, which only the side doing it knows.
    let grpc_incoming = match tls.as_ref() {
        Some(tls) => grpc_incoming.with_tls(tls.grpc.clone()),
        None => grpc_incoming,
    };
    let grpc_server = tokio::spawn(async move {
        let result = grpc_router
            .serve_with_incoming_shutdown(
                grpc_incoming,
                grpc_shutdown("grpc", public_grpc_telemetry),
            )
            .await;
        crate::events::server_stopped("grpc", &result);
        result
    });

    // Internal plaintext gRPC loopback (only when the public gRPC listener
    // serves TLS): carries the daemon's own exporter traffic, bound to an
    // ephemeral 127.0.0.1 port chosen before the telemetry init above.
    let internal_grpc_server = internal_grpc_listener.map(|listener| {
        let router =
            tumult_ingest::grpc::router_with_token(ingest.clone(), config.ingest_token.clone());
        let telemetry = Arc::clone(&telemetry);
        tokio::spawn(async move {
            let result = router
                .serve_with_incoming_shutdown(
                    tokio_stream::wrappers::TcpListenerStream::new(listener),
                    shutdown_after_telemetry_flush("grpc-loopback", telemetry),
                )
                .await;
            crate::events::server_stopped("grpc-loopback", &result);
            result
        })
    });

    // OTLP/HTTP server (smedja exporter target) + health + live reports + the
    // read-only query API backing the web UI.
    let http_addr = config.otlp_http_addr;
    let http_tls = tls.as_ref().map(|t| t.http.clone());
    let http_token = config.ingest_token.clone();
    let report_state = ReportState {
        db_path: config.db_path.clone(),
        metrics_dir: config.metrics_dir.clone(),
    };
    let api_state = tumult_api::ApiState::from_env_parts(
        config.db_path.clone(),
        config.metrics_dir.clone(),
        Some(ingest.clone()),
        Some(run_queue.clone()),
        // Secure cookies whenever the API is served beyond loopback.
        !tumult_auth::host_is_loopback(&http_addr.ip().to_string()),
    )
    .with_sign_in_rules(sign_in_rules)
    .with_entity_events(entities_on_map)
    .with_connectors(connectors_file)
    .forecast_from_env()
    .map_err(anyhow::Error::msg)?;
    if let Some(interval) = report_interval_from_env() {
        spawn_report_scheduler(
            config.db_path.clone(),
            config.metrics_dir.clone(),
            api_state.reports_dir().clone(),
            interval,
            std::sync::Arc::new(tumult_intelligence::llm::OpenAiCompatClient::from_env()),
        );
    }
    // Background tasks holding an `IngestWriter` clone must stop — and drop
    // that clone — before the drain below waits for the writer channel to
    // close, or shutdown hangs on the still-open channel.
    let background_shutdown = tokio_util::sync::CancellationToken::new();
    let lake_task = lake_interval_from_env().map(|interval| {
        spawn_lake_scheduler(
            config.db_path.clone(),
            ingest.clone(),
            tumult_lake::lake::LakeConfig::from_env(&config.db_path),
            interval,
            background_shutdown.clone(),
        )
    });
    // The open gave the backfill of the version rollup a short budget;
    // the rest is done here, a turn at a time, beside the telemetry.
    let backfill_task =
        spawn_version_backfill(ingest.clone(), BACKFILL_PAUSE, background_shutdown.clone());
    // Score jobs: sync the function register from the org file, then
    // store the daily requirement status. Same shutdown-drain contract.
    let score_task = crate::score_jobs::spawn_score_jobs(
        crate::score_jobs::ScoreJobs {
            db_path: config.db_path.clone(),
            runtime: std::sync::Arc::clone(api_state.score_runtime()),
            interval: crate::score_jobs::snapshot_interval_from_env(),
            reload: crate::score_jobs::reload_interval_from_env(),
            day_check: crate::score_jobs::DAY_CHECK,
            now: crate::score_jobs::now_ns,
        },
        ingest.clone(),
        background_shutdown.clone(),
    );
    // SLO days: count each complete UTC day of every SLO in use into
    // slo_daily. Same shutdown-drain contract.
    let slo_task = crate::slo_jobs::spawn_slo_jobs(
        crate::slo_jobs::SloJobs {
            db_path: config.db_path.clone(),
            day_check: crate::slo_jobs::DAY_CHECK,
            now: crate::score_jobs::now_ns,
        },
        ingest.clone(),
        background_shutdown.clone(),
    );
    // The made-up hours that a demo shows on the page Performance. No other
    // server starts this. Same shutdown-drain contract.
    let demo_task = (sign_in_rules == tumult_auth::SignInRules::Demo)
        .then(|| crate::demo_hours::spawn_demo_hours(ingest.clone(), background_shutdown.clone()));
    // Schedule scheduler: fires due interval schedules through the normal
    // run path every tick. Holds an IngestWriter clone, so it is cancelled
    // and awaited before the writer drain below, like the lake task.
    let schedule_task = tumult_ingest::schedules::spawn_schedule_scheduler(
        config.db_path.clone(),
        ingest.clone(),
        run_queue.clone(),
        tumult_ingest::schedules::tick_from_env(),
        background_shutdown.clone(),
    );
    // Webhook dispatcher: delivers due run-audit events to enabled webhooks
    // every tick. Same shutdown-drain contract as the other background tasks.
    let webhook_task = tumult_ingest::webhooks::spawn_webhook_dispatcher(
        config.db_path.clone(),
        ingest.clone(),
        tumult_ingest::webhooks::tick_from_env(),
        background_shutdown.clone(),
    );
    // GameDay supervisor: advances active campaigns through their
    // experiments as sequential child runs.
    let gameday_task = tumult_ingest::gamedays::spawn_gameday_supervisor(
        config.db_path.clone(),
        ingest.clone(),
        run_queue.clone(),
        tumult_ingest::gamedays::tick_from_env(),
        background_shutdown.clone(),
    );
    // Run retention: sweeps terminal runs (and their audit trails) older
    // than TUMULTD_RUN_RETENTION_DAYS. Same shutdown-drain contract.
    let retention_task = tumult_ingest::retention::spawn_run_retention(
        ingest.clone(),
        tumult_ingest::retention::tick_from_env(),
        tumult_ingest::retention::retention_days_from_env(),
        background_shutdown.clone(),
    );
    // Connector job: reads the tools of the connectors file, such as SigNoz,
    // and tells them of finished runs. Same shutdown-drain contract.
    let connector_task = (!connectors.is_empty()).then(|| {
        let tools = connectors.into_iter().map(|connector| {
            let source = tumult_connect::open(&connector);
            crate::connectors::Tool { connector, source }
        });
        crate::connectors::spawn_connector_job(
            crate::connectors::ConnectorJob {
                db_path: config.db_path.clone(),
                tools: tools.collect(),
                labels: tumult_api::AlertLabels::from_env(),
                look: crate::connectors::LOOK,
                now: crate::score_jobs::now_ns,
            },
            ingest.clone(),
            background_shutdown.clone(),
        )
    });
    // Says which runs a stop waits for, and ends them at a second signal.
    let runs_task = tokio::spawn(runs_at_stop::wait_for_the_runs(
        run_queue.clone(),
        background_shutdown.clone(),
    ));
    let ops_db_path = config.db_path.clone();
    let ops_ingest = ingest.clone();
    let http_server = tokio::spawn(async move {
        // The live /report endpoint rides the API's auth middleware: it
        // renders from the same store, so it follows the same credential and
        // role rules as /api (ROUTE_TABLE gates it at Viewer). The ops
        // endpoints (/healthz, /readyz, /metrics) follow the same pattern.
        let report_auth = axum::middleware::from_fn_with_state(
            api_state.clone(),
            tumult_api::auth::auth_middleware,
        );
        let ops_auth = axum::middleware::from_fn_with_state(
            api_state.clone(),
            tumult_api::auth::auth_middleware,
        );
        let ops_state = crate::ops::OpsState {
            db_path: ops_db_path,
            ingest: ops_ingest,
        };
        // A method that a route does not take is a 405 in the JSON error
        // shape, behind the same auth as the route.
        let method_not_allowed = tumult_api::error::method_not_allowed;
        let app = tumult_ingest::http::router_with_token(ingest, http_token)
            .merge(
                report_router(report_state)
                    .method_not_allowed_fallback(method_not_allowed)
                    .layer(report_auth),
            )
            .merge(
                crate::ops::router(ops_state)
                    .method_not_allowed_fallback(method_not_allowed)
                    .layer(ops_auth)
                    .layer(axum::middleware::from_fn(ui::metrics_page_for_browsers)),
            )
            .merge(tumult_api::router(api_state))
            // A path under /v1, /report, /healthz, /readyz, /metrics or /api
            // that no route takes is a 404 of the ingest or the API router.
            // Every other path is the UI to GET and HEAD, and so is /metrics
            // when a browser asks for HTML.
            .fallback(page_or_no_route)
            .layer(axum::middleware::map_response(
                browser_policy::tell_the_browser,
            ));
        let result = match http_tls {
            Some(tls_config) => {
                let handle = axum_server::Handle::new();
                let shutdown = handle.clone();
                tokio::spawn(async move {
                    shutdown_signal("https").await;
                    shutdown.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
                });
                let result = axum_server::from_tcp_rustls(http_listener.into_std()?, tls_config)?
                    .handle(handle)
                    .serve(app.into_make_service_with_connect_info::<std::net::SocketAddr>())
                    .await;
                crate::events::server_stopped("https", &result);
                result
            }
            None => {
                // ConnectInfo gives /api/auth/login the peer IP for its
                // per-ip|username throttle key.
                let result = axum::serve(
                    http_listener,
                    app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
                )
                .with_graceful_shutdown(shutdown_signal("http"))
                .await;
                crate::events::server_stopped("http", &result);
                result
            }
        };
        result
    });

    let mut tasks = vec![
        ("schedule scheduler", schedule_task),
        ("webhook dispatcher", webhook_task),
        ("gameday supervisor", gameday_task),
        ("run retention", retention_task),
        ("version backfill", backfill_task),
        ("score jobs", score_task),
        ("slo days", slo_task),
        ("runs at the stop", runs_task),
    ];
    tasks.extend(lake_task.map(|task| ("lake scheduler", task)));
    tasks.extend(connector_task.map(|task| ("connectors", task)));
    tasks.extend(demo_task.map(|task| ("demo hours", task)));
    let workers = Workers {
        shutdown: background_shutdown,
        tasks,
        run_queue,
        writer: writer_task,
    };
    crate::events::ready(&config, tls.is_some());
    // Both servers are down once this returns; their channel clones
    // (moved into the tasks) are dropped.
    let served = until_both_stop(grpc_server, http_server, &telemetry).await;
    finish(served, internal_grpc_server, workers, FAILED_DRAIN_LIMIT).await?;
    tracing::info!(name: "daemon.stopped", "tumultd stopped cleanly");
    Ok(())
}

/// Entity events as the environment sets them (`KRONIKA_ENTITY_EVENTS`,
/// `KRONIKA_ENTITY_LABEL_ALLOW`, `KRONIKA_ENTITY_ATTRIBUTE_ALLOW`): `None`,
/// the default, leaves every log record a log record.
fn entity_events(config: &Config) -> Option<tumult_ingest::EntityEvents> {
    let entities = tumult_ingest::EntityEvents::from_env(config.ingest_token.as_deref())?;
    tracing::info!(
        name: "daemon.entity_events.enabled",
        {
            entity.label_allow.count = entities.options().label_allow.len(),
            entity.attribute_allow.count = entities.options().attribute_allow.len(),
        },
        "entity events are stored as entities"
    );
    Some(entities)
}

/// The check of the run queue: every check of `tumult run`, with the plugins
/// the tool policy of `reader` lets a run use when the run is dispatched. A
/// plugin removed after a schedule was stored fails the run of its next
/// fire.
fn run_check(reader: tumult_core::tool_policy::Reader) -> tumult_ingest::runs::RunCheck {
    std::sync::Arc::new(move |experiment, vars| {
        // The log names the file; the caller learns the rule and the line,
        // and no path.
        let policy = tumult_exec::take_policy(&reader)?;
        let warn = |warning: &str| {
            tracing::warn!(
                name: "runs.plugin_discovery.warning",
                { warning = %warning },
                "a script plugin was left out"
            );
        };
        tumult_exec::check::check_under(experiment, vars, &policy, warn).map_err(|e| e.to_string())
    })
}
