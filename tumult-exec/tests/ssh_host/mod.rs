//! A remote host for the tests: an in-process SSH server on a loopback
//! port. It keeps the command and the program it is sent, starts nothing,
//! and answers what the test says, with status 0.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tumult_core::tool_policy::{Reader, Seat, ToolPolicy};

/// What the host prints for the program it was sent.
pub type Answer = Arc<dyn Fn(&str) -> String + Send + Sync>;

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
    answer: Answer,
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
        let program = String::from_utf8_lossy(&self.input).into_owned();
        std::fs::write(&self.got, format!("{}\n{program}", self.command))
            .expect("record the input");
        let said = (self.answer)(&program);
        ready(
            session
                .data(channel, said.into_bytes())
                .and_then(|()| session.exit_status_request(channel, 0))
                .and_then(|()| session.eof(channel))
                .and_then(|()| session.close(channel)),
        )
    }
}

/// Start the recorder on a loopback port, on a runtime of its own; the port.
fn start_recorder(got: PathBuf, answer: Answer) -> u16 {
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
            let mut config = server::Config::default();
            config.auth_rejection_time = Duration::ZERO;
            config.auth_rejection_time_initial = Some(Duration::ZERO);
            config.keys = vec![host_key];
            let config = Arc::new(config);
            while let Ok((stream, _)) = listener.accept().await {
                let handler = Recorder {
                    got: got.clone(),
                    answer: Arc::clone(&answer),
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

/// A host a test may name in a `run_tool` step, and the folder that holds
/// the key, the policy and what the host was sent.
pub struct Host {
    pub port: u16,
    key: PathBuf,
    got: PathBuf,
    policy_file: PathBuf,
}

impl Host {
    /// Start a host whose files are in `dir`, which the caller made the
    /// `HOME`: the host key is learnt into the known hosts there only.
    pub fn start(dir: &Path, answer: Answer) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let key = dir.join("id_client");
        std::fs::write(&key, CLIENT_KEY).expect("write the key");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let got = dir.join("got");
        let port = start_recorder(got.clone(), answer);
        let policy_file = dir.join("tools.toon");
        std::fs::write(
            &policy_file,
            format!(
                "allow_remote[1]:\n  - host: \"127.0.0.1\"\n    user: chaos\n    port: {port}\n    \
                 command: run_tool\n    key_file: \"{}\"\n    trust_on_first_use: true\n",
                key.display()
            ),
        )
        .expect("a policy file");
        Self {
            port,
            key,
            got,
            policy_file,
        }
    }

    /// The policy that lists the host, on the seat of the CLI.
    pub fn policy(&self) -> Arc<ToolPolicy> {
        let policy = ToolPolicy::load(&Reader::Service {
            operator: Some(self.policy_file.clone()),
        });
        Arc::new(policy.expect("the policy").on_seat(Seat::Cli))
    }

    /// [`Host::policy`], with the lines `more` in its file.
    #[allow(dead_code)]
    pub fn policy_with(&self, more: &str) -> ToolPolicy {
        let file = std::fs::read_to_string(&self.policy_file).expect("the policy file");
        std::fs::write(&self.policy_file, format!("{file}{more}")).expect("the policy file");
        Arc::unwrap_or_clone(self.policy())
    }

    /// The arguments of a `run_tool` step on the host.
    pub fn arguments(
        &self,
        plugin: &str,
        function: &str,
        arguments: &serde_json::Value,
    ) -> HashMap<String, serde_json::Value> {
        let all = serde_json::json!({
            "host": "127.0.0.1",
            "port": self.port,
            "user": "chaos",
            "key_file": self.key.display().to_string(),
            "host_key_policy": "trust-on-first-use",
            "connect_timeout_s": 5,
            "command_timeout_s": 5,
            "plugin": plugin,
            "function": function,
            "arguments": arguments,
        });
        serde_json::from_value(all).expect("an object")
    }

    /// The command and the program the host was sent last; empty for none.
    pub fn sent(&self) -> String {
        std::fs::read_to_string(&self.got).unwrap_or_default()
    }
}
