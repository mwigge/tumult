//! Execution-path tests against an in-process russh test server.
//!
//! The server binds an ephemeral loopback port per test — no Docker, no
//! external sshd, no shared state between tests. Command behavior is
//! scripted by exact command string, so stdout/stderr/exit-status mapping
//! is asserted end to end through the real SSH protocol.

use std::future::{ready, Future};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::net::TcpListener;

use tumult_plugin::native::{NativeArgs, NativeError, NativeExecutor};
use tumult_ssh::{AuthMethod, HostKeyPolicy, SshConfig, SshError, SshExecutor, SshSession};

// Throwaway ed25519 keys generated for this test suite only.
const CLIENT_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACCJRBvO3nZiCl90+1UcTLAAr/VXW9cq8mMJCQdND9MIXwAAAJhGBYBqRgWA
agAAAAtzc2gtZWQyNTUxOQAAACCJRBvO3nZiCl90+1UcTLAAr/VXW9cq8mMJCQdND9MIXw
AAAEAYABayWUtvHW8urprwIunsrzHwVY+vZnEf0sca5SDt6IlEG87edmIKX3T7VRxMsACv
9Vdb1yryYwkJB00P0whfAAAAEnR1bXVsdC10ZXN0LWNsaWVudAECAw==
-----END OPENSSH PRIVATE KEY-----
";

const HOST_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACBfVCuqvZencLa0RiSSBUK8Fte3ZeWNvNA665Tf+cXUqgAAAJj0e4Ic9HuC
HAAAAAtzc2gtZWQyNTUxOQAAACBfVCuqvZencLa0RiSSBUK8Fte3ZeWNvNA665Tf+cXUqg
AAAEAxvXRBUnx7Jcin5D2271AJtMlLOev8LVHrd47wJIIPR19UK6q9l6dwtrRGJJIFQrwW
17dl5Y280DrrlN/5xdSqAAAAEHR1bXVsdC10ZXN0LWhvc3QBAgMEBQ==
-----END OPENSSH PRIVATE KEY-----
";

// Throwaway keys of the other kinds a user may have: one with a passphrase,
// and an ECDSA one.
const CLIENT_KEY_PASSPHRASE: &str = "test-passphrase";
const ENCRYPTED_CLIENT_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABA+D2A0bN
K3ayE1eYqXwgLqAAAAIAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIP7rZmohu5invHvd
bRjd6lan/+6V5lmPVLRODpW6P+wBAAAAkDOoXV/Wb7oQF3lMp1nCQWYUmoLb0DMni/ldCv
NIf+8lGF9rbDW5gzoh1tZxmWJP8mgNAuOo3Zl8U26BbUzRsKRYVV4XDbBgrlq4Ea5tkpYx
3K0RcIYcaQYr18aKYSOpGMvYnBeZoPqM3QHPniRO3EsNbc8+cjiew5AKn3LTaIGmv322bn
mHnp39m/eXj4y/hg==
-----END OPENSSH PRIVATE KEY-----
";

const ECDSA_CLIENT_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAaAAAABNlY2RzYS
1zaGEyLW5pc3RwMjU2AAAACG5pc3RwMjU2AAAAQQSkx6k1tjv7PuyiSppfY3sbve9A9us6
kDamgeI2rJlR3gL/5aZcr/GlGIWbxZH2Xv3uXe+QT8ZZfWMh84hBS6wYAAAAqHWfqCR1n6
gkAAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBKTHqTW2O/s+7KJK
ml9jexu970D26zqQNqaB4jasmVHeAv/lplyv8aUYhZvFkfZe/e5d75BPxll9YyHziEFLrB
gAAAAhAM4QvRE+voS8QD1vMTfizIVZDpE37rsWCkXRRnSMJ1hdAAAAC3R1bXVsdC10ZXN0
AQIDBA==
-----END OPENSSH PRIVATE KEY-----
";

/// Server-side handler with scripted command behavior.
#[derive(Clone)]
struct TestHandler {
    reject_auth: bool,
}

impl server::Handler for TestHandler {
    type Error = russh::Error;

    fn auth_publickey(
        &mut self,
        _user: &str,
        _key: server::VerifiedPublicKey<'_>,
    ) -> impl Future<Output = Result<Auth, Self::Error>> + Send {
        ready(if self.reject_auth {
            Ok(Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            })
        } else {
            Ok(Auth::Accept)
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        ready(Self::handle_exec_request(channel, data, session))
    }
}

impl TestHandler {
    fn handle_exec_request(
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let command = String::from_utf8_lossy(data).to_string();
        session.channel_success(channel)?;
        match command.as_str() {
            "true" => {
                session.exit_status_request(channel, 0)?;
            }
            "greet" => {
                session.data(channel, &b"hello from tumult\n"[..])?;
                session.exit_status_request(channel, 0)?;
            }
            "fail" => {
                session.extended_data(channel, 1, &b"boom\n"[..])?;
                session.exit_status_request(channel, 3)?;
            }
            "no-status" => {
                // Close without ever reporting an exit status.
                session.data(channel, &b"partial output\n"[..])?;
            }
            "hang" => {
                // Keep the channel open forever: no output, no status, no close.
                return Ok(());
            }
            "die" => {
                // Tear the whole connection down mid-command.
                return Err(russh::Error::Disconnect);
            }
            "sigkill" => {
                session.extended_data(channel, 1, &b"about to die\n"[..])?;
                session.exit_signal_request(channel, russh::Sig::KILL, false, "", "")?;
            }
            "sigterm-quiet" => {
                // Signal death with no preceding stderr output.
                session.exit_signal_request(channel, russh::Sig::TERM, false, "", "")?;
            }
            "sigsegv-core" => {
                session.exit_signal_request(channel, russh::Sig::SEGV, true, "", "")?;
            }
            "signal-and-status" => {
                // Both a signal and an explicit status: the status must win.
                session.exit_signal_request(channel, russh::Sig::INT, false, "", "")?;
                session.exit_status_request(channel, 42)?;
            }
            _ => {
                session.extended_data(channel, 1, &b"command not found\n"[..])?;
                session.exit_status_request(channel, 127)?;
            }
        }
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }
}

/// Spawn a test SSH server on an ephemeral loopback port; the bound port.
async fn spawn_server(reject_auth: bool) -> u16 {
    spawn_server_with(reject_auth, |_| {}).await
}

/// As [`spawn_server`], with the settings `change` makes to the server.
async fn spawn_server_with(reject_auth: bool, change: impl FnOnce(&mut server::Config)) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();

    let host_key = russh::keys::decode_secret_key(HOST_KEY, None).expect("parse host key");
    let mut config = server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys = vec![host_key];
    change(&mut config);
    let config = Arc::new(config);

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let config = Arc::clone(&config);
            let handler = TestHandler { reject_auth };
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, stream, handler).await {
                    let _ = session.await;
                }
            });
        }
    });

    port
}

/// Write the embedded client key into `dir` with 0600 permissions.
fn write_client_key(dir: &tempfile::TempDir) -> PathBuf {
    write_key(dir, CLIENT_KEY)
}

/// Write `key` into `dir` with 0600 permissions.
fn write_key(dir: &tempfile::TempDir, key: &str) -> PathBuf {
    let path = dir.path().join("id_client");
    std::fs::write(&path, key).expect("write key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod key");
    }
    path
}

/// `SshSession` is not `Debug`, so `Result::expect_err` cannot be used on
/// connect results; unwrap the error by hand.
async fn connect_err(config: SshConfig) -> SshError {
    match SshSession::connect(config).await {
        Ok(_) => panic!("expected connection to fail"),
        Err(err) => err,
    }
}

fn config_for(port: u16, key_path: PathBuf) -> SshConfig {
    SshConfig::with_key("127.0.0.1", "chaos", key_path)
        .port(port)
        .connect_timeout(Duration::from_secs(2))
        .command_timeout(Duration::from_secs(2))
        .host_key_policy(HostKeyPolicy::AcceptAny)
}

// ── Execute round trip ────────────────────────────────────────

#[tokio::test]
async fn execute_captures_stdout_and_zero_exit() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("greet").await.expect("execute");

    assert_eq!(result.exit_code, 0);
    assert!(result.success());
    assert_eq!(result.stdout, "hello from tumult");
    assert_eq!(result.stderr, "");
    session.close().await.expect("close");
}

#[tokio::test]
async fn execute_maps_nonzero_exit_and_stderr() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("fail").await.expect("execute");

    assert_eq!(result.exit_code, 3);
    assert!(!result.success());
    assert_eq!(result.stderr, "boom");
    assert_eq!(result.stdout, "");
}

#[tokio::test]
async fn execute_defaults_to_exit_1_when_server_reports_no_status() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("no-status").await.expect("execute");

    assert_eq!(
        result.exit_code, 1,
        "missing exit status must map to failure, not success"
    );
    assert_eq!(result.stdout, "partial output");
}

#[tokio::test]
async fn execute_times_out_when_command_never_finishes() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let config =
        config_for(port, write_client_key(&dir)).command_timeout(Duration::from_millis(300));
    let session = SshSession::connect(config).await.expect("connect");

    let err = session.execute("hang").await.expect_err("must time out");

    match err {
        SshError::Timeout { seconds } => {
            assert!(
                (seconds - 0.3).abs() < 1e-9,
                "the error must report the configured deadline, got {seconds}"
            );
        }
        other => panic!("expected Timeout, got: {other:?}"),
    }
}

// ── Signal termination and exit-status precedence ─────────────

#[tokio::test]
async fn execute_maps_exit_signal_to_137_and_appends_note_to_stderr() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("sigkill").await.expect("execute");

    assert_eq!(
        result.exit_code, 137,
        "a signal death without exit status must map to 128 + 9"
    );
    assert!(!result.success());
    assert_eq!(result.stderr, "about to die\nkilled by signal: KILL");
}

#[tokio::test]
async fn execute_signal_note_alone_when_stderr_is_empty() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("sigterm-quiet").await.expect("execute");

    assert_eq!(result.exit_code, 137);
    assert_eq!(result.stderr, "killed by signal: TERM");
    assert_eq!(result.stdout, "");
}

#[tokio::test]
async fn execute_marks_core_dumped_signal_deaths() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("sigsegv-core").await.expect("execute");

    assert_eq!(result.exit_code, 137);
    assert_eq!(result.stderr, "killed by signal: SEGV (core dumped)");
}

#[tokio::test]
async fn execute_prefers_explicit_exit_status_over_signal() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let session = SshSession::connect(config_for(port, write_client_key(&dir)))
        .await
        .expect("connect");

    let result = session.execute("signal-and-status").await.expect("execute");

    assert_eq!(
        result.exit_code, 42,
        "an explicit exit status takes precedence over the signal fallback"
    );
    assert_eq!(result.stderr, "killed by signal: INT");
}

// ── Connection and auth failure paths ─────────────────────────

#[tokio::test]
async fn auth_rejection_maps_to_authentication_failed() {
    let port = spawn_server(true).await;
    let dir = tempfile::TempDir::new().unwrap();

    let err = connect_err(config_for(port, write_client_key(&dir))).await;

    match err {
        SshError::AuthenticationFailed { host, user, reason } => {
            assert_eq!(host, "127.0.0.1");
            assert_eq!(user, "chaos");
            assert!(reason.contains("rejected"), "unexpected reason: {reason}");
        }
        other => panic!("expected AuthenticationFailed, got: {other:?}"),
    }
}

/// Write the client key into `dir` with the given permission bits.
#[cfg(unix)]
fn write_client_key_with_mode(dir: &tempfile::TempDir, mode: u32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = write_client_key(dir);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod key");
    path
}

#[cfg(unix)]
#[tokio::test]
async fn key_readable_or_writable_by_others_is_refused_before_it_is_used() {
    // The server would accept this key; only the local permission check can
    // refuse it. 0o700 is owner-only but executable, which is also refused.
    let port = spawn_server(false).await;
    for mode in [0o644, 0o640, 0o620, 0o604, 0o601, 0o700] {
        let dir = tempfile::TempDir::new().unwrap();
        let key_path = write_client_key_with_mode(&dir, mode);

        let err = connect_err(config_for(port, key_path.clone())).await;

        match err {
            SshError::KeyPermissionsTooOpen { path, mode: seen } => {
                assert_eq!(path, key_path.display().to_string());
                assert_eq!(seen, mode, "reported mode for {mode:o}");
            }
            other => panic!("expected KeyPermissionsTooOpen for {mode:o}, got: {other:?}"),
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn owner_only_key_passes_the_permission_check() {
    let port = spawn_server(false).await;
    for mode in [0o600, 0o400] {
        let dir = tempfile::TempDir::new().unwrap();
        let key_path = write_client_key_with_mode(&dir, mode);

        let session = SshSession::connect(config_for(port, key_path))
            .await
            .unwrap_or_else(|err| panic!("mode {mode:o} must be accepted: {err:?}"));

        let result = session.execute("true").await.expect("execute");
        assert_eq!(result.exit_code, 0);
    }
}

#[tokio::test]
async fn a_key_with_a_passphrase_logs_in() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let mut config = config_for(port, write_key(&dir, ENCRYPTED_CLIENT_KEY));
    let AuthMethod::Key { passphrase, .. } = &mut config.auth else {
        panic!("the config names a key");
    };
    *passphrase = Some(CLIENT_KEY_PASSPHRASE.to_string().into());

    let session = SshSession::connect(config).await.expect("connect");

    let result = session.execute("greet").await.expect("execute");
    assert_eq!(result.stdout, "hello from tumult");
}

#[tokio::test]
async fn an_ecdsa_key_logs_in() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let config = config_for(port, write_key(&dir, ECDSA_CLIENT_KEY));

    let session = SshSession::connect(config).await.expect("connect");

    let result = session.execute("greet").await.expect("execute");
    assert_eq!(result.stdout, "hello from tumult");
}

/// A server that takes only AES, or no Curve25519, as a hardened host may, is
/// within reach.
#[tokio::test]
async fn a_server_with_only_aes_or_a_classic_key_exchange_is_reached() {
    for (cipher, kex) in [
        (russh::cipher::AES_256_GCM, russh::kex::CURVE25519),
        (russh::cipher::AES_256_CTR, russh::kex::DH_G16_SHA512),
        (russh::cipher::AES_128_CTR, russh::kex::DH_G14_SHA256),
        (russh::cipher::AES_256_GCM, russh::kex::DH_G18_SHA512),
        (
            russh::cipher::AES_256_GCM,
            russh::kex::MLKEM768X25519_SHA256,
        ),
    ] {
        let port = spawn_server_with(false, |config| {
            config.preferred.cipher = vec![cipher].into();
            config.preferred.kex = vec![kex].into();
        })
        .await;
        let dir = tempfile::TempDir::new().unwrap();
        // A classic key exchange computes for long in a build that is measured.
        let config =
            config_for(port, write_client_key(&dir)).connect_timeout(Duration::from_secs(60));

        let session = SshSession::connect(config)
            .await
            .unwrap_or_else(|err| panic!("{cipher:?} with {kex:?}: {err:?}"));

        let result = session.execute("greet").await.expect("execute");
        assert_eq!(result.stdout, "hello from tumult");
    }
}

#[tokio::test]
async fn connect_times_out_against_silent_listener() {
    // A TCP listener that accepts but never speaks SSH.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let silent = tokio::spawn(async move {
        let _socket = listener.accept().await;
        std::future::pending::<()>().await;
    });

    let dir = tempfile::TempDir::new().unwrap();
    let config =
        config_for(port, write_client_key(&dir)).connect_timeout(Duration::from_millis(300));

    let err = connect_err(config).await;

    assert!(
        matches!(err, SshError::Timeout { .. }),
        "expected Timeout, got: {err:?}"
    );
    silent.abort();
}

#[tokio::test]
async fn connect_to_closed_port_maps_to_connection_failed() {
    let closed = tumult_test_utils::RefusingPort::new();
    let port = closed.addr().port();

    let dir = tempfile::TempDir::new().unwrap();
    let err = connect_err(config_for(port, write_client_key(&dir))).await;

    match err {
        SshError::ConnectionFailed { host, port: p, .. } => {
            assert_eq!(host, "127.0.0.1");
            assert_eq!(p, port);
        }
        other => panic!("expected ConnectionFailed, got: {other:?}"),
    }
}

// ── Host key policies against a real server key ───────────────

#[tokio::test]
async fn trust_on_first_use_records_key_then_verify_accepts_it() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let key_path = write_client_key(&dir);
    let known_hosts = dir.path().join("known_hosts");

    // First connection: TOFU records the server key.
    let config = config_for(port, key_path.clone())
        .host_key_policy(HostKeyPolicy::TrustOnFirstUse)
        .known_hosts_path(known_hosts.clone());
    let session = SshSession::connect(config).await.expect("TOFU connect");
    session.close().await.expect("close");

    let contents = std::fs::read_to_string(&known_hosts).expect("known_hosts written");
    assert!(
        contents.contains(&format!("[127.0.0.1]:{port}")),
        "non-standard port must use bracket notation: {contents}"
    );

    // Second connection: strict Verify now accepts the recorded key.
    let config = config_for(port, key_path)
        .host_key_policy(HostKeyPolicy::Verify)
        .known_hosts_path(known_hosts);
    let session = SshSession::connect(config).await.expect("Verify connect");
    let result = session.execute("greet").await.expect("execute");
    assert_eq!(result.stdout, "hello from tumult");
}

#[tokio::test]
async fn verify_policy_rejects_unknown_server_key() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let known_hosts = dir.path().join("known_hosts");
    std::fs::write(&known_hosts, "").unwrap();

    let config = config_for(port, write_client_key(&dir))
        .host_key_policy(HostKeyPolicy::Verify)
        .known_hosts_path(known_hosts);

    let err = connect_err(config).await;

    // `SshSession::connect` passes the handler's typed host-key rejection
    // through untouched, as documented.
    assert!(
        matches!(err, SshError::HostKeyNotFound { .. }),
        "expected HostKeyNotFound, got: {err:?}"
    );
}

// ── Native executor dispatch ──────────────────────────────────

fn executor_args(port: u16, key_path: &std::path::Path, command: &str) -> NativeArgs {
    NativeArgs::from([
        ("host".into(), serde_json::json!("127.0.0.1")),
        ("port".into(), serde_json::json!(port)),
        ("user".into(), serde_json::json!("chaos")),
        (
            "key_file".into(),
            serde_json::json!(key_path.display().to_string()),
        ),
        ("host_key_policy".into(), serde_json::json!("accept-any")),
        ("command".into(), serde_json::json!(command)),
    ])
}

#[tokio::test]
async fn native_execute_returns_stdout_on_success() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let key_path = write_client_key(&dir);

    let output = SshExecutor
        .execute("execute", &executor_args(port, &key_path, "greet"))
        .await
        .expect("native execute");

    assert_eq!(output, "hello from tumult");
}

#[tokio::test]
async fn native_execute_maps_nonzero_exit_to_failed_error() {
    let port = spawn_server(false).await;
    let dir = tempfile::TempDir::new().unwrap();
    let key_path = write_client_key(&dir);

    let err = SshExecutor
        .execute("execute", &executor_args(port, &key_path, "fail"))
        .await
        .expect_err("non-zero exit must be an error");

    assert!(
        matches!(err, NativeError::Failed(_)),
        "expected Failed, got: {err:?}"
    );
    let message = err.to_string();
    assert!(
        message.contains('3'),
        "exit code must be reported: {message}"
    );
    assert!(
        message.contains("boom"),
        "stderr must be reported: {message}"
    );
}

// ── A bundled tool sent to `sh -s` ────────────────────────────

/// A server whose `sh -s` runs what it reads in a local `sh` with only the
/// stand-ins of `bin` on its path, and records what it read in `got`.
#[derive(Clone)]
struct ShellHandler {
    bin: PathBuf,
    got: PathBuf,
    input: Vec<u8>,
    command: String,
}

impl server::Handler for ShellHandler {
    type Error = russh::Error;

    fn auth_publickey(
        &mut self,
        _user: &str,
        _key: server::VerifiedPublicKey<'_>,
    ) -> impl Future<Output = Result<Auth, Self::Error>> + Send {
        ready(Ok(Auth::Accept))
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.command = String::from_utf8_lossy(data).to_string();
        ready(session.channel_success(channel))
    }

    fn data(
        &mut self,
        _channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.input.extend_from_slice(data);
        ready(Ok(()))
    }

    fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        ready(self.run(channel, session))
    }
}

impl ShellHandler {
    fn run(&self, channel: ChannelId, session: &mut Session) -> Result<(), russh::Error> {
        use std::io::Write as _;
        std::fs::write(
            &self.got,
            format!("{}\n{}", self.command, String::from_utf8_lossy(&self.input)),
        )
        .expect("record the input");
        if self.command != "sh -s" {
            session.exit_status_request(channel, 127)?;
            session.eof(channel)?;
            return session.close(channel);
        }
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-s")
            .env_clear()
            .env("PATH", &self.bin)
            .current_dir(&self.bin)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("a local sh");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(&self.input)
            .expect("write the program");
        let output = child.wait_with_output().expect("sh output");
        session.data(channel, output.stdout)?;
        session.extended_data(channel, 1, output.stderr)?;
        let code = output.status.code().map_or(137, i32::unsigned_abs);
        session.exit_status_request(channel, code)?;
        session.eof(channel)?;
        session.close(channel)
    }
}

/// Spawn a server with [`ShellHandler`] for `bin` and `got`; its port.
async fn spawn_shell_server(bin: PathBuf, got: PathBuf) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();
    let host_key = russh::keys::decode_secret_key(HOST_KEY, None).expect("parse host key");
    let mut config = server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys = vec![host_key];
    let config = Arc::new(config);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let handler = ShellHandler {
                bin: bin.clone(),
                got: got.clone(),
                input: Vec::new(),
                command: String::new(),
            };
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, stream, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    port
}

/// A folder with the stand-in `pgrep`, which records its arguments in
/// `calls` and says it found the process 4242.
fn stand_ins(dir: &tempfile::TempDir) -> (PathBuf, PathBuf) {
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("bin");
    let calls = dir.path().join("calls");
    let body = format!("printf '%s\\n' \"$@\" >> '{}'\necho 4242", calls.display());
    tumult_test_utils::fake_bin(&bin, "pgrep", &body);
    (bin, calls)
}

fn tool_arguments(pairs: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect()
}

#[tokio::test]
async fn run_tool_sends_the_bundled_script_to_sh_and_each_value_as_text() {
    let dir = tempfile::TempDir::new().unwrap();
    let (bin, calls) = stand_ins(&dir);
    let got = dir.path().join("got");
    let port = spawn_shell_server(bin, got.clone()).await;
    let known_hosts = dir.path().join("known_hosts");
    let config = config_for(port, write_client_key(&dir))
        .host_key_policy(HostKeyPolicy::TrustOnFirstUse)
        .known_hosts_path(known_hosts);

    let output = tumult_ssh::run_bundled_tool(
        config,
        "tumult-process",
        "process-exists",
        &tool_arguments(&[("name", "web server")]),
    )
    .await
    .expect("run_tool");

    let sent = std::fs::read_to_string(&got).unwrap();
    assert!(
        sent.starts_with("sh -s\nTUMULT_NAME='web server'\n#!/bin/sh\n"),
        "{sent}"
    );
    assert!(sent.contains("validate_process_name() {"), "{sent}");
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap(),
        "-x\n--\nweb server\n"
    );
    assert_eq!(output, "true");
}

#[tokio::test]
async fn run_tool_refuses_before_it_connects() {
    let dir = tempfile::TempDir::new().unwrap();
    let (bin, _calls) = stand_ins(&dir);
    let got = dir.path().join("got");
    let port = spawn_shell_server(bin, got.clone()).await;
    let key = write_client_key(&dir);
    let checked = |policy| {
        config_for(port, key.clone())
            .host_key_policy(policy)
            .known_hosts_path(dir.path().join("known_hosts"))
    };
    let cases = [
        (
            checked(HostKeyPolicy::AcceptAny),
            "tumult-process",
            "process-exists",
            vec![("name", "nginx")],
            "always checks the host key",
        ),
        (
            checked(HostKeyPolicy::TrustOnFirstUse),
            "tumult-process",
            "process-exists",
            vec![("command", "id")],
            "has no such argument",
        ),
        (
            checked(HostKeyPolicy::TrustOnFirstUse),
            "tumult-process",
            "process-exists",
            vec![("name", "-9")],
            "must match",
        ),
        (
            checked(HostKeyPolicy::TrustOnFirstUse),
            "tumult-ssh",
            "execute",
            vec![],
            "is none",
        ),
        (
            checked(HostKeyPolicy::TrustOnFirstUse),
            "tumult-db-postgres",
            "backup",
            vec![("pg_database", "a"), ("backup_path", "a.dump")],
            "this host only",
        ),
    ];
    for (config, plugin, function, pairs, expected) in cases {
        let refused =
            tumult_ssh::run_bundled_tool(config, plugin, function, &tool_arguments(&pairs))
                .await
                .expect_err("refused");
        assert!(
            matches!(refused, NativeError::InvalidArgument { .. }),
            "{refused:?}"
        );
        assert!(refused.to_string().contains(expected), "{refused}");
    }
    assert!(!got.exists(), "a refused tool reached the host");
}

#[tokio::test]
async fn native_run_tool_checks_the_host_key_and_the_arguments_before_it_connects() {
    let args = |extra: serde_json::Value| {
        let mut args = NativeArgs::from([
            ("host".into(), serde_json::json!("127.0.0.1")),
            ("port".into(), serde_json::json!(1)),
            ("user".into(), serde_json::json!("chaos")),
            ("plugin".into(), serde_json::json!("tumult-process")),
            ("function".into(), serde_json::json!("process-exists")),
            ("arguments".into(), serde_json::json!({"name": "nginx"})),
        ]);
        let serde_json::Value::Object(extra) = extra else {
            panic!("an object")
        };
        args.extend(extra);
        args
    };
    let refused = |extra| async move {
        SshExecutor
            .execute("run_tool", &args(extra))
            .await
            .expect_err("refused")
            .to_string()
    };

    assert!(
        refused(serde_json::json!({"host_key_policy": "accept-any"}))
            .await
            .contains("always checks the host key")
    );
    assert!(
        refused(serde_json::json!({"arguments": {"name": "nginx", "x": "1"}}))
            .await
            .contains("has no such argument")
    );
    assert!(refused(serde_json::json!({"arguments": "name=nginx"}))
        .await
        .contains("a map of argument names"));
    assert!(tumult_ssh::check_run_tool(&args(serde_json::json!({})), true).is_ok());
    for refused in [
        serde_json::json!({"host_key_policy": "accept-any"}),
        serde_json::json!({"arguments": {"pid": "${PID}"}}),
        serde_json::json!({"plugin": "tumult-ssh"}),
        serde_json::json!({"function": "no-such"}),
    ] {
        assert!(
            tumult_ssh::check_run_tool(&args(refused.clone()), true).is_err(),
            "{refused}"
        );
    }
    assert!(tumult_ssh::check_run_tool(
        &args(serde_json::json!({"arguments": {"pid": "${PID}"}})),
        false
    )
    .is_ok());
}

/// The host with the stand-ins of `dir`, and the arguments of a tool on it.
/// The host key is learnt into the known hosts of the `HOME` of the guard.
async fn host_of_a_tool(dir: &tempfile::TempDir) -> (NativeArgs, tumult_test_utils::EnvGuard) {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    let port = spawn_shell_server(dir.path().join("bin"), dir.path().join("got")).await;
    let mut args = executor_args(port, &write_client_key(dir), "unused");
    args.remove("command");
    args.insert("host_key_policy".into(), "trust-on-first-use".into());
    args.insert("plugin".into(), "tumult-process".into());
    args.insert("function".into(), "process-exists".into());
    args.insert("arguments".into(), serde_json::json!({"name": "nginx"}));
    (args, env)
}

/// The question for the programs reaches the shell of the host, and only
/// what is not on its path comes back.
#[tokio::test]
async fn the_host_says_which_programs_of_a_tool_it_lacks() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_bin, calls) = stand_ins(&dir);
    let (args, _env) = host_of_a_tool(&dir).await;

    let lack = tumult_ssh::missing_on_the_host(&args).await.unwrap();

    assert_eq!(lack.missing, ["dirname"]);
    assert!(!calls.exists(), "it started a program of the tool");
}

/// The answer is a few lines. A host that sends more than the limit is not
/// read further.
#[tokio::test]
async fn a_host_that_answers_without_end_is_not_read_to_its_end() {
    // The line about `dirname` comes first, then the stand-in of `cat`, with
    // which the question ends.
    let first = "tumult-lacks 0\n".len();
    for (more, taken) in [(0, true), (1, false), (100_000, false)] {
        let dir = tempfile::TempDir::new().unwrap();
        let (bin, _calls) = stand_ins(&dir);
        let size = 65_536 - first + more;
        let flood = format!("PATH=/usr/bin:/bin; head -c {size} /dev/zero | tr '\\0' x");
        tumult_test_utils::fake_bin(&bin, "cat", &flood);
        let (args, _env) = host_of_a_tool(&dir).await;

        let answer = tumult_ssh::missing_on_the_host(&args).await;

        match answer {
            Ok(lack) => assert!(taken && lack.missing == ["dirname"], "{more}"),
            Err(refused) => {
                let refused = refused.to_string();
                assert!(!taken, "{more}: {refused}");
                assert!(refused.contains("more than 65536 bytes"), "{refused}");
            }
        }
    }
}
