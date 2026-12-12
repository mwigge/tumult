//! The values of the fields: how a value of each kind is read from JSON
//! and written back.

use std::ops::RangeInclusive;

use chrono::{DateTime, NaiveDateTime};
use serde_json::Value;

use super::{FieldKind, FieldValue, TEXT_MAX_CHARS};
use crate::compliance::lei_is_valid;

/// How a time is written: UTC, to the second.
const TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";

pub(super) const TIME_REASON: &str = "is not a UTC time like 2026-03-02T08:10:00Z";

const DURATION_REASON: &str = "is not a duration like 01:05:30 (days, hours, minutes)";

const MINUTES_A_DAY: u32 = 24 * 60;

/// The value of a field of `kind`, or `None` for a field Tumult does not
/// keep, whose value is never read.
pub(super) fn parse_value(kind: FieldKind, value: &Value) -> Result<Option<FieldValue>, String> {
    let parsed = match kind {
        FieldKind::NotStored => return Ok(None),
        FieldKind::Text => FieldValue::Text(text(value)?),
        FieldKind::Time => {
            FieldValue::Time(value.as_str().and_then(parse_time).ok_or(TIME_REASON)?)
        }
        FieldKind::Duration => FieldValue::Duration(
            value
                .as_str()
                .and_then(parse_duration)
                .ok_or(DURATION_REASON)?,
        ),
        FieldKind::Choice(list) => FieldValue::Choice(choice(list, value)?),
        FieldKind::Choices(list) => FieldValue::Choices(choices(list, value)?),
        FieldKind::Flag => FieldValue::Flag(value.as_bool().ok_or("is not true or false")?),
        FieldKind::Count => {
            FieldValue::Count(value.as_u64().ok_or("is not a whole number of 0 or more")?)
        }
        FieldKind::Percent => FieldValue::Number(
            value
                .as_f64()
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or("is not a percentage from 0 to 100")?,
        ),
        FieldKind::Amount => FieldValue::Number(
            value
                .as_f64()
                .filter(|n| *n >= 0.0)
                .ok_or("is not an amount of 0 or more")?,
        ),
        FieldKind::Lei => FieldValue::Lei(lei(value)?),
    };
    Ok(Some(parsed))
}

impl FieldValue {
    /// The value as JSON, as a file writes it. A time is written to the
    /// second and a duration with two digits of days at least.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Text(text) | Self::Lei(text) => Value::from(text.as_str()),
            Self::Time(ns) => Value::from(time_text(*ns)),
            Self::Duration(minutes) => Value::from(duration_text(*minutes)),
            Self::Choice(item) => Value::from(*item),
            Self::Choices(items) => Value::from(items.clone()),
            Self::Flag(flag) => Value::from(*flag),
            Self::Count(count) => Value::from(*count),
            Self::Number(number) => Value::from(*number),
        }
    }
}

/// Check that `text` is not empty and not longer than the limit.
pub(super) fn check_text(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("is empty".into());
    }
    if text.chars().count() > TEXT_MAX_CHARS {
        return Err(format!("is longer than {TEXT_MAX_CHARS} characters"));
    }
    Ok(())
}

fn text(value: &Value) -> Result<String, String> {
    let Some(text) = value.as_str() else {
        return Err("is not text".into());
    };
    check_text(text)?;
    Ok(text.to_string())
}

/// Check that `lei` is a LEI with valid check digits.
pub(super) fn check_lei(lei: &str) -> Result<(), String> {
    if lei_is_valid(lei) {
        return Ok(());
    }
    Err(format!("'{lei}' is not a LEI with valid check digits"))
}

fn lei(value: &Value) -> Result<String, String> {
    let Some(lei) = value.as_str() else {
        return Err("is not text".into());
    };
    check_lei(lei)?;
    Ok(lei.to_string())
}

fn choice(list: &'static [&'static str], value: &Value) -> Result<&'static str, String> {
    let Some(text) = value.as_str() else {
        return Err("is not text".into());
    };
    list.iter()
        .copied()
        .find(|item| *item == text)
        .ok_or_else(|| format!("'{text}' is not one of the values of the field"))
}

fn choices(list: &'static [&'static str], value: &Value) -> Result<Vec<&'static str>, String> {
    let Some(items) = value.as_array() else {
        return Err("is not a list".into());
    };
    let mut picked = Vec::with_capacity(items.len());
    for item in items {
        let item = choice(list, item)?;
        if picked.contains(&item) {
            return Err(format!("lists '{item}' twice"));
        }
        picked.push(item);
    }
    Ok(picked)
}

/// The nanoseconds since the Unix epoch of a time written as
/// `YYYY-MM-DDThh:mm:ssZ`, or `None` for any other text.
pub(super) fn parse_time(text: &str) -> Option<i64> {
    let ns = NaiveDateTime::parse_from_str(text, TIME_FORMAT)
        .ok()?
        .and_utc()
        .timestamp_nanos_opt()?;
    (time_text(ns) == text).then_some(ns)
}

/// A time as a file writes it.
pub(super) fn time_text(ns: i64) -> String {
    DateTime::from_timestamp_nanos(ns)
        .format(TIME_FORMAT)
        .to_string()
}

/// The minutes of a duration written as `DD:HH:MM`, with one to three
/// digits of days, or `None` for any other text.
fn parse_duration(text: &str) -> Option<u32> {
    let mut parts = text.split(':');
    let days = digits(parts.next()?, 1..=3)?;
    let hours = digits(parts.next()?, 2..=2).filter(|hours| *hours < 24)?;
    let minutes = digits(parts.next()?, 2..=2).filter(|minutes| *minutes < 60)?;
    if parts.next().is_some() {
        return None;
    }
    Some(days * MINUTES_A_DAY + hours * 60 + minutes)
}

/// The number written in `part`, when it is digits only and its length is
/// one of `lengths`.
fn digits(part: &str, lengths: RangeInclusive<usize>) -> Option<u32> {
    let digits_only = part.bytes().all(|byte| byte.is_ascii_digit());
    if !digits_only || !lengths.contains(&part.len()) {
        return None;
    }
    part.parse().ok()
}

/// A duration as a file writes it.
fn duration_text(minutes: u32) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        minutes / MINUTES_A_DAY,
        minutes / 60 % 24,
        minutes % 60
    )
}
