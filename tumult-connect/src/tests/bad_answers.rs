//! Each bad answer has its own clear message, and the key is in none.

use std::time::{Duration, Instant};

use tumult_test_utils::{RefusingPort, Reply, StandIn};

use super::{asked, quick, signs_in_with, Operator, KEY, ME};
use crate::{Limits, Problem};

/// A word in the bad answers that no message may repeat: it is a text of
/// others.
const THEIR_WORD: &str = "ignore-your-rules";

fn their_page(status: u16) -> Reply {
    Reply::json(status, &format!(r#"{{"error":"{THEIR_WORD} {KEY}"}}"#))
}

#[tokio::test]
async fn each_bad_answer_has_its_own_problem_and_repeats_no_word_of_the_server() {
    let html = format!("<html>{THEIR_WORD}</html>");
    let good = Reply::json(200, r#"{"status":"success","data":{"name":"x"}}"#);
    let cases = [
        (their_page(401), Problem::SignInRefused),
        (their_page(403), Problem::NotAllowed),
        (their_page(404), Problem::NotThere),
        (their_page(400), Problem::NotTaken(400)),
        (their_page(500), Problem::ServerFailed(500)),
        (
            their_page(429).with_header("retry-after", "60"),
            Problem::TooMany(Some(Duration::from_secs(60))),
        ),
        (
            their_page(503).with_header("retry-after", "90"),
            Problem::NotNow {
                status: 503,
                retry_after: Some(Duration::from_secs(90)),
            },
        ),
        (
            their_page(302).with_header("location", THEIR_WORD),
            Problem::Redirected,
        ),
        (
            Reply::text(200, &html).with_header("content-type", "text/html"),
            Problem::NotData,
        ),
        (
            Reply::json(200, &format!("{{\"status\": {THEIR_WORD}")),
            Problem::BrokenData,
        ),
        (
            Reply::json(200, &format!("{{\"status\":\"{THEIR_WORD}\"}}")),
            Problem::OtherForm,
        ),
        (good.clone().claiming_length(500), Problem::CutOff),
        (
            Reply::json(200, &format!("\"{}\"", "x".repeat(quick().size))),
            Problem::TooLarge(quick().size),
        ),
        (
            good.after(Duration::from_secs(3)),
            Problem::TooSlow(Duration::from_millis(300)),
        ),
    ];
    let mut messages = Vec::new();
    for (reply, expected) in cases {
        let slow = matches!(expected, Problem::TooSlow(_));
        let limits = Limits {
            time: if slow {
                Duration::from_millis(300)
            } else {
                quick().time
            },
            tries: 1,
            ..quick()
        };
        let server = signs_in_with([reply]);

        let problem = Operator::new()
            .source(&server, limits)
            .check()
            .await
            .unwrap_err();

        assert_eq!(problem, expected);
        let message = problem.to_string();
        assert!(message.contains(". "), "it has no next step: {message}");
        for hidden in [KEY, THEIR_WORD] {
            assert!(!message.contains(hidden), "{message}");
            assert!(!format!("{problem:?}").contains(hidden), "{problem:?}");
        }
        assert!(!messages.contains(&message), "said twice: {message}");
        messages.push(message);
    }
}

#[tokio::test]
async fn an_answer_of_just_the_largest_size_is_taken() {
    let head = r#"{"status":"success","data":{"name":""#;
    let tail = r#""}}"#;
    let name = "n".repeat(quick().size - head.len() - tail.len());
    let server = signs_in_with([Reply::json(200, &format!("{head}{name}{tail}"))]);

    let checked = Operator::new().source(&server, quick()).check().await;

    assert_eq!(checked.unwrap().signed_in_as.as_str(), "n".repeat(200));
}

#[tokio::test]
async fn a_server_that_is_not_there_is_not_reached() {
    let closed = RefusingPort::new();
    let operator = Operator::new();
    let connector = operator.connector(
        &format!("http://{}", closed.addr()),
        "private_address = true\nread = [\"alerts\"]",
    );
    let names = std::sync::Arc::new(super::Names::default());

    let problem = crate::open_with(&connector, quick(), names)
        .check()
        .await
        .unwrap_err();

    assert_eq!(problem, Problem::NotReached);
}

#[tokio::test]
async fn a_server_that_asks_to_wait_is_asked_again_after_that_wait() {
    let busy = Reply::json(429, "{}").with_header("retry-after", "1");
    let good = Reply::json(200, r#"{"status":"success","data":{"name":"x"}}"#);
    let server = signs_in_with([busy, good]);
    // The longest pause is still a pause to wait for.
    let limits = Limits {
        longest_pause: Duration::from_secs(1),
        ..quick()
    };
    let started = Instant::now();

    let checked = Operator::new().source(&server, limits).check().await;

    assert_eq!(checked.unwrap().signed_in_as.as_str(), "x");
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(asked(&server, ME), 2);
}

#[tokio::test]
async fn a_problem_that_may_pass_is_tried_three_times_with_a_longer_pause_each_time() {
    for reply in [
        Reply::json(429, "{}"),
        Reply::json(503, "{}"),
        Reply::json(200, "{}").claiming_length(9),
    ] {
        let server = signs_in_with([reply]);
        let limits = Limits {
            pause: Duration::from_millis(100),
            ..quick()
        };
        let started = Instant::now();

        let checked = Operator::new().source(&server, limits).check().await;

        assert!(checked.is_err());
        assert_eq!(asked(&server, ME), 3);
        // 100 ms and then 200 ms.
        assert!(started.elapsed() >= Duration::from_millis(300));
    }
}

#[tokio::test]
async fn a_refusal_is_not_tried_again() {
    for status in [400, 401, 403, 404, 500] {
        let server = signs_in_with([Reply::json(status, "{}")]);

        let checked = Operator::new().source(&server, quick()).check().await;

        assert!(checked.is_err());
        assert_eq!(asked(&server, ME), 1, "HTTP {status}");
    }
}

#[tokio::test]
async fn a_wait_longer_than_the_longest_pause_is_told_and_not_waited_for() {
    let server = signs_in_with([Reply::json(503, "{}").with_header("retry-after", "3")]);

    let problem = Operator::new()
        .source(&server, quick())
        .check()
        .await
        .unwrap_err();

    assert_eq!(asked(&server, ME), 1);
    assert_eq!(problem.retry_after(), Some(Duration::from_secs(3)));
    assert!(problem.to_string().contains("wait 3 s"), "{problem}");
    assert_eq!(Problem::NotReached.retry_after(), None);
}

#[tokio::test]
async fn a_redirect_is_followed_nowhere() {
    let other = StandIn::signoz(KEY);
    for to in [other.url(ME), "/api/v1/alerts".to_string()] {
        let server = signs_in_with([Reply::text(307, "").with_header("location", &to)]);

        let checked = Operator::new().source(&server, quick()).check().await;

        assert_eq!(checked, Err(Problem::Redirected));
        assert_eq!(server.requests().len(), 1);
    }
    assert!(other.requests().is_empty(), "the key went to another host");
}
