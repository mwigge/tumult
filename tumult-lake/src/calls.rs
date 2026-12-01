//! The calls between services that the spans of a window show: a span
//! whose parent belongs to another service is a call from the service of
//! the parent to its own. The Star Map draws them as `calls` edges, and
//! `tumult topology suggest` proposes those the declared topology lacks.
//! Both read them with [`service_calls_sql`], so a suggestion stands on the
//! calls the map shows.

use crate::bind::{Binds, Bound};
use crate::scope;

/// How far before a window a parent span may start and still be joined to
/// a child inside it. Bounds the parent side of the span self-joins.
pub const PARENT_LOOKBACK_NS: i64 = 3_600 * 1_000_000_000;

/// The calls from `from_ns` to `to_ns`: a child span whose parent belongs
/// to another service, counted per client and server with its errors and
/// average duration. With `envs`, both ends must be in one of them; each
/// name is bound. Both sides of the join are bounded in time: the child by
/// the window, the parent by the window plus [`PARENT_LOOKBACK_NS`] before
/// it, so a call whose parent started more than an hour before the window
/// opened is not counted.
#[must_use]
pub fn service_calls_sql(from_ns: i64, to_ns: i64, envs: &[String]) -> Bound {
    let mut binds = Binds::new();
    let child = scope::and(scope::in_list("c.target_environment", envs, &mut binds));
    let parent = scope::and(scope::in_list("p.target_environment", envs, &mut binds));
    let sql = format!(
        "SELECT p.service_name AS client, c.service_name AS server, COUNT(*) AS calls, \
         COUNT(*) FILTER (WHERE c.status_code = 'Error') AS errors, \
         AVG(c.duration_ns) AS avg_duration_ns \
         FROM spans c JOIN spans p ON c.parent_span_id = p.span_id \
         WHERE p.service_name <> c.service_name AND p.service_name <> '' \
         AND c.service_name <> '' AND c.ts_ns >= {from_ns} AND c.ts_ns < {to_ns} \
         AND p.ts_ns >= {parent_from} AND p.ts_ns < {to_ns}{child}{parent} \
         GROUP BY 1, 2",
        parent_from = from_ns - PARENT_LOOKBACK_NS,
    );
    Bound { sql, binds }
}

/// The statements of the calls, for the SQL corpus.
#[cfg(all(test, feature = "duckdb"))]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let prod = ["prod".to_string()];
    tumult_test_utils::sql_statements![service_calls_sql(
        1_774_900_000_000_000_000,
        1_774_986_400_000_000_000,
        &prod
    )]
}

#[cfg(all(test, feature = "duckdb"))]
mod tests {
    use super::*;
    use crate::{SpanRow, Store};

    const MINUTE: i64 = 60 * 1_000_000_000;
    /// The window of the tests opens here.
    const FROM: i64 = 1_000 * 60 * MINUTE;

    /// A span of `service`, at `ts_ns`, under the span `parent`.
    fn span(id: &str, service: &str, ts_ns: i64, parent: Option<&str>) -> SpanRow {
        SpanRow {
            ts_ns,
            trace_id: format!("trace-{id}"),
            span_id: id.into(),
            parent_span_id: parent.map(str::to_string),
            span_name: "GET /".into(),
            span_kind: "Server".into(),
            status_code: "Ok".into(),
            service_name: service.into(),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }

    #[test]
    fn a_call_counts_when_its_parent_started_up_to_an_hour_before_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
        let mut rows = Vec::new();
        for (call, parent_age) in [("near", 30 * MINUTE), ("far", 90 * MINUTE)] {
            let parent = format!("{call}-a");
            rows.push(span(&parent, "a", FROM - parent_age, None));
            rows.push(span(
                &format!("{call}-b"),
                "b",
                FROM + MINUTE,
                Some(&parent),
            ));
        }
        store.writer().unwrap().insert_spans(&rows).unwrap();

        let stmt = service_calls_sql(FROM, FROM + 60 * MINUTE, &[]);
        let found = store
            .read_only()
            .unwrap()
            .query_json_rows_bound(&stmt.sql, stmt.binds.params())
            .unwrap();

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["client"], "a");
        assert_eq!(found[0]["server"], "b");
        assert_eq!(
            found[0]["calls"], 1,
            "only the parent of an hour or less counts"
        );
    }
}
