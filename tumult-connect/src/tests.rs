//! Tests of the guarded client and of each kind of tool against a stand-in on
//! 127.0.0.1, with a resolver of the test: no test reaches another host.

mod bad_answers;
mod dynatrace;
mod file;
mod grafana;
mod incidents;
mod reach;
mod signoz;

use std::collections::HashMap;
use std::net::IpAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tumult_http::Resolve;
use tumult_test_utils::{Reply, StandIn};

use crate::{open_with, Connector, Connectors, Limits, Source};

const KEY: &str = "k3y-that-nobody-may-see";
const ME: &str = "/api/v1/service_accounts/me";

/// A resolver with fixed answers.
#[derive(Default)]
struct Names(HashMap<String, Vec<IpAddr>>);

impl Names {
    fn with(name: &str, addresses: &[&str]) -> Self {
        let addresses = addresses.iter().map(|a| a.parse().unwrap()).collect();
        Self(HashMap::from([(name.to_string(), addresses)]))
    }
}

#[async_trait::async_trait]
impl Resolve for Names {
    async fn lookup(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        self.0
            .get(host)
            .cloned()
            .ok_or_else(|| std::io::Error::other("no such name in the test"))
    }
}

/// Short bounds, so that no test waits long.
fn quick() -> Limits {
    Limits {
        time: Duration::from_secs(5),
        size: 64 * 1024,
        tries: 3,
        pause: Duration::from_millis(1),
        longest_pause: Duration::from_secs(2),
    }
}

/// Write `text` to `path`, for its owner only.
fn write_private(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// The folder of an operator: a connectors file and a key file.
struct Operator(tempfile::TempDir);

impl Operator {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        write_private(&dir.path().join("key"), &format!("{KEY}\n"));
        Self(dir)
    }

    fn key_file(&self) -> PathBuf {
        self.0.path().join("key")
    }

    /// The one connector of a file for `url`, with the lines `more`.
    fn connector(&self, url: &str, more: &str) -> Connector {
        self.connector_of("signoz", url, more)
    }

    /// [`Operator::connector`] for a tool of the kind `kind`.
    fn connector_of(&self, kind: &str, url: &str, more: &str) -> Connector {
        let path = self.0.path().join("connectors.toml");
        let text = format!(
            "[[connector]]\nname = \"lab\"\nkind = \"{kind}\"\nurl = \"{url}\"\n\
             environment = \"test\"\nkey_file = \"{}\"\n{more}\n",
            self.key_file().display()
        );
        write_private(&path, &text);
        Connectors::read(&path)
            .unwrap()
            .find("lab")
            .unwrap()
            .clone()
    }

    /// The source for `server`, which reads alerts.
    fn source(&self, server: &StandIn, limits: Limits) -> Box<dyn Source> {
        self.source_that_reads(server, limits, r#"read = ["alerts"]"#)
    }

    fn source_that_reads(&self, server: &StandIn, limits: Limits, read: &str) -> Box<dyn Source> {
        let more = format!("private_address = true\n{read}");
        let connector = self.connector(&server.url(""), &more);
        open_with(&connector, limits, Names::default())
    }
}

/// How often `server` was asked for `path`.
fn asked(server: &StandIn, path: &str) -> usize {
    let line = |request: &String| {
        request
            .split_whitespace()
            .nth(1)
            .and_then(|asked| asked.split('?').next())
            == Some(path)
    };
    server.requests().iter().filter(|r| line(r)).count()
}

/// A stand-in whose sign-in gives `replies` in turn.
fn signs_in_with(replies: impl IntoIterator<Item = Reply>) -> StandIn {
    let server = StandIn::signoz(KEY);
    server.teach("GET", ME, replies);
    server
}
