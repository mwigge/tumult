//! TCP chaos-proxy actions.
//!
//! Every action is a plain async free function dispatched by the runner. A
//! proxy outlives the step that starts it: the disruptive `start` functions
//! spawn a detached `tumult-net-proxyd` daemon, and [`stop_proxy`] ends it.
//!
//! A proxy belongs to the run that started it ([`crate::owner`]): only the
//! rollback of that run, or the end of it, stops the proxy. The daemon gets
//! the folder of the run in its environment and leads a session of its own
//! that the run claims, as a process that a script leaves.
//!
//! - **Readiness**: a start on an address whose pidfile names a live proxyd
//!   is refused; after spawning, the start waits (with a short deadline) until
//!   the pidfile names the new daemon; a dead-on-arrival daemon (e.g. the port
//!   was already bound) fails the start with its captured stderr, and the
//!   start does not touch the pidfile.
//! - **The end**: [`stop_proxy`] says that a proxy is stopped only once its
//!   process ended. It is idempotent and safe to call when
//!   the run has no proxy.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tumult_otel::logging::err;

use crate::config::{FaultProfile, ProxySpec};
use crate::ending::{self, End};
use crate::error::NetError;
use crate::owner::{pidfile_path, Daemon, RunFolder, RUN_DIR};
use crate::pidfile;
use crate::startup_log::StartupLog;

/// Environment variable that overrides daemon discovery (used by tests and by
/// non-standard install layouts).
const PROXYD_ENV: &str = "TUMULT_NET_PROXYD";
/// The daemon binary name shipped alongside the CLI.
const PROXYD_BIN: &str = "tumult-net-proxyd";
/// How long a freshly spawned daemon gets to record its pid in its pidfile
/// before the start is declared failed.
const READY_TIMEOUT: Duration = Duration::from_secs(2);
/// Interval between looks at the pidfile and the daemon during a start.
const READY_POLL: Duration = Duration::from_millis(50);

/// Locate the `tumult-net-proxyd` daemon: honour the override env var, then look
/// next to the current executable (and one directory up, covering the Cargo
/// `target/<profile>/deps` test layout).
fn locate_proxyd() -> Result<PathBuf, NetError> {
    if let Ok(path) = std::env::var(PROXYD_ENV) {
        let candidate = PathBuf::from(path);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    let exe = std::env::current_exe()?;
    if let Some(dir) = exe.parent() {
        for candidate in [dir.join(PROXYD_BIN), dir.join("..").join(PROXYD_BIN)] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    Err(NetError::invalid(
        "proxyd",
        format!("could not locate `{PROXYD_BIN}`; set {PROXYD_ENV} to its path"),
    ))
}

/// Creates the daemon's stderr log off the async runtime's threads.
async fn create_startup_log(dir: PathBuf) -> Result<(StartupLog, std::fs::File), NetError> {
    let created = tokio::task::spawn_blocking(move || StartupLog::create(&dir))
        .await
        .map_err(std::io::Error::other)?;
    Ok(created?)
}

/// What became of a freshly spawned daemon.
enum Startup {
    /// The pidfile names it: it serves its listen address.
    Recorded,
    /// It exited first, and is reaped.
    Exited(std::process::ExitStatus),
    /// Neither happened within [`READY_TIMEOUT`].
    TimedOut,
}

/// Wait until the pidfile names `child`, `child` exits, or [`READY_TIMEOUT`]
/// elapses.
async fn await_startup(
    child: &mut std::process::Child,
    pidfile: &Path,
) -> Result<Startup, NetError> {
    let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Startup::Exited(status));
        }
        if pidfile::read(pidfile).await? == Some(child.id()) {
            return Ok(Startup::Recorded);
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(Startup::TimedOut);
        }
        tokio::time::sleep(READY_POLL).await;
    }
}

/// Kill a daemon that did not come up and wait for it, so not even a zombie
/// is left. The start fails either way, so a failure here is logged.
async fn end_daemon(mut child: std::process::Child) {
    let pid = child.id();
    let ended = match tokio::task::spawn_blocking(move || {
        child.kill()?;
        child.wait()
    })
    .await
    {
        Ok(waited) => waited.map(drop),
        Err(join) => Err(std::io::Error::other(join)),
    };
    if let Err(error) = ended {
        tracing::warn!(
            name: "net.proxy.reap.failed",
            { process.pid = pid, error.type = "io", error.message = %err(&error) },
            "the chaos proxy that did not come up could not be stopped"
        );
    }
}

/// Refuse a start on `listen` while its pidfile names a live proxyd: a new
/// daemon could not bind the address, and the pidfile must go on naming the
/// proxy that serves it. A pidfile that names no live proxyd is stale.
async fn refuse_a_second_proxy(listen: SocketAddr, pidfile: &Path) -> Result<(), NetError> {
    let Some(pid) = pidfile::read(pidfile).await? else {
        return Ok(());
    };
    if !is_proxyd_process(pid)? {
        return Ok(());
    }
    Err(NetError::invalid(
        "listen",
        format!(
            "a chaos proxy already runs on {listen} (pid {pid}); the run that started it stops it"
        ),
    ))
}

/// Spawn a detached daemon for `spec`, wait until it records itself in its
/// pidfile, and return the PID.
///
/// A start on an address whose pidfile names a live proxyd is refused before
/// anything is spawned. The daemon writes its pid to the pidfile once it has
/// bound `listen`; the start waits up to [`READY_TIMEOUT`] for that. A daemon
/// that exits first (e.g. the port was already bound) or does not record
/// itself in time fails the start with its captured stderr: it is stopped
/// and reaped, and the start does not touch the pidfile.
async fn spawn_proxy(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    profile: FaultProfile,
) -> Result<u32, NetError> {
    if listen == upstream {
        return Err(NetError::invalid(
            "upstream",
            format!("listen and upstream are both {listen}; a proxy loop is never useful"),
        ));
    }
    profile.validate()?;
    let daemon = locate_proxyd()?;
    let pidfile = pidfile_path(listen);
    refuse_a_second_proxy(listen, &pidfile).await?;
    let spec = ProxySpec {
        listen,
        upstream,
        profile,
        pidfile: pidfile.clone(),
    };

    // The detached daemon must outlive this step, so it is launched via std
    // (which never kills the child on drop). stderr goes to a log
    // file instead of the null device so the readiness check can report
    // *why* a dead-on-arrival daemon failed. The log removes itself when
    // this function leaves without a running daemon.
    let (log, stderr_file) = create_startup_log(run.log_dir(listen)).await?;
    // The daemon reads its spec from its arguments; of the environment it
    // gets only the variables that shape its log, and the folder of its run.
    let mut command = std::process::Command::new(&daemon);
    command.env_clear().env(RUN_DIR, run.path());
    for name in tumult_otel::logging::LOG_VARIABLES {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .args(spec.to_argv())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));
    let mut child = tumult_spawn::alone(|| command.spawn())?;
    let pid = child.id();

    let failure = match await_startup(&mut child, &pidfile).await {
        Ok(Startup::Recorded) => {
            if let Err(error) = run.take(listen, Daemon::that_runs(pid)) {
                end_daemon(child).await;
                return Err(error.into());
            }
            // The log stays for as long as the daemon runs: it is where the
            // daemon's structured events go. `stop_proxy` removes it.
            log.keep();
            reap_later(child);
            return Ok(pid);
        }
        Ok(Startup::Exited(status)) => format!("exited before it served {listen}: {status}"),
        Ok(Startup::TimedOut) => {
            end_daemon(child).await;
            format!(
                "did not record its pid in {} within {}s",
                pidfile.display(),
                READY_TIMEOUT.as_secs()
            )
        }
        Err(error) => {
            end_daemon(child).await;
            return Err(error);
        }
    };

    // Dead on arrival: surface the daemon's captured stderr.
    let reason = startup_failure_reason(&log.read().await);
    Err(NetError::invalid(
        "proxyd",
        format!("`{PROXYD_BIN}` (pid {pid}) {failure} ({reason})"),
    ))
}

/// Wait for the end of a daemon on a thread of its own: the daemon outlives
/// the step, and is no zombie of this process once it ended.
fn reap_later(mut child: std::process::Child) {
    let pid = child.id();
    let waits = std::thread::Builder::new()
        .name("tumult-net-reap".into())
        .spawn(move || child.wait());
    if let Err(error) = waits {
        tracing::warn!(
            name: "net.proxy.reap.failed",
            { process.pid = pid, error.type = "io", error.message = %err(&error) },
            "nothing waits for the end of a chaos proxy; it stays a zombie until this process ends"
        );
    }
}

/// Why a dead-on-arrival daemon failed, from its captured stderr.
///
/// The daemon logs JSON lines when stderr is a file; the last line's
/// `error.message` is the cause. Anything else (a panic message, text
/// format) is passed through as written.
fn startup_failure_reason(stderr: &str) -> String {
    let detail = stderr.trim();
    if detail.is_empty() {
        return "daemon produced no output".to_string();
    }
    let structured = detail
        .lines()
        .next_back()
        .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .and_then(|event| event.get("error.message")?.as_str().map(str::to_owned));
    format!("daemon stderr: {}", structured.as_deref().unwrap_or(detail))
}

/// Start a composite chaos proxy applying every fault in `profile`.
///
/// # Errors
///
/// Returns [`NetError`] if the profile is invalid, the daemon binary cannot be
/// located, or the daemon fails to spawn.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the proxy was started"]
pub async fn start_proxy(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    profile: FaultProfile,
) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let upstream_s = upstream.to_string();
    let _span = crate::telemetry::begin_start_proxy(&listen_s, &upstream_s);
    let pid = spawn_proxy(run, listen, upstream, profile).await?;
    crate::telemetry::event_proxy_started(pid);
    Ok(format!(
        "chaos proxy started on {listen_s} → {upstream_s} (pid {pid})"
    ))
}

/// Inject one-way latency (with optional deterministic jitter) into a proxy.
///
/// # Errors
///
/// Returns [`NetError`] if the daemon cannot be located or spawned.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the latency fault was injected"]
pub async fn inject_latency(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    delay_ms: u64,
    jitter_ms: u64,
    seed: u64,
) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let _span = crate::telemetry::begin_inject_latency(&listen_s, delay_ms);
    let profile = FaultProfile {
        delay_ms,
        jitter_ms,
        seed,
        ..FaultProfile::default()
    };
    let pid = spawn_proxy(run, listen, upstream, profile).await?;
    crate::telemetry::event_proxy_started(pid);
    Ok(format!(
        "latency fault active on {listen_s}: {delay_ms}ms +{jitter_ms}ms jitter (pid {pid})"
    ))
}

/// Throttle egress bandwidth through a proxy to `rate_bps` bytes/second.
///
/// # Errors
///
/// Returns [`NetError`] if the daemon cannot be located or spawned.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the throttle fault was injected"]
pub async fn throttle_bandwidth(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    rate_bps: usize,
) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let _span = crate::telemetry::begin_throttle_bandwidth(&listen_s, rate_bps);
    let profile = FaultProfile {
        rate_bps,
        ..FaultProfile::default()
    };
    let pid = spawn_proxy(run, listen, upstream, profile).await?;
    crate::telemetry::event_proxy_started(pid);
    Ok(format!(
        "bandwidth throttle active on {listen_s}: {rate_bps} B/s (pid {pid})"
    ))
}

/// Fragment writes through a proxy into fixed `slice_bytes`-sized segments.
///
/// # Errors
///
/// Returns [`NetError`] if the daemon cannot be located or spawned.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the fragmentation fault was injected"]
pub async fn fragment_stream(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    slice_bytes: usize,
) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let _span = crate::telemetry::begin_fragment_stream(&listen_s, slice_bytes);
    let profile = FaultProfile {
        slice_bytes,
        ..FaultProfile::default()
    };
    let pid = spawn_proxy(run, listen, upstream, profile).await?;
    crate::telemetry::event_proxy_started(pid);
    Ok(format!(
        "fragmentation fault active on {listen_s}: {slice_bytes}-byte slices (pid {pid})"
    ))
}

/// Corrupt forwarded bytes with per-byte `probability`.
///
/// The corruption RNG is seeded from `seed`, so the exact byte edits are
/// reproducible across runs (via `tokio-netem`'s `Corrupter::from_seed`).
///
/// # Errors
///
/// Returns [`NetError`] if `probability` is out of range or the daemon cannot
/// be located or spawned.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the corruption fault was injected"]
pub async fn corrupt_bytes(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    probability: f64,
    seed: u64,
) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let _span = crate::telemetry::begin_corrupt_bytes(&listen_s, probability);
    let profile = FaultProfile {
        corrupt_prob: probability,
        seed,
        ..FaultProfile::default()
    };
    let pid = spawn_proxy(run, listen, upstream, profile).await?;
    crate::telemetry::event_proxy_started(pid);
    Ok(format!(
        "corruption fault active on {listen_s}: p={probability} (pid {pid})"
    ))
}

/// Probabilistically hard-close forwarded connections mid-stream.
///
/// The termination RNG is seeded from `seed` for reproducibility (via
/// `tokio-netem`'s `Terminator::from_seed`).
///
/// # Errors
///
/// Returns [`NetError`] if `probability` is out of range or the daemon cannot
/// be located or spawned.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the termination fault was injected"]
pub async fn terminate_connections(
    run: RunFolder<'_>,
    listen: SocketAddr,
    upstream: SocketAddr,
    probability: f64,
    seed: u64,
) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let _span = crate::telemetry::begin_terminate_connections(&listen_s, probability);
    let profile = FaultProfile {
        terminate_prob: probability,
        seed,
        ..FaultProfile::default()
    };
    let pid = spawn_proxy(run, listen, upstream, profile).await?;
    crate::telemetry::event_proxy_started(pid);
    Ok(format!(
        "termination fault active on {listen_s}: p={probability} (pid {pid})"
    ))
}

/// Whether `pid` is a live `tumult-net-proxyd` daemon: its command line holds
/// the name of the binary. The pidfile lives in the world-writable temp dir,
/// so it can name any process.
#[cfg(target_os = "linux")]
#[expect(clippy::unnecessary_wraps, reason = "elsewhere `ps` may not run")]
fn is_proxyd_process(pid: u32) -> std::io::Result<bool> {
    let cmdline = tumult_spawn::proc::text_of(&pid.to_string(), "cmdline");
    Ok(cmdline.is_some_and(|cmdline| cmdline.contains(PROXYD_BIN)))
}

/// Off Linux `ps` gives the command line of `pid`.
#[cfg(all(unix, not(target_os = "linux")))]
fn is_proxyd_process(pid: u32) -> std::io::Result<bool> {
    ps_shows_proxyd(pid)
}

/// Without `ps` every pid counts as the daemon.
#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "on Unix `ps` may not run")]
fn is_proxyd_process(_pid: u32) -> std::io::Result<bool> {
    Ok(true)
}

/// Whether the command line that `ps` gives of `pid` holds the name of the
/// proxyd binary. `ps` gets the fixed `PATH` of a step, so it is found, and no
/// other variable.
///
/// # Errors
///
/// `ps` did not run, so nothing tells.
#[cfg(any(test, all(unix, not(target_os = "linux"))))]
pub(crate) fn ps_shows_proxyd(pid: u32) -> std::io::Result<bool> {
    ps_shows_proxyd_on(&tumult_spawn::environment::step_path(), pid)
}

/// [`ps_shows_proxyd`], with `ps` looked for on `path`.
#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn ps_shows_proxyd_on(path: &std::ffi::OsStr, pid: u32) -> std::io::Result<bool> {
    let mut command = std::process::Command::new("ps");
    command
        .env_clear()
        .env("PATH", path)
        .args(["-o", "command=", "-p", &pid.to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let said = tumult_spawn::alone(|| command.spawn())?.wait_with_output()?;
    Ok(String::from_utf8_lossy(&said.stdout).contains(PROXYD_BIN))
}

/// Stop the chaos proxy that `run` started on `listen`, and wait for its end.
///
/// This is the rollback for every disruptive action above. It is idempotent:
/// a run without a proxy on `listen` has nothing to stop. The proxy of another
/// run there is left alone, and the text says so.
///
/// # Errors
///
/// Returns [`NetError::NotStopped`] when the proxy still runs, and
/// [`NetError::Io`] when the folder of the run can not be read.
#[tracing::instrument(skip(run))]
#[must_use = "callers must check whether the proxy rollback succeeded"]
pub async fn stop_proxy(run: RunFolder<'_>, listen: SocketAddr) -> Result<String, NetError> {
    let listen_s = listen.to_string();
    let _span = crate::telemetry::begin_stop_proxy(&listen_s);
    let Some(daemon) = run.proxy_on(listen)? else {
        crate::telemetry::event_proxy_stopped(None);
        return Ok(format!(
            "no chaos proxy of this run on {listen_s}{}",
            another_run_has_one(listen).await?
        ));
    };
    let ended = ending::end(daemon, run).await?;
    run.forget(listen, daemon).await?;
    crate::telemetry::event_proxy_stopped(Some(daemon.pid));
    let how = match ended {
        End::Stopped => "stopped",
        End::WasOver => "ended already",
    };
    Ok(format!(
        "chaos proxy on {listen_s} {how} (pid {})",
        daemon.pid
    ))
}

/// The words on a proxy of another run on `listen`, when there is one.
async fn another_run_has_one(listen: SocketAddr) -> Result<&'static str, NetError> {
    let pid = pidfile::read(&pidfile_path(listen)).await?;
    let runs = pid.map_or(Ok(false), is_proxyd_process)?;
    Ok(if runs {
        "; the one that runs there belongs to another run, and only that run stops it"
    } else {
        ""
    })
}

#[cfg(test)]
mod tests {
    use tumult_test_utils::EnvGuard;

    use super::*;

    fn addr(s: &str) -> SocketAddr {
        s.parse().expect("valid socket addr")
    }

    /// A loopback address picked by the kernel, with the listener that owns
    /// it. The pidfile is keyed on the address, so the caller keeps the
    /// listener for as long as it uses the pidfile: while it is bound, the
    /// kernel cannot hand the same port to another test.
    fn reserved_addr() -> (std::net::TcpListener, SocketAddr) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
        let addr = listener.local_addr().expect("read the bound address");
        (listener, addr)
    }

    #[tokio::test]
    async fn stop_proxy_is_safe_when_nothing_is_running() {
        let dir = tempfile::tempdir().unwrap();
        let out = stop_proxy(RunFolder::new(dir.path()), addr("127.0.0.1:1"))
            .await
            .expect("idempotent");
        assert_eq!(out, "no chaos proxy of this run on 127.0.0.1:1");
    }

    #[tokio::test]
    async fn start_proxy_rejects_listen_equal_to_upstream() {
        // Rejected before any daemon lookup/spawn, so no proxyd is needed.
        let err = start_proxy(
            RunFolder::new(Path::new("/nowhere")),
            addr("127.0.0.1:65000"),
            addr("127.0.0.1:65000"),
            FaultProfile::default(),
        )
        .await
        .expect_err("a proxy loop must be rejected");
        assert!(err.to_string().contains("proxy loop"), "err: {err}");
    }

    /// A pidfile can name any process: one that is no proxy does not refuse a
    /// start, and no stop signals it.
    #[tokio::test]
    async fn a_pidfile_that_names_another_process_is_no_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let (_reserved, listen) = reserved_addr();
        let pidfile = pidfile_path(listen);
        tokio::fs::write(&pidfile, std::process::id().to_string())
            .await
            .unwrap();

        let refused = refuse_a_second_proxy(listen, &pidfile).await;
        let out = stop_proxy(RunFolder::new(dir.path()), listen).await;
        let _ = tokio::fs::remove_file(&pidfile).await;

        refused.expect("no proxy runs there");
        assert_eq!(
            out.expect("nothing to stop"),
            format!("no chaos proxy of this run on {listen}")
        );
    }

    fn unique_temp_file(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tumult-net-test-{tag}-{}", std::process::id()))
    }

    /// The pid a message names as `(pid N)`.
    #[cfg(unix)]
    fn pid_named_in(text: &str) -> Option<u32> {
        let (_, rest) = text.split_once("(pid ")?;
        rest.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    }

    /// Whether `pid` is a process of the host, a zombie included.
    #[cfg(unix)]
    fn process_exists(pid: u32) -> bool {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// `TUMULT_NET_PROXYD` is process-global, so every scenario that mutates it
    /// is driven sequentially from this one test.
    #[tokio::test]
    async fn proxyd_env_override_scenarios() {
        // 1. An override pointing at an existing file wins over any daemon
        //    found beside the test executable.
        let real_file = unique_temp_file("real-proxyd");
        std::fs::write(&real_file, b"not really a daemon").unwrap();
        let mut env = EnvGuard::lock();
        env.set(PROXYD_ENV, &real_file);
        let found = locate_proxyd().expect("an existing override file must be honoured");
        assert_eq!(found, real_file);

        // 2. An override pointing at a nonexistent path falls through to the
        //    sibling-daemon search beside the current executable; with no such
        //    daemon the error must name the env var. Which branch runs depends
        //    on the build layout (Cargo places `tumult-net-proxyd` one
        //    directory up from the test binary when it is built).
        let missing = unique_temp_file("missing-proxyd");
        env.set(PROXYD_ENV, &missing);
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        let sibling_exists =
            dir.join(PROXYD_BIN).is_file() || dir.join("..").join(PROXYD_BIN).is_file();
        match locate_proxyd() {
            Err(err) => {
                assert!(!sibling_exists, "a sibling daemon exists but was not found");
                assert!(err.to_string().contains(PROXYD_ENV), "err: {err}");
            }
            Ok(path) => {
                assert!(
                    sibling_exists,
                    "no sibling daemon exists, yet one was found"
                );
                assert!(path.ends_with(PROXYD_BIN), "path: {}", path.display());
            }
        }

        // 3. A stand-in that never serves: it runs but never records its pid,
        //    so the start must fail when the wait is over, surfacing the
        //    stand-in's captured stderr, and leave no pidfile, no log and no
        //    process behind.
        let script = unique_temp_file("dead-proxyd");
        #[cfg(unix)]
        tumult_test_utils::write_executable(&script, "#!/bin/sh\necho boom >&2\nexec sleep 30\n");
        #[cfg(not(unix))]
        std::fs::write(&script, b"#!/bin/sh\necho boom >&2\nexec sleep 30\n").unwrap();
        env.set(PROXYD_ENV, &script);
        // A port this test holds: the pidfile is keyed on the address, and
        // no proxy can serve an address that is taken.
        let (_reserved, listen) = reserved_addr();
        let dir = tempfile::tempdir().unwrap();
        let run = RunFolder::new(dir.path());
        let err = start_proxy(run, listen, addr("127.0.0.1:9"), FaultProfile::default())
            .await
            .expect_err("a daemon that never records its pid must fail the start");
        let msg = err.to_string();
        assert!(msg.contains("did not record its pid"), "err: {msg}");
        assert!(msg.contains("boom"), "captured stderr missing, err: {msg}");
        assert!(
            !pidfile_path(listen).exists(),
            "no pidfile is left when the daemon never comes up"
        );
        assert!(
            !run.log_dir(listen).exists(),
            "the log must be removed when the daemon never comes up"
        );
        #[cfg(unix)]
        {
            let pid = pid_named_in(&msg).expect("the error names the stand-in's pid");
            assert!(!process_exists(pid), "the stand-in {pid} is reaped");
        }
        let _ = std::fs::remove_file(&script);

        // 4. An override pointing at an existing but non-executable file fails
        //    the spawn itself.
        let not_exec = unique_temp_file("not-exec-proxyd");
        std::fs::write(&not_exec, b"plain text, no exec bit").unwrap();
        env.set(PROXYD_ENV, &not_exec);
        let err = start_proxy(run, listen, addr("127.0.0.1:9"), FaultProfile::default())
            .await
            .expect_err("a non-executable daemon path must fail to spawn");
        assert!(matches!(err, NetError::Io(_)), "err: {err}");
        assert!(
            !run.log_dir(listen).exists(),
            "a daemon that never started must leave no log behind"
        );
        let _ = std::fs::remove_file(&not_exec);
        let _ = std::fs::remove_file(&real_file);
    }

    #[cfg(unix)]
    #[test]
    fn ps_tells_the_daemon_from_another_process_of_this_user() {
        use std::os::unix::process::CommandExt;
        let sleeper = |name: &str| {
            std::process::Command::new("sleep")
                .arg0(name)
                .arg("30")
                .spawn()
                .expect("spawn sleep")
        };
        let mut daemon = sleeper(PROXYD_BIN);
        let mut other = sleeper("sleep");

        let mut shown = false;
        for _ in 0..100 {
            shown = ps_shows_proxyd(daemon.id()).unwrap();
            if shown {
                break;
            }
            // sleep: interval of the bounded wait for the exec of the child.
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let other_shown = ps_shows_proxyd(other.id()).unwrap();
        for child in [&mut daemon, &mut other] {
            child.kill().expect("kill sleep");
            child.wait().expect("reap sleep");
        }
        let after = ps_shows_proxyd(daemon.id()).unwrap();

        assert!(shown, "the daemon is not known");
        assert!(!other_shown, "another process counts as the daemon");
        assert!(!after, "a reaped process counts as the daemon");
        let without_ps = ps_shows_proxyd_on("/no/such/folder".as_ref(), other.id());
        assert!(without_ps.is_err(), "nothing tells: {without_ps:?}");
    }

    #[tokio::test]
    async fn invalid_profile_fails_validation_before_daemon_lookup() {
        // `FaultProfile::validate` runs before any daemon discovery, so this
        // fails deterministically regardless of whether a proxyd exists; the
        // typed field name proves the validation branch ran.
        let profile = FaultProfile {
            corrupt_prob: 1.5,
            ..FaultProfile::default()
        };
        let run = RunFolder::new(Path::new("/nowhere"));
        let err = start_proxy(run, addr("127.0.0.1:0"), addr("127.0.0.1:9"), profile)
            .await
            .expect_err("an out-of-range probability must be rejected");
        match err {
            NetError::InvalidConfig { field, .. } => assert_eq!(field, "corrupt_prob"),
            other => panic!("expected InvalidConfig, got: {other}"),
        }
    }

    #[tokio::test]
    async fn proxy_loop_is_rejected_by_every_fault_action() {
        // listen == upstream is rejected before any daemon lookup, so every
        // action body runs deterministically with no proxyd present.
        let same = addr("127.0.0.1:64123");
        let run = RunFolder::new(Path::new("/nowhere"));
        let results = [
            start_proxy(run, same, same, FaultProfile::default()).await,
            inject_latency(run, same, same, 10, 5, 42).await,
            throttle_bandwidth(run, same, same, 1024).await,
            fragment_stream(run, same, same, 64).await,
            corrupt_bytes(run, same, same, 0.5, 7).await,
            terminate_connections(run, same, same, 0.25, 7).await,
        ];
        for out in results {
            let err = out.expect_err("a proxy loop must be rejected");
            assert!(err.to_string().contains("proxy loop"), "err: {err}");
        }
    }

    #[test]
    fn a_startup_failure_reason_is_the_structured_cause_or_else_the_raw_text() {
        let structured = concat!(
            r#"{"timestamp":"2026-01-01T00:00:00.000000Z","level":"ERROR","#,
            r#""event.name":"net.proxyd.failed","message":"proxy failed","#,
            r#""error.message":"Address already in use (os error 98)"}"#,
            "\n"
        );
        // A JSON line without a cause is no better than text: shown whole.
        let causeless = r#"{"level":"INFO","message":"listening"}"#;
        let cases = [
            (
                structured.to_string(),
                "daemon stderr: Address already in use (os error 98)".to_string(),
            ),
            (
                format!("starting\n{structured}"),
                "daemon stderr: Address already in use (os error 98)".to_string(),
            ),
            (
                "thread 'main' panicked\n".to_string(),
                "daemon stderr: thread 'main' panicked".to_string(),
            ),
            (causeless.to_string(), format!("daemon stderr: {causeless}")),
            ("  \n".to_string(), "daemon produced no output".to_string()),
        ];
        for (stderr, expected) in cases {
            assert_eq!(startup_failure_reason(&stderr), expected, "{stderr:?}");
        }
    }
}
