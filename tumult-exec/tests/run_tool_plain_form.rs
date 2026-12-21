//! A `run_tool` step sends each host of the tool it runs in the plain form
//! the judge read. The remote host is an in-process SSH server on a loopback
//! port that records the command and the program it is sent, and answers
//! with status 0; it runs nothing.
#![cfg(unix)]

use std::future::{ready, Future};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tumult_core::runner::ActivityExecutor as _;
use tumult_core::types::{Activity, Provider};
use tumult_exec::ProviderExecutor;

// Throwaway ed25519 keys of the tests of tumult-ssh.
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

/// A server that records what `sh -s` reads in `got`.
#[derive(Clone)]
struct Recorder {
    got: PathBuf,
    input: Vec<u8>,
    command: String,
}

impl server::Handler for Recorder {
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
        std::fs::write(
            &self.got,
            format!("{}\n{}", self.command, String::from_utf8_lossy(&self.input)),
        )
        .expect("record the input");
        ready(
            session
                .data(channel, &b"PONG\n"[..])
                .and_then(|()| session.exit_status_request(channel, 0))
                .and_then(|()| session.eof(channel))
                .and_then(|()| session.close(channel)),
        )
    }
}

/// Start the recorder on a loopback port, on a runtime of its own; the port.
fn start_recorder(got: PathBuf) -> u16 {
    let (port_tx, port_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind loopback");
            port_tx
                .send(listener.local_addr().expect("local addr").port())
                .expect("send the port");
            let host_key = russh::keys::decode_secret_key(HOST_KEY, None).expect("host key");
            let config = Arc::new(server::Config {
                auth_rejection_time: Duration::ZERO,
                auth_rejection_time_initial: Some(Duration::ZERO),
                keys: vec![host_key],
                ..Default::default()
            });
            while let Ok((stream, _)) = listener.accept().await {
                let handler = Recorder {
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
    });
    port_rx.recv().expect("the port")
}

#[test]
fn a_tool_on_a_remote_host_is_sent_each_host_in_the_plain_form_the_judge_read() {
    let dir = tempfile::TempDir::new().expect("a temp dir");
    // The host key is learnt into the known hosts of this HOME only.
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    let key = dir.path().join("id_client");
    std::fs::write(&key, CLIENT_KEY).expect("write the key");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    let got = dir.path().join("got");
    let port = start_recorder(got.clone());
    let policy_file = dir.path().join("tools.toon");
    std::fs::write(
        &policy_file,
        format!(
            "allow_remote[1]:\n  - host: \"127.0.0.1\"\n    user: chaos\n    port: {port}\n    \
             command: run_tool\n    key_file: \"{}\"\n    trust_on_first_use: true\n",
            key.display()
        ),
    )
    .expect("a policy file");
    let policy =
        tumult_core::tool_policy::ToolPolicy::load(&tumult_core::tool_policy::Reader::Service {
            operator: Some(policy_file),
        })
        .expect("the policy")
        .on_seat(tumult_core::tool_policy::Seat::Cli);
    let executor = ProviderExecutor::new(Arc::new(policy), std::collections::HashMap::new());
    let arguments = serde_json::json!({
        "host": "127.0.0.1",
        "port": port,
        "user": "chaos",
        "key_file": key.display().to_string(),
        "host_key_policy": "trust-on-first-use",
        "connect_timeout_s": 5,
        "command_timeout_s": 5,
        "plugin": "tumult-db-redis",
        "function": "redis-ping",
        "arguments": {"redis_host": "Demo-Redis"},
    });
    let serde_json::Value::Object(arguments) = arguments else {
        panic!("an object");
    };

    let outcome = executor.execute(&Activity {
        name: "remote-ping".into(),
        provider: Provider::Native {
            plugin: "tumult-ssh".into(),
            function: "run_tool".into(),
            arguments: arguments.into_iter().collect(),
        },
        ..Default::default()
    });

    let sent = std::fs::read_to_string(&got).unwrap_or_default();
    assert!(outcome.success, "{outcome:?}\n{sent}");
    assert!(sent.starts_with("sh -s\n"), "{sent}");
    assert!(sent.contains("TUMULT_REDIS_HOST='demo-redis'\n"), "{sent}");
    assert!(!sent.contains("Demo-Redis"), "{sent}");
}
