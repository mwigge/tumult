//! A stand-in for a tool of another vendor, such as `SigNoz`, for tests of
//! what connects to it. A test teaches it the answers of the tool, good and
//! bad. It is our own server: nothing of a vendor is in it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::http_stub::{HttpStub, Reply};

mod dynatrace;

/// The replies to each method and path, in turn. The last one stays.
type Taught = HashMap<(String, String), VecDeque<Reply>>;

/// A running stand-in. It stops when dropped.
pub struct StandIn {
    stub: HttpStub,
    taught: Arc<Mutex<Taught>>,
}

impl StandIn {
    /// A tool that answers a request only when its header `header` is
    /// `value`: any other gets a 401. A path that nobody taught gets a 404.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn signed_in_by(header: &str, value: &str) -> Self {
        let (header, value) = (header.to_string(), value.to_string());
        Self::that_lets_in(move |request| header_of(request, &header) == Some(value.as_str()))
    }

    /// A collector that takes OTLP over HTTP from anyone, as the one of
    /// `SigNoz` on your own machines does.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn collector() -> Self {
        let collector = Self::that_lets_in(|_| true);
        let kept = Reply::json(200, r#"{"partialSuccess":{}}"#);
        collector.teach("POST", "/v1/traces", [kept]);
        collector
    }

    fn that_lets_in(may_ask: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        let taught = Arc::new(Mutex::new(Taught::new()));
        let known = Arc::clone(&taught);
        let stub = HttpStub::start_on_requests(move |request| {
            if !may_ask(request) {
                return Reply::json(401, UNAUTHENTICATED);
            }
            next_reply(&known, request)
        });
        Self { stub, taught }
    }

    /// Answer `method` on `path`, whatever its query, with each of `replies`
    /// in turn, and then always with the last one. It replaces what the path
    /// answered before.
    ///
    /// # Panics
    ///
    /// Panics when a thread of the server panicked.
    pub fn teach(&self, method: &str, path: &str, replies: impl IntoIterator<Item = Reply>) {
        self.taught.lock().expect("what is taught").insert(
            (method.to_string(), path.to_string()),
            replies.into_iter().collect(),
        );
    }

    /// The URL of `path` on this server.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        self.stub.url(path)
    }

    /// The port of the server.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.stub.port()
    }

    /// Every request the server got so far, each as its head and body.
    #[must_use]
    pub fn requests(&self) -> Vec<String> {
        self.stub.requests()
    }

    /// A stand-in for `SigNoz` v0.157.2 that takes the key `key` and lets its
    /// user read everything. Its answers have the form that a running
    /// `SigNoz` gave, with values of our own.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn signoz(key: &str) -> Self {
        let signoz = Self::signed_in_by("signoz-api-key", key);
        for (method, path, body) in SIGNOZ_ANSWERS {
            signoz.teach(method, path, [Reply::json(200, body)]);
        }
        signoz
    }
}

/// The refusal of a key.
const UNAUTHENTICATED: &str = r#"{"status":"error","error":{"type":"unauthenticated",
    "code":"unauthenticated","message":"unauthenticated","errors":[],"suggestions":[]}}"#;

/// The good answers of a `SigNoz`: method, path and body.
const SIGNOZ_ANSWERS: [(&str, &str, &str); 5] = [
    (
        "GET",
        "/api/v1/service_accounts/me",
        r#"{"status":"success","data":{"id":"sa-1","name":"tumult-reader","email":"reader@example.com",
            "status":"active","orgId":"org-1","serviceAccountRoles":[{"id":"r-1","roleId":"role-1",
            "serviceAccountId":"sa-1","role":{"id":"role-1","name":"signoz-viewer"}}]}}"#,
    ),
    ("GET", "/api/v1/alerts", r#"{"status":"success","data":[]}"#),
    (
        "POST",
        "/api/v2/services",
        r#"{"status":"success","data":[
            {"serviceName":"mail","p99":2000000.5,"avgDuration":1000000.25,"numCalls":60,
             "callRate":0.2,"numErrors":0,"errorRate":0,"num4XX":0,"fourXXRate":0,
             "dataWarning":{"topLevelOps":["overflow_operation","send"]}},
            {"serviceName":"shop","p99":134904709.2,"avgDuration":38743255.08,"numCalls":487,
             "callRate":1.5,"numErrors":3,"errorRate":25,"num4XX":0,"fourXXRate":0,
             "dataWarning":{"topLevelOps":["overflow_operation","GET /orders"]}}]}"#,
    ),
    (
        "POST",
        "/api/v1/dependency_graph",
        r#"[{"parent":"shop","child":"mail","callCount":60,"callRate":0.2,"errorRate":50,
             "p99":3000000.5,"p95":2000000,"p90":1000000,"p75":900000,"p50":800000},
            {"parent":"shop","child":"postgresql","callCount":487,"callRate":1.4,"errorRate":0,
             "p99":20808624.6,"p95":5548993.7,"p90":5258518,"p75":641823.5,"p50":504213}]"#,
    ),
    (
        "POST",
        "/api/v5/query_range",
        r#"{"status":"success","data":{"type":"time_series",
            "meta":{"rowsScanned":0,"bytesScanned":0,"durationMs":0,"stepIntervals":{"A":300}},
            "data":{"results":[{"queryName":"A","aggregations":null}]}}}"#,
    ),
];

/// The value of the header `name` in the head of `request`.
fn header_of<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    request
        .lines()
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}

/// The next reply that is taught for `request`.
fn next_reply(taught: &Mutex<Taught>, request: &str) -> Reply {
    let mut line = request.split_whitespace();
    let method = line.next().unwrap_or_default().to_string();
    let path = line.next().unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default().to_string();
    next_reply_to(taught, &(method, path))
}

/// The next reply that is taught for `key`: a method and a path.
fn next_reply_to(taught: &Mutex<Taught>, key: &(String, String)) -> Reply {
    let mut taught = taught.lock().expect("what is taught");
    let nothing = || Reply::json(404, r#"{"status":"error","error":"no such page"}"#);
    let Some(replies) = taught.get_mut(key) else {
        return nothing();
    };
    let last = replies.len() <= 1;
    let reply = if last {
        replies.front().cloned()
    } else {
        replies.pop_front()
    };
    reply.unwrap_or_else(nothing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    /// The status line and the body that `server` answers.
    fn ask(server: &StandIn, line: &str, key: &str) -> String {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        write!(stream, "{line} HTTP/1.1\r\nX-Key: {key}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn a_stand_in_gives_what_it_was_taught_in_turn_and_only_to_the_right_key() {
        let server = StandIn::signed_in_by("x-key", "right");
        let replies = [Reply::json(503, "{}"), Reply::json(200, "[1]")];
        server.teach("GET", "/alerts", replies);

        let mut answers = Vec::new();
        for (line, key) in [
            ("GET /alerts", "wrong"),
            ("GET /alerts?limit=1", "right"),
            ("GET /alerts", "right"),
            ("GET /alerts", "right"),
            ("POST /alerts", "right"),
        ] {
            let answer = ask(&server, line, key);
            answers.push(answer.split(' ').nth(1).unwrap().to_string());
        }

        assert_eq!(answers, ["401", "503", "200", "200", "404"]);
        assert!(server.url("/alerts").ends_with("/alerts"));
    }
}
