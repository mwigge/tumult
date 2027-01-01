//! Tests of `tumult-http` on a real HTTP server on 127.0.0.1, with a
//! resolver the test controls: no test reaches another host.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tumult_core::tool_policy::{HttpRule, HttpRules, Seat, CARRIES_SERVER_VALUE};
use tumult_plugin::native::NativeArgs;
use tumult_test_utils::{HttpStub, Reply};

use super::*;
use crate::sample::nearest_rank;

/// A resolver with fixed answers, that counts its lookups.
#[derive(Default)]
struct Names {
    answers: HashMap<String, Vec<IpAddr>>,
    lookups: AtomicUsize,
}

impl Names {
    fn with(entries: &[(&str, &[&str])]) -> Self {
        Self {
            answers: entries
                .iter()
                .map(|(name, addresses)| {
                    let addresses = addresses.iter().map(|a| a.parse().unwrap()).collect();
                    ((*name).to_string(), addresses)
                })
                .collect(),
            lookups: AtomicUsize::new(0),
        }
    }
}

#[async_trait::async_trait]
impl Resolve for Names {
    async fn lookup(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        self.answers
            .get(host)
            .cloned()
            .ok_or_else(|| std::io::Error::other("no such name in the test"))
    }
}

fn args(value: serde_json::Value) -> NativeArgs {
    let serde_json::Value::Object(map) = value else {
        panic!("arguments are an object");
    };
    map.into_iter().collect()
}

fn cli() -> HttpRules {
    HttpRules::new(&[], Seat::Cli)
}

async fn call(function: &str, value: serde_json::Value) -> Result<serde_json::Value, String> {
    call_with(function, value, &cli(), &Names::default()).await
}

async fn call_with(
    function: &str,
    value: serde_json::Value,
    rules: &HttpRules,
    names: &Names,
) -> Result<serde_json::Value, String> {
    run(function, &args(value), rules, names)
        .await
        .map(|output| serde_json::from_str(&output).unwrap())
        .map_err(|error| error.to_string())
}

#[tokio::test]
async fn check_passes_on_the_expected_status_and_gives_status_time_and_body() {
    let server = HttpStub::start(|_| Reply::text(200, "ok: all good"));

    let output = call("check", serde_json::json!({"url": server.url("/health")}))
        .await
        .unwrap();

    assert_eq!(output["status"], 200);
    assert_eq!(output["host"], "127.0.0.1");
    assert_eq!(output["port"], server.port());
    assert_eq!(output["body"], "ok: all good");
    assert_eq!(output["body_truncated"], false);
    assert!(output["time_ms"].is_u64(), "{output}");
    assert!(server.requests()[0].starts_with("GET /health HTTP/1.1"));
}

#[tokio::test]
async fn check_fails_on_a_status_that_is_not_expected() {
    let server = HttpStub::start(|line| {
        if line.contains("/missing") {
            Reply::text(404, "")
        } else {
            Reply::text(503, "busy")
        }
    });

    let failed = call("check", serde_json::json!({"url": server.url("/")}))
        .await
        .unwrap_err();
    let listed = call(
        "check",
        serde_json::json!({"url": server.url("/"), "expect_status": [200, "5xx"]}),
    )
    .await
    .unwrap();
    let exact = call(
        "check",
        serde_json::json!({"url": server.url("/missing"), "expect_status": 404}),
    )
    .await
    .unwrap();

    assert_eq!(failed, "the response status 503 is not the expected 2xx");
    assert_eq!(listed["status"], 503);
    assert_eq!(exact["status"], 404);
}

#[tokio::test]
async fn check_judges_the_body_by_text_regex_and_json_pointer() {
    let server = HttpStub::start(|_| Reply::text(200, r#"{"status":"up","checks":[1,2]}"#));
    let url = server.url("/");

    for (rule, passes) in [
        (serde_json::json!({"body_contains": "\"up\""}), true),
        (serde_json::json!({"body_contains": "down"}), false),
        (
            serde_json::json!({"body_regex": "checks.:\\[1,\\d\\]"}),
            true,
        ),
        (serde_json::json!({"body_regex": "^down"}), false),
        (
            serde_json::json!({"json_pointer": "/status", "json_equals": "up"}),
            true,
        ),
        (
            serde_json::json!({"json_pointer": "/checks/1", "json_equals": 2}),
            true,
        ),
        (
            serde_json::json!({"json_pointer": "/status", "json_equals": "down"}),
            false,
        ),
    ] {
        let mut given = rule.clone();
        given["url"] = serde_json::json!(url);
        let outcome = call("check", given).await;
        assert_eq!(outcome.is_ok(), passes, "{rule}: {outcome:?}");
        if let Err(reason) = outcome {
            assert!(reason.contains("the body does not pass"), "{reason}");
            assert!(!reason.contains("checks"), "{reason}");
        }
    }
}

#[tokio::test]
async fn the_output_shows_at_most_the_cap_of_the_body() {
    let long = "a".repeat(BODY_SHOWN_CAP * 3);
    let server = HttpStub::start(move |_| Reply::text(200, &long));

    let output = call("check", serde_json::json!({"url": server.url("/")}))
        .await
        .unwrap();

    assert_eq!(BODY_SHOWN_CAP, 4096);
    assert_eq!(output["body"].as_str().unwrap().len(), BODY_SHOWN_CAP);
    assert_eq!(output["body_truncated"], true);
}

#[tokio::test]
async fn the_output_shows_a_response_header_only_when_the_step_names_it() {
    let server = HttpStub::start(|_| {
        Reply::text(200, "")
            .with_header("x-version", "7")
            .with_header("set-cookie", "session=private")
    });

    let named = call(
        "check",
        serde_json::json!({"url": server.url("/"), "response_headers": ["x-version"]}),
    )
    .await
    .unwrap();
    let unnamed = call("check", serde_json::json!({"url": server.url("/")}))
        .await
        .unwrap();

    assert_eq!(named["headers"], serde_json::json!({"x-version": "7"}));
    assert!(unnamed.get("headers").is_none(), "{unnamed}");
    assert!(!named.to_string().contains("session"), "{named}");
}

#[tokio::test]
async fn send_makes_a_request_with_its_method_headers_and_json_body() {
    let server = HttpStub::start(|_| Reply::text(202, "accepted"));

    let output = call(
        "send",
        serde_json::json!({
            "url": server.url("/lab/fault"),
            "headers": {"x-lab": "one"},
            "json": {"mode": "slow", "ms": 300},
        }),
    )
    .await
    .unwrap();
    let put = call(
        "send",
        serde_json::json!({"url": server.url("/lab/reset"), "method": "PUT", "body": "now"}),
    )
    .await
    .unwrap();

    assert_eq!(output["status"], 202);
    assert_eq!(put["status"], 202);
    let requests = server.requests();
    assert!(
        requests[0].starts_with("POST /lab/fault HTTP/1.1"),
        "{}",
        requests[0]
    );
    assert!(requests[0].contains("x-lab: one"), "{}", requests[0]);
    assert!(
        requests[0].contains("content-type: application/json"),
        "{}",
        requests[0]
    );
    assert!(
        requests[0].ends_with(r#"{"mode":"slow","ms":300}"#),
        "{}",
        requests[0]
    );
    assert!(
        requests[1].starts_with("PUT /lab/reset HTTP/1.1"),
        "{}",
        requests[1]
    );
    assert!(requests[1].ends_with("now"), "{}", requests[1]);
}

#[tokio::test]
async fn wait_until_repeats_the_check_until_it_passes() {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = std::sync::Arc::clone(&count);
    let server = HttpStub::start(move |_| {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
            Reply::text(503, "starting")
        } else {
            Reply::text(200, "ready")
        }
    });

    let output = call(
        "wait_until",
        serde_json::json!({"url": server.url("/ready"), "interval_s": 0.5, "deadline_s": 5}),
    )
    .await
    .unwrap();

    assert_eq!(output["status"], 200);
    assert_eq!(output["attempts"], 3);
}

#[tokio::test]
async fn wait_until_fails_when_its_next_check_would_pass_its_deadline() {
    let server = HttpStub::start(|_| Reply::text(503, "down"));
    let started = Instant::now();

    let failed = call(
        "wait_until",
        serde_json::json!({"url": server.url("/"), "interval_s": 30, "deadline_s": 30}),
    )
    .await
    .unwrap_err();

    // It says so at once, and does not wait the interval out.
    assert!(started.elapsed() < Duration::from_secs(20), "{failed}");
    assert!(
        failed.starts_with("wait_until did not pass within 30 s after 1 attempts"),
        "{failed}"
    );
    assert!(
        failed.ends_with("the response status 503 is not the expected 2xx"),
        "{failed}"
    );
}

#[tokio::test]
async fn a_request_that_takes_longer_than_its_timeout_fails_at_the_timeout() {
    let server = HttpStub::start(|_| Reply::text(200, "late").after(Duration::from_secs(3)));
    let started = Instant::now();

    let failed = call(
        "check",
        serde_json::json!({"url": server.url("/"), "timeout_s": 0.3}),
    )
    .await
    .unwrap_err();

    assert!(started.elapsed() < Duration::from_secs(2), "{failed}");
    assert!(
        failed.contains("timed out") || failed.contains("did not end"),
        "{failed}"
    );
}

/// The parse of `function` with `value`: what a step gives, before any
/// request.
fn parsed(function: &str, value: serde_json::Value) -> Result<Call, String> {
    Call::parse(function, &args(value)).map_err(|error| error.to_string())
}

#[test]
fn a_time_out_of_its_bounds_is_refused_not_cut() {
    assert_eq!(MAX_TIMEOUT, Duration::from_secs(60));
    assert_eq!(MAX_INTERVAL, Duration::from_secs(60));
    assert_eq!(MAX_DEADLINE, Duration::from_secs(900));
    for (key, value) in [
        ("timeout_s", serde_json::json!(61)),
        ("timeout_s", serde_json::json!(0)),
        ("timeout_s", serde_json::json!(-1)),
        ("timeout_s", serde_json::json!("10")),
        ("interval_s", serde_json::json!(60.5)),
        ("deadline_s", serde_json::json!(901)),
    ] {
        let mut given = serde_json::json!({"url": "http://127.0.0.1:9/"});
        given[key] = value.clone();
        let Err(refused) = parsed("wait_until", given) else {
            panic!("{key} {value} is taken");
        };
        assert!(
            refused.starts_with(&format!("argument `{key}`")),
            "{refused}"
        );
        assert!(refused.contains("at most"), "{refused}");
    }
    let at_the_bounds = parsed(
        "wait_until",
        serde_json::json!({
            "url": "http://127.0.0.1:9/",
            "timeout_s": 60,
            "interval_s": 60,
            "deadline_s": 900,
        }),
    )
    .unwrap();
    assert_eq!(at_the_bounds.timeout, MAX_TIMEOUT);
    assert_eq!(at_the_bounds.interval, MAX_INTERVAL);
    assert_eq!(at_the_bounds.deadline, MAX_DEADLINE);
}

#[test]
fn each_method_is_read_whatever_its_case_and_another_is_refused() {
    for (name, method) in [
        ("get", reqwest::Method::GET),
        ("HEAD", reqwest::Method::HEAD),
        ("post", reqwest::Method::POST),
        ("PUT", reqwest::Method::PUT),
        ("patch", reqwest::Method::PATCH),
        ("DELETE", reqwest::Method::DELETE),
        ("options", reqwest::Method::OPTIONS),
    ] {
        let call = parsed(
            "send",
            serde_json::json!({"url": "http://127.0.0.1:9/", "method": name}),
        )
        .unwrap();
        assert_eq!(call.method, method, "{name}");
    }
    let refused = parsed(
        "send",
        serde_json::json!({"url": "http://127.0.0.1:9/", "method": "TRACE"}),
    )
    .unwrap_err();
    assert!(refused.starts_with("argument `method`"), "{refused}");
}

#[test]
fn a_json_body_gets_its_content_type_unless_the_step_names_one() {
    let content_type = |value: serde_json::Value| -> Option<String> {
        parsed("send", value)
            .unwrap()
            .headers
            .get(reqwest::header::CONTENT_TYPE)
            .map(|value| value.to_str().unwrap().to_string())
    };
    let url = "http://127.0.0.1:9/";

    assert_eq!(
        content_type(serde_json::json!({"url": url, "json": {"a": 1}})).as_deref(),
        Some("application/json")
    );
    assert_eq!(
        content_type(serde_json::json!({
            "url": url,
            "json": {"a": 1},
            "headers": {"content-type": "application/merge-patch+json"},
        }))
        .as_deref(),
        Some("application/merge-patch+json")
    );
    assert_eq!(
        content_type(serde_json::json!({"url": url, "body": "a"})),
        None
    );
}

#[test]
fn a_status_rule_outside_http_or_an_empty_list_is_refused() {
    let url = "http://127.0.0.1:9/";
    for expect in [
        serde_json::json!([]),
        serde_json::json!(600),
        serde_json::json!(99),
        serde_json::json!("6xx"),
        serde_json::json!("0xx"),
        serde_json::json!([200, "9xx"]),
    ] {
        let refused = parsed(
            "check",
            serde_json::json!({"url": url, "expect_status": expect.clone()}),
        )
        .err()
        .unwrap_or_else(|| panic!("{expect} is taken"));
        assert!(refused.starts_with("argument `expect_status`"), "{refused}");
    }
    for expect in [
        serde_json::json!(100),
        serde_json::json!(599),
        serde_json::json!("1xx"),
        serde_json::json!("5XX"),
    ] {
        assert!(
            parsed(
                "check",
                serde_json::json!({"url": url, "expect_status": expect.clone()})
            )
            .is_ok(),
            "{expect}"
        );
    }
}

#[test]
fn a_regex_is_at_most_its_cap_and_a_pointer_starts_with_a_slash() {
    let url = "http://127.0.0.1:9/";
    // A class of one letter written many times compiles small: only the
    // length of the text is at its cap.
    let at_the_cap = format!("[{}]", "a".repeat(1022));
    let past_the_cap = format!("[{}]", "a".repeat(1023));

    assert!(parsed(
        "check",
        serde_json::json!({"url": url, "body_regex": at_the_cap})
    )
    .is_ok());
    let long = parsed(
        "check",
        serde_json::json!({"url": url, "body_regex": past_the_cap}),
    )
    .unwrap_err();
    assert!(long.starts_with("argument `body_regex`"), "{long}");
    let pointer = parsed(
        "check",
        serde_json::json!({"url": url, "json_pointer": "status", "json_equals": "up"}),
    )
    .unwrap_err();
    assert!(pointer.starts_with("argument `json_pointer`"), "{pointer}");
    assert!(parsed(
        "check",
        serde_json::json!({"url": url, "json_pointer": "", "json_equals": "up"}),
    )
    .is_ok());
}

#[tokio::test]
async fn an_argument_the_function_does_not_declare_is_refused() {
    let refused = call(
        "check",
        serde_json::json!({"url": "http://127.0.0.1:9/", "interval_s": 1}),
    )
    .await
    .unwrap_err();
    let both = call(
        "send",
        serde_json::json!({"url": "http://127.0.0.1:9/", "body": "a", "json": {}}),
    )
    .await
    .unwrap_err();

    assert_eq!(
        refused,
        "the step gives 1 argument that check does not take; see tumult discover --plugin \
         tumult-http"
    );
    assert_eq!(both, "argument `json`: give body or json, not both");
}

/// A name the step gives may hold a value filled in: no error names it.
#[tokio::test]
async fn an_argument_or_a_function_it_does_not_take_is_refused_without_its_name() {
    const SERVER: &str = "Q7J9VZK3W8";
    let keys = call(
        "check",
        serde_json::json!({"url": "http://127.0.0.1:9/", SERVER: "x", "Q7SECOND": "y"}),
    )
    .await
    .unwrap_err();
    let function = run(
        SERVER,
        &args(serde_json::json!({"url": "http://127.0.0.1:9/"})),
        &cli(),
        &Names::default(),
    )
    .await
    .unwrap_err()
    .to_string();
    let judged_first = call(
        "check",
        serde_json::json!({"url": "http://169.254.169.254/", SERVER: "x"}),
    )
    .await
    .unwrap_err();

    assert_eq!(
        keys,
        "the step gives 2 arguments that check does not take; see tumult discover --plugin \
         tumult-http"
    );
    assert_eq!(
        function,
        "tumult-http has no such function (it has check, send, wait_until and sample)"
    );
    assert!(!keys.contains("Q7"), "{keys}");
    assert!(!function.contains("Q7"), "{function}");
    assert_eq!(judged_first, HttpRule::MetadataAddress.to_string());
}

#[test]
fn wait_until_waits_at_least_half_a_second_between_two_checks() {
    let url = "http://127.0.0.1:9/";
    for low in [0.4, 0.1, 0.001] {
        let refused = parsed(
            "wait_until",
            serde_json::json!({"url": url, "interval_s": low}),
        )
        .err()
        .unwrap_or_else(|| panic!("{low} is taken"));
        assert!(refused.starts_with("argument `interval_s`"), "{refused}");
        assert!(refused.contains("at least 0.5"), "{refused}");
    }
    let lowest = parsed(
        "wait_until",
        serde_json::json!({"url": url, "interval_s": 0.5}),
    )
    .unwrap();
    assert_eq!(lowest.interval, MIN_INTERVAL);
    assert_eq!(MIN_INTERVAL, Duration::from_millis(500));
}

#[test]
fn a_header_that_the_client_sets_is_refused() {
    let url = "http://127.0.0.1:9/";
    for name in [
        "Host",
        "content-length",
        "Transfer-Encoding",
        "CONNECTION",
        "upgrade",
        "TE",
        "trailer",
        "Keep-Alive",
        "proxy-authorization",
        "Proxy-Anything",
    ] {
        let refused = parsed(
            "send",
            serde_json::json!({"url": url, "headers": {name: "x"}}),
        )
        .err()
        .unwrap_or_else(|| panic!("{name} is taken"));
        assert!(
            refused.starts_with("argument `headers`"),
            "{name}: {refused}"
        );
    }
    assert!(parsed(
        "send",
        serde_json::json!({"url": url, "headers": {"x-proxy": "x"}})
    )
    .is_ok());
}

/// The body rules run within the time of the step: a slow regular
/// expression on a large body ends the step at its timeout.
/// The reviewer's two patterns and the worst cases measured for the
/// bound: nested counted repeats, alternations and long classes. Each is
/// refused, or ends well within its bound on the largest body.
const COSTLY_PATTERNS: [&str; 7] = [
    "(?:(?:a?){300}){300}b",
    "(?:a?){400}b",
    "(?:(?:a?){6}){6}b",
    "(?:a|aa|aaa|b){13}c",
    "(?:[a-zA-Z0-9_]?){40}!",
    "(?:a+?){52}b",
    "(?:a?){17}(?:a?){17}b",
];

/// What the judge of `pattern` says about the longest body that is read, and
/// the processor time it took on this thread.
#[cfg(unix)]
async fn judged_and_timed(server: &HttpStub, pattern: &str) -> (String, Duration) {
    let rule = serde_json::json!({"url": server.url("/"), "body_regex": pattern});
    let call = match parsed("check", rule) {
        Ok(call) => call,
        Err(refused) => return (refused, Duration::ZERO),
    };
    let url = server.url("/").parse().unwrap();
    let answer = request::perform(&call, &url, &cli(), &Names::default())
        .await
        .unwrap();
    tumult_test_utils::cpu_time_of(|| call.judge(&answer, 1).unwrap_err())
}

#[cfg(unix)]
#[tokio::test]
async fn a_costly_body_regex_is_refused_or_ends_within_its_bound() {
    let body = "a".repeat(BODY_READ_CAP);
    let server = HttpStub::start(move |_| Reply::text(200, &body));
    let mut slow = Vec::new();
    for pattern in COSTLY_PATTERNS {
        let (failed, took) = judged_and_timed(&server, pattern).await;

        assert!(failed.contains("body_regex"), "{pattern}: {failed}");
        if took > Duration::from_secs(2) {
            slow.push(format!("{pattern}: {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}

/// A background step runs on a plain thread, with a runtime of its own
/// that waits for its tasks when it ends: the step still returns at its
/// timeout, whatever its body rule or its server does.
#[test]
fn a_check_on_a_plain_thread_returns_at_its_timeout() {
    let body = "a".repeat(BODY_READ_CAP);
    let costly = HttpStub::start(move |_| Reply::text(200, &body));
    let slow = HttpStub::start(|_| Reply::text(200, "ok").after(Duration::from_secs(6)));
    let cases = [
        (costly.url("/"), "(?:a?){300}b"),
        (costly.url("/"), "(?:a+?){52}b"),
        (slow.url("/"), "ok"),
    ];
    for (url, pattern) in cases {
        let (sent, said) = std::sync::mpsc::channel();
        let started = Instant::now();
        std::thread::spawn(move || {
            let given =
                args(serde_json::json!({"url": url, "timeout_s": 1, "body_regex": pattern}));
            let result = tumult_core::sync_bridge::sync_await(run(
                "check",
                &given,
                &cli(),
                &Names::default(),
            ));
            let _ = sent.send(result.map_err(|error| error.to_string()));
        });

        let result = said
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("{pattern}: the step did not return"));
        let took = started.elapsed();

        assert!(took < Duration::from_secs(3), "{pattern}: {took:?}");
        let failed = result.unwrap_err();
        assert!(
            failed == PAST_THE_TIMEOUT
                || failed.contains("body_regex")
                || failed == "the request did not end within 1 s"
                || failed == "the request timed out",
            "{pattern}: {failed}"
        );
    }
}

/// On the CLI a name under a wildcard entry is judged at the connect: an
/// address it resolves to on loopback or a metadata address is refused,
/// and no request is sent.
#[tokio::test]
async fn on_the_cli_a_wildcard_name_at_loopback_or_metadata_is_refused_at_the_connect() {
    let server = HttpStub::start(|_| Reply::text(200, "reached"));
    let rules = HttpRules::new(&["*.lab.test".to_string()], Seat::Cli);
    let names = Names::with(&[
        ("loop.lab.test", &["127.0.0.1"]),
        ("meta.lab.test", &["169.254.169.254"]),
    ]);
    for (name, rule) in [
        ("loop.lab.test", HttpRule::LocalAddress),
        ("meta.lab.test", HttpRule::MetadataAddress),
    ] {
        let url = format!("http://{name}:{}/", server.port());

        let refused = call_with("check", serde_json::json!({"url": url}), &rules, &names)
            .await
            .unwrap_err();

        assert_eq!(refused, rule.to_string(), "{name}");
    }
    assert!(server.requests().is_empty(), "a request was sent");
}

#[tokio::test]
async fn a_metadata_address_by_name_literal_decimal_or_mapped_form_is_refused() {
    let names = Names::with(&[("metadata.test", &["169.254.169.254"])]);
    for url in [
        "http://metadata.test/latest/",
        "http://169.254.169.254/latest/",
        "http://2852039166/latest/",
        "http://[::ffff:169.254.169.254]/latest/",
    ] {
        let refused = call_with("check", serde_json::json!({"url": url}), &cli(), &names)
            .await
            .unwrap_err();
        assert_eq!(refused, HttpRule::MetadataAddress.to_string(), "{url}");
        assert!(!refused.contains("latest"), "{refused}");
    }
}

#[tokio::test]
async fn a_name_with_two_addresses_of_which_one_is_refused_is_refused() {
    let server = HttpStub::start(|_| Reply::text(200, "reached"));
    let names = Names::with(&[("twice.test", &["127.0.0.1", "169.254.169.254"])]);
    let url = format!("http://twice.test:{}/", server.port());

    let refused = call_with("check", serde_json::json!({"url": url}), &cli(), &names)
        .await
        .unwrap_err();

    assert_eq!(refused, HttpRule::MetadataAddress.to_string());
    assert!(server.requests().is_empty(), "the request was sent");
}

#[tokio::test]
async fn a_name_is_looked_up_once_and_the_request_goes_to_its_judged_address() {
    let server = HttpStub::start(|_| Reply::text(200, "shop"));
    let names = Names::with(&[("shop.test", &["127.0.0.1"])]);
    let url = format!("http://shop.test:{}/", server.port());

    let output = call_with("check", serde_json::json!({"url": url}), &cli(), &names)
        .await
        .unwrap();

    assert_eq!(output["host"], "shop.test");
    assert_eq!(names.lookups.load(Ordering::SeqCst), 1);
    assert!(
        server.requests()[0].contains("host: shop.test"),
        "{:?}",
        server.requests()
    );
}

#[tokio::test]
async fn loopback_is_refused_to_a_service_unless_listed() {
    let server = HttpStub::start(|_| Reply::text(200, "local"));
    let service = HttpRules::new(&[], Seat::Service);
    let listed = HttpRules::new(&[format!("127.0.0.1:{}", server.port())], Seat::Service);
    let wildcard = HttpRules::new(&["*.lab.test".to_string()], Seat::Service);
    let names = Names::with(&[("a.lab.test", &["127.0.0.1"])]);
    let by_name = serde_json::json!({"url": format!("http://a.lab.test:{}/", server.port())});
    let direct = serde_json::json!({"url": server.url("/")});

    let refused = call_with("check", direct.clone(), &service, &names)
        .await
        .unwrap_err();
    let unlisted = call_with("check", by_name.clone(), &service, &names)
        .await
        .unwrap_err();
    let under_a_wildcard = call_with("check", by_name, &wildcard, &names)
        .await
        .unwrap_err();
    let allowed = call_with("check", direct, &listed, &names).await;

    assert_eq!(refused, HttpRule::LocalAddress.to_string());
    assert_eq!(unlisted, HttpRule::ServiceHostNotListed.to_string());
    assert_eq!(under_a_wildcard, HttpRule::LocalAddress.to_string());
    assert!(allowed.is_ok(), "{allowed:?}");
    assert!(server.requests().len() == 1);
}

#[tokio::test]
async fn a_redirect_is_not_followed_unless_the_step_asks() {
    let server = HttpStub::start(|line| {
        if line.contains("/old") {
            Reply::text(302, "").with_header("location", "/new")
        } else {
            Reply::text(200, "new")
        }
    });

    let kept = call(
        "check",
        serde_json::json!({"url": server.url("/old"), "expect_status": 302}),
    )
    .await
    .unwrap();
    let followed = call(
        "check",
        serde_json::json!({"url": server.url("/old"), "follow_redirects": true}),
    )
    .await
    .unwrap();

    assert_eq!(kept["status"], 302);
    assert_eq!(followed["body"], "new");
}

#[tokio::test]
async fn a_redirect_to_a_refused_address_is_refused() {
    let server = HttpStub::start(|_| {
        Reply::text(302, "").with_header("location", "http://169.254.169.254/latest/")
    });

    let refused = call(
        "check",
        serde_json::json!({"url": server.url("/"), "follow_redirects": true}),
    )
    .await
    .unwrap_err();

    assert_eq!(refused, HttpRule::MetadataAddress.to_string());
}

#[tokio::test]
async fn a_redirect_does_not_carry_a_server_value_to_another_host() {
    let other = HttpStub::start(|_| Reply::text(200, "other"));
    let to_other = other.url("/collect");
    let first = HttpStub::start(move |_| Reply::text(307, "").with_header("location", &to_other));
    let rules = HttpRules::new(
        &[
            format!("127.0.0.1:{}", first.port()),
            format!("127.0.0.1:{}", other.port()),
        ],
        Seat::Cli,
    );
    let step = |carries: bool| {
        let mut given = serde_json::json!({
            "url": first.url("/login"),
            "headers": {"authorization": "Bearer server-secret"},
            "follow_redirects": true,
        });
        if carries {
            given[CARRIES_SERVER_VALUE] = serde_json::json!(true);
        }
        given
    };

    let refused = call_with("check", step(true), &rules, &Names::default())
        .await
        .unwrap_err();

    assert_eq!(refused, HttpRule::RedirectCarries.to_string());
    assert!(other.requests().is_empty(), "{:?}", other.requests());
    assert!(first.requests()[0].contains("server-secret"));
    // Without a server value the hop goes on, judged as its own request.
    let followed = call_with("check", step(false), &rules, &Names::default()).await;
    assert!(followed.is_ok(), "{followed:?}");
    assert_eq!(other.requests().len(), 1);
}

/// The hop goes from one port to another and back. A credential typed into
/// the step stays with the first server, also when the request comes back
/// to it by way of the other one.
#[tokio::test]
async fn a_redirect_to_another_origin_leaves_typed_credentials_behind() {
    let back = std::sync::Arc::new(std::sync::OnceLock::<String>::new());
    let to_first = std::sync::Arc::clone(&back);
    let other = HttpStub::start(move |_| {
        Reply::text(302, "").with_header("location", to_first.get().unwrap())
    });
    let to_other = other.url("/other");
    let first = HttpStub::start(move |line| {
        if line.contains("/old") {
            Reply::text(302, "").with_header("location", "/moved")
        } else if line.contains("/moved") {
            Reply::text(302, "").with_header("location", &to_other)
        } else {
            Reply::text(200, "back")
        }
    });
    back.set(first.url("/back")).unwrap();

    let output = call(
        "check",
        serde_json::json!({
            "url": first.url("/old"),
            "headers": {
                "Authorization": "Bearer typed-token",
                "Cookie": "session=typed-cookie",
                "X-Lab": "one",
            },
            "follow_redirects": true,
        }),
    )
    .await
    .unwrap();

    assert_eq!(output["body"], "back");
    let at_first = first.requests();
    let at_other = other.requests();
    for same_origin in &at_first[..2] {
        assert!(same_origin.contains("typed-token"), "{same_origin}");
        assert!(same_origin.contains("typed-cookie"), "{same_origin}");
    }
    for after in [&at_other[0], &at_first[2]] {
        assert!(!after.contains("typed-"), "{after}");
        assert!(after.contains("x-lab: one"), "{after}");
    }
}

#[tokio::test]
async fn a_request_that_carries_a_server_value_goes_only_to_a_listed_host() {
    let server = HttpStub::start(|_| Reply::text(200, "ok"));
    let mut given = serde_json::json!({
        "url": server.url("/"),
        "headers": {"authorization": "Bearer server-secret"},
    });
    given[CARRIES_SERVER_VALUE] = serde_json::json!(true);
    let listed = HttpRules::new(&[format!("127.0.0.1:{}", server.port())], Seat::Cli);

    let refused = call("check", given.clone()).await.unwrap_err();
    let allowed = call_with("check", given, &listed, &Names::default()).await;

    assert_eq!(refused, HttpRule::HostNotListed.to_string());
    assert_eq!(server.requests().len(), 1);
    assert!(allowed.is_ok(), "{allowed:?}");
}

#[test]
fn each_function_declares_its_arguments() {
    let names = |function: &str| -> Vec<&str> {
        HttpExecutor
            .arguments(function)
            .iter()
            .map(|argument| argument.name)
            .collect()
    };
    assert!(names("check").contains(&"url"));
    assert!(names("send").contains(&"json"));
    assert!(names("wait_until").contains(&"deadline_s"));
    assert!(!names("check").contains(&"deadline_s"));
    assert!(HttpExecutor.arguments("check").iter().any(|a| a.required));
}

#[test]
fn the_executor_names_its_plugin_functions_and_probes() {
    assert_eq!(HttpExecutor.name(), "tumult-http");
    assert_eq!(
        HttpExecutor.functions(),
        ["check", "send", "wait_until", "sample"]
    );
    assert_eq!(HttpExecutor.probes(), ["check", "wait_until", "sample"]);
    assert!(HttpExecutor.arguments("hold").is_empty());
}

/// The executor on its own has the strictest rules: those of a service
/// with no `http_hosts`.
#[tokio::test]
async fn the_executor_on_its_own_refuses_loopback() {
    let server = HttpStub::start(|_| Reply::text(200, "ok"));

    let refused = HttpExecutor
        .execute("check", &args(serde_json::json!({"url": server.url("/")})))
        .await
        .unwrap_err();

    assert_eq!(refused.to_string(), HttpRule::LocalAddress.to_string());
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn the_system_resolver_gives_the_address_of_a_literal() {
    let found = SystemResolver.lookup("127.0.0.1", 80).await.unwrap();

    assert_eq!(found, vec!["127.0.0.1".parse::<IpAddr>().unwrap()]);
}

#[tokio::test]
async fn the_time_of_a_request_is_in_milliseconds() {
    let server = HttpStub::start(|_| Reply::text(200, "late").after(Duration::from_millis(120)));

    let output = call("check", serde_json::json!({"url": server.url("/")}))
        .await
        .unwrap();

    let time = output["time_ms"].as_u64().unwrap();
    assert!((120..10_000).contains(&time), "{time}");
    assert!(output.get("attempts").is_none(), "{output}");
}

#[tokio::test]
async fn the_output_cuts_the_body_at_the_end_of_a_whole_character() {
    // One byte, then characters of two bytes: byte 4096 is inside one.
    let body = format!("a{}", "\u{e9}".repeat(3000));
    let server = HttpStub::start(move |_| Reply::text(200, &body));

    let output = call("check", serde_json::json!({"url": server.url("/")}))
        .await
        .unwrap();

    let shown = output["body"].as_str().unwrap();
    assert_eq!(shown.len(), BODY_SHOWN_CAP - 1);
    assert!(shown.ends_with('\u{e9}'), "{shown}");
    assert_eq!(output["body_truncated"], true);
}

#[tokio::test]
async fn a_body_rule_judges_the_body_up_to_the_read_cap() {
    let within = format!("{}MIDDLE{}", "a".repeat(300_000), "b".repeat(300_000));
    let beyond = format!("{}END", "a".repeat(BODY_READ_CAP));
    let server = HttpStub::start(move |line| {
        Reply::text(
            200,
            if line.contains("/within") {
                &within
            } else {
                &beyond
            },
        )
    });

    let found = call(
        "check",
        serde_json::json!({"url": server.url("/within"), "body_contains": "MIDDLE"}),
    )
    .await;
    let past_the_cap = call(
        "check",
        serde_json::json!({"url": server.url("/beyond"), "body_contains": "END"}),
    )
    .await
    .unwrap_err();

    assert!(found.is_ok(), "{found:?}");
    assert!(
        past_the_cap.contains("the body does not pass"),
        "{past_the_cap}"
    );
}

#[tokio::test]
async fn a_body_that_ends_before_its_length_is_a_body_that_could_not_be_read() {
    let server = HttpStub::start(|_| Reply::text(200, "short").claiming_length(100));

    let failed = call("check", serde_json::json!({"url": server.url("/")}))
        .await
        .unwrap_err();

    assert_eq!(failed, "the response body could not be read");
}

/// A 303, and a 301 or 302 after a POST, go on as a GET with no body; any
/// other redirect keeps the method and the body.
#[tokio::test]
async fn a_followed_redirect_keeps_or_changes_the_method_as_http_says() {
    for (status, method, next) in [
        (303, "POST", "GET"),
        (302, "POST", "GET"),
        (301, "POST", "GET"),
        (307, "POST", "POST"),
        (302, "PUT", "PUT"),
    ] {
        let server = HttpStub::start(move |line| {
            if line.contains("/old") {
                Reply::text(status, "").with_header("location", "/new")
            } else {
                Reply::text(200, "new")
            }
        });

        call(
            "send",
            serde_json::json!({
                "url": server.url("/old"),
                "method": method,
                "body": "payload",
                "follow_redirects": true,
            }),
        )
        .await
        .unwrap();

        let requests = server.requests();
        let second = &requests[1];
        assert!(
            second.starts_with(&format!("{next} /new HTTP/1.1")),
            "{status} {method}: {second}"
        );
        assert_eq!(
            second.ends_with("payload"),
            next != "GET",
            "{status} {method}: {second}"
        );
    }
}

/// A judge that takes longer than the step may ends the step at its
/// `timeout_s`. The rule on the body takes about a tenth of a second and the
/// time of the step is over when it starts, so the step ends first however
/// slow the machine is.
#[tokio::test]
async fn a_body_rule_past_the_timeout_ends_the_step_at_its_timeout() {
    let body = "a".repeat(tumult_core::tool_policy::BODY_REGEX_WINDOW);
    let server = HttpStub::start(move |_| Reply::text(200, &body));
    let rule = serde_json::json!({
        "url": server.url("/"),
        "body_regex": "(?:a|aa|aaa|b){12}c",
        "timeout_s": 60,
    });
    let call = std::sync::Arc::new(parsed("check", rule).unwrap());
    let url = server.url("/").parse().unwrap();
    let (rules, names) = (cli(), Names::default());
    let answered = || request::perform(&call, &url, &rules, &names);
    let now = tokio::time::Instant::now();
    let a_minute_ago = now.checked_sub(Duration::from_secs(60)).unwrap();

    let answer = answered().await.unwrap();
    let past = judged_in_time(&call, answer, a_minute_ago)
        .await
        .unwrap_err();
    let answer = answered().await.unwrap();
    let in_time = judged_in_time(&call, answer, now).await;

    assert_eq!(past, PAST_THE_TIMEOUT);
    let missed = in_time.unwrap_err();
    assert!(
        missed.contains("body_regex"),
        "the rule itself says no: {missed}"
    );
}

/// `body_regex` sees the first 64 KiB of the body and no more; the other
/// rules see all that is read.
#[tokio::test]
async fn a_body_regex_sees_the_first_64_kib_of_the_body() {
    let window = tumult_core::tool_policy::BODY_REGEX_WINDOW;
    let body = format!("{}MARK", "a".repeat(window));
    let server = HttpStub::start(move |_| Reply::text(200, &body));
    let url = server.url("/");

    let past = call(
        "check",
        serde_json::json!({"url": url, "body_regex": "MARK"}),
    )
    .await
    .unwrap_err();
    let within = call("check", serde_json::json!({"url": url, "body_regex": "^a"})).await;
    let contained = call(
        "check",
        serde_json::json!({"url": url, "body_contains": "MARK"}),
    )
    .await;

    assert!(past.ends_with("does not pass body_regex"), "{past}");
    assert!(within.is_ok(), "{within:?}");
    assert!(contained.is_ok(), "{contained:?}");
}

#[test]
fn check_arguments_judges_the_arguments_as_a_run_reads_them() {
    let url = "http://shop.test/";
    let fine = crate::check_arguments(
        "wait_until",
        &args(serde_json::json!({"url": url, "deadline_s": 900})),
    );
    let too_long = crate::check_arguments(
        "wait_until",
        &args(serde_json::json!({"url": url, "deadline_s": 901})),
    );
    let not_text = crate::check_arguments("check", &args(serde_json::json!({"url": 5})));

    assert!(fine.is_ok(), "{fine:?}");
    assert!(too_long.unwrap_err().to_string().contains("`deadline_s`"));
    assert!(not_text.unwrap_err().to_string().contains("`url`"));
}

#[tokio::test]
async fn sample_sends_its_requests_one_after_another_and_gives_the_nearest_rank_times() {
    let server = HttpStub::start(|_| Reply::text(200, "work"));
    let started = Instant::now();

    let output = call(
        "sample",
        serde_json::json!({"url": server.url("/work"), "count": 5, "gap_ms": 50}),
    )
    .await
    .unwrap();

    // Four gaps of 50 ms between five requests.
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(200));
    assert_eq!(server.requests().len(), 5);
    assert_eq!(output["count"], 5);
    assert_eq!(output["expected"], 5);
    assert_eq!(output["last_status"], 200);
    assert_eq!(output["port"], server.port());
    let ms = |key: &str| output[key].as_f64().unwrap();
    assert!(ms("min_ms") <= ms("p50_ms"), "{output}");
    assert!(ms("p50_ms") <= ms("p95_ms"), "{output}");
    assert!(ms("p95_ms") <= ms("max_ms"), "{output}");
    assert!(ms("max_ms") <= took.as_secs_f64() * 1000.0, "{output}");
    assert!(output.get("body").is_none(), "{output}");
}

#[tokio::test]
async fn a_sample_waits_for_no_gap_before_its_first_request() {
    let server = HttpStub::start(|_| Reply::text(200, "work"));
    let two = serde_json::json!({"url": server.url("/"), "count": 2, "gap_ms": 1000});

    // One gap between the two, and none before the first: a gap before the
    // first too takes 2 s each time. A slow machine is only late now and then.
    let mut shortest = Duration::MAX;
    for _ in 0..5 {
        let started = Instant::now();
        call("sample", two.clone()).await.unwrap();
        shortest = shortest.min(started.elapsed());
        if shortest < Duration::from_secs(2) {
            break;
        }
    }

    assert!(shortest < Duration::from_secs(2), "{shortest:?}");
}

#[tokio::test]
async fn sample_counts_an_unexpected_or_failed_answer_and_does_not_fail_on_it() {
    let server = HttpStub::start(|_| Reply::text(503, "down"));
    let slow = HttpStub::start(|_| Reply::text(200, "late").after(Duration::from_secs(2)));

    let down = call(
        "sample",
        serde_json::json!({"url": server.url("/"), "count": 2, "gap_ms": 50}),
    )
    .await
    .unwrap();
    let late = call(
        "sample",
        serde_json::json!({"url": slow.url("/"), "count": 2, "gap_ms": 50, "timeout_s": 0.2}),
    )
    .await
    .unwrap();
    let listed = call(
        "sample",
        serde_json::json!({"url": server.url("/"), "count": 2, "expect_status": 503}),
    )
    .await
    .unwrap();

    assert_eq!(
        (down["expected"].clone(), down["last_status"].clone()),
        (0.into(), 503.into())
    );
    // A request that fails has no status, and its time counts to the end.
    assert_eq!(late["expected"], 0);
    assert!(late["last_status"].is_null(), "{late}");
    assert!(late["min_ms"].as_f64().unwrap() >= 200.0, "{late}");
    assert_eq!(listed["expected"], 2);
}

#[tokio::test]
async fn sample_follows_the_host_rules_of_check() {
    let server = HttpStub::start(|_| Reply::text(200, "local"));
    let service = HttpRules::new(&[], Seat::Service);

    let refused = call_with(
        "sample",
        serde_json::json!({"url": server.url("/"), "count": 2}),
        &service,
        &Names::default(),
    )
    .await
    .unwrap_err();

    assert_eq!(refused, HttpRule::LocalAddress.to_string());
    assert!(server.requests().is_empty());
}

#[test]
fn a_sample_out_of_its_bounds_or_with_a_body_rule_is_refused() {
    for (given, key) in [
        (serde_json::json!({"count": 1}), "count"),
        (serde_json::json!({"count": 21}), "count"),
        (serde_json::json!({"count": 2.5}), "count"),
        (serde_json::json!({"gap_ms": 49}), "gap_ms"),
        (serde_json::json!({"gap_ms": 1001}), "gap_ms"),
        (serde_json::json!({"timeout_s": 61}), "timeout_s"),
    ] {
        let mut value = serde_json::json!({"url": "http://shop.test/"});
        value
            .as_object_mut()
            .unwrap()
            .extend(given.as_object().unwrap().clone());
        let Err(refused) = parsed("sample", value) else {
            panic!("{key} out of its bounds was taken");
        };
        assert!(
            refused.starts_with(&format!("argument `{key}`")),
            "{refused}"
        );
    }
    for other in ["body_regex", "json", "method", "headers"] {
        let value = serde_json::json!({"url": "http://shop.test/", other: "x"});
        let refused = parsed("sample", value).map(drop).unwrap_err();
        assert!(refused.contains("that sample does not take"), "{refused}");
    }
    let taken = parsed("sample", serde_json::json!({"url": "http://shop.test/"})).unwrap();
    assert_eq!((taken.count, taken.gap), (8, Duration::from_millis(100)));
}

#[test]
fn the_nearest_rank_of_eight_times_is_the_highest_for_p95_and_the_fourth_for_p50() {
    let times: Vec<f64> = (1..=8).map(f64::from).collect();

    assert!((nearest_rank(&times, 0.95) - 8.0).abs() < f64::EPSILON);
    assert!((nearest_rank(&times, 0.5) - 4.0).abs() < f64::EPSILON);
    assert!((nearest_rank(&[3.0, 9.0], 0.95) - 9.0).abs() < f64::EPSILON);
}

#[tokio::test]
async fn pad_path_makes_the_path_longer_and_leaves_the_host_and_the_query() {
    let server = HttpStub::start(|_| Reply::text(414, "too long"));
    let long = |pad: serde_json::Value| {
        serde_json::json!({
            "url": server.url("/checkout/1?q=2"),
            "pad_path": pad,
            "expect_status": "4xx",
        })
    };

    call("check", long(serde_json::json!(3))).await.unwrap();
    call("check", long(serde_json::json!(0))).await.unwrap();
    call("send", long(serde_json::json!(60_000))).await.unwrap();

    let asked = server.requests();
    assert!(asked[0].contains("/checkout/1999?q=2"), "{}", asked[0]);
    assert!(asked[1].contains("/checkout/1?q=2"), "{}", asked[1]);
    let nines = asked[2].chars().filter(|c| *c == '9').count();
    assert!(nines >= 60_000, "{nines} digits");
}

#[tokio::test]
async fn pad_path_has_a_limit_and_wait_until_does_not_take_it() {
    let with =
        |pad: serde_json::Value| serde_json::json!({"url": "http://127.0.0.1:1/", "pad_path": pad});
    for wrong in [serde_json::json!(60_001), serde_json::json!(-1)] {
        let refused = call("check", with(wrong)).await.unwrap_err();
        assert!(refused.contains("from 0 to 60000"), "{refused}");
    }
    let refused = call("wait_until", with(serde_json::json!(1))).await;
    assert!(refused.unwrap_err().contains("does not take"));
}

#[test]
fn the_executor_says_from_where_a_request_looks_by_its_url_and_the_rule_without_one() {
    let executor = HttpExecutor;
    let layer = |given| executor.layer("check", &args(given));

    assert_eq!(
        layer(serde_json::json!({"url": "http://shop/health"})),
        Some(tumult_plugin::Layer::Grey)
    );
    assert_eq!(
        layer(serde_json::json!({"url": "http://shop/orders"})),
        Some(tumult_plugin::Layer::Black)
    );
    assert_eq!(layer(serde_json::json!({})), None);
    let note = executor.layer_note("check").unwrap();
    assert!(note.starts_with("Outside, or Told when"), "{note}");
}
