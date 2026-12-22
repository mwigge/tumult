//! Read-only network probes used to validate steady state.

use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::error::NetError;

/// Default connect timeout for reachability and latency probes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Report whether a TCP `host:port` accepts a connection within the timeout.
///
/// A refused, timed-out, or unresolvable endpoint is reported as `Ok(false)`
/// rather than an error, so the probe composes cleanly with tolerance checks.
///
/// # Errors
///
/// Returns [`NetError`] only for unexpected local failures; ordinary
/// unreachability is surfaced as `Ok(false)`.
#[tracing::instrument]
#[must_use = "a reachability probe result must be checked against a tolerance"]
pub async fn reachable(host: &str, port: u16) -> Result<bool, NetError> {
    let _span = crate::telemetry::begin_reachable(host, port);
    let target = format!("{host}:{port}");
    match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target.as_str())).await {
        Ok(Ok(_stream)) => Ok(true),
        // Connection refused / reset / DNS failure — the endpoint is not reachable.
        Ok(Err(_)) | Err(_) => Ok(false),
    }
}

/// Measure the TCP handshake latency to `host:port` in milliseconds.
///
/// # Errors
///
/// Returns [`NetError::Io`] if the connection cannot be established (refused,
/// timed out, or unresolvable) within the timeout.
#[tracing::instrument]
#[must_use = "a latency probe result must be checked against a tolerance"]
pub async fn measured_latency(host: &str, port: u16) -> Result<f64, NetError> {
    let _span = crate::telemetry::begin_measured_latency(host, port);
    let target = format!("{host}:{port}");
    let start = Instant::now();
    let connect = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target.as_str())).await;
    match connect {
        Ok(Ok(_stream)) => Ok(start.elapsed().as_secs_f64() * 1000.0),
        Ok(Err(e)) => Err(NetError::Io(e)),
        Err(_elapsed) => Err(NetError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("connect to {target} timed out after {CONNECT_TIMEOUT:?}"),
        ))),
    }
}

/// The question of the greeting `name`, or `None` when there is no such
/// greeting. Each one only reads: a step picks one by its name and never
/// gives the bytes, so a probe can not send a command of its own.
#[must_use]
pub fn greeting(name: &str) -> Option<&'static [u8]> {
    match name {
        "redis-ping" => Some(b"PING\r\n"),
        _ => None,
    }
}

/// Report whether `host:port` answers `question` with at least one byte
/// within `wait`, the connect included.
///
/// A port can accept a connection while nothing behind it answers, such as
/// the published port of a paused container. A refused, silent or
/// unresolvable endpoint is `false`, as [`reachable`] has it.
#[tracing::instrument(skip(question))]
#[must_use = "an answer probe result must be checked against a tolerance"]
pub async fn answers(host: &str, port: u16, question: &[u8], wait: Duration) -> bool {
    let _span = crate::telemetry::begin_answers(host, port);
    let asked = async {
        let mut stream = TcpStream::connect((host, port)).await?;
        stream.write_all(question).await?;
        let mut answer = [0_u8; 1];
        stream.read(&mut answer).await
    };
    matches!(tokio::time::timeout(wait, asked).await, Ok(Ok(read)) if read > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// A server on a free port that reads one question and gives `answer`,
    /// or holds the connection open and stays silent.
    async fn server(answer: Option<&'static [u8]>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut question = [0_u8; 6];
            stream.read_exact(&mut question).await.unwrap();
            assert_eq!(&question, b"PING\r\n");
            match answer {
                Some(answer) => stream.write_all(answer).await.unwrap(),
                None => std::future::pending().await,
            }
        });
        port
    }

    #[tokio::test]
    async fn answers_is_true_for_a_server_that_answers_the_greeting() {
        let port = server(Some(b"+PONG\r\n")).await;
        let ping = greeting("redis-ping").unwrap();
        assert!(answers("127.0.0.1", port, ping, Duration::from_secs(5)).await);
    }

    #[tokio::test]
    async fn answers_is_false_for_a_port_that_accepts_and_stays_silent() {
        let port = server(None).await;
        let ping = greeting("redis-ping").unwrap();
        assert!(!answers("127.0.0.1", port, ping, Duration::from_millis(200)).await);
    }

    #[tokio::test]
    async fn answers_is_false_for_a_server_that_closes_without_a_byte() {
        let port = server(Some(b"")).await;
        let ping = greeting("redis-ping").unwrap();
        assert!(!answers("127.0.0.1", port, ping, Duration::from_secs(5)).await);
    }

    #[test]
    fn a_greeting_is_one_of_a_fixed_list() {
        assert_eq!(greeting("redis-ping"), Some(&b"PING\r\n"[..]));
        assert_eq!(greeting("FLUSHALL"), None);
        assert_eq!(greeting(""), None);
    }

    #[tokio::test]
    async fn reachable_is_true_for_a_live_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(reachable("127.0.0.1", addr.port()).await.unwrap());
    }

    #[tokio::test]
    async fn reachable_is_false_for_a_closed_port() {
        // Bind then drop to obtain a free port. Under a fully parallel test run a
        // sibling can transiently re-bind that just-freed ephemeral port, so retry
        // with fresh ports and only fail if every attempt appears reachable.
        let mut last = true;
        for _ in 0..8 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            last = reachable("127.0.0.1", port).await.unwrap();
            if !last {
                break;
            }
        }
        assert!(!last, "a freshly-freed port kept reporting reachable");
    }

    #[tokio::test]
    async fn measured_latency_returns_a_finite_value() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let ms = measured_latency("127.0.0.1", addr.port()).await.unwrap();
        assert!(ms.is_finite() && ms >= 0.0);
    }
}
