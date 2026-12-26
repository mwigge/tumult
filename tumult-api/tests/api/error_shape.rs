//! Every error of the API is `{"error": "<reason>"}`: a path that no route
//! takes, a method that a path does not take, and a body, query or path
//! that the parser refuses. Each case runs through the real router on a
//! lake in a temp dir.

use crate::common::*;
use serde_json::Value;

/// One answer: its status, its `Content-Type` and its `Allow` header, and
/// its body as JSON (`Value::Null` with the text when it is not JSON).
struct Answer {
    status: u16,
    content_type: String,
    allow: String,
    body: Value,
    text: String,
}

impl Answer {
    /// The `error` of a JSON body. Fails the test on any other body.
    fn error(&self) -> &str {
        assert!(
            self.content_type.starts_with("application/json"),
            "{} {}: {}",
            self.status,
            self.content_type,
            self.text
        );
        self.body["error"]
            .as_str()
            .unwrap_or_else(|| panic!("no `error` in {}", self.text))
    }
}

/// A request with an optional `Content-Type` and body, and an optional
/// bearer token.
async fn send(
    base: &str,
    method: &str,
    path: &str,
    body: Option<(&str, Vec<u8>)>,
    token: Option<&str>,
) -> Answer {
    let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
    let mut request = reqwest::Client::new().request(method, format!("{base}{path}"));
    if let Some((content_type, bytes)) = body {
        if !content_type.is_empty() {
            request = request.header("content-type", content_type);
        }
        request = request.body(bytes);
    }
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let resp = request.send().await.unwrap();
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default()
    };
    let (status, content_type, allow) = (
        resp.status().as_u16(),
        header("content-type"),
        header("allow"),
    );
    let text = resp.text().await.unwrap();
    let body = serde_json::from_str(&text).unwrap_or(Value::Null);
    Answer {
        status,
        content_type,
        allow,
        body,
        text,
    }
}

/// Paths under `/api` that no route takes: the prefix, a trailing slash
/// after it and after a route, a name nobody uses, and more segments than
/// a route has.
const UNKNOWN: [&str; 6] = [
    "/api",
    "/api/",
    "/api/nope",
    "/api/overview/",
    "/api/runs/x/",
    "/api/runs/x/y/z",
];

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

#[tokio::test]
async fn a_path_under_api_that_no_route_takes_answers_404_in_the_json_shape() {
    let srv = spawn_server().await;
    for method in METHODS {
        for path in UNKNOWN {
            let answer = send(&srv.base, method, path, None, None).await;
            assert_eq!(answer.status, 404, "{method} {path}: {}", answer.text);
            let error = answer.error();
            assert!(error.contains(path), "{method} {path}: {error}");
        }
    }
}

/// The daemon's own prefixes beside `/api`: a path below them that no
/// route takes is a 404 too, never the web page and never a `200`.
#[tokio::test]
async fn a_path_below_the_ops_and_report_paths_that_no_route_takes_answers_404() {
    let srv = spawn_server().await;
    for path in [
        "/healthz/",
        "/readyz/",
        "/readyz/x",
        "/metrics/",
        "/metrics/x/y",
        "/report/",
        "/report/x",
    ] {
        let answer = send(&srv.base, "GET", path, None, None).await;
        assert_eq!(answer.status, 404, "{path}: {}", answer.text);
        assert!(answer.error().contains(path), "{path}");
    }
}

#[tokio::test]
async fn a_known_path_answers_405_in_the_json_shape_for_a_method_it_does_not_take() {
    let srv = spawn_server().await;
    for (method, path, allowed) in [
        ("PUT", "/api/overview", "GET"),
        ("DELETE", "/api/runs/validate", "POST"),
        ("POST", "/api/runs/x", "GET"),
    ] {
        let answer = send(&srv.base, method, path, None, None).await;
        assert_eq!(answer.status, 405, "{method} {path}: {}", answer.text);
        assert!(
            answer.allow.contains(allowed),
            "{method} {path}: Allow {}",
            answer.allow
        );
        let error = answer.error();
        assert!(
            error.contains(method) && error.contains(path),
            "{method} {path}: {error}"
        );
    }
}

/// With users, a caller without a token learns nothing about which paths
/// exist: an unknown path is a 401, as a known one is. Every signed-in
/// caller gets the 404, whatever its role and scopes. A method the route
/// table does not list needs Admin, so it is a 405 for an admin and a 403
/// below, as before.
#[tokio::test]
async fn with_users_an_unknown_path_is_401_without_a_token_and_404_for_every_role() {
    let srv = spawn_server().await;
    let admin = add_scoped_token(&srv, "ada", "admin", &[]).await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "viewer", &["staging"]).await;
    for path in UNKNOWN.iter().chain(&["/api/users/x/y", "/healthz/"]) {
        let answer = send(&srv.base, "POST", path, None, None).await;
        assert_eq!(answer.status, 401, "{path}: {}", answer.text);
        assert_eq!(
            answer.error(),
            "you are not signed in, or your token is not valid. Sign in \
             again, or send another token",
            "{path}"
        );
        for token in [&admin, &viewer, &scoped] {
            let answer = send(&srv.base, "POST", path, None, Some(token)).await;
            assert_eq!(answer.status, 404, "{path}: {}", answer.text);
            assert!(answer.error().contains(path), "{path}");
        }
    }
    let known = send(&srv.base, "POST", "/api/overview", None, None).await;
    assert_eq!(known.status, 401, "{}", known.text);
    let wrong_method = send(&srv.base, "PUT", "/api/overview", None, Some(&admin)).await;
    assert_eq!(wrong_method.status, 405, "{}", wrong_method.text);
    assert!(wrong_method.error().contains("PUT"));
    let below_admin = send(&srv.base, "PUT", "/api/overview", None, Some(&viewer)).await;
    assert_eq!(below_admin.status, 403, "{}", below_admin.text);
}

/// One request that the parser of the route refuses: the status it
/// answered before this change, and a word the reason must name.
struct Refused {
    method: &'static str,
    path: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
    status: u16,
    names: &'static str,
}

fn json_body(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// Every kind of extractor the routes use, each refused once: a JSON body
/// with a missing field (top level, nested, and read by hand in the attach
/// route), a JSON body that does not parse, a body without its content
/// type, a body over the limit (`Json` and `Bytes`), a query field of the
/// wrong type, and a path segment that is not UTF-8.
fn refused_requests() -> Vec<Refused> {
    vec![
        Refused {
            method: "POST",
            path: "/api/runs/x/break-glass",
            content_type: "application/json",
            body: json_body("{}"),
            status: 422,
            names: "justification",
        },
        Refused {
            method: "POST",
            path: "/api/import/journal",
            content_type: "application/json",
            body: json_body(r#"{"journal":{"title":"x"}}"#),
            status: 422,
            names: "journal",
        },
        Refused {
            method: "POST",
            path: "/api/users/x/scopes",
            content_type: "application/json",
            body: json_body(r#"{}"#),
            status: 422,
            names: "environments",
        },
        Refused {
            method: "POST",
            path: "/api/manual/experiments/x/attachments",
            content_type: "application/json",
            body: json_body("{}"),
            status: 422,
            names: "kind",
        },
        Refused {
            method: "POST",
            path: "/api/import/journal",
            content_type: "application/json",
            body: json_body("{nope"),
            status: 400,
            names: "JSON",
        },
        Refused {
            method: "POST",
            path: "/api/ask",
            content_type: "",
            body: json_body(r#"{"question":"x"}"#),
            status: 415,
            names: "Content-Type",
        },
        Refused {
            method: "POST",
            path: "/api/runs/validate",
            content_type: "application/json",
            body: vec![b' '; 3 * 1024 * 1024],
            status: 413,
            names: "limit",
        },
        Refused {
            method: "POST",
            path: "/api/org",
            content_type: "application/yaml",
            body: vec![b' '; 3 * 1024 * 1024],
            status: 413,
            names: "limit",
        },
        Refused {
            method: "GET",
            path: "/api/logs?limit=abc",
            content_type: "",
            body: Vec::new(),
            status: 400,
            names: "limit",
        },
        Refused {
            method: "GET",
            path: "/api/experiments/windows?from=0&to=abc",
            content_type: "",
            body: Vec::new(),
            status: 400,
            names: "to",
        },
        Refused {
            method: "GET",
            path: "/api/gate/x?min_score=abc",
            content_type: "",
            body: Vec::new(),
            status: 400,
            names: "min_score",
        },
        Refused {
            method: "GET",
            path: "/api/runs/%FF",
            content_type: "",
            body: Vec::new(),
            status: 400,
            names: "id",
        },
        // The DR view read its query by hand before this change, in the
        // JSON shape already.
        Refused {
            method: "GET",
            path: "/api/dr?bogus=1",
            content_type: "",
            body: Vec::new(),
            status: 400,
            names: "bogus",
        },
    ]
}

/// Every case is sent before the test fails, so a failure lists them all.
#[tokio::test]
async fn a_body_query_or_path_the_parser_refuses_answers_in_the_json_shape_with_its_status() {
    let srv = spawn_server().await;
    let mut wrong = Vec::new();
    for case in refused_requests() {
        let label = format!("{} {}", case.method, case.path);
        let body = (case.method == "POST").then_some((case.content_type, case.body));
        let answer = send(&srv.base, case.method, case.path, body, None).await;
        let error = answer.body["error"].as_str().unwrap_or_default();
        let json = answer.content_type.starts_with("application/json");
        if answer.status != case.status || !json || !error.contains(case.names) {
            wrong.push(format!(
                "{label}: {} {} {}",
                answer.status, answer.content_type, answer.text
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An answer that is not a refusal keeps its type: a plain-text success
/// is not wrapped.
#[tokio::test]
async fn an_answer_that_is_not_an_error_is_not_wrapped() {
    let srv = spawn_server().await;
    let answer = send(
        &srv.base,
        "GET",
        "/api/topology/suggest?range=24h",
        None,
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_eq!(answer.content_type, "application/toml");
    assert!(answer.text.starts_with('#'), "{}", answer.text);
}
