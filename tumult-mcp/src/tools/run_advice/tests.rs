use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use tumult_core::slo::{advice_json, test_advice, TestBand, TestPolicy};
use tumult_core::types::NfrObjective;

use super::*;

/// The advice the page of an SLO gives when 30 % of its budget is left.
fn care() -> TestAdvice {
    test_advice(0.3, 0.7, &TestPolicy::default())
}

/// A request a daemon saw: its request line and its authorization header.
type Request = (String, Option<String>);

/// A daemon on a loopback port that gives each request the answer `status`
/// with `body`. `seen` gets each request.
struct Daemon {
    base: String,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl Daemon {
    fn answering(status: &'static str, body: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    return;
                };
                let mut reader = BufReader::new(stream.try_clone().expect("a stream"));
                let mut line = String::new();
                reader.read_line(&mut line).expect("a request line");
                let mut authorization = None;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).expect("a header");
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':') {
                        if name.eq_ignore_ascii_case("authorization") {
                            authorization = Some(value.trim().to_string());
                        }
                    }
                }
                log.lock()
                    .expect("the log")
                    .push((line.trim().to_string(), authorization));
                let answer = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).expect("an answer");
            }
        });
        Self { base, seen }
    }

    fn seen(&self) -> Vec<Request> {
        self.seen.lock().expect("the log").clone()
    }
}

/// The page of an SLO whose window leaves 30 % of its budget.
fn page_in_care() -> String {
    serde_json::json!({ "slo": { "test_advice": advice_json(Some(&care())) } }).to_string()
}

/// An experiment whose objectives name the SLOs `slos`.
fn naming(slos: &[&str]) -> Experiment {
    let nfr = slos
        .iter()
        .map(|slo| NfrObjective {
            id: format!("{slo}-up"),
            kind: tumult_core::types::NfrKind::ErrorRate,
            metric: "during.error_rate".into(),
            operator: tumult_core::types::NfrOperator::Lte,
            threshold: 0.5,
            window_s: None,
            criticality: tumult_core::types::NfrCriticality::default(),
            description: None,
            slo: Some((*slo).to_string()),
        })
        .collect();
    Experiment {
        title: "names SLOs".into(),
        nfr,
        ..Default::default()
    }
}

#[test]
fn the_advice_of_the_page_of_an_slo_is_the_advice_at_the_start() {
    let page: serde_json::Value = serde_json::from_str(&page_in_care()).unwrap();

    let advice = advice_in(&page["slo"]["test_advice"]).unwrap();

    assert_eq!(advice, care());
    assert_eq!(advice.band, TestBand::Care);
}

#[test]
fn a_page_with_no_band_gives_the_reason_of_the_daemon() {
    let why = advice_in(&advice_json(None)).unwrap_err();

    assert_eq!(
        why,
        "the daemon gives no test advice: The window holds no event yet, so its error \
         budget cannot be read."
    );
}

#[test]
fn a_page_with_no_band_and_no_reason_says_so() {
    let why = advice_in(&serde_json::json!({ "band": null })).unwrap_err();

    assert_eq!(why, "the daemon gives no test advice: it gives no reason");
}

#[test]
fn a_band_this_server_does_not_know_is_no_advice() {
    let mut given = advice_json(Some(&care()));
    given["band"] = serde_json::json!("maybe");

    let why = advice_in(&given).unwrap_err();

    assert!(
        why.starts_with("the daemon gave test advice that cannot be read: "),
        "{why}"
    );
}

#[test]
fn the_daemon_gives_the_advice_of_each_slo_asked_with_the_token() {
    let daemon = Daemon::answering("200 OK", page_in_care());

    let found = from_daemon(&format!("{}/", daemon.base), Some("kro_t"), &["a", "b"]);

    assert_eq!(found.advice.get("a"), Some(&care()));
    assert_eq!(found.advice.get("b"), Some(&care()));
    assert!(found.missing.is_empty(), "{:?}", found.missing);
    let token = Some("Bearer kro_t".to_string());
    assert_eq!(
        daemon.seen(),
        vec![
            ("GET /api/slos/a HTTP/1.1".to_string(), token.clone()),
            ("GET /api/slos/b HTTP/1.1".to_string(), token),
        ]
    );
}

#[test]
fn a_daemon_asked_without_a_token_gets_no_authorization() {
    let daemon = Daemon::answering("200 OK", page_in_care());

    from_daemon(&daemon.base, None, &["a"]);

    assert_eq!(
        daemon.seen(),
        vec![("GET /api/slos/a HTTP/1.1".to_string(), None)]
    );
}

#[test]
fn an_slo_the_daemon_does_not_keep_has_no_advice_and_says_why() {
    let daemon = Daemon::answering("404 Not Found", "{}".into());

    let found = from_daemon(&daemon.base, None, &["gone"]);

    assert!(found.advice.is_empty());
    assert_eq!(
        found.missing,
        vec![(
            "gone".to_string(),
            "the daemon keeps no SLO of that id, or the SLO is outside the scopes of the token \
             in TUMULT_DAEMON_TOKEN"
                .to_string()
        )]
    );
}

#[test]
fn a_daemon_that_does_not_know_the_token_names_the_variable_of_the_token() {
    let daemon = Daemon::answering("401 Unauthorized", "{}".into());

    let found = from_daemon(&daemon.base, None, &["a"]);

    assert_eq!(
        found.missing,
        vec![(
            "a".to_string(),
            "the daemon answered HTTP 401 Unauthorized: set TUMULT_DAEMON_TOKEN to a token \
             the daemon knows"
                .to_string()
        )]
    );
}

#[test]
fn a_daemon_that_forbids_the_token_names_the_variable_of_the_token() {
    let daemon = Daemon::answering("403 Forbidden", "{}".into());

    let found = from_daemon(&daemon.base, Some("kro_t"), &["a"]);

    assert_eq!(
        found.missing,
        vec![(
            "a".to_string(),
            "the daemon answered HTTP 403 Forbidden: the token in TUMULT_DAEMON_TOKEN may not \
             read this SLO"
                .to_string()
        )]
    );
}

#[test]
fn another_refusal_of_the_daemon_gives_its_status_as_the_reason() {
    let daemon = Daemon::answering("503 Service Unavailable", "{}".into());

    let found = from_daemon(&daemon.base, None, &["a"]);

    assert_eq!(
        found.missing,
        vec![(
            "a".to_string(),
            "the daemon answered HTTP 503 Service Unavailable".to_string()
        )]
    );
}

#[test]
fn a_daemon_that_answers_no_json_has_no_advice() {
    let daemon = Daemon::answering("200 OK", "not json".into());

    let found = from_daemon(&daemon.base, None, &["a"]);

    let (slo, why) = &found.missing[0];
    assert_eq!(slo, "a");
    assert!(
        why.starts_with("the daemon gave an answer that is not JSON: "),
        "{why}"
    );
}

#[test]
fn a_daemon_that_does_not_answer_is_named_without_its_credentials() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);

    let found = from_daemon(
        &format!("http://user:secret@127.0.0.1:{port}"),
        None,
        &["a"],
    );

    let (_, why) = &found.missing[0];
    assert!(why.starts_with("the daemon at http://127.0.0.1:"), "{why}");
    assert!(why.contains(" did not answer: "), "{why}");
    assert!(!why.contains("secret"), "{why}");
}

#[test]
fn a_run_with_no_lake_reads_no_advice_and_says_where_it_looked() {
    let dir = tempfile::TempDir::new().unwrap();
    let lake = dir.path().join("lake.duckdb");

    let found = from_lake(&lake, &["a", "b"]);

    let why = format!("there is no lake at {}", lake.display());
    assert!(found.advice.is_empty());
    assert_eq!(
        found.missing,
        vec![("a".to_string(), why.clone()), ("b".to_string(), why)]
    );
    assert!(!lake.exists(), "reading the advice made a lake");
}

#[test]
fn a_lake_that_cannot_be_opened_gives_the_reason() {
    let dir = tempfile::TempDir::new().unwrap();
    let lake = dir.path().join("lake.duckdb");
    std::fs::write(&lake, "not a lake").unwrap();

    let found = from_lake(&lake, &["a"]);

    let (_, why) = &found.missing[0];
    assert!(why.starts_with("the lake cannot be read: "), "{why}");
}

#[test]
fn a_run_that_names_no_slo_asks_nobody() {
    let daemon = Daemon::answering("200 OK", page_in_care());
    let store = RunStore::Daemon(daemon.base.clone());

    let advice = advice_at_start(&store, Path::new("unused"), &naming(&[]));

    assert!(advice.is_empty());
    assert!(daemon.seen().is_empty());
}

#[test]
fn a_run_that_stores_in_the_daemon_asks_the_daemon_for_each_slo_once() {
    let daemon = Daemon::answering("200 OK", page_in_care());
    let store = RunStore::Daemon(daemon.base.clone());

    let advice = advice_at_start(&store, Path::new("unused"), &naming(&["a", "a"]));

    assert_eq!(
        advice.into_iter().collect::<Vec<_>>(),
        vec![("a".to_string(), care())]
    );
    assert_eq!(daemon.seen().len(), 1);
}

#[test]
fn a_run_that_stores_nothing_reads_the_lake_of_its_store_path() {
    let dir = tempfile::TempDir::new().unwrap();
    let lake = dir.path().join("lake.duckdb");

    let advice = advice_at_start(&RunStore::Skipped, &lake, &naming(&["a"]));

    assert!(advice.is_empty());
    assert!(!lake.exists(), "reading the advice made a lake");
}
