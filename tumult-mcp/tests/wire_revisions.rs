//! The two revisions of the MCP standard that clients speak: 2025-11-25,
//! with a handshake and sessions, and 2026-07-28, where each request says by
//! itself who sends it. The real process answers both, over both transports.

mod support;

use std::time::Duration;

use serde_json::{json, Value};

use support::{daemon::Daemon, is_error, stateless, text, HttpServer, Reply, Setup, STATELESS};

/// No limit on the number of requests, for a test that sends many.
const NO_RATE_LIMIT: (&str, &str) = ("TUMULT_MCP_RATE_LIMIT_RPS", "0");

/// How long a test waits for an answer before it says there is none.
const ANSWER: Duration = Duration::from_secs(10);

/// Longer than the answer of two seconds takes.
const SLOW: Duration = Duration::from_secs(5);

/// What a client of any revision does: list the tools, call one that reads,
/// and get a refusal for an argument the tool does not know.
fn use_the_server(mut ask: impl FnMut(&str, Value) -> Value) {
    let listed = ask("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().map(Vec::len);
    assert_eq!(tools, Some(56), "{listed}");

    let who = ask(
        "tools/call",
        json!({ "name": "tumult_whoami", "arguments": {} }),
    );
    assert_eq!(
        who["result"]["structuredContent"],
        json!({ "role": "operator", "authenticated": false }),
        "{who}"
    );

    let refused = ask(
        "tools/call",
        json!({ "name": "tumult_whoami", "arguments": { "no_such_argument": 1 } }),
    );
    assert!(is_error(&refused["result"]), "{refused}");
    assert!(
        text(&refused["result"]).contains("`no_such_argument`"),
        "{refused}"
    );
}

/// The one answer of a reply to [`HttpServer::ask`].
fn answer(reply: &Reply) -> Value {
    reply
        .message(&json!(1))
        .unwrap_or_else(|| panic!("no answer: {} {}", reply.status, reply.body))
}

/// Call `tumult_whoami` with `token` and give the role the server saw.
fn role_seen(http: &HttpServer, token: &str) -> Value {
    let call = json!({ "name": "tumult_whoami", "arguments": {} });
    answer(&http.ask(Some(token), &[], "tools/call", &call))["result"]["structuredContent"]["role"]
        .clone()
}

#[test]
fn a_client_of_2025_11_25_uses_the_server_over_stdio() {
    let setup = Setup::new();
    let mut stdio = setup.bare_server(&[]);
    let opened = stdio.initialize("2025-11-25");
    assert_eq!(opened["result"]["protocolVersion"], "2025-11-25");
    use_the_server(|method, params| stdio.request(method, params));
}

#[test]
fn a_client_of_2025_11_25_uses_the_server_over_http() {
    let setup = Setup::new();
    let http = setup.http_server(&[]);
    let session = http.session(None);
    assert!(!session.id.is_empty());
    use_the_server(|method, params| session.request(method, &params));
}

#[test]
fn a_client_of_2026_07_28_uses_the_server_over_stdio_without_a_handshake() {
    let setup = Setup::new();
    let mut stdio = setup.bare_server(&[]);
    use_the_server(|method, params| {
        let answer = stdio
            .request_within(method, stateless(&params), ANSWER)
            .unwrap_or_else(|| panic!("no answer to {method}"));
        assert_eq!(answer["result"]["resultType"], "complete", "{answer}");
        answer
    });
}

#[test]
fn a_client_of_2026_07_28_uses_the_server_over_http_without_a_session() {
    let setup = Setup::new();
    let http = setup.http_server(&[]);
    use_the_server(|method, params| {
        let reply = http.ask(None, &[], method, &params);
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.header("mcp-session-id"), None);
        let answer = answer(&reply);
        assert_eq!(answer["result"]["resultType"], "complete", "{answer}");
        answer
    });
}

#[test]
fn discover_names_the_server_and_the_revisions_it_takes() {
    let setup = Setup::new();
    let mut stdio = setup.bare_server(&[]);
    let http = setup.http_server(&[]);
    for answer in [
        stdio
            .request_within("server/discover", stateless(&json!({})), ANSWER)
            .expect("an answer over stdio"),
        answer(&http.ask(None, &[], "server/discover", &json!({}))),
    ] {
        let found = &answer["result"];
        let revisions = found["supportedVersions"].as_array().expect("revisions");
        for revision in ["2025-11-25", STATELESS] {
            assert!(revisions.contains(&json!(revision)), "{answer}");
        }
        assert_eq!(
            found["capabilities"],
            json!({ "prompts": {}, "resources": {}, "tools": {} })
        );
        let server = &found["_meta"]["io.modelcontextprotocol/serverInfo"];
        assert_eq!(server["name"], "tumult-mcp", "{answer}");
        assert_eq!(server["version"], env!("CARGO_PKG_VERSION"), "{answer}");
    }
}

/// A client that tries the newest revision first sends `server/discover`
/// and waits. Without an answer it hangs until its own time limit.
/// The server lists the same tools until it is started again. Files of the
/// workspace change at any time. What a caller may see depends on its token,
/// so no cache may give one caller the result of another.
#[test]
fn a_result_of_2026_07_28_says_how_long_its_caller_may_keep_it() {
    let setup = Setup::new();
    support::write_process_experiment(&setup.workspace, "kept.toon", "true", &[]);
    let http = setup.http_server(&[]);
    let session = http.session(None);
    let listed = answer(&http.ask(None, &[], "resources/list", &json!({})));
    let file = json!({ "uri": listed["result"]["resources"][0]["uri"] });

    for (method, params, kept_ms) in [
        ("server/discover", json!({}), 300_000),
        ("tools/list", json!({}), 300_000),
        ("resources/list", json!({}), 0),
        ("resources/read", file, 0),
    ] {
        let result = &answer(&http.ask(None, &[], method, &params))["result"];
        assert_eq!(result["ttlMs"], kept_ms, "{method}: {result}");
        assert_eq!(result["cacheScope"], "private", "{method}: {result}");

        // A client of the older revision gets a result without the hints.
        if method != "server/discover" {
            let result = &session.request(method, &params)["result"];
            assert!(result.is_object(), "{method}");
            for hint in ["ttlMs", "cacheScope", "resultType"] {
                assert!(result.get(hint).is_none(), "{method}: {result}");
            }
        }
    }
}

#[test]
fn each_request_before_the_handshake_gets_an_answer_and_the_handshake_still_works() {
    let setup = Setup::new();
    let mut stdio = setup.bare_server(&[]);
    for (method, params) in [
        ("server/discover", json!({})),
        ("tools/list", json!({})),
        ("no/such/method", json!({})),
        ("ping", json!({})),
    ] {
        let answer = stdio.request_within(method, params, ANSWER);
        assert!(answer.is_some(), "no answer to {method}");
    }
    stdio.initialize("2025-11-25");
    use_the_server(|method, params| stdio.request(method, params));
}

#[test]
fn a_handshake_for_a_revision_the_server_does_not_know_is_answered_with_one_it_does() {
    let setup = Setup::new();
    let mut stdio = setup.bare_server(&[]);
    let params = support::initialize_params("2099-01-01");
    let answer = stdio
        .request_within("initialize", params, ANSWER)
        .expect("an answer");
    assert_eq!(
        answer["result"]["protocolVersion"], "2025-11-25",
        "{answer}"
    );
}

/// The role belongs to the request. A session may be shared, by a proxy or
/// by a client that changes its token, and no caller gets the role of
/// another one.
#[test]
fn callers_that_share_a_session_each_keep_the_role_of_their_own_token() {
    let next = std::sync::atomic::AtomicU64::new(1);
    let wrong =
        roles_of_another_caller(|| json!(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    assert_eq!(
        wrong, 0,
        "{wrong} of 1000 calls had the role of another caller"
    );
}

#[test]
fn callers_that_share_a_session_and_a_request_id_each_get_their_own_answer() {
    let wrong = roles_of_another_caller(|| json!(7));
    assert_eq!(
        wrong, 0,
        "{wrong} of 1000 calls got the answer of another caller, or none"
    );
}

/// A daemon that names the user of each token by its role, and takes two
/// seconds to say where a run stands. It leaves the file `asked` once it is
/// asked for one.
fn slow_daemon(asked: std::path::PathBuf) -> (tokio::runtime::Runtime, String) {
    use axum::{http::HeaderMap, routing::get, Json, Router};
    async fn who(headers: HeaderMap) -> Json<Value> {
        let token = headers["authorization"].to_str().unwrap();
        let role = token.trim_start_matches("Bearer kro_").to_string();
        Json(json!({ "user_id": role, "username": role, "role": role, "environments": [] }))
    }
    let run = move || {
        std::fs::write(&asked, "").expect("leave a mark");
        async {
            // sleep: the answer that takes long is what the test is about
            tokio::time::sleep(Duration::from_secs(2)).await;
            Json(json!({ "run": { "id": "r-1", "state": "running" } }))
        }
    };
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let url = runtime.block_on(async {
        let app = Router::new()
            .route("/api/mcp/principal", get(who))
            .route("/api/runs/{id}", get(run));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        url
    });
    (runtime, url)
}

#[test]
fn a_caller_gets_no_answer_of_another_by_resuming_its_stream() {
    let setup = Setup::new();
    let started = setup.workspace.join("started");
    let (_runtime, url) = slow_daemon(started.clone());
    let http = setup.http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &url)]);
    let (operator, viewer) = ("kro_operator", "kro_viewer");
    let session = http.session(Some(viewer));

    let (ran, read) = std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            let run = json!({ "run_id": "r-1" });
            session.call_as(Some(operator), "tumult_run_status", &run)
        });
        while !started.exists() {
            assert!(!run.is_finished(), "the call ended before it was asked");
            // sleep: interval of the poll, bounded by the end of the call
            std::thread::sleep(Duration::from_millis(10));
        }
        let streams = [0, 1, 2, 3].map(|stream| {
            let session = &session;
            let last_event = format!("0/{stream}");
            scope.spawn(move || session.resume_as(Some(viewer), &last_event, SLOW))
        });
        let read = streams.map(|stream| stream.join().expect("a stream"));
        (run.join().expect("the call answers"), read.concat())
    });
    assert!(!is_error(&ran), "{ran}");
    assert!(!read.contains("jsonrpc"), "{read}");
}

/// Two viewers and two operators call `tumult_whoami` on one session at the
/// same time, 250 times each, with the request ids of `id`. How many answers
/// did not name the role of the caller.
fn roles_of_another_caller(id: impl Fn() -> Value + Sync) -> usize {
    let setup = Setup::new();
    let daemon = Daemon::start(&setup.home.join("daemon"));
    let http = setup.http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &daemon.url)]);
    let session = http.session(Some(&daemon.viewer));
    let of = |role| match role {
        "viewer" => &daemon.viewer,
        _ => &daemon.operator,
    };

    std::thread::scope(|scope| {
        let callers = ["viewer", "operator", "viewer", "operator"].map(|role| {
            let (session, id, token) = (&session, &id, of(role));
            scope.spawn(move || {
                (0..250)
                    .filter(|_| {
                        let id = id();
                        let call = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                            "params": { "name": "tumult_whoami", "arguments": {} } });
                        let who = session.post_as(Some(token), &call).message(&id);
                        who.is_none_or(|who| who["result"]["structuredContent"]["role"] != role)
                    })
                    .count()
            })
        });
        callers
            .map(|caller| caller.join().expect("a caller"))
            .iter()
            .sum()
    })
}

#[test]
fn each_request_of_2026_07_28_has_the_role_of_its_own_token() {
    let setup = Setup::new();
    let daemon = Daemon::start(&setup.home.join("daemon"));
    let http = setup.http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &daemon.url)]);
    std::thread::scope(|scope| {
        for (role, token) in [("viewer", &daemon.viewer), ("operator", &daemon.operator)] {
            let http = &http;
            scope.spawn(move || {
                for _ in 0..50 {
                    assert_eq!(role_seen(http, token), role);
                }
            });
        }
    });
}
