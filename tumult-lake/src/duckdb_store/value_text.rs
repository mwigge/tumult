//! How a value of a query reads as the text of a cell of
//! [`AnalyticsStore::query`](super::AnalyticsStore::query).
//!
//! A number prints its digits, and a date and a time print in ISO form,
//! such as `2026-01-01 10:00:00`. A time with a zone prints in UTC. A
//! list prints as `[1, 2]`, a struct as `{'a': 1}` and a map as
//! `{'k'=2}`. A text inside them is quoted, as in SQL.

use std::fmt::Write as _;

use duckdb::types::{TimeUnit, Value};

/// `value` as the text of a cell: a text as it is.
pub(super) fn cell(value: &Value) -> String {
    match value {
        Value::Text(text) | Value::Enum(text) => text.clone(),
        Value::Union(inner) => cell(inner),
        other => item(other),
    }
}

/// `value` as an item of a list, a struct or a map: a text is quoted.
fn item(value: &Value) -> String {
    match value {
        Value::Null => "NULL".to_string(),
        Value::Boolean(b) => b.to_string(),
        Value::TinyInt(n) => n.to_string(),
        Value::SmallInt(n) => n.to_string(),
        Value::Int(n) => n.to_string(),
        Value::BigInt(n) => n.to_string(),
        Value::HugeInt(n) => n.to_string(),
        Value::UTinyInt(n) => n.to_string(),
        Value::USmallInt(n) => n.to_string(),
        Value::UInt(n) => n.to_string(),
        Value::UBigInt(n) => n.to_string(),
        Value::UHugeInt(n) => n.to_string(),
        Value::Float(f) => format!("{f:.2}"),
        Value::Double(f) => format!("{f:.4}"),
        Value::Decimal(d) => d.to_string(),
        Value::Text(text) | Value::Enum(text) => quoted(text),
        Value::Blob(bytes) | Value::Geometry(bytes) => blob(bytes),
        Value::Date32(days) => date(*days),
        Value::Timestamp(unit, ticks) => timestamp(*unit, *ticks),
        Value::Time64(unit, ticks) => clock(ticks.saturating_mul(nanos_per_tick(*unit))),
        Value::Interval {
            months,
            days,
            nanos,
        } => interval(*months, *days, *nanos),
        Value::List(items) | Value::Array(items) => {
            format!("[{}]", joined(items.iter().map(item)))
        }
        Value::Struct(fields) => format!(
            "{{{}}}",
            joined(
                fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", quoted(k), item(v)))
            )
        ),
        Value::Map(entries) => format!(
            "{{{}}}",
            joined(
                entries
                    .iter()
                    .map(|(k, v)| format!("{}={}", item(k), item(v)))
            )
        ),
        Value::Union(inner) => item(inner),
        // A kind of value that this version of duckdb-rs does not have.
        other => format!("{other:?}"),
    }
}

fn joined(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(", ")
}

/// `text` in single quotes, with each quote in it doubled.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// `bytes` as `DuckDB` prints a blob: a printable ASCII byte as it is, the
/// backslash and any other byte as `\xHH`.
fn blob(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, &b| {
        if (b' '..=b'~').contains(&b) && b != b'\\' {
            text.push(char::from(b));
        } else {
            let _ = write!(text, "\\x{b:02X}");
        }
        text
    })
}

/// A date `days` after 1970-01-01, as `YYYY-MM-DD`. The endless dates of
/// `DuckDB` print as `infinity` and `-infinity`, and a date too far for
/// the calendar as its number of days.
fn date(days: i32) -> String {
    if days == i32::MAX {
        return "infinity".to_string();
    }
    if days == -i32::MAX {
        return "-infinity".to_string();
    }
    chrono::DateTime::from_timestamp(i64::from(days) * 86_400, 0).map_or_else(
        || format!("{days} days from 1970-01-01"),
        |day| day.format("%Y-%m-%d").to_string(),
    )
}

/// A point in time `ticks` of `unit` after 1970, as
/// `YYYY-MM-DD HH:MM:SS` and the fraction of a second when there is one.
/// The endless times print as `infinity` and `-infinity`, and a time too
/// far for the calendar as its number of ticks.
fn timestamp(unit: TimeUnit, ticks: i64) -> String {
    if ticks == i64::MAX {
        return "infinity".to_string();
    }
    if ticks == -i64::MAX {
        return "-infinity".to_string();
    }
    let per_second = 1_000_000_000 / nanos_per_tick(unit);
    let nanos = ticks.rem_euclid(per_second) * nanos_per_tick(unit);
    let time = u32::try_from(nanos)
        .ok()
        .and_then(|nanos| chrono::DateTime::from_timestamp(ticks.div_euclid(per_second), nanos));
    let Some(time) = time else {
        return format!("{ticks} {} from 1970-01-01", unit_name(unit));
    };
    format!(
        "{}{}",
        time.format("%Y-%m-%d %H:%M:%S"),
        fraction(nanos.unsigned_abs())
    )
}

fn nanos_per_tick(unit: TimeUnit) -> i64 {
    match unit {
        TimeUnit::Second => 1_000_000_000,
        TimeUnit::Millisecond => 1_000_000,
        TimeUnit::Microsecond => 1_000,
        TimeUnit::Nanosecond => 1,
    }
}

fn unit_name(unit: TimeUnit) -> &'static str {
    match unit {
        TimeUnit::Second => "seconds",
        TimeUnit::Millisecond => "milliseconds",
        TimeUnit::Microsecond => "microseconds",
        TimeUnit::Nanosecond => "nanoseconds",
    }
}

/// `nanos` as a clock, `HH:MM:SS` and the fraction of a second when there
/// is one, with a minus before a time back.
fn clock(nanos: i64) -> String {
    let sign = if nanos < 0 { "-" } else { "" };
    let n = nanos.unsigned_abs();
    let hours = n / 3_600_000_000_000;
    let minutes = n / 60_000_000_000 % 60;
    let seconds = n / 1_000_000_000 % 60;
    format!(
        "{sign}{hours:02}:{minutes:02}:{seconds:02}{}",
        fraction(n % 1_000_000_000)
    )
}

/// The fraction of a second of `nanos` without its trailing zeros, such
/// as `.25`. Nothing for a whole second.
fn fraction(nanos: u64) -> String {
    if nanos == 0 {
        return String::new();
    }
    format!(".{nanos:09}").trim_end_matches('0').to_string()
}

/// An interval as `DuckDB` prints it, such as
/// `1 year 2 months 3 days 04:05:06`. The clock is left out when it is
/// zero and a part comes before it.
fn interval(months: i32, days: i32, nanos: i64) -> String {
    let parts = [(months / 12, "year"), (months % 12, "month"), (days, "day")];
    let mut text: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, unit)| {
            let plural = if n.abs() == 1 { "" } else { "s" };
            format!("{n} {unit}{plural}")
        })
        .collect();
    if nanos != 0 || text.is_empty() {
        text.push(clock(nanos));
    }
    text.join(" ")
}
