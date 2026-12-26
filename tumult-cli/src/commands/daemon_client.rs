//! The HTTP client of every command that asks the daemon: the journal of
//! `run`, the target version of a run, `gate`, `perf`, `manual`, `change`
//! and `topology suggest`.
//!
//! It trusts the system store and the web roots built into the binary.
//! When `TUMULT_DAEMON_CA_FILE` names a PEM file, it trusts the CA
//! certificates in that file as well: a daemon with a certificate from a
//! private CA. When the daemon certificate is refused, the error gives the
//! reason and what to do.

use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rustls::CertificateError;
use tumult_otel::logging::err_sources;

/// Env var naming a PEM file of CA certificates the client trusts as well
/// as the system store.
const CA_FILE_ENV: &str = "TUMULT_DAEMON_CA_FILE";

/// What to do when the daemon certificate comes from an unknown CA.
const UNKNOWN_ISSUER_HINT: &str = "the daemon certificate is not signed by a CA this client \
     trusts; set TUMULT_DAEMON_CA_FILE to the PEM file of its CA";

/// What to do when the daemon certificate is for another host.
const WRONG_HOST_HINT: &str = "the daemon certificate does not name the host of the daemon \
     URL; use a host name or address that the certificate names";

/// What to do when the daemon certificate is marked as a CA, as
/// `openssl req -x509` makes it by default.
const CA_AS_SERVER_HINT: &str = "the daemon certificate is marked as a CA, and a client does \
     not take a CA certificate as the certificate of a server; make it again with \
     basicConstraints=critical,CA:FALSE (openssl: -addext basicConstraints=critical,CA:FALSE)";

/// A client for the daemon API whose requests time out after `timeout`.
///
/// # Errors
///
/// Returns an error when the file of `TUMULT_DAEMON_CA_FILE` cannot be
/// read or holds no certificate, or when the client cannot be built.
pub(crate) fn client(timeout: Duration) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder().timeout(timeout);
    for certificate in private_ca()? {
        builder = builder.add_root_certificate(certificate);
    }
    builder.build().context("failed to build HTTP client")
}

/// The certificates in the file of `TUMULT_DAEMON_CA_FILE`; none when it
/// is unset or empty.
fn private_ca() -> Result<Vec<reqwest::Certificate>> {
    let Some(path) = std::env::var_os(CA_FILE_ENV).filter(|path| !path.is_empty()) else {
        return Ok(Vec::new());
    };
    let path = Path::new(&path);
    let pem = std::fs::read(path)
        .with_context(|| format!("{CA_FILE_ENV}: cannot read {}", path.display()))?;
    let certificates = reqwest::Certificate::from_pem_bundle(&pem)
        .with_context(|| format!("{CA_FILE_ENV}: cannot parse {}", path.display()))?;
    if certificates.is_empty() {
        bail!("{CA_FILE_ENV}: {} holds no PEM certificate", path.display());
    }
    Ok(certificates)
}

/// Why a request to the daemon got no answer: the cause chain, without the
/// URL, which may carry credentials. When the daemon certificate was
/// refused, what to do follows the reason.
pub(crate) fn transport_error(error: reqwest::Error) -> String {
    let hint = refused_certificate(&error).and_then(hint_for);
    let chain = err_sources(&error.without_url()).to_string();
    match hint {
        Some(hint) => format!("{chain}: {hint}"),
        None => chain,
    }
}

/// What to do when no setting says where the daemon is.
pub(crate) const NO_DAEMON_URL: &str = "this command asks the Tumult daemon, the server behind \
     Krönika, and does not know where it is. Give its address with --daemon-url, or once for \
     every command: export TUMULT_DAEMON_URL=http://localhost:14318 (that is the address of the \
     demo). When the daemon has users, also set TUMULT_DAEMON_TOKEN to your token. An admin makes \
     one on the page Users of Krönika";

/// How a person gets the token of `TUMULT_DAEMON_TOKEN` for their runs, and
/// how to go on without one.
const HOW_TO_SEND_A_RUN: &str = "Set TUMULT_DAEMON_TOKEN to the token of a user with the role \
     operator. An admin makes it on the page Users of Krönika, under API tokens. Or run it and \
     store nothing with --no-ingest";

/// Stop before a run when the daemon at `base` says that it would not take
/// its journal from the user of `TUMULT_DAEMON_TOKEN`. When the daemon does
/// not answer, or not as it should, the run goes on: its journal is written
/// in any case, and the store says then what happened.
///
/// # Errors
///
/// Returns why the daemon would refuse the journal, and what to do.
pub(crate) async fn refuse_who_may_not_import(base: &str) -> Result<()> {
    let token = std::env::var(super::run::DAEMON_TOKEN_ENV).unwrap_or_default();
    let Ok(client) = client(Duration::from_secs(3)) else {
        return Ok(());
    };
    let mut request = client.get(format!("{}/api/me", base.trim_end_matches('/')));
    if !token.is_empty() {
        request = request.bearer_auth(&token);
    }
    let Ok(answer) = request.send().await else {
        return Ok(());
    };
    if !answer.status().is_success() {
        return Ok(());
    }
    let Ok(me) = answer.json::<serde_json::Value>().await else {
        return Ok(());
    };
    match may_not_import(&me, !token.is_empty()) {
        Some(why) => bail!(
            "the run did not start, because the Tumult daemon at {} would not store it: {why}. \
             {HOW_TO_SEND_A_RUN}",
            tumult_otel::logging::sanitize_url(base)
        ),
        None => Ok(()),
    }
}

/// Why the one that `me`, the answer of `GET /api/me`, names may not send a
/// journal: `None` when they may, or the daemon has no sign-in.
fn may_not_import(me: &serde_json::Value, with_a_token: bool) -> Option<String> {
    if me["auth_required"] != true {
        return None;
    }
    if me["authenticated"] != true {
        let why = if with_a_token {
            "it does not take the token in TUMULT_DAEMON_TOKEN. The token is wrong, it ended, or \
             it is one for MCP only"
        } else {
            "it asks who sends the run, and TUMULT_DAEMON_TOKEN is not set"
        };
        return Some(why.to_string());
    }
    let user = me["username"].as_str().unwrap_or("of the token");
    if me["role"] == "viewer" {
        return Some(format!(
            "the user {user} has the role viewer, and an operator sends runs"
        ));
    }
    let scoped = me["env_scopes"].as_array().is_some_and(|s| !s.is_empty());
    scoped.then(|| {
        format!(
            "the user {user} may act only in some environments, and a run sent from the command \
             line needs a user of all of them"
        )
    })
}

/// Why a request to the daemon at `base` got no answer, and what to do. The
/// line of the network comes last.
pub(crate) fn no_answer(base: &str, error: reqwest::Error) -> String {
    let at = tumult_otel::logging::sanitize_url(base);
    if failed_in_tls(&error) {
        return format!(
            "the connection to the Tumult daemon at {at} is not safe, so nothing was sent: {}",
            transport_error(error)
        );
    }
    let slow = error.is_timeout();
    let reason = transport_error(error);
    if slow {
        return format!(
            "the Tumult daemon at {at} did not answer in time. Try again, or look at its log. \
             The network says: {reason}"
        );
    }
    format!(
        "the Tumult daemon does not answer at {at}. Check that it runs and that the address is \
         right. The daemon of the demo starts with: make demo. The network says: {reason}"
    )
}

/// An answer of the daemon that is not a success: what it `said`, and what
/// to do when it does not know who asks.
pub(crate) fn refused(status: reqwest::StatusCode, said: &str) -> String {
    let said = said.trim_end_matches('.');
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return format!(
            "the Tumult daemon does not know who you are: {said} (HTTP {status}). Set \
             TUMULT_DAEMON_TOKEN to your token. An admin makes one on the page Users of Krönika"
        );
    }
    format!("the Tumult daemon answered: {said} (HTTP {status})")
}

/// Whether TLS stopped the request: the daemon certificate was refused, or
/// the handshake failed. A daemon is there, then: it was not trusted.
pub(crate) fn failed_in_tls(error: &reqwest::Error) -> bool {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = cause {
        if as_rustls_error(current).is_some() {
            return true;
        }
        cause = current.source();
    }
    false
}

/// The reason rustls gave for refusing the daemon certificate, when that
/// is somewhere in the causes of `error`.
fn refused_certificate<'a>(
    error: &'a (dyn std::error::Error + 'static),
) -> Option<&'a CertificateError> {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if let Some(rustls::Error::InvalidCertificate(reason)) = as_rustls_error(current) {
            return Some(reason);
        }
        cause = current.source();
    }
    None
}

/// `error` as a rustls error, also when an I/O error carries it. The TLS
/// connector wraps the I/O error of the handshake in another one, and the
/// `source` of an I/O error skips the error it carries.
fn as_rustls_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a rustls::Error> {
    if let Some(found) = error.downcast_ref::<rustls::Error>() {
        return Some(found);
    }
    let carried = error.downcast_ref::<std::io::Error>()?.get_ref()?;
    as_rustls_error(carried)
}

/// What to do about a certificate refused for `reason`, when there is a
/// plain answer.
fn hint_for(reason: &CertificateError) -> Option<&'static str> {
    match reason {
        CertificateError::UnknownIssuer => Some(UNKNOWN_ISSUER_HINT),
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            Some(WRONG_HOST_HINT)
        }
        CertificateError::Other(other) if ca_used_as_server(other) => Some(CA_AS_SERVER_HINT),
        _ => None,
    }
}

/// Whether the certificate was refused for being a CA certificate.
fn ca_used_as_server(other: &rustls::OtherError) -> bool {
    matches!(
        other.0.downcast_ref::<webpki::Error>(),
        Some(webpki::Error::CaUsedAsEndEntity)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;

    /// The error of a request to `base` that gives up after a tenth of a
    /// second.
    async fn failed(base: &str) -> reqwest::Error {
        client(Duration::from_millis(100))
            .unwrap()
            .get(base)
            .send()
            .await
            .unwrap_err()
    }

    #[test]
    fn only_a_user_who_may_send_a_run_starts_one() {
        let me = |role: &str, scopes: &[&str]| {
            serde_json::json!({
                "auth_required": true, "authenticated": true, "username": "anna",
                "role": role, "env_scopes": scopes,
            })
        };
        let open = serde_json::json!({"auth_required": false, "authenticated": false});
        assert_eq!(may_not_import(&open, false), None);
        for role in ["operator", "approver", "admin"] {
            assert_eq!(may_not_import(&me(role, &[]), true), None, "{role}");
        }
        let nobody = serde_json::json!({"auth_required": true, "authenticated": false});
        let unset = may_not_import(&nobody, false).unwrap();
        assert!(unset.ends_with("TUMULT_DAEMON_TOKEN is not set"), "{unset}");
        let wrong = may_not_import(&nobody, true).unwrap();
        assert!(wrong.ends_with("one for MCP only"), "{wrong}");
        let viewer = may_not_import(&me("viewer", &[]), true).unwrap();
        assert!(viewer.contains("anna has the role viewer"), "{viewer}");
        let scoped = may_not_import(&me("operator", &["dev"]), true).unwrap();
        assert!(scoped.contains("only in some environments"), "{scoped}");
    }

    #[tokio::test]
    async fn a_daemon_that_is_not_there_is_told_with_its_address_and_no_password() {
        let port = {
            let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            free.local_addr().unwrap().port()
        };
        let base = format!("http://anna:s3cret@127.0.0.1:{port}");

        let said = no_answer(&base, failed(&base).await);

        assert!(
            said.starts_with(&format!(
                "the Tumult daemon does not answer at http://127.0.0.1:{port}. Check that it runs"
            )),
            "{said}"
        );
        assert!(!said.contains("s3cret"), "{said}");
    }

    #[tokio::test]
    async fn a_daemon_that_is_slow_is_not_told_as_one_that_is_off() {
        // It takes the connection and never answers.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", silent.local_addr().unwrap());

        let said = no_answer(&base, failed(&base).await);

        assert!(said.contains(" did not answer in time. "), "{said}");
    }

    #[test]
    fn a_refusal_says_what_the_daemon_said_and_only_a_401_asks_for_a_token() {
        let unknown = refused(StatusCode::UNAUTHORIZED, "you are not signed in.");
        assert!(
            unknown.starts_with(
                "the Tumult daemon does not know who you are: you are not signed in (HTTP 401"
            ),
            "{unknown}"
        );
        assert!(unknown.contains("Set TUMULT_DAEMON_TOKEN"), "{unknown}");
        assert_eq!(
            refused(StatusCode::FORBIDDEN, "your role is viewer"),
            "the Tumult daemon answered: your role is viewer (HTTP 403 Forbidden)"
        );
    }
}
