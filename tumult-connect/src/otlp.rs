//! A finished run as one OTLP span, for a tool that has no route to mark a
//! run. It goes out as JSON over HTTP.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::client::Client;
use crate::problem::Problem;
use crate::source::RunMark;

/// Where OTLP over HTTP takes spans.
const TRACES: &str = "/v1/traces";

/// The name of the span of a run. It is the same for each run: the title
/// is an attribute.
const SPAN_NAME: &str = "tumult.run";

/// Tell the server of `client` of `run`.
pub(crate) async fn send_run(
    client: &Client,
    run: &RunMark,
    kronika: Option<&Url>,
) -> Result<(), Problem> {
    kept(&client.give(TRACES, &spans_of(run, kronika)).await?)
}

/// Whether the server of `client` takes spans: it is sent none.
pub(crate) async fn check(client: &Client) -> Result<(), Problem> {
    let nothing = json!({"resourceSpans": []});
    kept(&client.give(TRACES, &nothing).await?)
}

/// Whether the server kept every span: it answers that it took a request
/// also when it refused what is in it.
fn kept(answer: &Value) -> Result<(), Problem> {
    let refused = &answer["partialSuccess"]["rejectedSpans"];
    // JSON of protobuf writes a 64-bit number as text.
    let none = match refused {
        Value::Null => true,
        Value::String(count) => count == "0",
        count => count.as_u64() == Some(0),
    };
    if none {
        return Ok(());
    }
    Err(Problem::NotKept)
}

/// The export request with the one span of `run`. Its ids are made from the
/// id of the run, so a run that is sent twice is one trace.
fn spans_of(run: &RunMark, kronika: Option<&Url>) -> Value {
    let hash = Sha256::digest(format!("tumult.run\0{}", run.run_id));
    let link = kronika.map(|base| page_of(base, &run.run_id));
    let attributes = [
        ("resilience.experiment.id", Some(run.run_id.as_str())),
        ("resilience.experiment.name", Some(run.title.as_str())),
        ("resilience.target.system", run.target.as_deref()),
        (
            "resilience.target.environment",
            Some(run.environment.as_str()),
        ),
        ("resilience.fault.type", run.fault.as_deref()),
        ("resilience.outcome.status", Some(run.outcome.as_str())),
        ("tumult.run.url", link.as_deref()),
    ];
    // 1 is OK and 2 is ERROR.
    let status = if run.outcome == "completed" { 1 } else { 2 };
    json!({"resourceSpans": [{
        "resource": {"attributes": [
            attribute("service.name", "tumult"),
            attribute("deployment.environment.name", &run.environment),
        ]},
        "scopeSpans": [{
            "scope": {"name": "tumult-connect", "version": env!("CARGO_PKG_VERSION")},
            "spans": [{
                "traceId": hex(&hash[..16]),
                "spanId": hex(&hash[16..24]),
                "name": SPAN_NAME,
                "kind": 1,
                "startTimeUnixNano": nanos(run.started_at),
                "endTimeUnixNano": nanos(run.ended_at),
                "attributes": attributes
                    .into_iter()
                    .filter_map(|(name, value)| Some(attribute(name, value?)))
                    .collect::<Vec<_>>(),
                "status": {"code": status},
            }],
        }],
    }]})
}

/// `bytes` in lower-case hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a String can not fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn attribute(name: &str, value: &str) -> Value {
    json!({"key": name, "value": {"stringValue": value}})
}

/// `at` as OTLP writes it in JSON: nanoseconds, as text.
fn nanos(at: DateTime<Utc>) -> String {
    at.timestamp_nanos_opt().unwrap_or_default().to_string()
}

/// The page of the run `run_id` in the Krönika at `base`.
pub(crate) fn page_of(base: &Url, run_id: &str) -> String {
    let mut page = base.clone();
    if let Ok(mut path) = page.path_segments_mut() {
        path.pop_if_empty().extend(["experiments", run_id]);
    }
    page.into()
}
