//! The bound of the questions to the daemon, per source and in all. A
//! source that sends tokens that name no one is held back, and a user who
//! calls from another source still gets through. Each test runs a stand-in
//! for the daemon on loopback, and callers from several loopback addresses.

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::response::IntoResponse;
use tokio::io::AsyncWriteExt;
use tumult_test_utils::EnvGuard;

use super::{post_mcp, read_reply, start, Reply, Tokens, INITIALIZE};

/// A token of the form of the daemon, from `label` and `n`.
fn token(label: &str, n: usize) -> String {
    format!("kro_{label}{n:060}")
}

/// A token of the user `name`: each `n` is another token of that user.
fn user_token(name: &str, n: usize) -> String {
    format!("kro_user{name}x{n:050}")
}

/// Whom the stand-in counts a question for: the user of a token made by
/// [`user_token`], all tokens that name no one together, or else the
/// token itself.
fn group(token: &str) -> String {
    if let Some(name) = user_of(token) {
        return format!("user {name}");
    }
    if token.starts_with("kro_bad") {
        return "bad".to_string();
    }
    token.to_string()
}

/// The user of a token made by [`user_token`].
fn user_of(token: &str) -> Option<&str> {
    token.strip_prefix("kro_user")?.split('x').next()
}

/// The answer of the stand-in: a token that starts with `kro_good` names
/// its own user, a token of [`user_token`] names that user, every other
/// token names no one.
fn good_or_no_one(token: Option<String>) -> axum::response::Response {
    let Some(token) = token else {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    };
    let user = match user_of(&token) {
        Some(name) => name.to_string(),
        None if token.starts_with("kro_good") => token.clone(),
        None => return axum::http::StatusCode::UNAUTHORIZED.into_response(),
    };
    axum::Json(serde_json::json!({
        "user_id": format!("u-{user}"), "username": user, "role": "viewer", "environments": []
    }))
    .into_response()
}

/// A stand-in for the daemon. It counts the questions, and for each token
/// the most questions it had open at once; a revoked token names no one.
struct Daemon {
    url: String,
    asked: Arc<AtomicUsize>,
    revoked: Arc<Mutex<HashSet<String>>>,
    /// The tokens that name the user of another token now.
    moved: Arc<Mutex<HashMap<String, String>>>,
    open: Arc<Mutex<HashMap<String, Questions>>>,
}

impl Daemon {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn revoke(&self, token: &str) {
        self.revoked.lock().unwrap().insert(token.to_string());
    }

    /// From now on `token` names the user of `other`.
    fn move_to(&self, token: &str, other: &str) {
        let (token, other) = (token.to_string(), other.to_string());
        self.moved.lock().unwrap().insert(token, other);
    }

    /// The most questions of the group of `token` open at once.
    fn most_open(&self, token: &str) -> usize {
        self.open
            .lock()
            .unwrap()
            .get(&group(token))
            .map_or(0, |(_, _, most)| *most)
    }

    /// The questions asked for the group of `token`.
    fn asked_for(&self, token: &str) -> usize {
        self.open
            .lock()
            .unwrap()
            .get(&group(token))
            .map_or(0, |(asked, _, _)| *asked)
    }
}

/// For one group of [`group`]: the questions asked, open now and the most
/// at once.
type Questions = (usize, usize, usize);

/// A stand-in that takes `delay` to answer each question.
async fn daemon(delay: Duration) -> Daemon {
    let asked = Arc::new(AtomicUsize::new(0));
    let revoked = Arc::new(Mutex::new(HashSet::new()));
    let open = Arc::new(Mutex::new(HashMap::<String, Questions>::new()));
    let moved = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let names = Arc::clone(&moved);
    let (counted, gone, held) = (Arc::clone(&asked), Arc::clone(&revoked), Arc::clone(&open));
    let principal = move |headers: axum::http::HeaderMap| {
        let (counted, gone, held) = (Arc::clone(&counted), Arc::clone(&gone), Arc::clone(&held));
        let names = Arc::clone(&names);
        async move {
            counted.fetch_add(1, Ordering::SeqCst);
            let token = headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer "))
                .unwrap_or_default()
                .to_string();
            {
                let mut held = held.lock().unwrap();
                let (asked, now, most) = held.entry(group(&token)).or_default();
                *asked += 1;
                *now += 1;
                *most = (*most).max(*now);
            }
            tokio::time::sleep(delay).await;
            held.lock().unwrap().entry(group(&token)).or_default().1 -= 1;
            if gone.lock().unwrap().contains(&token) {
                return axum::http::StatusCode::UNAUTHORIZED.into_response();
            }
            let other = names.lock().unwrap().get(&token).cloned();
            good_or_no_one(Some(other.unwrap_or(token)))
        }
    };
    let router = axum::Router::new().route("/api/mcp/principal", axum::routing::get(principal));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("the stand-in serves");
    });
    Daemon {
        url: format!("http://{addr}"),
        asked,
        revoked,
        moved,
        open,
    }
}

/// The `initialize` of `token`, sent from the loopback address `source`.
async fn ask_from(source: Ipv4Addr, port: u16, token: &str) -> Reply {
    let bearer = format!("Bearer {token}");
    send_from(
        source,
        port,
        &post_mcp(port, &[("Authorization", &bearer)], INITIALIZE),
    )
    .await
}

/// A GET of the endpoint with `token`, as a client that listens, sent from
/// the loopback address `source`.
async fn get_from(source: Ipv4Addr, port: u16, token: &str) -> Reply {
    let request = format!(
        "GET /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\
         Authorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    send_from(source, port, &request).await
}

/// Send `request` from the loopback address `source`, and read the head of
/// the answer.
async fn send_from(source: Ipv4Addr, port: u16, request: &str) -> Reply {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind(SocketAddr::from((source, 0))).unwrap();
    let mut stream = socket
        .connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    read_reply(&mut stream, Some("\r\n\r\n")).await
}

const FLOOD: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);
const USER: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 3);

/// 64 connections from [`FLOOD`] send tokens that name no one, each a new
/// token, until `stop`. Gives the statuses of the answers.
fn flood(port: u16, stop: Arc<AtomicBool>) -> tokio::task::JoinHandle<Vec<u16>> {
    flood_from(vec![FLOOD; 64], port, stop, None)
}

/// One connection from each of `sources` sends requests until `stop`:
/// with `same`, that token each time, else a new token that names no one
/// each time. Gives the statuses of the answers.
fn flood_from(
    sources: Vec<Ipv4Addr>,
    port: u16,
    stop: Arc<AtomicBool>,
    same: Option<String>,
) -> tokio::task::JoinHandle<Vec<u16>> {
    tokio::spawn(async move {
        let sent = Arc::new(AtomicUsize::new(0));
        let senders: Vec<_> = sources
            .into_iter()
            .map(|source| {
                let (stop, sent, same) = (Arc::clone(&stop), Arc::clone(&sent), same.clone());
                tokio::spawn(async move {
                    let mut statuses = Vec::new();
                    while !stop.load(Ordering::SeqCst) {
                        let n = sent.fetch_add(1, Ordering::SeqCst);
                        let sent_token = same.clone().unwrap_or_else(|| token("bad", n));
                        statuses.push(ask_from(source, port, &sent_token).await.status);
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

    let known = token("good", 9);
    let first = ask_from(FLOOD, server.port, &known).await.status;
    let mut statuses = Vec::new();
    for n in 0..3 {
        statuses.push(ask_from(FLOOD, server.port, &token("bad", n)).await.status);
    }
    let asked = daemon.asked();
    let over = ask_from(FLOOD, server.port, &token("bad", 3)).await;
    let good_there = ask_from(FLOOD, server.port, &token("good", 0)).await;
    let good_elsewhere = ask_from(USER, server.port, &token("good", 1)).await;
    let known_there = ask_from(FLOOD, server.port, &known).await;

    assert_eq!(first, 200);
    assert_eq!(statuses, [401; 3]);
    assert_eq!(
        known_there.status, 200,
        "a token already in passes: {}",
        known_there.body
    );
    assert_eq!(over.status, 429, "{}", over.body);
    assert!(over.header("retry-after").is_some(), "{}", over.head);
    assert_eq!(good_there.status, 429, "{}", good_there.body);
    assert_eq!(good_elsewhere.status, 200, "{}", good_elsewhere.body);
    assert_eq!(
        daemon.asked(),
        asked + 2,
        "the good token of the other source, and the known token: each asked"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_third_new_token_of_a_source_waits_and_gets_429_after_two_seconds() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::from_secs(3)).await;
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

/// The statuses of `count` requests with `token` from `source`, sent at
/// once.
async fn at_once(source: Ipv4Addr, port: u16, token: &str, count: usize) -> Vec<u16> {
    let asks: Vec<_> = (0..count)
        .map(|_| {
            let token = token.to_string();
            tokio::spawn(async move { ask_from(source, port, &token).await.status })
        })
        .collect();
    let mut statuses = Vec::new();
    for ask in asks {
        statuses.push(ask.await.unwrap());
    }
    statuses
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eight_requests_at_once_with_one_good_token_from_one_address_all_get_through() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    let daemon = daemon(Duration::ZERO).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let user = token("good", 0);

    let first_use = at_once(USER, server.port, &user, 8).await;
    let known = at_once(USER, server.port, &user, 8).await;

    assert_eq!(first_use, [200; 8], "the first use: none gets 429");
    assert_eq!(known, [200; 8]);
    assert_eq!(daemon.asked(), 16, "each request asks the daemon");
}

// The measured numbers go to the output of the test, for the record.
#[allow(clippy::print_stderr)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_known_user_behind_the_address_of_a_flood_gets_through() {
    let mut env = EnvGuard::lock();
    for delay in [Duration::ZERO, Duration::from_millis(500)] {
        let daemon = daemon(delay).await;
        let server = start(
            &mut env,
            "127.0.0.1",
            Tokens::Daemon(daemon.url.clone()),
            None,
        )
        .await;
        let user = token("good", 0);
        assert_eq!(ask_from(FLOOD, server.port, &user).await.status, 200);
        let stop = Arc::new(AtomicBool::new(false));
        let flooding = flood(server.port, Arc::clone(&stop));
        // sleep: the flood is over its bound before the user calls again
        tokio::time::sleep(Duration::from_secs(1)).await;

        let mut statuses = Vec::new();
        for _ in 0..20 {
            statuses.push(ask_from(FLOOD, server.port, &user).await.status);
        }
        stop.store(true, Ordering::SeqCst);
        let flooded = flooding.await.unwrap();

        let held = flooded.iter().filter(|status| **status == 429).count();
        eprintln!(
            "measured: one address, a daemon of {delay:?}: the known user got {} of 20 \
             through; the flood sent {} ({held} got 429)",
            statuses.iter().filter(|s| **s == 200).count(),
            flooded.len()
        );
        assert_eq!(statuses, [200; 20], "a daemon of {delay:?}");
        assert!(held > 0, "the flood is held back");
    }
}

// The measured numbers go to the output of the test, for the record.
#[allow(clippy::print_stderr)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_user_behind_the_address_of_a_flood_gets_429_until_the_window_ends() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::ZERO).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let stop = Arc::new(AtomicBool::new(false));
    let flooding = flood(server.port, Arc::clone(&stop));
    // sleep: the flood is over its bound before the user calls
    tokio::time::sleep(Duration::from_secs(1)).await;
    let user = token("good", 0);

    let during = ask_from(FLOOD, server.port, &user).await;
    stop.store(true, Ordering::SeqCst);
    flooding.await.unwrap();
    let stopped = std::time::Instant::now();
    let mut after = ask_from(FLOOD, server.port, &user).await;
    while after.status == 429 && stopped.elapsed() < Duration::from_secs(35) {
        let wait: u64 = after.header("retry-after").unwrap().parse().unwrap();
        // sleep: the answer says how long to wait
        tokio::time::sleep(Duration::from_secs(wait)).await;
        after = ask_from(FLOOD, server.port, &user).await;
    }
    let waited = stopped.elapsed();

    eprintln!(
        "measured: a new user behind the flood got {} first, then {} after {waited:?}",
        during.status, after.status
    );
    assert_eq!(during.status, 429, "{}", during.body);
    assert!(during.header("retry-after").is_some(), "{}", during.head);
    assert_eq!(after.status, 200, "{}", after.body);
    assert!(waited <= Duration::from_secs(31), "{waited:?}");
}

// The measured numbers go to the output of the test, for the record.
#[allow(clippy::print_stderr)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_tokens_from_two_hundred_addresses_leave_a_known_user_through_from_the_first_second() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::from_millis(500)).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let user = token("good", 0);
    assert_eq!(ask_from(USER, server.port, &user).await.status, 200);
    let sources: Vec<_> = (1..=200).map(|n| Ipv4Addr::new(127, 0, 2, n)).collect();
    let stop = Arc::new(AtomicBool::new(false));
    let flooding = flood_from(sources, server.port, Arc::clone(&stop), None);

    let mut statuses = Vec::new();
    for _ in 0..20 {
        statuses.push(ask_from(USER, server.port, &user).await.status);
    }
    stop.store(true, Ordering::SeqCst);
    let flooded = flooding.await.unwrap();

    eprintln!(
        "measured: 200 addresses, a daemon of 500ms: the known user got {} of 20 through; the \
         flood sent {} ({} got 429, {} got 503)",
        statuses.iter().filter(|s| **s == 200).count(),
        flooded.len(),
        flooded.iter().filter(|s| **s == 429).count(),
        flooded.iter().filter(|s| **s == 503).count()
    );
    assert_eq!(statuses, [200; 20]);
    assert!(
        daemon.most_open(&token("bad", 0)) <= 16,
        "tokens not known hold at most half of the pool: {}",
        daemon.most_open(&token("bad", 0))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_known_token_the_daemon_then_refuses_is_refused_at_once() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::ZERO).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let user = token("good", 0);

    let before = ask_from(USER, server.port, &user).await.status;
    daemon.revoke(&user);
    let revoked = ask_from(USER, server.port, &user).await.status;
    let asked = daemon.asked();
    let again = ask_from(USER, server.port, &user).await.status;

    assert_eq!((before, revoked, again), (200, 401, 401));
    assert_eq!(
        daemon.asked(),
        asked,
        "the refused token is kept as one that names no one"
    );
}

// The measured numbers go to the output of the test, for the record.
#[allow(clippy::print_stderr)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_token_in_a_flood_has_eight_questions_open_at_most_and_others_are_served() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::from_millis(300)).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let busy = token("good", 0);
    let others: Vec<_> = (1..4).map(|n| token("good", n)).collect();
    for user in std::iter::once(&busy).chain(&others) {
        assert_eq!(ask_from(USER, server.port, user).await.status, 200);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let flooding = flood_from(
        vec![FLOOD; 64],
        server.port,
        Arc::clone(&stop),
        Some(busy.clone()),
    );
    // sleep: the flood is under way before the others call
    tokio::time::sleep(Duration::from_millis(500)).await;

    let mut statuses = Vec::new();
    for _ in 0..5 {
        for user in &others {
            statuses.push(ask_from(USER, server.port, user).await.status);
        }
    }
    stop.store(true, Ordering::SeqCst);
    let flooded = flooding.await.unwrap();

    eprintln!(
        "measured: one token on 64 connections: the others got {} of {} through; the token had \
         {} questions open at most; its flood sent {}",
        statuses.iter().filter(|s| **s == 200).count(),
        statuses.len(),
        daemon.most_open(&busy),
        flooded.len()
    );
    assert_eq!(statuses, [200; 15]);
    assert!(daemon.most_open(&busy) <= 8, "{}", daemon.most_open(&busy));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_known_token_the_daemon_refused_is_a_new_token_once_its_refusal_is_forgotten() {
    let mut env = EnvGuard::lock();
    env.set("TUMULT_MCP_BAD_TOKENS_PER_SOURCE", "1");
    let daemon = daemon(Duration::ZERO).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let user = token("good", 0);
    assert_eq!(ask_from(USER, server.port, &user).await.status, 200);
    daemon.revoke(&user);
    assert_eq!(ask_from(USER, server.port, &user).await.status, 401);
    // sleep: the refusal of the token is kept for 30 seconds; the bad
    // token below counts against the address for 30 seconds from then
    tokio::time::sleep(Duration::from_secs(29)).await;
    assert_eq!(
        ask_from(USER, server.port, &token("bad", 0)).await.status,
        401
    );
    // sleep: past the 30 seconds of the refusal of the token
    tokio::time::sleep(Duration::from_secs(2)).await;
    let asked = daemon.asked();

    let again = ask_from(USER, server.port, &user).await;

    assert_eq!(
        again.status, 429,
        "a new token under the bound of its address: {}",
        again.body
    );
    assert_eq!(daemon.asked(), asked, "no question to the daemon");
}

/// `connections` connections from `source`, each sending the tokens of
/// `tokens` in turn until `stop`, at a pace of ten a second: half of them
/// an `initialize`, half a GET. Gives the statuses of the answers.
fn flood_with(
    source: Ipv4Addr,
    port: u16,
    tokens: Vec<String>,
    connections: usize,
    stop: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<Vec<u16>> {
    tokio::spawn(async move {
        let tokens = Arc::new(tokens);
        let senders: Vec<_> = (0..connections)
            .map(|c| {
                let (stop, tokens) = (Arc::clone(&stop), Arc::clone(&tokens));
                tokio::spawn(async move {
                    let mut statuses = Vec::new();
                    let mut n = c;
                    while !stop.load(Ordering::SeqCst) {
                        let sent = &tokens[n % tokens.len()];
                        let reply = if c % 2 == 0 {
                            ask_from(source, port, sent).await
                        } else {
                            get_from(source, port, sent).await
                        };
                        statuses.push(reply.status);
                        n += 1;
                        // sleep: a pace of ten requests a second for each connection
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
async fn one_account_with_twenty_tokens_on_eight_connections_each_holds_back_no_other_account() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_MCP_CALLS_AT_ONCE");
    // Each request of the flood opens a session. The rate is under test here,
    // not the bound on sessions, which counts after the daemon is asked.
    env.set("TUMULT_MCP_SESSIONS_PER_USER", "1000");
    let daemon = daemon(Duration::from_millis(500)).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let tokens: Vec<_> = (0..20).map(|n| user_token("viewer", n)).collect();
    for token in &tokens {
        assert_eq!(ask_from(FLOOD, server.port, token).await.status, 200);
    }
    let others: Vec<_> = ["anna", "ben", "cleo"]
        .iter()
        .map(|name| user_token(name, 0))
        .collect();
    for other in &others {
        assert_eq!(ask_from(USER, server.port, other).await.status, 200);
    }
    let asked_before = daemon.asked_for(&tokens[0]);
    let stop = Arc::new(AtomicBool::new(false));
    let flooding = flood_with(FLOOD, server.port, tokens.clone(), 160, Arc::clone(&stop));
    // sleep: the flood is under way before the others call
    tokio::time::sleep(Duration::from_secs(1)).await;

    let calls: Vec<_> = others
        .iter()
        .map(|other| {
            let (other, port) = (other.clone(), server.port);
            tokio::spawn(async move {
                let mut timed = Vec::new();
                for _ in 0..20 {
                    let started = std::time::Instant::now();
                    let status = ask_from(USER, port, &other).await.status;
                    timed.push((status, started.elapsed()));
                }
                timed
            })
        })
        .collect();
    let mut timed = Vec::new();
    for call in calls {
        timed.extend(call.await.unwrap());
    }
    stop.store(true, Ordering::SeqCst);
    let flooded = flooding.await.unwrap();

    let slowest = timed.iter().map(|(_, took)| *took).max().unwrap();
    let through = flooded.iter().filter(|s| ![429, 503].contains(*s)).count();
    let asked = daemon.asked_for(&tokens[0]) - asked_before;
    eprintln!(
        "measured: one account, 20 tokens on 160 connections, a daemon of 500ms: the others got \
         {} of 60 through, the slowest in {slowest:?}; the account sent {} ({through} passed the \
         gate, {} got 429, {} got 503), had {} questions open at most, and was asked {asked} times",
        timed.iter().filter(|(s, _)| *s == 200).count(),
        flooded.len(),
        flooded.iter().filter(|s| **s == 429).count(),
        flooded.iter().filter(|s| **s == 503).count(),
        daemon.most_open(&tokens[0]),
    );
    assert!(timed.iter().all(|(status, _)| *status == 200), "{timed:?}");
    assert!(slowest < Duration::from_millis(1500), "{slowest:?}");
    assert!(
        daemon.most_open(&tokens[0]) <= 8,
        "{}",
        daemon.most_open(&tokens[0])
    );
    assert_eq!(
        asked, through,
        "a refused request of the account asks the daemon nothing"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_who_rotates_tokens_pushes_no_token_of_another_user_out_of_the_known_set() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::ZERO).await;
    let server = start(
        &mut env,
        "127.0.0.1",
        Tokens::Daemon(daemon.url.clone()),
        None,
    )
    .await;
    let honest = user_token("honest", 0);
    assert_eq!(ask_from(FLOOD, server.port, &honest).await.status, 200);

    let rotating: Vec<_> = (0..16_u8)
        .map(|c| {
            let port = server.port;
            let source = Ipv4Addr::new(127, 0, 3, 1 + c / 2);
            tokio::spawn(async move {
                let mut n = usize::from(c);
                while n < 4200 {
                    ask_from(source, port, &user_token("rot", n)).await;
                    n += 16;
                }
            })
        })
        .collect();
    for rotation in rotating {
        rotation.await.unwrap();
    }
    let mut bad = Vec::new();
    for n in 0..20 {
        bad.push(ask_from(FLOOD, server.port, &token("bad", n)).await.status);
    }
    let over = ask_from(FLOOD, server.port, &token("bad", 20)).await.status;

    let after = ask_from(FLOOD, server.port, &honest).await;

    assert_eq!(bad, [401; 20]);
    assert_eq!(over, 429, "the address is over its bound");
    assert_eq!(after.status, 200, "{}", after.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sixteen_questions_at_once_of_one_known_user_wait_for_their_places() {
    let mut env = EnvGuard::lock();
    let daemon = daemon(Duration::from_millis(500)).await;
    let url = daemon.url.clone();
    let server = start(&mut env, "127.0.0.1", Tokens::Daemon(url), None).await;
    let (user, port) = (user_token("anna", 0), server.port);
    assert_eq!(ask_from(USER, port, &user).await.status, 200);

    let calls: Vec<_> = (0..16)
        .map(|_| {
            let user = user.clone();
            tokio::spawn(async move { get_from(USER, port, &user).await.status })
        })
        .collect();
    let mut statuses = Vec::new();
    for call in calls {
        statuses.push(call.await.unwrap());
    }

    // 400 is the answer of the endpoint behind the gate: a GET names a
    // session.
    assert_eq!(statuses, [400; 16]);
    assert_eq!(daemon.most_open(&user), 8, "a quarter of the pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_known_token_that_names_another_user_now_takes_the_limits_of_that_user() {
    let mut env = EnvGuard::lock();
    env.set("TUMULT_MCP_CALLS_AT_ONCE", "1");
    let daemon = daemon(Duration::ZERO).await;
    let url = daemon.url.clone();
    let server = start(&mut env, "127.0.0.1", Tokens::Daemon(url), None).await;
    let port = server.port;
    let (moving, ben) = (user_token("anna", 0), user_token("ben", 0));
    assert_eq!(ask_from(USER, port, &moving).await.status, 200);
    daemon.move_to(&moving, &ben);
    // A request whose body has not all come holds the one place of ben.
    let bearer = format!("Bearer {ben}");
    let whole = post_mcp(port, &[("Authorization", &bearer)], INITIALIZE);
    let held = super::send(port, &whole[..whole.len() - 10]).await;
    // sleep: the server reads the head of the request before the next one
    tokio::time::sleep(Duration::from_millis(300)).await;

    let moved = ask_from(USER, port, &moving).await;
    let anna = ask_from(USER, port, &user_token("anna", 1)).await;

    assert_eq!(moved.status, 429, "the place of ben is taken");
    assert_eq!(anna.status, 200, "the place of anna came back");
    drop(held);
}
