//! The message that Alertmanager and Grafana send, and the alerts that a
//! connector finds in its tool, read into the alerts the lake keeps. Every
//! text of them comes from outside: it is cut to a length, loses its hidden
//! characters and is never more than text.

use std::collections::BTreeMap;

use chrono::DateTime;
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_intelligence::sanitise::outside_text;
use tumult_lake::{AlertNotice, AlertSource, CLOCK_SKEW, EARLIEST_SIGHT_NS};

use super::settings::AlertLabels;

/// The most alerts of one message that are kept.
pub const MAX_ALERTS: usize = 1000;

/// The most labels of one alert that are kept.
const MAX_LABELS: usize = 40;

/// The longest name of an alert, a service or a label, in characters.
const MAX_NAME_CHARS: usize = 128;

/// The longest severity, in characters.
const MAX_SEVERITY_CHARS: usize = 32;

/// The longest summary or value of a label, in characters.
const MAX_LINE_CHARS: usize = 256;

/// The longest description, in characters.
const MAX_DESCRIPTION_CHARS: usize = 1024;

/// The longest link, in bytes. A longer one is left out.
const MAX_LINK_BYTES: usize = 1024;

/// The longest fingerprint, in bytes. Alertmanager and Grafana send 16.
const MAX_FINGERPRINT_BYTES: usize = 64;

/// What the name of an alert is when its labels give none.
const NO_NAME: &str = "alert without a name";

/// Words in the name of a label whose value is not kept.
const SECRET_WORDS: [&str; 5] = ["password", "passwd", "secret", "token", "apikey"];

/// What stands in the place of the value of such a label.
const HIDDEN: &str = "(hidden)";

/// The body of the webhook. A field that is not read here may be new, and is
/// left alone.
#[derive(Deserialize)]
struct Body {
    version: String,
    alerts: Vec<Alert>,
    #[serde(default, rename = "truncatedAlerts")]
    truncated: u64,
}

/// One alert of the body.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Alert {
    status: String,
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
    #[serde(default)]
    annotations: Option<BTreeMap<String, String>>,
    starts_at: String,
    #[serde(default)]
    ends_at: Option<String>,
    #[serde(default, rename = "generatorURL")]
    generator_url: Option<String>,
    fingerprint: String,
}

/// An alert that a connector found in its tool, as the tool gave it.
#[derive(Debug, Clone, Default)]
pub struct FoundAlert {
    /// What the tool calls the set of labels of the alert.
    pub fingerprint: String,
    /// The labels.
    pub labels: Option<BTreeMap<String, String>>,
    /// The texts for a person.
    pub annotations: Option<BTreeMap<String, String>>,
    /// When it started, as RFC 3339.
    pub starts_at: String,
    /// When it ended, as RFC 3339; `None` while it is open.
    pub ended_at: Option<String>,
    /// The page of its rule.
    pub link: Option<String>,
}

/// The alerts of `found` as the lake keeps them, by the rules of a message:
/// those that name another environment than `environment` or that can not be
/// read are left out, and so are all past the first [`MAX_ALERTS`]. The
/// second value is how many were left out.
#[must_use]
pub fn found_alerts(
    found: Vec<FoundAlert>,
    source: AlertSource,
    environment: &str,
    labels: &AlertLabels,
    now_ns: i64,
) -> (Vec<AlertNotice>, usize) {
    let alerts: Vec<Alert> = found
        .into_iter()
        .map(|alert| Alert {
            status: match alert.ended_at {
                Some(_) => "resolved".to_owned(),
                None => "firing".to_owned(),
            },
            labels: alert.labels,
            annotations: alert.annotations,
            starts_at: alert.starts_at,
            ends_at: alert.ended_at,
            generator_url: alert.link,
            fingerprint: alert.fingerprint,
        })
        .collect();
    let message = kept(&alerts, source, environment, labels, now_ns);
    (message.notices, message.skipped)
}

/// Why an alert is not kept, in words for the person who set up the sender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Skipped {
    /// It names another environment than the token it came with.
    OtherEnvironment(String),
    /// It can not be read.
    Unreadable(String),
}

impl Skipped {
    /// The reason, as text.
    pub(super) fn reason(&self) -> &str {
        match self {
            Self::OtherEnvironment(reason) | Self::Unreadable(reason) => reason,
        }
    }
}

/// What a message holds.
#[derive(Debug, Default)]
pub(super) struct Message {
    /// The alerts to keep.
    pub(super) notices: Vec<AlertNotice>,
    /// How many alerts are not kept.
    pub(super) skipped: usize,
    /// Why the first of them is not.
    pub(super) why: Option<Skipped>,
    /// How many alerts the sender cut out of the message itself.
    pub(super) truncated: u64,
}

impl Message {
    fn skip(&mut self, alerts: usize, why: Skipped) {
        self.skipped += alerts;
        self.why.get_or_insert(why);
    }
}

/// Read the message `body` that came at `now_ns` with a token for the alerts
/// of `environment`.
///
/// # Errors
/// A text for the sender when the body is not one of the two forms.
pub(super) fn read(
    body: &[u8],
    environment: &str,
    labels: &AlertLabels,
    now_ns: i64,
) -> Result<Message, String> {
    let body: Body = serde_json::from_slice(body).map_err(|e| {
        format!(
            "this is not a message of Alertmanager or Grafana: {e}. If the receiver has a payload \
             or a template of its own, remove it, so that the standard message is sent"
        )
    })?;
    let source = match body.version.as_str() {
        "4" => AlertSource::Alertmanager,
        "1" => AlertSource::Grafana,
        other => {
            let other = outside_text(other, MAX_SEVERITY_CHARS);
            return Err(format!(
                "this message has the version {other:?}. Tumult reads version 4 of Alertmanager \
                 and version 1 of Grafana"
            ));
        }
    };
    Ok(Message {
        truncated: body.truncated,
        ..kept(&body.alerts, source, environment, labels, now_ns)
    })
}

/// The alerts of `alerts` to keep, and how many are not.
fn kept(
    alerts: &[Alert],
    source: AlertSource,
    environment: &str,
    labels: &AlertLabels,
    now_ns: i64,
) -> Message {
    let mut message = Message::default();
    let over = alerts.len().saturating_sub(MAX_ALERTS);
    for alert in alerts.iter().take(MAX_ALERTS) {
        match alert.notice(source, environment, labels, now_ns) {
            Ok(notice) => message.notices.push(notice),
            Err(why) => message.skip(1, why),
        }
    }
    if over > 0 {
        let reason = format!(
            "at most {MAX_ALERTS} alerts of one message are kept. Set max_alerts of the receiver \
             to {MAX_ALERTS}, or send smaller groups"
        );
        message.skip(over, Skipped::Unreadable(reason));
    }
    message
}

impl Alert {
    /// The alert as the lake keeps it.
    fn notice(
        &self,
        source: AlertSource,
        environment: &str,
        names: &AlertLabels,
        now_ns: i64,
    ) -> Result<AlertNotice, Skipped> {
        self.check_environment(environment, names)?;
        let started_at_ns = time(&self.starts_at, now_ns).ok_or_else(|| {
            unreadable("startsAt is no time between the year 2000 and now, by the clock of Tumult")
        })?;
        Ok(AlertNotice {
            source,
            environment: environment.to_owned(),
            fingerprint: self.fingerprint()?.to_owned(),
            name: self
                .label("alertname")
                .map_or_else(|| NO_NAME.to_owned(), |name| name_text(&name)),
            service: names.service(&self.labels()).map(|name| name_text(&name)),
            severity: self
                .label("severity")
                .map(|text| outside_text(&text, MAX_SEVERITY_CHARS).to_lowercase()),
            summary: self.annotation("summary", MAX_LINE_CHARS),
            started_at_ns,
            resolved_at_ns: self.ended_at(started_at_ns, now_ns),
            sent_json: self.sent().to_string(),
        })
    }

    /// The labels, by name.
    fn labels(&self) -> BTreeMap<&str, &str> {
        texts(self.labels.as_ref())
    }

    /// The label `name`, when it says something.
    fn label(&self, name: &str) -> Option<String> {
        said(self.labels().get(name)?)
    }

    /// The annotation `name`, at most `max_chars` of it.
    fn annotation(&self, name: &str, max_chars: usize) -> Option<String> {
        let annotations = texts(self.annotations.as_ref());
        said(annotations.get(name)?).map(|text| outside_text(&text, max_chars))
    }

    /// Refuse an alert whose labels name another environment.
    fn check_environment(&self, environment: &str, names: &AlertLabels) -> Result<(), Skipped> {
        let Some(named) = names.environment(&self.labels()) else {
            return Ok(());
        };
        if named == environment {
            return Ok(());
        }
        let named = name_text(&named);
        Err(Skipped::OtherEnvironment(format!(
            "an alert names the environment {named}, and this token is for the alerts of \
             {environment}. Send each environment with a token of its own"
        )))
    }

    /// The fingerprint: letters and digits, as both senders make it.
    fn fingerprint(&self) -> Result<&str, Skipped> {
        let print = self.fingerprint.as_str();
        let plain = print.bytes().all(|b| b.is_ascii_alphanumeric());
        if print.is_empty() || print.len() > MAX_FINGERPRINT_BYTES || !plain {
            return Err(unreadable("an alert has no fingerprint that can be read"));
        }
        Ok(print)
    }

    /// When the alert ended: `None` while it fires. An end that is no time,
    /// is before the start or is still to come is the time of the notice.
    fn ended_at(&self, started_at_ns: i64, now_ns: i64) -> Option<i64> {
        if self.status != "resolved" {
            return None;
        }
        let said = self.ends_at.as_deref().and_then(|at| time(at, now_ns));
        Some(said.filter(|at| *at >= started_at_ns).unwrap_or(now_ns))
    }

    /// What the source sent of the alert, bounded: the labels, the
    /// description and the links that can be shown.
    fn sent(&self) -> Value {
        let labels: BTreeMap<String, String> = self
            .labels()
            .into_iter()
            .take(MAX_LABELS)
            .map(|(name, value)| (name_text(name), label_value(name, value)))
            .collect();
        let annotations = texts(self.annotations.as_ref());
        json!({
            "labels": labels,
            "description": self.annotation("description", MAX_DESCRIPTION_CHARS),
            "runbook_url": annotations.get("runbook_url").and_then(|url| link(url)),
            "source_url": self.generator_url.as_deref().and_then(link),
        })
    }
}

fn unreadable(reason: &str) -> Skipped {
    Skipped::Unreadable(reason.to_owned())
}

/// `map` with its texts borrowed; empty when there is none.
fn texts(map: Option<&BTreeMap<String, String>>) -> BTreeMap<&str, &str> {
    map.into_iter()
        .flatten()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

/// `text` without the space around it, `None` when nothing is left.
pub(super) fn said(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// `text` as a name: short, with no hidden character.
fn name_text(text: &str) -> String {
    outside_text(text, MAX_NAME_CHARS)
}

/// The value of the label `name` as it is kept.
fn label_value(name: &str, value: &str) -> String {
    let plain: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    if SECRET_WORDS.iter().any(|word| plain.contains(word)) {
        return HIDDEN.to_owned();
    }
    outside_text(value, MAX_LINE_CHARS)
}

/// The time `text` in unix nanoseconds, when it lies between 2000 and as far
/// ahead of `now_ns` as two honest clocks differ.
fn time(text: &str, now_ns: i64) -> Option<i64> {
    let at = DateTime::parse_from_rfc3339(text)
        .ok()?
        .timestamp_nanos_opt()?;
    let skew = i64::try_from(CLOCK_SKEW.as_nanos()).unwrap_or(i64::MAX);
    (at >= EARLIEST_SIGHT_NS && at <= now_ns.saturating_add(skew)).then_some(at)
}

/// `url` when it is a web link that is safe to show: short, with no hidden
/// character, no space and no user or password in it. It is never fetched.
fn link(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let clean = outside_text(url, MAX_LINK_BYTES) == url;
    let whole = url.len() <= MAX_LINK_BYTES && !url.contains(char::is_whitespace);
    (clean && whole && !host.is_empty() && !host.contains(['@', '\\'])).then(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: i64 = 1_000_000_000;

    #[test]
    fn a_time_lies_between_2000_and_five_minutes_ahead_of_the_clock() {
        let now = 1_795_000_000 * NS;
        let at = |ns: i64| time(&DateTime::from_timestamp_nanos(ns).to_rfc3339(), now);
        let latest = now + 300 * NS;
        assert_eq!(at(latest), Some(latest));
        assert_eq!(at(latest + 1), None);
        assert_eq!(at(EARLIEST_SIGHT_NS), Some(EARLIEST_SIGHT_NS));
        assert_eq!(at(EARLIEST_SIGHT_NS - 1), None);
        assert_eq!(time("2026-11-18", now), None);
    }

    #[test]
    fn a_link_is_a_short_web_link_with_no_password_in_it() {
        let kept = |url: &str| link(url).as_deref() == Some(url);
        assert!(kept("https://prometheus.example.com/graph?g0.expr=a@b"));
        assert!(kept("http://127.0.0.1:9090"));
        let longest = format!("http://a/{}", "x".repeat(MAX_LINK_BYTES - 9));
        assert!(kept(&longest));
        for bad in [
            &format!("{longest}x"),
            "javascript:alert(1)",
            "ftp://example.com",
            "https://",
            "https:///path",
            "https://user:secret@example.com/",
            "https://example.com\\@other.example.com",
            "https://example.com/a b",
            "https://example.com/\u{202e}",
            "",
        ] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_value_of_a_label_that_names_a_secret_is_hidden() {
        for name in ["token", "API_KEY", "api-key", "db.password", "clientSecret"] {
            assert_eq!(label_value(name, "x"), HIDDEN, "{name}");
        }
        assert_eq!(label_value("pod", "x"), "x");
    }

    fn alert(fingerprint: &str) -> Alert {
        Alert {
            status: "resolved".into(),
            labels: None,
            annotations: None,
            starts_at: "2026-11-18T11:06:40Z".into(),
            ends_at: None,
            generator_url: None,
            fingerprint: fingerprint.into(),
        }
    }

    #[test]
    fn a_fingerprint_is_letters_and_digits_and_not_long() {
        let longest = "a1".repeat(MAX_FINGERPRINT_BYTES / 2);
        assert_eq!(alert(&longest).fingerprint(), Ok(longest.as_str()));
        for bad in ["", "a b", "a/b", &format!("{longest}0")] {
            assert!(alert(bad).fingerprint().is_err(), "{bad}");
        }
    }

    #[test]
    fn an_alert_may_end_when_it_starts_but_not_before() {
        let (start, now) = (1_795_000_000 * NS, 1_795_000_900 * NS);
        let mut alert = alert("a1");
        alert.ends_at = Some("2026-11-18T11:06:40Z".into());
        assert_eq!(alert.ended_at(start, now), Some(start));
        alert.ends_at = Some("2026-11-18T11:06:39Z".into());
        assert_eq!(alert.ended_at(start, now), Some(now));
        alert.status = "firing".into();
        assert_eq!(alert.ended_at(start, now), None);
    }

    #[test]
    fn an_alert_with_no_labels_has_a_name_that_says_so() {
        let names = AlertLabels::default();
        let now = 1_795_000_900 * NS;
        let notice = alert("a1").notice(AlertSource::Grafana, "dev", &names, now);
        let notice = notice.unwrap();
        assert_eq!(notice.name, NO_NAME);
        assert_eq!((notice.service, notice.severity), (None, None));
    }
}
