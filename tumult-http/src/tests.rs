//! Tests of `tumult-http` on a real HTTP server on 127.0.0.1, with a
//! resolver the test controls: no test reaches another host.

use std::cell::Cell;
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use tumult_core::tool_policy::{HttpRule, HttpRules, Seat, CARRIES_SERVER_VALUE};
use tumult_plugin::native::NativeArgs;
use tumult_test_utils::{HttpStub, Reply};

use super::*;

/// A resolver with fixed answers, that counts its lookups.
#[derive(Default)]
struct Names {
    answers: HashMap<String, Vec<IpAddr>>,
    lookups: Cell<usize>,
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
            lookups: Cell::new(0),
        }
    }
}

#[async_trait::async_trait(?Send)]
impl Resolve for Names {
    async fn lookup(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        self.lookups.set(self.lookups.get() + 1);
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
        serde_json::json!({"url": server.url("/ready"), "interval_s": 0.05, "deadline_s": 5}),
    )
    .await
    .unwrap();

    assert_eq!(output["status"], 200);
    assert_eq!(output["attempts"], 3);
}

#[tokio::test]
async fn wait_until_fails_when_its_deadline_ends() {
    let server = HttpStub::start(|_| Reply::text(503, "down"));
    let started = Instant::now();

    let failed = call(
        "wait_until",
        serde_json::json!({"url": server.url("/"), "interval_s": 0.1, "deadline_s": 0.5}),
    )
    .await
    .unwrap_err();

    assert!(started.elapsed() < Duration::from_secs(3), "{failed}");
    assert!(
        failed.starts_with("wait_until did not pass within 0.5 s"),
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

#[tokio::test]
async fn a_time_out_of_its_bounds_is_refused_not_cut() {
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
        let refused = call("wait_until", given).await.unwrap_err();
        assert!(
            refused.starts_with(&format!("invalid argument `{key}`")),
            "{refused}"
        );
        assert!(refused.contains("at most"), "{refused}");
    }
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

    assert!(
        refused.starts_with("invalid argument `interval_s`"),
        "{refused}"
    );
    assert_eq!(both, "invalid argument `json`: give body or json, not both");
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
    assert_eq!(names.lookups.get(), 1);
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
    let names = Names::with(&[("local.test", &["127.0.0.1"])]);
    let by_name = format!("http://local.test:{}/", server.port());
    let direct = serde_json::json!({"url": server.url("/")});

    let refused = call_with("check", direct.clone(), &service, &names)
        .await
        .unwrap_err();
    let by_name_refused = call_with(
        "check",
        serde_json::json!({"url": by_name}),
        &service,
        &names,
    )
    .await
    .unwrap_err();
    let allowed = call_with("check", direct, &listed, &names).await;

    assert_eq!(refused, HttpRule::LocalAddress.to_string());
    assert_eq!(by_name_refused, HttpRule::LocalAddress.to_string());
    assert!(allowed.is_ok(), "{allowed:?}");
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
