//! A stand-in for Dynatrace: a tool that is asked in its query language, and
//! that takes events. Its answers were written by us from what its public
//! pages say, with values of our own. No answer of a real Dynatrace was seen,
//! so a test against it proves what Tumult does and not what Dynatrace does.

use std::sync::{Arc, Mutex};

use super::{header_of, next_reply, next_reply_to, StandIn, Taught, UNAUTHENTICATED};
use crate::http_stub::{HttpStub, Reply};

const EXECUTE: &str = "/platform/storage/query/v1/query:execute";
const EVENTS: &str = "/api/v2/events/ingest";

impl StandIn {
    /// A stand-in for Dynatrace. It answers questions to `key`, and takes
    /// events from `events_key` only. What it answers to a question is taught
    /// with the method `DQL` and the start of the question, up to its first
    /// comma or brace, such as `smartscapeNodes "SERVICE"`.
    ///
    /// # Panics
    ///
    /// Panics when no port can be bound on `127.0.0.1`.
    #[must_use]
    pub fn dynatrace(key: &str, events_key: &str) -> Self {
        let taught = Arc::new(Mutex::new(Taught::new()));
        let known = Arc::clone(&taught);
        let (key, events_key) = (key.to_string(), events_key.to_string());
        let stub = HttpStub::start_on_requests(move |request| {
            let of_events = path_of(request) == EVENTS;
            let wanted = if of_events { &events_key } else { &key };
            if token_of(request) != Some(wanted.as_str()) {
                return Reply::json(401, UNAUTHENTICATED);
            }
            if path_of(request) != EXECUTE {
                return next_reply(&known, request);
            }
            next_reply_to(&known, &("DQL".to_string(), question_of(request)), request)
        });
        let dynatrace = Self { stub, taught };
        for (question, records) in RECORDS {
            dynatrace.teach("DQL", question, [Self::records(records)]);
        }
        dynatrace.teach("POST", EVENTS, [Reply::json(201, EVENT_KEPT)]);
        dynatrace
    }

    /// The whole answer to a question: `records`, a JSON list, and no warning.
    #[must_use]
    pub fn records(records: &str) -> Reply {
        Self::records_with(records, "[]")
    }

    /// The answer to a question: `records` with `notifications`, both JSON
    /// lists.
    #[must_use]
    pub fn records_with(records: &str, notifications: &str) -> Reply {
        let body = format!(
            r#"{{"state":"SUCCEEDED","progress":100,"result":{{"records":{records},"types":[],
                "metadata":{{"grail":{{"scannedBytes":1024,"notifications":{notifications}}}}}}}}}"#
        );
        Reply::json(200, &body)
    }
}

/// The token in the head of `request`, after the word that says its kind.
fn token_of(request: &str) -> Option<&str> {
    let (kind, token) = header_of(request, "authorization")?.split_once(' ')?;
    ["Bearer", "Api-Token"].contains(&kind).then_some(token)
}

fn path_of(request: &str) -> &str {
    let target = request.split_whitespace().nth(1).unwrap_or_default();
    target.split('?').next().unwrap_or_default()
}

/// The start of the question in the body of `request`.
fn question_of(request: &str) -> String {
    let body = request.split("\r\n\r\n").nth(1).unwrap_or_default();
    let query = body.split(r#""query":""#).nth(1).unwrap_or_default();
    let start = query.split([',', '{']).next().unwrap_or_default();
    start.replace('\\', "").trim().to_string()
}

const EVENT_KEPT: &str =
    r#"{"reportCount":1,"eventIngestResults":[{"correlationId":"c-1","status":"OK"}]}"#;

/// The good answers: the start of the question, and the records.
const RECORDS: [(&str, &str); 5] = [
    (
        r#"smartscapeNodes "SERVICE""#,
        r#"[{"id":"SERVICE-01","name":"shop"},{"id":"SERVICE-02","name":"mail"}]"#,
    ),
    (
        r#"smartscapeNodes "*""#,
        r#"[{"id":"SERVICE-01","name":"shop"},{"id":"SERVICE-02","name":"mail"},
            {"id":"DB_DATABASE_POSTGRESQL-03","name":"orders"}]"#,
    ),
    (
        r#"smartscapeEdges "calls""#,
        r#"[{"source_id":"SERVICE-01","target_id":"SERVICE-02","target_type":"SERVICE"},
            {"source_id":"SERVICE-01","target_id":"DB_DATABASE_POSTGRESQL-03",
             "target_type":"DB_DATABASE_POSTGRESQL"}]"#,
    ),
    (
        "fetch dt.davis.problems",
        r#"[{"event.id":"-71_1798435800000V2","display_id":"P-1","event.name":"Shop is slow",
             "event.category":"SLOWDOWN","event.start":"2026-12-28T05:30:00.000000000Z",
             "maintenance.is_under_maintenance":false,
             "root_cause.smartscape_entity":"SERVICE-01",
             "smartscape.affected_entities":["SERVICE-01","SERVICE-02"]}]"#,
    ),
    ("timeseries", "[]"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_known_by_its_start_and_a_token_by_what_follows_its_kind() {
        let request = "POST /platform/storage/query/v1/query:execute?x=1 HTTP/1.1\r\n\
                       Authorization: Bearer abc\r\n\r\n\
                       {\"query\":\"smartscapeNodes \\\"SERVICE\\\", from:-1h\"}";

        assert_eq!(question_of(request), r#"smartscapeNodes "SERVICE""#);
        assert_eq!(path_of(request), EXECUTE);
        assert_eq!(token_of(request), Some("abc"));
        assert_eq!(token_of("GET / HTTP/1.1\r\nAuthorization: abc\r\n"), None);
    }
}
