//! A finished run as one annotation of Grafana, with its start and its end.
//! It belongs to no dashboard: a dashboard shows it when it asks for the tag
//! `tumult`.
//!
//! Grafana takes the same annotation twice. So each has the id of its run as
//! a tag, and Tumult looks for that tag before it makes one: a run whose
//! answer was lost, or that the daemon did not note before it stopped, is
//! found and not made again.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::client::Client;
use crate::otlp::{hex, page_of};
use crate::outside::OutsideText;
use crate::problem::Problem;
use crate::source::RunMark;

const MARKS: &str = "/api/annotations";

/// What the key may do, each right with the things it holds for.
const RIGHTS: &str = "/api/access-control/user/permissions";

/// The things of a right that hold for an annotation of no dashboard.
const EVERYWHERE: [&str; 4] = [
    "annotations:type:organization",
    "annotations:type:*",
    "annotations:*",
    "*",
];

/// The longest value of a tag. Grafana keeps 100 characters of one, and 500
/// of all tags together.
const LONGEST_VALUE: usize = 64;

/// Make the mark of `run`, unless Grafana has it.
pub(super) async fn make(
    client: &Client,
    run: &RunMark,
    kronika: Option<&Url>,
) -> Result<(), Problem> {
    if is_there(client, run).await.map_err(may_not_write)? {
        return Ok(());
    }
    let answer = client.give(MARKS, &mark_of(run, kronika)).await;
    let id = answer.map_err(may_not_write)?["id"].as_u64();
    if id.is_some_and(|id| id > 0) {
        return Ok(());
    }
    Err(Problem::NotKept)
}

/// Whether the key may look for a mark and make one: it makes none.
pub(super) async fn check(client: &Client) -> Result<(), Problem> {
    let rights = client.get(RIGHTS, &[]).await.map_err(may_not_write)?;
    let rights = rights.as_object().ok_or(Problem::OtherForm)?;
    let may = |right: &str| {
        let things = rights.get(right).and_then(Value::as_array);
        let mut things = things.into_iter().flatten().filter_map(Value::as_str);
        things.any(|thing| EVERYWHERE.contains(&thing))
    };
    if may("annotations:read") && may("annotations:create") {
        return Ok(());
    }
    Err(Problem::MayNotWrite)
}

/// `problem`, in the words for a key that should write.
fn may_not_write(problem: Problem) -> Problem {
    match problem {
        Problem::NotAllowed => Problem::MayNotWrite,
        other => other,
    }
}

async fn is_there(client: &Client, run: &RunMark) -> Result<bool, Problem> {
    let (from, to) = times_of(run);
    let query = [
        ("from", from.to_string()),
        ("to", to.to_string()),
        ("tags", tag_of_run(&run.run_id)),
        ("limit", "1".to_owned()),
    ];
    let query = query
        .each_ref()
        .map(|(name, value)| (*name, value.as_str()));
    let found = client.get(MARKS, &query).await?;
    let found = found.as_array().ok_or(Problem::OtherForm)?;
    Ok(!found.is_empty())
}

/// The start and the end of `run`, in milliseconds.
fn times_of(run: &RunMark) -> (i64, i64) {
    let end = run.ended_at.timestamp_millis();
    (run.started_at.timestamp_millis(), end)
}

fn mark_of(run: &RunMark, kronika: Option<&Url>) -> Value {
    let (time, time_end) = times_of(run);
    let service = run.target.as_deref();
    let fault = run.fault.as_deref();
    let parts = [
        ("Environment", "environment", Some(run.environment.as_str())),
        ("Service", "service", service),
        ("Fault", "fault", fault),
        ("Outcome", "outcome", Some(run.outcome.as_str())),
    ];
    let mut tags = vec!["tumult".to_owned(), tag_of_run(&run.run_id)];
    let mut lines = vec![format!("Tumult: {}", shown(&run.title))];
    for (title, tag, value) in parts {
        let Some(value) = value else { continue };
        lines.push(format!("{title}: {}", shown(value)));
        tags.extend(tag_with(tag, value));
    }
    if let Some(base) = kronika {
        let page = shown_whole(&page_of(base, &run.run_id));
        lines.push(format!("<a href=\"{page}\">Open the run in Krönika</a>"));
    }
    json!({"time": time, "timeEnd": time_end, "tags": tags, "text": lines.join("\n")})
}

/// The tag that only the run `run_id` has. An id that Grafana would cut or
/// change stands there as its hash.
fn tag_of_run(run_id: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
    if (1..=LONGEST_VALUE).contains(&run_id.len()) && run_id.bytes().all(plain) {
        return format!("tumult-run:{run_id}");
    }
    let hash = Sha256::digest(run_id);
    format!("tumult-run:{}", hex(&hash[..16]))
}

/// The tag `name:value`, `None` when nothing of `value` can be shown.
/// Grafana ends a value at a colon.
fn tag_with(name: &str, value: &str) -> Option<String> {
    let value = OutsideText::new(value).to_string().replace(':', "-");
    let value: String = value.chars().take(LONGEST_VALUE).collect();
    let value = value.trim();
    (!value.is_empty()).then(|| format!("{name}:{value}"))
}

/// `text` for a mark: short, and with nothing that Grafana could take for
/// HTML, which it shows in a mark.
fn shown(text: &str) -> String {
    shown_whole(OutsideText::new(text).as_str())
}

fn shown_whole(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
