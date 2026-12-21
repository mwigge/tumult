//! The bound of the questions to the daemon, per source and in all. A
//! source that sends tokens that name no one is held back, and a user who
//! calls from another source still gets through. Each test runs a stand-in
//! for the daemon on loopback, and callers from several loopback addresses.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::response::IntoResponse;
use tokio::io::AsyncWriteExt;
use tumult_test_utils::EnvGuard;

use super::identity::{stand_in_slow, StandIn};
use super::{post_mcp, read_reply, start, Reply, Tokens, INITIALIZE};

/// A token of the form of the daemon, from `label` and `n`.
fn token(label: &str, n: usize) -> String {
    format!("kro_{label}{n:060}")
}

/// The answer of the stand-in: a token that starts with `kro_good` names
/// its own user, every other token names no one.
fn good_or_no_one(token: Option<String>) -> axum::response::Response {
    let Some(good) = token.filter(|t| t.starts_with("kro_good")) else {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    };
    axum::Json(serde_json::json!({
        "user_id": format!("u-{good}"), "username": good, "role": "viewer", "environments": []
    }))
    .into_response()
}

async fn daemon(delay: Duration) -> StandIn {
    stand_in_slow(delay, good_or_no_one).await
}

/// The `initialize` of `token`, sent from the loopback address `source`.
async fn ask_from(source: Ipv4Addr, port: u16, token: &str) -> Reply {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind(SocketAddr::from((source, 0))).unwrap();
    let mut stream = socket
        .connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .unwrap();
    let bearer = format!("Bearer {token}");
    let request = post_mcp(port, &[("Authorization", &bearer)], INITIALIZE);
    stream.write_all(request.as_bytes()).await.unwrap();
    read_reply(&mut stream, Some("\r\n\r\n")).await
}

const FLOOD: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);
const USER: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 3);

/// 64 connections from [`FLOOD`] send tokens that name no one, each a new
/// token, until `stop`. Gives the count of answers by status.
fn flood(port: u16, stop: Arc<AtomicBool>) -> tokio::task::JoinHandle<Vec<u16>> {
    tokio::spawn(async move {
        let sent = Arc::new(AtomicUsize::new(0));
        let senders: Vec<_> = (0..64)
            .map(|_| {
                let (stop, sent) = (Arc::clone(&stop), Arc::clone(&sent));
                tokio::spawn(async move {
                    let mut statuses = Vec::new();
                    while !stop.load(Ordering::SeqCst) {
                        let n = sent.fetch_add(1, Ordering::SeqCst);
                        statuses.push(ask_from(FLOOD, port, &token("bad", n)).await.status);
                        // sleep: a pace that keeps the ports of one source free
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    statuses
                })
            })
            .collect();
        let mut statuses = Vec::new();
        for sender in senders {
            statuses.extend(sender.await.unwrap());
        }
        statuses
    })
}

// The measured numbers go to the output of the test, for the record.
#[allow(clippy::print_stderr)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flood_of_tokens_that_name_no_one_from_one_source_lets_a_user_of_another_through() {
    let mut env = EnvGuard::lock();
    for delay in [Duration::ZERO, Duration::from_secs(2)] {
        let daemon = daemon(delay).await;
        let server = start(
            &mut env,
            "127.0.0.1",
            Tokens::Daemon(daemon.url.clone()),
            None,
        )
        .await;
        let stop = Arc::new(AtomicBool::new(false));
        let flooding = flood(server.port, Arc::clone(&stop));
        // sleep: the flood is under way before the user calls
        tokio::time::sleep(Duration::from_millis(300)).await;

        let mut through = 0;
        for n in 0..20 {
            let reply = ask_from(USER, server.port, &token("good", n)).await;
            if reply.status == 200 {
                through += 1;
            }
        }
        stop.store(true, Ordering::SeqCst);
        let flooded = flooding.await.unwrap();

        let held = flooded.iter().filter(|status| **status == 429).count();
        eprintln!(
            "measured: a daemon of {delay:?}: the user got {through} of 20 through; the flood \
             sent {} ({held} got 429); the daemon was asked {} times",
            flooded.len(),
            daemon.asked()
        );
        assert_eq!(
            through,
            20,
            "a daemon of {delay:?}: the user got {through} of 20 through; the flood sent {} \
             ({held} got 429), the daemon was asked {} times",
            flooded.len(),
            daemon.asked()
        );
        assert!(held > 0, "the flood is held back");
        // The user's 20, and per 30 s at most 20 failed tokens of the
        // flood and 2 open; the slow run spans two such windows.
        assert!(
            daemon.asked() <= 20 + 2 * (20 + 2),
            "a daemon of {delay:?}: the flood costs at most its bound of daemon questions: {}",
            daemon.asked()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forty_good_tokens_in_flight_at_once_from_many_sources_all_get_through() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::from_millis(300)).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let asks: Vec<_> = (0..40)
        .map(|n| {
            let port = server.port;
            let source = Ipv4Addr::new(127, 0, 1, u8::try_from(10 + n / 2).unwrap());
            tokio::spawn(async move { ask_from(source, port, &token("good", n)).await.status })
        })
        .collect();
    let mut statuses = Vec::new();
    for ask in asks {
        statuses.push(ask.await.unwrap());
    }

    assert_eq!(statuses, [200; 40]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_over_its_bound_of_failed_tokens_gets_429_without_a_daemon_question() {
    let mut env = EnvGuard::lock();
    env.set("TUMULT_MCP_BAD_TOKENS_PER_SOURCE", "3");
    let daemon = daemon(Duration::ZERO).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let mut statuses = Vec::new();
    for n in 0..3 {
        statuses.push(ask_from(FLOOD, server.port, &token("bad", n)).await.status);
    }
    let asked = daemon.asked();
    let over = ask_from(FLOOD, server.port, &token("bad", 3)).await;
    let good_there = ask_from(FLOOD, server.port, &token("good", 0)).await;
    let good_elsewhere = ask_from(USER, server.port, &token("good", 1)).await;

    assert_eq!(statuses, [401; 3]);
    assert_eq!(over.status, 429, "{}", over.body);
    assert!(over.header("retry-after").is_some(), "{}", over.head);
    assert_eq!(good_there.status, 429, "{}", good_there.body);
    assert_eq!(good_elsewhere.status, 200, "{}", good_elsewhere.body);
    assert_eq!(
        daemon.asked(),
        asked + 1,
        "only the good token of the other source"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_with_two_questions_open_gets_429_for_a_third() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::from_millis(800)).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let asks: Vec<_> = (0..3)
        .map(|n| {
            let port = server.port;
            tokio::spawn(async move { ask_from(FLOOD, port, &token("good", n)).await })
        })
        .collect();
    let mut replies = Vec::new();
    for ask in asks {
        replies.push(ask.await.unwrap());
    }

    let statuses: Vec<_> = replies.iter().map(|reply| reply.status).collect();
    assert_eq!(
        statuses.iter().filter(|s| **s == 200).count(),
        2,
        "{statuses:?}"
    );
    let over: Vec<_> = replies.iter().filter(|reply| reply.status == 429).collect();
    assert_eq!(over.len(), 1, "{statuses:?}");
    assert!(over[0].header("retry-after").is_some());
    assert_eq!(daemon.asked(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_waits_too_long_for_a_question_to_the_daemon_gets_503() {
    let mut env = EnvGuard::lock();
    env.set("TUMULT_MCP_LOOKUPS_AT_ONCE", "1");
    let daemon = daemon(Duration::from_secs(3)).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;

    let port = server.port;
    let first = tokio::spawn(async move { ask_from(FLOOD, port, &token("good", 0)).await });
    // sleep: the first question holds the one slot
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = std::time::Instant::now();
    let second = ask_from(USER, port, &token("good", 1)).await;
    let waited = started.elapsed();

    assert_eq!(second.status, 503, "{}", second.body);
    assert!(second.header("retry-after").is_some(), "{}", second.head);
    assert!(
        waited >= Duration::from_millis(1900) && waited < Duration::from_secs(3),
        "{waited:?}"
    );
    assert_eq!(first.await.unwrap().status, 200);
}
